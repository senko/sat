//! The terminal state of one shell, and the events that its effects produce.
//!
//! [`Screen`] wraps a libghostty-vt terminal. Bytes from the child go in
//! with [`Screen::feed`]. Requests of the program (title, bell, working
//! directory, notification, progress) become plain-data [`Event`]s that the
//! caller drains with [`Screen::take_events`]. Answers to queries of the
//! program (DSR, DA, XTVERSION, size reports) are collected as bytes for the
//! PTY, drained with [`Screen::take_replies`].
//!
//! Sequences: <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>
//! (XTVERSION, DSR, DA, XTWINOPS), OSC 7 (working directory), OSC 9 and
//! OSC 777 (notification), OSC 9;4 (progress, `ConEmu`).
//!
//! libghostty-vt aborts the process when a callback panics. The callbacks
//! here do not index, unwrap or allocate without bound.

use libghostty_vt::{
    Terminal,
    effect::{
        DesktopNotification, OnBell, OnDesktopNotification, OnProgressReport, OnPtyWrite,
        OnPwdChanged, OnSize, OnTitleChanged, OnXtversion, ProgressReport, ProgressState,
    },
    fmt::{Format, Formatter},
    mode::Mode,
    point::{Coordinate, Point},
    report::SizeReportSize,
    selection::Selection,
    terminal::ScrollViewport,
};

use crate::{
    Error,
    frame::{DEFAULT_BACKGROUND, DEFAULT_FOREGROUND, Frame, Reader, RowKey},
    input::KeyEvent,
};

/// The most events that the screen keeps between two calls of
/// [`Screen::take_events`]. A program that floods the terminal with bells
/// or titles cannot grow the queue without bound; later events are dropped.
const MAX_EVENTS: usize = 1024;

/// The most reply bytes that the screen keeps between two calls of
/// [`Screen::take_replies`].
const MAX_REPLY_BYTES: usize = 64 * 1024;

/// The longest text (title, directory, notification) that an event keeps,
/// in bytes. The rest is cut at a character boundary.
const MAX_TEXT_BYTES: usize = 4096;

/// The default number of scrollback lines (roadmap M1 item 6).
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;

/// Bytes of scrollback memory that [`Screen`] allows per line of the line
/// limit. libghostty-vt stores 8 bytes per cell, so 4 KiB covers a line of
/// 512 columns; styles, hyperlinks and graphemes add to that, and the
/// engine prunes whole pages (about 400 KB) only. The byte limit must be
/// large, because libghostty-vt's own default (10,000 bytes, one page)
/// would cut the history to a few hundred lines. With a narrower terminal
/// the line limit decides; the byte limit only bounds a wide terminal
/// with many styles (10,000 lines: about 41 MB at most, plus one page).
const SCROLLBACK_BYTES_PER_LINE: usize = 4096;

/// The engine prunes whole pages and can keep fewer lines than its limit
/// (measured: 9,900 to 9,980 of 10,000 at 80 to 300 columns). The screen
/// gives it a limit that is larger by `1 / SCROLLBACK_MARGIN_DIVISOR`, so
/// that it keeps at least the requested lines at 20 columns and wider
/// (measured with limits of 10,000 to 11,000).
const SCROLLBACK_MARGIN_DIVISOR: usize = 10;

/// Settings that a [`Screen`] gets when it is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenOptions {
    /// The least lines that the primary screen keeps above the visible
    /// rows, for limits of several thousand lines at 20 columns and wider.
    /// The screen allows 10 % more, and the engine prunes whole pages, so
    /// it keeps about that many; small limits are rounded to a page (a
    /// limit of 200 keeps about 110 lines at 200 columns). `0` turns the
    /// scrollback off.
    pub scrollback_lines: usize,
}

impl Default for ScreenOptions {
    fn default() -> Self {
        Self {
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
        }
    }
}

/// Where the viewport is in the scrollable area (scrollback plus the
/// active area), in rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollPosition {
    /// Rows above the top of the viewport. `0` is the oldest row.
    pub offset: u64,
    /// All rows: scrollback plus the active area.
    pub total: u64,
    /// The rows of the viewport.
    pub visible: u64,
}

impl ScrollPosition {
    /// True when the viewport shows the active area (the bottom).
    pub fn at_bottom(&self) -> bool {
        self.offset.saturating_add(self.visible) >= self.total
    }
}

