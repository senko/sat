//! The environment of the child process (ADR 0007).
//!
//! The child gets the environment of the caller, with these changes:
//! `TERM`, `COLORTERM=truecolor`, `TERM_PROGRAM=sat`,
//! `TERM_PROGRAM_VERSION`; and without the variables that describe another
//! terminal that sat may have been started from.

use std::ffi::{OsStr, OsString};

use crate::terminfo;

/// A list of environment variables.
pub type Env = Vec<(OsString, OsString)>;

/// Variables that are removed by exact name.
const REMOVED_NAMES: [&str; 4] = ["VTE_VERSION", "WINDOWID", "TMUX", "TMUX_PANE"];

/// Variables that are removed by name prefix.
const REMOVED_PREFIXES: [&str; 4] = ["GHOSTTY_", "KITTY_", "ALACRITTY_", "WEZTERM_"];

/// The version that `TERM_PROGRAM_VERSION` reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn is_removed(name: &OsStr) -> bool {
    let bytes = name.as_encoded_bytes();
    REMOVED_NAMES.iter().any(|n| bytes == n.as_bytes())
        || REMOVED_PREFIXES
            .iter()
            .any(|p| bytes.starts_with(p.as_bytes()))
}

fn is_set_by_sat(name: &OsStr) -> bool {
    ["TERM", "COLORTERM", "TERM_PROGRAM", "TERM_PROGRAM_VERSION"]
        .iter()
        .any(|n| name.as_encoded_bytes() == n.as_bytes())
}

/// Builds the environment of the child from `base` (normally the caller's
/// environment) and the chosen `term`.
pub fn child_env(base: impl IntoIterator<Item = (OsString, OsString)>, term: &str) -> Env {
    let mut env: Env = base
        .into_iter()
        .filter(|(name, _)| !is_removed(name) && !is_set_by_sat(name))
        .collect();
    env.push(("TERM".into(), term.into()));
    env.push(("COLORTERM".into(), "truecolor".into()));
    env.push(("TERM_PROGRAM".into(), "sat".into()));
    env.push(("TERM_PROGRAM_VERSION".into(), VERSION.into()));
    env
}

/// Looks up `name` in an environment list.
pub fn get<'a>(env: &'a [(OsString, OsString)], name: &str) -> Option<&'a OsStr> {
    env.iter()
        .rev()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_os_str())
}

/// Chooses `TERM` for `base`: looks for the `xterm-ghostty` terminfo entry
/// in the directories that `base` implies.
pub fn choose_term(base: &[(OsString, OsString)]) -> &'static str {
    terminfo::choose_term(&terminfo::search_dirs(|name| get(base, name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(pairs: &[(&str, &str)]) -> Env {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    fn lookup<'a>(env: &'a Env, name: &str) -> Option<&'a str> {
        get(env, name).and_then(|v| v.to_str())
    }

    #[test]
    fn sets_the_terminal_variables() {
        let env = child_env(
            base(&[("TERM", "dumb"), ("COLORTERM", "no"), ("PATH", "/bin")]),
            "xterm-256color",
        );
        assert_eq!(lookup(&env, "TERM"), Some("xterm-256color"));
        assert_eq!(lookup(&env, "COLORTERM"), Some("truecolor"));
        assert_eq!(lookup(&env, "TERM_PROGRAM"), Some("sat"));
        assert_eq!(lookup(&env, "TERM_PROGRAM_VERSION"), Some(VERSION));
        assert_eq!(lookup(&env, "PATH"), Some("/bin"));
        assert_eq!(env.iter().filter(|(n, _)| n == "TERM").count(), 1);
    }

    #[test]
    fn removes_variables_of_other_terminals() {
        let env = child_env(
            base(&[
                ("VTE_VERSION", "7600"),
                ("WINDOWID", "1"),
                ("GHOSTTY_RESOURCES_DIR", "/x"),
                ("KITTY_WINDOW_ID", "1"),
                ("ALACRITTY_LOG", "/x"),
                ("WEZTERM_PANE", "1"),
                ("TMUX", "/tmp/tmux"),
                ("TMUX_PANE", "%1"),
                ("TERM_PROGRAM", "tmux"),
                ("TERM_PROGRAM_VERSION", "3"),
                ("KITTENS", "kept"),
                ("HOME", "/home/a"),
            ]),
            "xterm-ghostty",
        );
        let names: Vec<_> = env.iter().filter_map(|(n, _)| n.to_str()).collect();
        for gone in [
            "VTE_VERSION",
            "WINDOWID",
            "GHOSTTY_RESOURCES_DIR",
            "KITTY_WINDOW_ID",
            "ALACRITTY_LOG",
            "WEZTERM_PANE",
            "TMUX",
            "TMUX_PANE",
        ] {
            assert!(!names.contains(&gone), "{gone}");
        }
        assert_eq!(lookup(&env, "TERM_PROGRAM"), Some("sat"));
        assert_eq!(lookup(&env, "KITTENS"), Some("kept"));
        assert_eq!(lookup(&env, "HOME"), Some("/home/a"));
    }

    #[test]
    fn choose_term_uses_the_inherited_terminfo_dir() {
        let dir = std::env::temp_dir().join(format!("sat-env-terminfo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("x")).unwrap();
        let b = base(&[("TERMINFO", dir.to_str().unwrap())]);
        std::fs::write(dir.join("x").join("xterm-ghostty"), b"x").unwrap();
        let term = choose_term(&b);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(term, "xterm-ghostty");
    }
}
