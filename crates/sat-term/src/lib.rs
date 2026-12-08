//! Terminal sessions for sat.
//!
//! A session joins a libghostty-vt terminal (parser, screen, scrollback)
//! with the PTY of a child process. This crate does not depend on GTK, so
//! its tests run without a display. For now it holds only the terminal
//! state. The PTY comes with milestone 1 (docs/roadmap.md).

use libghostty_vt::{
    Terminal,
    fmt::{Format, Formatter},
};

/// Errors from the terminal engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// libghostty-vt reported an error.
    #[error("libghostty-vt: {0}")]
    Vt(#[from] libghostty_vt::Error),
}

/// The terminal state of one shell: screen, cursor and scrollback.
pub struct Screen {
    terminal: Terminal<'static>,
}

impl Screen {
    /// Creates an empty screen with `cols` columns and `rows` rows.
    pub fn new(cols: u16, rows: u16) -> Result<Self, Error> {
        Ok(Self {
            terminal: Terminal::new(cols, rows)?,
        })
    }

    /// Processes output of the child process (text and control sequences).
    pub fn feed(&mut self, bytes: &[u8]) {
        self.terminal.vt_write(bytes);
    }

    /// Returns the text of the screen, without styles and without
    /// trailing whitespace. Invalid UTF-8 becomes U+FFFD.
    pub fn plain_text(&self) -> Result<String, Error> {
        let mut formatter = Formatter::new(&self.terminal)?;
        formatter.set_format(Format::Plain)?.set_trim(true)?;
        let bytes = formatter.format_alloc(None)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Returns the version of the libghostty-vt library, for example "1.0.2".
pub fn engine_version() -> String {
    libghostty_vt::build_info::version_string()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_drops_styles_and_handles_line_ends() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"hello \x1b[1;31mworld\x1b[0m\r\nsecond line");
        assert_eq!(screen.plain_text().unwrap(), "hello world\nsecond line");
    }

    #[test]
    fn invalid_bytes_do_not_panic() {
        let mut screen = Screen::new(10, 3).unwrap();
        screen.feed(&[0xff, 0xfe, 0x1b, b'[', 0xc3, b'x', 0x9b, 0x00]);
        assert!(screen.plain_text().is_ok());
    }

    #[test]
    fn engine_version_is_the_pinned_release() {
        assert_eq!(engine_version(), "1.0.2");
    }
}