/// Progress state of an OSC 9;4 report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// Remove the progress indication.
    Remove,
    /// Determinate progress.
    Set,
    /// A failed state.
    Error,
    /// Indeterminate progress.
    Indeterminate,
    /// Paused.
    Pause,
}

/// Something that the running program asked the terminal to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The title changed (OSC 0 or OSC 2). Invalid UTF-8 became U+FFFD.
    TitleChanged(String),
    /// A BEL character arrived.
    Bell,
    /// The working directory changed (OSC 7). The value is the raw URI,
    /// for example `file://host/home/user`; an empty value clears it.
    WorkingDirectory(String),
    /// A desktop notification (OSC 9 or OSC 777). The text is untrusted.
    Notification {
        /// Title; empty when the protocol has none.
        title: String,
        /// Body text.
        body: String,
    },
    /// A progress report (OSC 9;4).
    ProgressReport {
        /// The state.
        state: Progress,
        /// Percentage 0 to 100, when the program gave one.
        percent: Option<u8>,
    },
}

/// Collects effects of the terminal. Lives inside the libghostty-vt
/// terminal as its effect handler.
struct Handler {
    events: Vec<Event>,
    replies: Vec<u8>,
    /// Cell size in pixels; `None` while unknown (size reports then say 0).
    cell_px: Option<(u32, u32)>,
}

impl Handler {
    fn push(&mut self, event: Event) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(event);
        }
    }
}

/// Converts bytes from the program to a string: invalid UTF-8 becomes
/// U+FFFD, and the text is cut at [`MAX_TEXT_BYTES`].
fn text(bytes: &[u8]) -> String {
    let mut s = String::from_utf8_lossy(bytes).into_owned();
    if s.len() > MAX_TEXT_BYTES {
        let mut end = MAX_TEXT_BYTES;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

impl OnPtyWrite for Handler {
    fn on_pty_write<'t>(&mut self, _terminal: &'t Terminal<'_>, data: &'t [u8]) {
        if self.replies.len().saturating_add(data.len()) <= MAX_REPLY_BYTES {
            self.replies.extend_from_slice(data);
        }
    }
}

impl OnBell for Handler {
    fn on_bell(&mut self, _terminal: &Terminal<'_>) {
        // Collapse a run of bells into one event.
        if self.events.last() != Some(&Event::Bell) {
            self.push(Event::Bell);
        }
    }
}

impl OnTitleChanged for Handler {
    fn on_title_changed(&mut self, terminal: &Terminal<'_>) {
        let title = terminal.title().map(text).unwrap_or_default();
        self.push(Event::TitleChanged(title));
    }
}

impl OnPwdChanged for Handler {
    fn on_pwd_changed(&mut self, terminal: &Terminal<'_>) {
        let pwd = terminal.pwd().map(text).unwrap_or_default();
        self.push(Event::WorkingDirectory(pwd));
    }
}

impl OnDesktopNotification for Handler {
    fn on_desktop_notification<'t>(
        &mut self,
        _terminal: &'t Terminal<'_>,
        notification: DesktopNotification<'t>,
    ) {
        self.push(Event::Notification {
            title: text(notification.title()),
            body: text(notification.body()),
        });
    }
}

impl OnProgressReport for Handler {
    fn on_progress_report<'t>(&mut self, _terminal: &'t Terminal<'_>, report: ProgressReport<'t>) {
        let state = match report.state() {
            Ok(ProgressState::Remove) => Progress::Remove,
            Ok(ProgressState::Set) => Progress::Set,
            Ok(ProgressState::Error) => Progress::Error,
            Ok(ProgressState::Indeterminate) => Progress::Indeterminate,
            Ok(ProgressState::Pause) => Progress::Pause,
            // A state that these bindings do not know.
            _ => return,
        };
        self.push(Event::ProgressReport {
            state,
            percent: report.progress(),
        });
    }
}

impl OnXtversion for Handler {
    fn on_xtversion<'t>(&mut self, _terminal: &'t Terminal<'_>) -> Option<&'t [u8]> {
        Some(concat!("sat ", env!("CARGO_PKG_VERSION")).as_bytes())
    }
}

impl OnSize for Handler {
    fn on_size(&mut self, terminal: &Terminal<'_>) -> Option<SizeReportSize> {
        // Zero cell size means unknown; programs treat it so.
        let (cell_width, cell_height) = self.cell_px.unwrap_or((0, 0));
        Some(SizeReportSize {
            rows: terminal.rows().ok()?,
            columns: terminal.cols().ok()?,
            cell_width,
            cell_height,
        })
    }
}

