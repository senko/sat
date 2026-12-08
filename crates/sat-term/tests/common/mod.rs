//! Helpers that the integration tests share. Each test binary uses a part.

use std::path::{Path, PathBuf};

use rustix::process::Pid;
use sat_term::{Frame, Screen, Session};

/// Creates an empty directory `<prefix>-<name>` in the test temp directory.
pub(crate) fn scratch(prefix: &str, name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{prefix}-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    dir
}

/// Reads a full frame from `screen`.
pub(crate) fn frame_of(screen: &mut Screen) -> Frame {
    let mut frame = Frame::default();
    screen
        .read_frame(&mut frame, |_, _| true)
        .expect("read_frame");
    frame
}

/// The process ID of the child of `session`.
pub(crate) fn pid_of(session: &Session) -> Pid {
    Pid::from_raw(i32::try_from(session.pid()).expect("pid fits")).expect("pid")
}
