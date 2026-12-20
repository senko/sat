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

/// Reads the file `rel` below `fixtures/`.
pub(crate) fn fixture(rel: &str) -> Vec<u8> {
    std::fs::read(fixtures().join(rel)).unwrap_or_else(|e| panic!("read fixture {rel}: {e}"))
}

/// Standard base64 with padding. This crate and `sat` (`tests/support`)
/// keep one copy each: there is no shared test crate.
pub(crate) fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let at = |i: usize| u32::from(c.get(i).copied().unwrap_or(0));
        let n = (at(0) << 16) | (at(1) << 8) | at(2);
        for i in 0..4 {
            if i <= c.len() {
                let index = usize::try_from((n >> (18 - 6 * i)) & 63).expect("6 bits");
                out.push(char::from(T.get(index).copied().expect("index below 64")));
            } else {
                out.push('=');
            }
        }
    }
    out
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
