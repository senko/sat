//! Finds out whether a terminfo entry exists on this machine, to choose
//! `TERM` (ADR 0007): `xterm-ghostty` if its entry is installed, else
//! `xterm-256color`.
//!
//! Search order, as in ncurses terminfo(5): `$TERMINFO`, `~/.terminfo`,
//! `$TERMINFO_DIRS`, then the system directories. A directory holds the
//! entry as `x/xterm-ghostty` (letter) or `78/xterm-ghostty` (hex code of the
//! first byte; used on case-insensitive file systems).

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

/// The terminal name that matches libghostty-vt's behaviour.
pub const GHOSTTY_TERM: &str = "xterm-ghostty";

/// The name that is used when [`GHOSTTY_TERM`] is not installed.
pub const FALLBACK_TERM: &str = "xterm-256color";

const SYSTEM_DIRS: [&str; 3] = ["/etc/terminfo", "/lib/terminfo", "/usr/share/terminfo"];

/// Returns the terminfo directories in search order. `get` looks up a
/// variable of the environment that the child inherits.
pub fn search_dirs<'a>(get: impl Fn(&str) -> Option<&'a OsStr>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = get("TERMINFO").filter(|d| !d.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(home) = get("HOME").filter(|h| !h.is_empty()) {
        dirs.push(Path::new(home).join(".terminfo"));
    }
    if let Some(list) = get("TERMINFO_DIRS") {
        // An empty element means the system default; the defaults follow.
        dirs.extend(std::env::split_paths(list).filter(|p| !p.as_os_str().is_empty()));
    }
    dirs.extend(SYSTEM_DIRS.iter().map(PathBuf::from));
    dirs
}

/// Returns true when one of `dirs` holds an entry for `name`.
pub fn entry_exists(dirs: &[PathBuf], name: &str) -> bool {
    let Some(first) = name.bytes().next() else {
        return false;
    };
    // A name with a path separator is not a terminfo name.
    if name.contains('/') || name.contains('\0') {
        return false;
    }
    let letter = char::from(first).to_string();
    let hex = format!("{first:02x}");
    dirs.iter()
        .any(|dir| dir.join(&letter).join(name).is_file() || dir.join(&hex).join(name).is_file())
}

/// Chooses `TERM`: [`GHOSTTY_TERM`] if installed in one of `dirs`, else
/// [`FALLBACK_TERM`].
pub fn choose_term(dirs: &[PathBuf]) -> &'static str {
    if entry_exists(dirs, GHOSTTY_TERM) {
        GHOSTTY_TERM
    } else {
        FALLBACK_TERM
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, fs};

    /// A temporary directory that is removed when the test ends.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("sat-terminfo-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    #[test]
    fn finds_letter_and_hex_subdirectories() {
        let (sa, sb, se) = (scratch("letter"), scratch("hex"), scratch("empty"));
        let (a, b, empty) = (sa.0.clone(), sb.0.clone(), se.0.clone());
        fs::create_dir_all(a.join("x")).unwrap();
        fs::write(a.join("x").join(GHOSTTY_TERM), b"x").unwrap();
        fs::create_dir_all(b.join("78")).unwrap();
        fs::write(b.join("78").join(GHOSTTY_TERM), b"x").unwrap();
        assert!(entry_exists(std::slice::from_ref(&a), GHOSTTY_TERM));
        assert!(entry_exists(std::slice::from_ref(&b), GHOSTTY_TERM));
        assert!(!entry_exists(std::slice::from_ref(&empty), GHOSTTY_TERM));
        assert!(entry_exists(&[empty, a], GHOSTTY_TERM));
        assert_eq!(choose_term(&[b]), GHOSTTY_TERM);
    }

    #[test]
    fn falls_back_to_xterm_256color() {
        let empty = scratch("fallback");
        assert_eq!(choose_term(std::slice::from_ref(&empty.0)), FALLBACK_TERM);
        assert_eq!(choose_term(&[]), FALLBACK_TERM);
    }

    #[test]
    fn odd_names_do_not_match() {
        let scratch = scratch("odd");
        let dir = scratch.0.clone();
        assert!(!entry_exists(std::slice::from_ref(&dir), ""));
        assert!(!entry_exists(&[dir], "../x"));
    }

    #[test]
    fn search_order() {
        let vars: Vec<(&str, OsString)> = vec![
            ("TERMINFO", "/t".into()),
            ("HOME", "/h".into()),
            ("TERMINFO_DIRS", "/a::/b".into()),
        ];
        let get = |k: &str| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.as_os_str())
        };
        let dirs = search_dirs(get);
        let expected: Vec<PathBuf> = [
            "/t",
            "/h/.terminfo",
            "/a",
            "/b",
            "/etc/terminfo",
            "/lib/terminfo",
            "/usr/share/terminfo",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(dirs, expected);
    }

    #[test]
    fn search_with_empty_environment() {
        let dirs = search_dirs(|_| None);
        assert_eq!(dirs.len(), 3);
    }
}