/// The terminal state of one shell: screen, cursor and scrollback.
pub struct Screen {
    terminal: Terminal<'static>,
    /// The key encoder; its options follow the terminal's modes.
    encoder: libghostty_vt::key::Encoder<'static>,
    /// The render state that [`Screen::read_frame`] reads.
    reader: Reader,
}

impl Screen {
    /// Creates an empty screen with `cols` columns and `rows` rows.
    ///
    /// Grapheme clustering (mode 2027) is on (ADR 0006). The default
    /// colors are [`DEFAULT_FOREGROUND`] and [`DEFAULT_BACKGROUND`] with
    /// libghostty-vt's default palette. The cell size is unknown until
    /// [`Screen::resize`] sets it.
    pub fn new(cols: u16, rows: u16) -> Result<Self, Error> {
        Self::with_options(cols, rows, ScreenOptions::default())
    }

    /// Like [`Screen::new`], with `options`.
    pub fn with_options(cols: u16, rows: u16, options: ScreenOptions) -> Result<Self, Error> {
        let mut terminal = Terminal::new(cols, rows)?;
        let lines = options.scrollback_lines;
        terminal
            .set_scrollback_max_lines(Some(
                lines.saturating_add(lines / SCROLLBACK_MARGIN_DIVISOR),
            ))?
            .set_scrollback_max_bytes(Some(lines.saturating_mul(SCROLLBACK_BYTES_PER_LINE)))?;
        let handler = Handler {
            events: Vec::new(),
            replies: Vec::new(),
            cell_px: None,
        };
        terminal
            .register_effects(handler)?
            .with_on_pty_write()?
            .with_on_bell()?
            .with_on_title_changed()?
            .with_on_pwd_changed()?
            .with_on_desktop_notification()?
            .with_on_progress_report()?
            .with_on_xtversion()?
            .with_on_size()?;
        terminal.set_mode(Mode::GRAPHEME_CLUSTER, true)?;
        terminal
            .set_default_fg_color(Some(DEFAULT_FOREGROUND.into()))?
            .set_default_bg_color(Some(DEFAULT_BACKGROUND.into()))?;
        Ok(Self {
            terminal,
            encoder: libghostty_vt::key::Encoder::new()?,
            reader: Reader::new()?,
        })
    }

    /// Processes output of the child process (text and control sequences).
    pub fn feed(&mut self, bytes: &[u8]) {
        self.terminal.vt_write(bytes);
    }

    /// Changes the size in cells and the size of one cell in pixels
    /// (`0` means unknown; size reports then say 0 for the cell size).
    pub fn resize(
        &mut self,
        cols: u16,
        rows: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> Result<(), Error> {
        self.terminal
            .resize(cols, rows, cell_width_px, cell_height_px)?;
        if let Ok(handler) = self.terminal.effect_handler_mut::<Handler>() {
            handler.cell_px = (cell_width_px > 0 && cell_height_px > 0)
                .then_some((cell_width_px, cell_height_px));
        }
        Ok(())
    }

    /// Returns the number of columns.
    pub fn cols(&self) -> u16 {
        self.terminal.cols().unwrap_or(0)
    }

    /// Returns the number of rows.
    pub fn rows(&self) -> u16 {
        self.terminal.rows().unwrap_or(0)
    }

    /// Tells whether the alternate screen is active (full-screen programs
    /// such as `less` and `vim`). It has no scrollback.
    pub fn is_alternate_screen(&self) -> bool {
        matches!(
            self.terminal.active_screen(),
            Ok(libghostty_vt::screen::Screen::Alternate)
        )
    }

    /// Tells whether the program wants the wheel as arrow keys in the
    /// alternate screen (alternate scroll, mode 1007; on by default).
    pub fn alternate_scroll(&self) -> bool {
        self.terminal.mode(Mode::ALT_SCROLL).unwrap_or(true)
    }

    /// Scrolls the viewport by `rows`: negative up (to older rows),
    /// positive down. The viewport stops at the top and at the bottom.
    pub fn scroll_rows(&mut self, rows: isize) {
        self.scroll(ScrollViewport::Delta(rows));
    }

    /// Scrolls the viewport by `pages` of the visible rows: negative up,
    /// positive down.
    pub fn scroll_pages(&mut self, pages: isize) {
        let page = isize::try_from(self.rows().max(1)).unwrap_or(1);
        self.scroll_rows(pages.saturating_mul(page));
    }

    /// Scrolls the viewport to the oldest row.
    pub fn scroll_to_top(&mut self) {
        self.scroll(ScrollViewport::Top);
    }

    /// Scrolls the viewport to the active area. Does nothing when it is
    /// there already.
    pub fn scroll_to_bottom(&mut self) {
        self.scroll(ScrollViewport::Bottom);
    }

    fn scroll(&mut self, to: ScrollViewport) {
        if let Err(e) = self.terminal.scroll_viewport(to) {
            log::debug!("cannot scroll the viewport: {e}");
        }
    }

    /// The position of the viewport, `None` when the engine cannot tell.
    pub fn scroll_position(&self) -> Option<ScrollPosition> {
        let bar = self.terminal.scrollbar().ok()?;
        Some(ScrollPosition {
            offset: bar.offset,
            total: bar.total,
            visible: bar.len,
        })
    }

    /// Returns and clears the queued events, oldest first.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.terminal
            .effect_handler_mut::<Handler>()
            .map(|h| std::mem::take(&mut h.events))
            .unwrap_or_default()
    }

