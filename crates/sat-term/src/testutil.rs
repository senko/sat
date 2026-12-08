//! Helpers that the unit tests of this crate share. The integration tests
//! have their own in `tests/common/mod.rs`.

use std::path::PathBuf;

use crate::{Frame, Screen};

/// A temporary directory that is removed when the test ends.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Creates an empty directory for the test `name` (the process ID keeps
/// parallel test runs apart).
pub(crate) fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("sat-term-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    Scratch(dir)
}

/// Reads a full frame from `screen`. (`tests/common/mod.rs` has the same
/// function for the integration tests.)
pub(crate) fn frame_of(screen: &mut Screen) -> Frame {
    let mut frame = Frame::default();
    screen
        .read_frame(&mut frame, |_, _| true)
        .expect("read_frame");
    frame
}
