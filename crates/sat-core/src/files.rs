//! File helpers that config and state share: the XDG file location and the
//! capped read of a regular file.
//!
//! XDG base directories:
//! <https://specifications.freedesktop.org/basedir-spec/latest/>.

use std::{
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

/// `<base>/sat/<file>`, where `<base>` is `xdg` or, when `xdg` is empty or
/// relative (the XDG specification says to ignore it), `$HOME/<home_sub>`.
/// `None` when neither gives an absolute directory.
pub(crate) fn xdg_file(
    xdg: Option<OsString>,
    home: Option<OsString>,
    home_sub: &str,
    file: &str,
) -> Option<PathBuf> {
    let absolute = |v: Option<OsString>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg).or_else(|| absolute(home).map(|h| h.join(home_sub)))?;
    Some(base.join("sat").join(file))
}

/// Why [`read_regular_capped`] gave no bytes.
#[derive(Debug)]
pub(crate) enum ReadProblem {
    /// The path is not a regular file (a directory, FIFO or device).
    NotAFile,
    /// The file is larger than the cap.
    TooLarge,
    /// The metadata call or the open failed.
    Open(std::io::Error),
    /// The read failed.
    Read(std::io::Error),
}

/// Reads at most `max` bytes of the regular file at `path`; `Ok(None)` when
/// the file does not exist (also when it vanishes before the open). Only a
/// regular file is read: opening a FIFO without a writer would block, and a
/// device such as /dev/zero never ends.
pub(crate) fn read_regular_capped(path: &Path, max: usize) -> Result<Option<Vec<u8>>, ReadProblem> {
    match fs::metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(ReadProblem::NotAFile),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ReadProblem::Open(e)),
    }
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ReadProblem::Open(e)),
    };
    let mut bytes = Vec::new();
    // One byte more than the cap shows that the file is too large, without
    // reading all of a huge file.
    let limit = u64::try_from(max).unwrap_or(u64::MAX).saturating_add(1);
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(ReadProblem::Read)?;
    if bytes.len() > max {
        return Err(ReadProblem::TooLarge);
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    #[test]
    fn xdg_file_prefers_absolute_xdg_then_home() {
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(
            xdg_file(os("/x"), os("/h"), ".config", "f"),
            Some(PathBuf::from("/x/sat/f"))
        );
        assert_eq!(
            xdg_file(os("rel"), os("/h"), ".config", "f"),
            Some(PathBuf::from("/h/.config/sat/f"))
        );
        assert_eq!(xdg_file(os(""), os("rel"), ".config", "f"), None);
        assert_eq!(xdg_file(None, None, ".config", "f"), None);
    }

    #[test]
    fn read_regular_capped_cases() {
        let dir = Scratch::new("files");
        let file = dir.path().join("f");
        assert!(matches!(read_regular_capped(&file, 4), Ok(None)));
        fs::write(&file, b"abcd").expect("write");
        assert_eq!(
            read_regular_capped(&file, 4).expect("read"),
            Some(b"abcd".to_vec())
        );
        fs::write(&file, b"abcde").expect("write");
        assert!(matches!(
            read_regular_capped(&file, 4),
            Err(ReadProblem::TooLarge)
        ));
        assert!(matches!(
            read_regular_capped(dir.path(), 4),
            Err(ReadProblem::NotAFile)
        ));
    }
}