    /// Returns and clears the bytes that the terminal wants to send to the
    /// child: answers to DSR, DA, XTVERSION and size queries.
    pub fn take_replies(&mut self) -> Vec<u8> {
        self.terminal
            .effect_handler_mut::<Handler>()
            .map(|h| std::mem::take(&mut h.replies))
            .unwrap_or_default()
    }

    /// Tells whether the screen looks different from the last frame that
    /// [`Screen::read_frame`] produced (text, attributes, colors or cursor).
    /// Call it after feeding output, to decide whether to redraw. An error
    /// counts as a change.
    pub fn needs_redraw(&mut self) -> bool {
        self.reader.changed(&self.terminal).unwrap_or(true)
    }

    /// Fills `frame` with the visible screen, and marks the screen as
    /// drawn.
    ///
    /// For each row, `want(key, dirty)` decides whether the row's cells are
    /// read: a renderer that caches rows by [`RowKey`] asks only for dirty
    /// rows and rows that it does not have. The cells of the cursor row are
    /// always read. On an error, `frame` may hold a partial frame.
    pub fn read_frame(
        &mut self,
        frame: &mut Frame,
        want: impl FnMut(RowKey, bool) -> bool,
    ) -> Result<(), Error> {
        self.reader.read(&self.terminal, frame, want)
    }

    /// Encodes a key event for the program, with the encoder options taken
    /// from the terminal's current modes. The result may be empty (for
    /// example a release in the legacy encoding, or a composing key).
    pub fn encode_key(&mut self, event: &KeyEvent) -> Result<Vec<u8>, Error> {
        self.encoder.set_options_from_terminal(&self.terminal);
        crate::input::encode(&mut self.encoder, event)
    }

    /// The focus report for gained or lost focus (`CSI I`, `CSI O`), or
    /// `None` while the program has not enabled focus reporting (mode
    /// 1004).
    pub fn encode_focus(&self, gained: bool) -> Option<Vec<u8>> {
        if !self.terminal.mode(Mode::FOCUS_EVENT).unwrap_or(false) {
            return None;
        }
        let event = if gained {
            libghostty_vt::focus::Event::Gained
        } else {
            libghostty_vt::focus::Event::Lost
        };
        let mut buf = [0u8; 8];
        let n = event.encode(&mut buf).ok()?;
        buf.get(..n).map(<[u8]>::to_vec)
    }

