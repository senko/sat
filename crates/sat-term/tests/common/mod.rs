//! Helpers that the integration tests share. Each test binary uses a part.

use std::{
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    time::Instant,
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::{Pid, PidfdFlags, pidfd_open},
};
use sat_term::{Frame, Screen, Session};

/// Creates an empty directory `<prefix>-<name>` in the test temp directory.
pub(crate) fn scratch(prefix: &str, name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{prefix}-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the scratch directory");
    dir
}

/// The `fixtures/` directory of the repository.
pub(crate) fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// Reads a full frame from `screen`. (`src/testutil.rs` has the same
/// function for the unit tests: a unit test and an integration test cannot
/// share a module.)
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

/// Opens a pidfd for `pid`. Open it before the child can be reaped.
pub(crate) fn open_pidfd(pid: Pid) -> OwnedFd {
    pidfd_open(pid, PidfdFlags::empty()).expect("pidfd_open")
}

/// Waits until the process of `pidfd` exits or `deadline` passes. True when
/// it exited. Does not reap the process.
pub(crate) fn wait_pidfd(pidfd: &OwnedFd, deadline: Instant) -> bool {
    let left = deadline.saturating_duration_since(Instant::now());
    let spec = Timespec {
        tv_sec: left.as_secs().try_into().expect("seconds"),
        tv_nsec: 0,
    };
    let mut fds = [PollFd::new(pidfd, PollFlags::IN)];
    poll(&mut fds, Some(&spec)).expect("poll") == 1
}
