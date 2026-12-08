//! Which shell sat starts (ADR 0007): `$SHELL`, else the shell in the user's
//! line of `/etc/passwd`, else `/bin/bash`.
//!
//! The passwd format is described in passwd(5):
//! `name:password:uid:gid:gecos:home:shell`.

use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

/// The shell of last resort.
pub(crate) const FALLBACK_SHELL: &str = "/bin/bash";

/// The fields of a passwd line that sat uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PasswdEntry {
    /// The home directory, when the field is not empty.
    pub(crate) home: Option<PathBuf>,
    /// The login shell, when the field is not empty.
    pub(crate) shell: Option<PathBuf>,
}

/// Finds the line of user `uid` in the text of a passwd file. Lines that do
/// not parse are skipped.
pub(crate) fn find_passwd_entry(passwd: &str, uid: u32) -> Option<PasswdEntry> {
    passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let line_uid: u32 = fields.nth(2)?.parse().ok()?;
        if line_uid != uid {
            return None;
        }
        // After uid: gid, gecos, home, shell.
        let mut rest = fields.skip(1);
        let _gecos = rest.next()?;
        let non_empty = |s: Option<&str>| s.filter(|s| !s.is_empty()).map(PathBuf::from);
        let home = non_empty(rest.next());
        let shell = non_empty(rest.next());
        Some(PasswdEntry { home, shell })
    })
}

/// Reads the passwd entry of the current user from `/etc/passwd`.
pub(crate) fn current_user_entry() -> Option<PasswdEntry> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    find_passwd_entry(&text, rustix::process::getuid().as_raw())
}

/// Chooses the shell: `env_shell` (the value of `$SHELL`) if not empty,
/// else `passwd_shell`, else [`FALLBACK_SHELL`].
pub(crate) fn resolve_shell(env_shell: Option<&OsStr>, passwd_shell: Option<&PathBuf>) -> OsString {
    if let Some(shell) = env_shell.filter(|s| !s.is_empty()) {
        return shell.to_owned();
    }
    if let Some(shell) = passwd_shell.filter(|s| !s.as_os_str().is_empty()) {
        return shell.clone().into_os_string();
    }
    OsString::from(FALLBACK_SHELL)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
        garbage line\n\
        bad:x:notanumber:0::/x:/bin/sh\n\
        alice:x:1000:1000:Alice,,,:/home/alice:/usr/bin/zsh\n\
        nobody:x:65534:65534:nobody:/nonexistent:\n";

    #[test]
    fn passwd_entry_by_uid() {
        let e = find_passwd_entry(PASSWD, 1000).unwrap();
        assert_eq!(e.home, Some(PathBuf::from("/home/alice")));
        assert_eq!(e.shell, Some(PathBuf::from("/usr/bin/zsh")));
        assert_eq!(
            find_passwd_entry(PASSWD, 0).unwrap().shell,
            Some("/bin/bash".into())
        );
    }

    #[test]
    fn passwd_empty_shell_and_missing_user() {
        assert_eq!(find_passwd_entry(PASSWD, 65534).unwrap().shell, None);
        assert_eq!(find_passwd_entry(PASSWD, 4242), None);
        assert_eq!(find_passwd_entry("", 0), None);
        assert_eq!(find_passwd_entry("a:b:0", 0), None);
    }

    #[test]
    fn env_shell_wins() {
        let passwd = PathBuf::from("/usr/bin/zsh");
        assert_eq!(
            resolve_shell(Some(OsStr::new("/usr/bin/fish")), Some(&passwd)),
            "/usr/bin/fish"
        );
    }

    #[test]
    fn passwd_shell_when_env_is_unset_or_empty() {
        let passwd = PathBuf::from("/usr/bin/zsh");
        assert_eq!(resolve_shell(None, Some(&passwd)), "/usr/bin/zsh");
        assert_eq!(
            resolve_shell(Some(OsStr::new("")), Some(&passwd)),
            "/usr/bin/zsh"
        );
    }

    #[test]
    fn bash_as_last_resort() {
        assert_eq!(resolve_shell(None, None), "/bin/bash");
        assert_eq!(
            resolve_shell(Some(OsStr::new("")), Some(&PathBuf::new())),
            "/bin/bash"
        );
    }
}