    /// Returns the text of the viewport (the rows that the user sees:
    /// scrolled back, they are not the active area), without styles and
    /// without trailing whitespace. Invalid UTF-8 becomes U+FFFD.
    pub fn plain_text(&self) -> Result<String, Error> {
        let last = Coordinate {
            x: self.terminal.cols()?.saturating_sub(1),
            y: u32::from(self.terminal.rows()?.saturating_sub(1)),
        };
        let first = Coordinate { x: 0, y: 0 };
        let selection = Selection::new(
            &self.terminal,
            self.terminal.grid_ref(Point::Viewport(first))?,
            self.terminal.grid_ref(Point::Viewport(last))?,
            false,
        );
        let mut formatter = Formatter::new(&self.terminal)?;
        formatter
            .set_format(Format::Plain)?
            .set_trim(true)?
            .set_selection(Some(selection))?;
        let bytes = formatter.format_alloc(None)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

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
    fn events_from_effects() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"\x1b]2;my title\x07\x07\x07");
        screen.feed(b"\x1b]7;file://host/tmp/a%20b\x1b\\");
        screen.feed(b"\x1b]9;hello there\x07");
        screen.feed(b"\x1b]9;4;1;42\x07");
        assert_eq!(
            screen.take_events(),
            vec![
                Event::TitleChanged("my title".into()),
                Event::Bell,
                Event::WorkingDirectory("file://host/tmp/a%20b".into()),
                Event::Notification {
                    title: String::new(),
                    body: "hello there".into()
                },
                Event::ProgressReport {
                    state: Progress::Set,
                    percent: Some(42)
                },
            ]
        );
        assert_eq!(screen.take_events(), Vec::new());
    }

    #[test]
    fn invalid_utf8_in_title_and_notification() {
        let mut screen = Screen::new(20, 4).unwrap();
        // libghostty-vt drops a title that is not UTF-8 and keeps the
        // notification bytes as they are; the event text is lossy.
        screen.feed(b"\x1b]2;a\xff\xfeb\x07\x1b]9;x\xc3\x28y\x07");
        let events = screen.take_events();
        assert!(events.iter().any(|e| matches!(
            e,
            Event::Notification { body, .. } if body.contains('\u{fffd}')
        )));
    }

    #[test]
    fn event_queue_is_bounded() {
        let mut screen = Screen::new(20, 4).unwrap();
        for i in 0..(MAX_EVENTS * 2) {
            screen.feed(format!("\x1b]2;t{i}\x07").as_bytes());
        }
        assert_eq!(screen.take_events().len(), MAX_EVENTS);
    }

    #[test]
    fn dsr_is_answered() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"ab\x1b[6n");
        assert_eq!(screen.take_replies(), b"\x1b[1;3R");
        assert_eq!(screen.take_replies(), b"");
    }

    #[test]
    fn device_attributes_are_answered() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"\x1b[c\x1b[>c");
        let replies = screen.take_replies();
        let s = String::from_utf8_lossy(&replies);
        assert!(s.contains("\x1b[?"), "{s:?}");
        assert!(s.contains("\x1b[>"), "{s:?}");
    }

    #[test]
    fn xtversion_names_sat() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"\x1b[>q");
        let replies = screen.take_replies();
        let s = String::from_utf8_lossy(&replies);
        assert!(s.contains("sat 0."), "{s:?}");
    }

    #[test]
    fn size_report_uses_the_cell_size() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"\x1b[18t\x1b[16t");
        assert_eq!(screen.take_replies(), b"\x1b[8;4;20t\x1b[6;0;0t");
        screen.resize(20, 4, 9, 18).unwrap();
        screen.feed(b"\x1b[16t");
        assert_eq!(screen.take_replies(), b"\x1b[6;18;9t");
    }

    #[test]
    fn grapheme_clustering_is_on() {
        let mut screen = Screen::new(20, 4).unwrap();
        // Thumbs up with skin tone: one cluster, two cells.
        screen.feed("\u{1f44d}\u{1f3fd}x".as_bytes());
        assert_eq!(screen.terminal.cursor_x().unwrap(), 3);
    }

    /// Feeds the numbers `1..=n`, one per line.
    fn feed_numbers(screen: &mut Screen, n: usize) {
        let mut out = String::new();
        for i in 1..=n {
            let _ = write!(out, "{i}\r\n");
        }
        screen.feed(out.as_bytes());
    }

    #[test]
    fn scrollback_keeps_at_least_the_default_lines() {
        let mut screen = Screen::new(80, 24).unwrap();
        feed_numbers(&mut screen, 12_000);
        let pos = screen.scroll_position().unwrap();
        assert!(pos.at_bottom());
        assert!(pos.total >= 10_000 + 24, "only {} rows kept", pos.total);
        screen.scroll_to_top();
        let text = screen.plain_text().unwrap();
        let first: usize = text.lines().next().unwrap().trim().parse().unwrap();
        assert!(first <= 2001, "the oldest row is {first}");
    }

    #[test]
    fn scrollback_of_wide_colored_lines_keeps_the_lines() {
        let mut screen = Screen::new(200, 24).unwrap();
        let mut out = String::new();
        for i in 0..12_000 {
            let _ = write!(out, "\x1b[3{}m{i} {}\x1b[0m\r\n", i % 8, "x".repeat(190));
        }
        screen.feed(out.as_bytes());
        assert!(screen.scroll_position().unwrap().total >= 10_024);
    }

    #[test]
    fn scrollback_line_limit_is_an_option() {
        let mut screen = Screen::with_options(
            80,
            24,
            ScreenOptions {
                scrollback_lines: 100,
            },
        )
        .unwrap();
        feed_numbers(&mut screen, 20_000);
        let total = screen.scroll_position().unwrap().total;
        assert!((124..2000).contains(&total), "{total}");
        let mut off = Screen::with_options(
            80,
            24,
            ScreenOptions {
                scrollback_lines: 0,
            },
        )
        .unwrap();
        feed_numbers(&mut off, 100);
        assert_eq!(off.scroll_position().unwrap().total, 24);
    }

    #[test]
    fn scrolling_moves_the_viewport() {
        let mut screen = Screen::new(20, 5).unwrap();
        feed_numbers(&mut screen, 100);
        let bottom = screen.scroll_position().unwrap();
        assert!(bottom.at_bottom());
        assert_eq!(bottom.visible, 5);
        let bottom_text = screen.plain_text().unwrap();
        screen.scroll_rows(-3);
        let up = screen.scroll_position().unwrap();
        assert_eq!(up.offset, bottom.offset - 3);
        assert!(!up.at_bottom());
        assert_ne!(screen.plain_text().unwrap(), bottom_text);
        screen.scroll_rows(1);
        assert_eq!(screen.scroll_position().unwrap().offset, bottom.offset - 2);
        screen.scroll_pages(-1);
        assert_eq!(screen.scroll_position().unwrap().offset, bottom.offset - 7);
        screen.scroll_pages(1);
        assert_eq!(screen.scroll_position().unwrap().offset, bottom.offset - 2);
        screen.scroll_to_top();
        assert_eq!(screen.scroll_position().unwrap().offset, 0);
        screen.scroll_rows(-10);
        assert_eq!(screen.scroll_position().unwrap().offset, 0);
        screen.scroll_to_bottom();
        assert_eq!(screen.scroll_position().unwrap(), bottom);
        assert_eq!(screen.plain_text().unwrap(), bottom_text);
        screen.scroll_rows(50);
        assert_eq!(screen.scroll_position().unwrap(), bottom);
        screen.scroll_rows(isize::MIN);
        screen.scroll_rows(isize::MAX);
        assert!(screen.scroll_position().unwrap().at_bottom());
    }

    #[test]
    fn output_keeps_the_viewport_on_what_the_user_reads() {
        let mut screen = Screen::new(20, 5).unwrap();
        feed_numbers(&mut screen, 100);
        screen.scroll_rows(-20);
        let text = screen.plain_text().unwrap();
        feed_numbers(&mut screen, 30);
        assert_eq!(screen.plain_text().unwrap(), text);
        assert!(!screen.scroll_position().unwrap().at_bottom());
    }

    #[test]
    fn alternate_screen_and_alternate_scroll() {
        let mut screen = Screen::new(20, 5).unwrap();
        assert!(!screen.is_alternate_screen());
        assert!(screen.alternate_scroll());
        screen.feed(b"\x1b[?1049h");
        assert!(screen.is_alternate_screen());
        screen.feed(b"\x1b[?1007l");
        assert!(!screen.alternate_scroll());
        screen.feed(b"\x1b[?1049l");
        assert!(!screen.is_alternate_screen());
    }

    #[test]
    fn scrolling_marks_the_screen_for_redraw() {
        let mut screen = Screen::new(20, 5).unwrap();
        feed_numbers(&mut screen, 100);
        let mut frame = Frame::default();
        screen.read_frame(&mut frame, |_, _| true).unwrap();
        assert!(!screen.needs_redraw());
        screen.scroll_rows(-2);
        assert!(screen.needs_redraw());
        let before: Vec<_> = frame.rows.iter().map(|r| r.key).collect();
        screen.read_frame(&mut frame, |_, _| true).unwrap();
        let after: Vec<_> = frame.rows.iter().map(|r| r.key).collect();
        // Two rows scrolled in at the top; the others moved down and keep
        // their keys.
        assert_eq!(after.get(2..), before.get(..3));
        assert!(frame.rows.iter().all(|r| r.has_cells));
    }
}
