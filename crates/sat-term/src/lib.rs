//! Terminal sessions for sat.
//!
//! A [`Session`] joins a libghostty-vt terminal ([`Screen`]) with the PTY of
//! a child process (ADR 0007). The crate does not depend on GTK or GLib, so
//! its tests run without a display. The caller (the `sat` crate) owns the
//! event loop: it watches [`Session::fd`], calls [`Session::read_available`]
//! when the fd is readable, and drains [`Screen::take_events`].
//!
//! Besides the session, the crate holds the pure helpers that start a child
//! (shell lookup, terminfo lookup, the child environment in [`env`], of
//! which only the [`env::Env`] type and `choose_term` are public) and the
//! fixture recorder `sat-record`.

pub mod activity;
pub mod env;
pub mod frame;
pub mod image;
pub mod input;
pub mod link;
pub mod mouse;
pub mod screen;
pub mod selection;
pub mod session;
mod shell;
mod terminfo;
#[cfg(test)]
mod testutil;

pub use frame::Frame;
pub use image::{
    DEFAULT_IMAGE_STORAGE_LIMIT, ImageLayer, ImagePixels, ImagePlacement, MAX_IMAGE_PLACEMENTS,
    PixelFormat, init,
};
pub use input::{Action, Key, KeyEvent, Mods};
pub use link::{Link, LinkKind, Refused, Span, check_open, display_target, local_host_name};
pub use mouse::{MouseAction, MouseButton, MouseEvent};
pub use screen::{
    ClipboardTarget, DEFAULT_SCROLLBACK_LINES, Event, MAX_CLIPBOARD_BYTES, MAX_PASTE_BYTES,
    Progress, PromptMark, Screen, ScreenOptions, ScrollPosition, StatusKind, StatusState,
};
pub use selection::Pointer;
pub use session::{Poll, ReadOutcome, Session, SessionOptions, live_sessions};

/// Errors from the terminal engine and the PTY.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// libghostty-vt reported an error.
    #[error("libghostty-vt: {0}")]
    Vt(#[from] libghostty_vt::Error),
    /// A system call on the PTY or the child failed.
    #[error("{what}: {source}")]
    Io {
        /// The operation that failed.
        what: &'static str,
        /// The cause.
        source: std::io::Error,
    },
    /// The PTY could not be opened or the child could not be started.
    #[error("cannot start {program}: {source}")]
    Spawn {
        /// The program that sat tried to start.
        program: String,
        /// The cause.
        source: pty_process::Error,
    },
    /// The PTY could not be resized.
    #[error("cannot resize the PTY: {0}")]
    Resize(pty_process::Error),
    /// The input buffer is full; the input was not queued.
    #[error("the pending input buffer is full")]
    InputBufferFull,
    /// The pasted text is longer than [`MAX_PASTE_BYTES`].
    #[error("the pasted text is too large")]
    PasteTooLarge,
}

/// Returns the version of the libghostty-vt library, for example "1.0.2".
pub fn engine_version() -> String {
    init();
    libghostty_vt::build_info::version_string()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_version_is_the_pinned_release() {
        assert_eq!(engine_version(), "1.0.2");
    }
}
