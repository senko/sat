//! Helpers that the unit tests of this crate share. The integration tests
//! have their own in `tests/hostile.rs`.

use std::path::{Path, PathBuf};

/// A temporary directory that is removed when the guard drops, also when
/// the test panics.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// Creates an empty directory for the test `name`. The process ID keeps
    /// parallel test runs apart; TMPDIR is the checkout's `tmp/`
    /// (`.cargo/config.toml`).
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("sat-core-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        Self(dir)
    }

    /// The directory.
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
