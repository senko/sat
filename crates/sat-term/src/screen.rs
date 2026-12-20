//! The terminal state of one shell, and the events that its effects produce.
//!
//! [`Screen`] wraps a libghostty-vt terminal. Bytes from the child go in
//! with [`Screen::feed`]. Requests of the program (title, bell, working
//! directory, notification, progress) become plain-data [`Event`]s that the
//! caller drains with [`Screen::take_events`]. Answers to queries of the
//! program (DSR, DA, XTVERSION, size reports) are collected as bytes for the
//! PTY, drained with [`Screen::take_replies`].
//!
//! The events: [`Event::TitleChanged`], [`Event::Bell`],
//! [`Event::WorkingDirectory`], [`Event::Notification`],
//! [`Event::ProgressReport`], [`Event::ProgramStatus`], [`Event::Prompt`],
//! [`Event::Reset`] and [`Event::ClipboardWrite`].
//!
//! Sequences: <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>
//! (XTVERSION, DSR, DA, XTWINOPS, OSC 52 clipboard), OSC 7 (working
//! directory), OSC 9 and OSC 777 (notification), OSC 9;4 (progress,
//! `ConEmu`), OSC 7501 (program status,
//! <https://www.superlogical.com/rex/docs/build/program-status>) and
//! OSC 133 (shell marks, semantic prompts,
//! <https://gitlab.freedesktop.org/Per_Bothner/specifications/-/blob/master/proposals/semantic-prompts.md>).
//!
//! Clipboard (OSC 52): a program's write becomes [`Event::ClipboardWrite`]
//! (at most [`MAX_CLIPBOARD_BYTES`]); a program's read is always denied,
//! and the program gets an empty clipboard. A program that can print to the
//! terminal could otherwise read what the user copied from another
//! application (passwords), so the content of the clipboard never goes to
//! the program. Writes are allowed: the user cannot tell the program from
//! the shell, and the common use (remote `vim`, `tmux`) needs them.
//!
//! libghostty-vt aborts the process when a callback panics. The callbacks
//! here do not index, unwrap or allocate without bound.

use std::time::{Duration, Instant};

use libghostty_vt::{
    Terminal,
    effect::{
        ClipboardLocation, ClipboardRead, ClipboardReadError, ClipboardWrite, ClipboardWriteError,
        DesktopNotification, OnBell, OnClipboardRead, OnClipboardWrite, OnDesktopNotification,
        OnProgramStatus, OnProgressReport, OnPtyWrite, OnPwdChanged, OnReset, OnSemanticPrompt,
        OnSize, OnTitleChanged, OnXtversion, ProgramStatus, ProgramStatusKind, ProgramStatusState,
        ProgressReport, ProgressState, Replied, SemanticPrompt, SemanticPromptKind,
    },
    fmt::{Format, Formatter},
    key,
    mode::Mode,
    point::{Coordinate, Point},
    report::SizeReportSize,
    selection::{Selection, gesture::Gesture},
    terminal::{Boundary, ScrollViewport},
};

use crate::mouse::{MouseEncoder, MouseEvent};

use crate::{
    Error,
    frame::{CursorShape, DEFAULT_BACKGROUND, DEFAULT_FOREGROUND, Frame, Reader, Rgb, RowKey},
    image::{DEFAULT_IMAGE_STORAGE_LIMIT, ImagePixels, PixelFormat, without_placeholders},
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

/// The longest program status id that an event keeps, in bytes.
pub(crate) const MAX_STATUS_ID_BYTES: usize = 256;

/// The longest program status app, title or message that an event keeps,
/// in bytes.
pub(crate) const MAX_STATUS_TEXT_BYTES: usize = 256;

/// The longest clipboard text from a program (OSC 52) that the screen
/// accepts, in bytes after decoding. A longer write is denied. At most one
/// write per target waits in the event queue (a later write replaces an
/// earlier one), so the queue holds at most twice this.
pub const MAX_CLIPBOARD_BYTES: usize = 1024 * 1024;

/// The longest paste that [`Screen::encode_paste`] takes, in bytes.
pub const MAX_PASTE_BYTES: usize = 64 * 1024 * 1024;

/// The default number of scrollback lines (ADR 0012, `scrollback-lines`).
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenOptions {
    /// The least lines that the primary screen keeps above the visible
    /// rows, for limits of several thousand lines at 20 columns and wider.
    /// The screen allows 10 % more, and the engine prunes whole pages, so
    /// it keeps about that many; small limits are rounded to a page (a
    /// limit of 200 keeps about 110 lines at 200 columns). `0` turns the
    /// scrollback off.
    pub scrollback_lines: usize,
    /// The default foreground color; `None` means [`DEFAULT_FOREGROUND`].
    pub foreground: Option<Rgb>,
    /// The default background color; `None` means [`DEFAULT_BACKGROUND`].
    pub background: Option<Rgb>,
    /// Overrides of palette entries (index, color) on top of
    /// libghostty-vt's default palette. Later entries win. A program can
    /// still change the palette (OSC 4); a reset (OSC 104) returns to this
    /// palette.
    pub palette: Vec<(u8, Rgb)>,
    /// The cursor shape at the start and after DECSCUSR 0 (a program's
    /// "reset cursor style"). The config file offers `Block`, `Bar` and
    /// `Underline` only.
    pub cursor_shape: CursorShape,
    /// Bytes of decoded images that each screen (primary and alternate)
    /// keeps; the engine deletes the oldest images above it. `0` turns
    /// the kitty graphics protocol off.
    pub image_storage_limit: u64,
}

impl Default for ScreenOptions {
    fn default() -> Self {
        Self {
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            foreground: None,
            background: None,
            palette: Vec::new(),
            cursor_shape: CursorShape::Block,
            image_storage_limit: DEFAULT_IMAGE_STORAGE_LIMIT,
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

/// The state in a program status report (OSC 7501).
/// <https://www.superlogical.com/rex/docs/build/program-status>
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusState {
    /// At rest, waiting for the user's next instruction.
    Idle,
    /// Running on its own.
    Working,
    /// Finished a piece of work; the result is ready.
    Done,
    /// Cannot continue until the user does something.
    Blocked,
    /// Failed and stopped.
    Error,
    /// Not a state: remove the record with this id and its subtree (every
    /// record when the id is empty).
    Clear,
}

/// What a blocked program needs, in a program status report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    /// Not said, not blocked, or unknown to this version.
    None,
    /// Approval to do something.
    Permission,
    /// An answer that the user has to type.
    Question,
    /// A login, password or token.
    Auth,
}

/// A shell mark (OSC 133).
/// <https://gitlab.freedesktop.org/Per_Bothner/specifications/-/blob/master/proposals/semantic-prompts.md>
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptMark {
    /// The shell started drawing a prompt (`A`).
    PromptStart,
    /// The user can type a command (`B`).
    InputStart,
    /// The command started running (`C`).
    OutputStart,
    /// The command finished (`D`).
    CommandEnd {
        /// The exit code, when the shell sent one.
        exit_code: Option<i32>,
    },
}

/// The clipboard that a program writes with OSC 52.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardTarget {
    /// The system clipboard (`c`).
    Clipboard,
    /// The primary selection (`p`, and `s`, the selection).
    Primary,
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
    /// A program status report (OSC 7501). Only reports that pass the
    /// checks of the spec arrive. The strings are untrusted; the id and
    /// the other strings are cut at 256 bytes.
    ProgramStatus {
        /// The state.
        state: StatusState,
        /// What a blocked program needs.
        kind: StatusKind,
        /// Percentage 0 to 100, when the program gave one.
        progress: Option<u8>,
        /// The record that the report is about; empty for the root record.
        id: String,
        /// A stable program name; empty when absent.
        app: String,
        /// A short label; empty when absent.
        title: String,
        /// One line of text; empty when absent.
        message: String,
    },
    /// A shell mark (OSC 133).
    Prompt(PromptMark),
    /// The program did a full reset (RIS). libghostty-vt has already sent
    /// a clear report for the program status records and a progress
    /// removal before this event.
    Reset,
    /// The program set the clipboard (OSC 52). The text is untrusted, at
    /// most [`MAX_CLIPBOARD_BYTES`]; invalid UTF-8 became U+FFFD. A write
    /// that clears the clipboard produces no event.
    ClipboardWrite {
        /// Which clipboard.
        target: ClipboardTarget,
        /// The text.
        text: String,
    },
}

/// Collects effects of the terminal. Lives inside the libghostty-vt
/// terminal as its effect handler.
struct Handler {
    events: Vec<Event>,
    replies: Vec<u8>,
    /// Cell size in pixels; `None` while unknown (size reports then say 0).
    cell_px: Option<(u32, u32)>,
    /// Events dropped at the cap since the last `take_events`.
    dropped_events: usize,
}

impl Handler {
    fn push(&mut self, event: Event) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(event);
        } else {
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }

    /// Queues a clipboard write. It replaces an earlier one for the same
    /// target that nobody has taken yet.
    fn push_clipboard(&mut self, target: ClipboardTarget, text: String) {
        self.events
            .retain(|e| !matches!(e, Event::ClipboardWrite { target: t, .. } if *t == target));
        self.push(Event::ClipboardWrite { target, text });
    }
}

/// Converts bytes from the program to a string: invalid UTF-8 becomes
/// U+FFFD, and the text is cut at [`MAX_TEXT_BYTES`].
fn text(bytes: &[u8]) -> String {
    text_max(bytes, MAX_TEXT_BYTES)
}

/// Like [`text`], cut at `max` bytes. Cuts the bytes first, so that a huge
/// input is not copied.
fn text_max(bytes: &[u8], max: usize) -> String {
    let head = bytes.get(..max.saturating_add(4)).unwrap_or(bytes);
    let mut s = String::from_utf8_lossy(head).into_owned();
    crate::frame::truncate_at_char(&mut s, max);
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

impl OnProgramStatus for Handler {
    fn on_program_status<'t>(&mut self, _terminal: &'t Terminal<'_>, report: ProgramStatus<'t>) {
        let state = match report.state() {
            Ok(ProgramStatusState::Idle) => StatusState::Idle,
            Ok(ProgramStatusState::Working) => StatusState::Working,
            Ok(ProgramStatusState::Done) => StatusState::Done,
            Ok(ProgramStatusState::Blocked) => StatusState::Blocked,
            Ok(ProgramStatusState::Error) => StatusState::Error,
            Ok(ProgramStatusState::Clear) => StatusState::Clear,
            // A state that these bindings do not know.
            _ => return,
        };
        let kind = match report.kind() {
            Ok(ProgramStatusKind::Permission) => StatusKind::Permission,
            Ok(ProgramStatusKind::Question) => StatusKind::Question,
            Ok(ProgramStatusKind::Auth) => StatusKind::Auth,
            _ => StatusKind::None,
        };
        self.push(Event::ProgramStatus {
            state,
            kind,
            progress: report.progress().filter(|p| *p <= 100),
            id: text_max(report.id(), MAX_STATUS_ID_BYTES),
            app: text_max(report.app(), MAX_STATUS_TEXT_BYTES),
            title: text_max(report.title(), MAX_STATUS_TEXT_BYTES),
            message: text_max(report.message(), MAX_STATUS_TEXT_BYTES),
        });
    }
}

impl OnSemanticPrompt for Handler {
    fn on_semantic_prompt<'t>(&mut self, _terminal: &'t Terminal<'_>, report: SemanticPrompt<'t>) {
        let mark = match report.kind() {
            Ok(SemanticPromptKind::PromptStart) => PromptMark::PromptStart,
            Ok(SemanticPromptKind::InputStart) => PromptMark::InputStart,
            Ok(SemanticPromptKind::OutputStart) => PromptMark::OutputStart,
            Ok(SemanticPromptKind::CommandEnd) => PromptMark::CommandEnd {
                exit_code: report.exit_code(),
            },
            // A kind that these bindings do not know.
            _ => return,
        };
        self.push(Event::Prompt(mark));
    }
}

impl OnReset for Handler {
    fn on_reset(&mut self, _terminal: &Terminal<'_>) {
        self.push(Event::Reset);
    }
}

impl OnClipboardWrite for Handler {
    fn on_clipboard_write<'t>(
        &mut self,
        _terminal: &'t Terminal<'_>,
        write: ClipboardWrite<'t>,
    ) -> Replied {
        let target = match write.location() {
            ClipboardLocation::Standard => ClipboardTarget::Clipboard,
            _ => ClipboardTarget::Primary,
        };
        let text = write
            .contents()
            .find(|c| c.mime.starts_with(b"text/"))
            .map(|c| c.data);
        let result = match text {
            Some(data) if data.len() > MAX_CLIPBOARD_BYTES => Err(ClipboardWriteError::Denied),
            Some([]) => Ok(()),
            Some(data) => {
                self.push_clipboard(target, String::from_utf8_lossy(data).into_owned());
                Ok(())
            }
            // No text representation, or a request to clear the clipboard.
            None if write.contents().len() == 0 => Ok(()),
            None => Err(ClipboardWriteError::Unsupported),
        };
        write.reply(result).finish()
    }
}

impl OnClipboardRead for Handler {
    fn on_clipboard_read<'t>(
        &mut self,
        _terminal: &'t Terminal<'_>,
        read: ClipboardRead<'t>,
    ) -> Replied {
        // Never give the clipboard to a program: the answer is an empty
        // clipboard (OSC 52) or an error status (OSC 5522).
        read.reply(Err(ClipboardReadError::Denied)).finish()
    }
}

/// The XTVERSION answer.
const XTVERSION: &str = concat!("sat ", env!("CARGO_PKG_VERSION"));

impl OnXtversion for Handler {
    fn on_xtversion<'t>(&mut self, _terminal: &'t Terminal<'_>) -> Option<&'t [u8]> {
        Some(XTVERSION.as_bytes())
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
    pub(crate) terminal: Terminal<'static>,
    /// The key encoder; its options follow the terminal's modes.
    key_encoder: key::Encoder<'static>,
    /// The mouse encoder (ADR 0018); it keeps the cell of the last event.
    mouse: MouseEncoder,
    /// A mouse reset waits for the parser to reach the ground state
    /// ([`Screen::disable_mouse_reporting`]).
    mouse_reset_pending: bool,
    /// The render state that [`Screen::read_frame`] reads.
    reader: Reader,
    /// The state of the selection gesture (clicks, drags).
    pub(crate) gesture: Gesture<'static>,
    /// The digest of the selected text when the selection was made (see
    /// [`Screen::selection_touched_by_output`]).
    pub(crate) selection_digest: Option<u64>,
    /// The time of the first animation tick; the engine's clock counts
    /// milliseconds from it.
    animation_epoch: Option<Instant>,
    /// The last time that went to the engine, in milliseconds (the clock
    /// must not go back).
    animation_ms: u64,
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
        crate::init();
        crate::image::note_storage_limit(options.image_storage_limit);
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
            dropped_events: 0,
        };
        Self::register_effects(&mut terminal, handler)?;
        terminal.set_mode(Mode::GRAPHEME_CLUSTER, true)?;
        Self::apply_options(&mut terminal, options)?;
        Ok(Self {
            terminal,
            key_encoder: key::Encoder::new()?,
            mouse: MouseEncoder::new()?,
            mouse_reset_pending: false,
            reader: Reader::new()?,
            gesture: Gesture::new()?,
            selection_digest: None,
            animation_epoch: None,
            animation_ms: 0,
        })
    }

    /// Registers the terminal effects (callbacks) with `handler`.
    fn register_effects(terminal: &mut Terminal<'static>, handler: Handler) -> Result<(), Error> {
        terminal
            .register_effects(handler)?
            .with_on_pty_write()?
            .with_on_bell()?
            .with_on_title_changed()?
            .with_on_pwd_changed()?
            .with_on_desktop_notification()?
            .with_on_progress_report()?
            .with_on_program_status()?
            .with_on_semantic_prompt()?
            .with_on_reset()?
            .with_on_clipboard_write()?
            .with_on_clipboard_read()?
            .with_on_xtversion()?
            .with_on_size()?;
        Ok(())
    }

    /// Sets the default colors, the palette and the cursor style from
    /// `options`.
    fn apply_options(
        terminal: &mut Terminal<'static>,
        options: ScreenOptions,
    ) -> Result<(), Error> {
        terminal
            .set_default_fg_color(Some(
                options.foreground.unwrap_or(DEFAULT_FOREGROUND).into(),
            ))?
            .set_default_bg_color(Some(
                options.background.unwrap_or(DEFAULT_BACKGROUND).into(),
            ))?
            .set_default_cursor_style(Some(options.cursor_shape.into()))?;
        // Images come only through the stream: the file, temporary file
        // and shared memory media stay off (ADR 0021). The engine opens a
        // named file with a blocking call, and sat runs every terminal on
        // one thread.
        terminal
            .set_kitty_image_storage_limit(Some(options.image_storage_limit))?
            .set_kitty_image_from_file_allowed(false)?
            .set_kitty_image_temp_file_dir(None)?
            .set_kitty_image_from_shared_mem_allowed(false)?;
        if !options.palette.is_empty() {
            let mut palette = libghostty_vt::color::Palette::default();
            for (index, color) in options.palette {
                palette.set(libghostty_vt::color::PaletteIndex(index), color.into());
            }
            terminal.set_default_color_palette(Some(palette))?;
        }
        Ok(())
    }

    /// Processes output of the child process (text and control sequences).
    ///
    /// A selection whose cells the output wrote to is cleared
    /// ([`Screen::selection_touched_by_output`]).
    ///
    /// The engine forgets the remembered mouse cell when the mode, the
    /// format or the size changes. When the output turns mouse reporting on
    /// or off, this also forgets it, which covers a switch off and on with
    /// no mouse event in between.
    ///
    /// A pending mouse reset ([`Screen::disable_mouse_reporting`]) is
    /// applied at the first ground point of `bytes`, before the rest.
    pub fn feed(&mut self, bytes: &[u8]) {
        let had_mouse = self.mouse_tracking();
        if self.mouse_reset_pending {
            self.feed_with_pending_reset(bytes);
        } else {
            self.terminal.vt_write(bytes);
        }
        if had_mouse != self.mouse_tracking() {
            // Reporting went on or off (or a reset): the first motion
            // after a change is reported, also in the remembered cell.
            self.mouse.forget_cell();
        }
        if self.selection_touched_by_output() {
            self.clear_selection();
        }
    }

    /// Feeds `bytes` up to the first point where the parser is in the ground
    /// state, applies the pending mouse reset there, and feeds the rest.
    fn feed_with_pending_reset(&mut self, bytes: &[u8]) {
        let consumed = match self.terminal.vt_write_until(bytes, Boundary::GROUND) {
            Ok(Some(stop)) => stop.consumed.min(bytes.len()),
            // The whole chunk ended inside a sequence: still pending.
            Ok(None) => return,
            Err(e) => {
                // Cannot happen with a valid boundary; do not lose output.
                log::warn!("vt_write_until failed: {e}");
                self.terminal.vt_write(bytes);
                self.mouse_reset_pending = false;
                return;
            }
        };
        self.write_mouse_reset();
        self.terminal.vt_write(bytes.get(consumed..).unwrap_or(&[]));
    }

    /// Writes the mouse reset sequence. The parser must be at ground.
    fn write_mouse_reset(&mut self) {
        self.mouse_reset_pending = false;
        self.terminal
            .vt_write(b"\x1b[?9;1000;1002;1003;1005;1006;1015;1016l");
        self.mouse.forget_cell();
    }

    /// Moves the engine's dirty flags to the render state (which keeps them
    /// for the next frame).
    pub(crate) fn consume_dirty(&mut self) {
        let _ = self.reader.changed(&self.terminal);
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

    /// The size of one cell in pixels, `None` while unknown.
    pub(crate) fn cell_px(&self) -> Option<(u32, u32)> {
        self.terminal
            .effect_handler::<Handler>()
            .ok()
            .and_then(|h| h.cell_px)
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
            .map(|h| {
                if h.dropped_events > 0 {
                    log::debug!(
                        "event queue full ({MAX_EVENTS}): dropped {} events",
                        h.dropped_events
                    );
                    h.dropped_events = 0;
                }
                std::mem::take(&mut h.events)
            })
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

    /// Copies the decoded pixels of the image `id` on the active screen.
    /// `None` when there is no such image, when its pixels have not all
    /// arrived (chunks still on the way), or when the size of the data
    /// does not match `width * height * bytes per pixel`.
    pub fn image_pixels(&self, id: u32) -> Option<ImagePixels> {
        let graphics = self.terminal.kitty_graphics().ok()?;
        let image = graphics.image(id)?;
        let format = PixelFormat::from_vt(image.format().ok()?)?;
        let (width, height) = (image.width().ok()?, image.height().ok()?);
        let data = image.data().ok()??;
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(format.bytes_per_pixel())?;
        if data.len() != expected {
            return None;
        }
        Some(ImagePixels {
            generation: image.generation().ok()?,
            width,
            height,
            format,
            data: data.to_vec(),
        })
    }

    /// Advances the animations of the active screen to `now` and returns
    /// the time of the next frame, or `None` when nothing plays. The
    /// caller owns the clock: the screen never reads it. The first call
    /// sets the epoch; the engine's millisecond clock never goes back,
    /// also when `now` does. An animated frame changes the image
    /// generation, so [`Screen::needs_redraw`] reports it.
    pub fn tick_animation(&mut self, now: Instant) -> Option<Instant> {
        let epoch = *self.animation_epoch.get_or_insert(now);
        let ms = u64::try_from(now.saturating_duration_since(epoch).as_millis())
            .unwrap_or(u64::MAX)
            .max(self.animation_ms);
        self.animation_ms = ms;
        let mut graphics = self.terminal.kitty_graphics().ok()?;
        let next = graphics.tick_animation(ms).ok()??;
        // The engine's next time is on our clock; never earlier than now.
        epoch
            .checked_add(Duration::from_millis(next))
            .map(|t| t.max(now))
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
        self.key_encoder.set_options_from_terminal(&self.terminal);
        // When the flags cannot be read, assume the kitty protocol: the
        // legacy C0 rule then stays off.
        let kitty_flags = self
            .terminal
            .kitty_keyboard_flags()
            .unwrap_or(key::KittyKeyFlags::ALL);
        crate::input::encode(&mut self.key_encoder, kitty_flags, event)
    }

    /// Tells whether a program has the mouse: one of the tracking modes 9,
    /// 1000, 1002 or 1003 is on. The GUI sends the mouse to the program only
    /// then (ADR 0018).
    ///
    /// The answer is the OR of the four mode bits. The encoder uses the
    /// mode that the program set last, and a reset of any of the four
    /// switches it off. They differ only when a program sets one mode, sets
    /// a second, and resets the second while it wants the first (for
    /// example 1000, 1003, then `?1003l`): this returns true and
    /// [`Screen::encode_mouse`] returns nothing. Programs reset what they
    /// set, and xterm and Ghostty behave the same.
    pub fn mouse_tracking(&self) -> bool {
        !self.mouse_reset_pending && self.terminal.is_mouse_tracking().unwrap_or(false)
    }

    /// Encodes a mouse event for the program, with the tracking mode and
    /// the format taken from the terminal's current modes. `event`'s
    /// position is in device pixels from the top-left corner of the grid.
    /// The result is empty when the program gets nothing (see
    /// [`MouseEvent`], and: no mode is on, the cell size
    /// is unknown, motion stays in the same cell, the X10 format cannot
    /// say a column or row beyond 223, a press outside the grid in mode
    /// 1000).
    pub fn encode_mouse(&mut self, event: &MouseEvent) -> Result<Vec<u8>, Error> {
        if self.mouse_reset_pending {
            return Ok(Vec::new());
        }
        let cell_px = self.cell_px();
        let (cols, rows) = (self.cols(), self.rows());
        self.mouse
            .encode(&self.terminal, cell_px, cols, rows, event)
    }

    /// Switches mouse reporting off: the tracking modes 9, 1000, 1002 and
    /// 1003 and the formats 1005, 1006, 1015 and 1016. The GUI calls it
    /// when the foreground program has ended and the shell is back at its
    /// prompt, because a program that crashed leaves the modes on.
    ///
    /// The engine's setter for a mode changes only the mode bit, not the
    /// tracking mode and the format that the encoder reads, so this feeds
    /// the sequence `CSI ? 9;1000;1002;1003;1005;1006;1015;1016 l` to the
    /// parser. It writes the sequence only when the parser is in the ground
    /// state (`Terminal::is_vt_ground`): the last read can end inside a
    /// sequence or a UTF-8 character, and an out-of-band sequence there
    /// would corrupt the output. Otherwise the reset is pending: the next
    /// [`Screen::feed`] applies it at its first ground point, before any
    /// later enable sequence. While it is pending, `mouse_tracking()` is
    /// false and `encode_mouse` returns nothing. The remembered cell is
    /// forgotten.
    pub fn disable_mouse_reporting(&mut self) {
        self.mouse.forget_cell();
        if self.mouse_reset_pending {
            return;
        }
        if self.terminal.is_vt_ground().unwrap_or(false) {
            self.write_mouse_reset();
        } else {
            self.mouse_reset_pending = true;
        }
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

    /// Encodes pasted text for the program: wrapped in `ESC [ 200 ~` and
    /// `ESC [ 201 ~` when the program turned on bracketed paste (mode
    /// 2004), else with newlines as carriage returns. libghostty-vt
    /// replaces unsafe C0 control bytes and DEL (including ESC, so that the
    /// text cannot end a bracketed paste early) with spaces; sat replaces
    /// the C1 control characters U+0080–U+009F too (U+009B is CSI and
    /// U+0085 is NEL for a program that reads them as single bytes). Fails
    /// with [`Error::PasteTooLarge`] for more than [`MAX_PASTE_BYTES`].
    pub fn encode_paste(&self, text: &str) -> Result<Vec<u8>, Error> {
        if text.len() > MAX_PASTE_BYTES {
            return Err(Error::PasteTooLarge);
        }
        let bracketed = self.terminal.mode(Mode::BRACKETED_PASTE).unwrap_or(false);
        let mut data = without_c1_controls(text).into_bytes();
        // The wrapper adds 12 bytes.
        let mut out = vec![0u8; data.len().saturating_add(16)];
        loop {
            match libghostty_vt::paste::encode(&mut data, bracketed, &mut out) {
                Ok(n) => {
                    out.truncate(n);
                    return Ok(out);
                }
                Err(libghostty_vt::Error::OutOfSpace { required }) if required > out.len() => {
                    out.resize(required, 0);
                }
                Err(e) => return Err(e.into()),
            }
        }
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
        self.format_plain(selection, false)
    }

    /// The text of `selection` as plain text, trailing blanks trimmed;
    /// `unwrap` joins soft wrapped rows. Invalid UTF-8 becomes U+FFFD.
    pub(crate) fn format_plain(
        &self,
        selection: Selection<'_>,
        unwrap: bool,
    ) -> Result<String, Error> {
        let mut formatter = Formatter::new(&self.terminal)?;
        formatter
            .set_format(Format::Plain)?
            .set_unwrap(unwrap)?
            .set_trim(true)?
            .set_selection(Some(selection))?;
        let bytes = formatter.format_alloc(None)?;
        Ok(without_placeholders(&String::from_utf8_lossy(&bytes)))
    }
}

/// `text` with each C1 control character (U+0080–U+009F) replaced by a
/// space.
fn without_c1_controls(text: &str) -> String {
    text.chars()
        .map(|c| {
            if ('\u{80}'..='\u{9f}').contains(&c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use crate::testutil::frame_of;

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
    fn paste_is_bracketed_only_when_the_program_asks() {
        let mut screen = Screen::new(20, 4).unwrap();
        // Every newline becomes a carriage return (what Enter sends).
        assert_eq!(screen.encode_paste("a\nb\r\nc").unwrap(), b"a\rb\r\rc");
        screen.feed(b"\x1b[?2004h");
        assert_eq!(
            screen.encode_paste("a\nb").unwrap(),
            b"\x1b[200~a\nb\x1b[201~"
        );
        screen.feed(b"\x1b[?2004l");
        assert_eq!(screen.encode_paste("x").unwrap(), b"x");
    }

    #[test]
    fn paste_cannot_end_the_bracket_early_or_inject_controls() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(b"\x1b[?2004h");
        let out = screen
            .encode_paste("a\x1b[201~rm -rf\x03\x00\x7fb\u{9b}c")
            .unwrap();
        let inner = out
            .strip_prefix(b"\x1b[200~".as_slice())
            .and_then(|o| o.strip_suffix(b"\x1b[201~".as_slice()))
            .unwrap();
        assert!(!inner.contains(&0x1b), "{inner:?}");
        assert!(!inner.iter().any(|&b| b < 0x20 && b != b'\n' && b != b'\t'));
        assert!(!inner.contains(&0x7f));
        assert!(inner.starts_with(b"a "));
        // No C1 control characters either: U+009B is CSI, U+0085 is NEL.
        let text = String::from_utf8_lossy(inner);
        assert!(
            !text.chars().any(|c| ('\u{80}'..='\u{9f}').contains(&c)),
            "{text:?}"
        );
        let out = screen.encode_paste("a\u{9b}201~b\u{85}c").unwrap();
        assert!(
            !out.windows(2)
                .any(|w| w == [0xc2, 0x9b] || w == [0xc2, 0x85])
        );
    }

    #[test]
    fn paste_of_nothing_and_of_too_much() {
        let screen = Screen::new(20, 4).unwrap();
        assert_eq!(screen.encode_paste("").unwrap(), b"");
        let big = "x".repeat(MAX_PASTE_BYTES + 1);
        assert!(matches!(
            screen.encode_paste(&big),
            Err(Error::PasteTooLarge)
        ));
    }

    #[test]
    fn clipboard_write_becomes_an_event_and_read_is_denied() {
        let mut screen = Screen::new(20, 4).unwrap();
        // "hello" in base64; `c` is the clipboard, `p` the primary selection.
        screen.feed(b"\x1b]52;c;aGVsbG8=\x07\x1b]52;p;d29ybGQ=\x1b\\");
        assert_eq!(
            screen.take_events(),
            [
                Event::ClipboardWrite {
                    target: ClipboardTarget::Clipboard,
                    text: "hello".into()
                },
                Event::ClipboardWrite {
                    target: ClipboardTarget::Primary,
                    text: "world".into()
                },
            ]
        );
        // A later write replaces an earlier one that nobody took.
        screen.feed(b"\x1b]52;c;YQ==\x07\x1b]52;c;Yg==\x07");
        assert_eq!(
            screen.take_events(),
            [Event::ClipboardWrite {
                target: ClipboardTarget::Clipboard,
                text: "b".into()
            }]
        );
        // A read gets an empty answer, never the clipboard.
        screen.feed(b"\x1b]52;c;?\x07");
        let reply = screen.take_replies();
        assert_eq!(reply, b"\x1b]52;c;\x07");
        assert_eq!(screen.take_events(), vec![]);
    }

    #[test]
    fn clipboard_write_is_capped_and_bad_data_is_ignored() {
        let mut screen = Screen::new(20, 4).unwrap();
        // "eHh4" is "xxx" in base64.
        let big = "eHh4".repeat(MAX_CLIPBOARD_BYTES / 3 + 1);
        screen.feed(format!("\x1b]52;c;{big}\x07").as_bytes());
        assert_eq!(screen.take_events(), vec![]);
        screen.feed(b"\x1b]52;c;!!!not base64\x07\x1b]52;c;\x07\x1b]52;;\x07");
        assert_eq!(screen.take_events(), vec![]);
        // Invalid UTF-8 becomes U+FFFD.
        screen.feed(b"\x1b]52;c;//4=\x07");
        assert_eq!(
            screen.take_events(),
            [Event::ClipboardWrite {
                target: ClipboardTarget::Clipboard,
                text: "\u{fffd}\u{fffd}".into()
            }]
        );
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
    fn program_status_prompt_and_reset_events() {
        let mut screen = Screen::new(20, 4).unwrap();
        screen.feed(
            b"\x1b]7501;state=blocked:kind=permission:id=a/b:app=cargo:title=VA==:msg=QXBwbHk/\x1b\\",
        );
        screen.feed(b"\x1b]7501;state=working:progress=42\x1b\\");
        screen.feed(b"\x1b]7501;state=clear:id=a\x1b\\");
        screen.feed(b"\x1b]133;A\x07\x1b]133;B\x07\x1b]133;C\x07\x1b]133;D;3\x07");
        screen.feed(b"\x1bc");
        let events = screen.take_events();
        assert_eq!(
            events.first(),
            Some(&Event::ProgramStatus {
                state: StatusState::Blocked,
                kind: StatusKind::Permission,
                progress: None,
                id: "a/b".into(),
                app: "cargo".into(),
                title: "T".into(),
                message: "Apply?".into(),
            })
        );
        assert!(events.contains(&Event::ProgramStatus {
            state: StatusState::Working,
            kind: StatusKind::None,
            progress: Some(42),
            id: String::new(),
            app: String::new(),
            title: String::new(),
            message: String::new(),
        }));
        assert!(events.iter().any(|e| matches!(
            e,
            Event::ProgramStatus { state: StatusState::Clear, id, .. } if id == "a"
        )));
        for mark in [
            PromptMark::PromptStart,
            PromptMark::InputStart,
            PromptMark::OutputStart,
            PromptMark::CommandEnd { exit_code: Some(3) },
        ] {
            assert!(events.contains(&Event::Prompt(mark)), "{mark:?}");
        }
        assert_eq!(events.last(), Some(&Event::Reset));
    }

    #[test]
    fn program_status_text_is_capped() {
        let mut screen = Screen::new(20, 4).unwrap();
        let long = "i".repeat(5000);
        screen.feed(
            format!("\x1b]7501;state=done:id={long}:app={long}:title={long}\x1b\\").as_bytes(),
        );
        // The engine refuses fields over its own limits (id 128, app 32
        // bytes); whatever arrives obeys sat's caps.
        for event in screen.take_events() {
            if let Event::ProgramStatus { id, app, title, .. } = event {
                assert!(id.len() <= MAX_STATUS_ID_BYTES);
                assert!(app.len() <= MAX_STATUS_TEXT_BYTES);
                assert!(title.len() <= MAX_STATUS_TEXT_BYTES);
            }
        }
        // A message within the engine's limit (2048 bytes) but over sat's
        // cap: base64 of 2001 bytes "a".
        let app = "p".repeat(32);
        let msg = "YWFh".repeat(667);
        screen.feed(format!("\x1b]7501;state=done:id=x:app={app}:msg={msg}\x1b\\").as_bytes());
        let events = screen.take_events();
        let Some(Event::ProgramStatus {
            id,
            app: got_app,
            message,
            ..
        }) = events.first()
        else {
            panic!("no program status event: {events:?}");
        };
        assert_eq!(id, "x");
        assert_eq!(got_app, &app);
        assert!(!message.is_empty() && message.len() <= MAX_STATUS_TEXT_BYTES);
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
                ..ScreenOptions::default()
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
                ..ScreenOptions::default()
            },
        )
        .unwrap();
        feed_numbers(&mut off, 100);
        assert_eq!(off.scroll_position().unwrap().total, 24);
    }

    fn styled(options: ScreenOptions) -> Screen {
        Screen::with_options(20, 5, options).unwrap()
    }

    #[test]
    fn configured_default_colors_reach_the_frame() {
        let fg = Rgb::new(1, 2, 3);
        let bg = Rgb::new(4, 5, 6);
        let mut screen = styled(ScreenOptions {
            foreground: Some(fg),
            background: Some(bg),
            ..ScreenOptions::default()
        });
        let frame = frame_of(&mut screen);
        assert_eq!((frame.foreground, frame.background), (fg, bg));
        let mut plain = styled(ScreenOptions::default());
        let frame = frame_of(&mut plain);
        assert_eq!(
            (frame.foreground, frame.background),
            (DEFAULT_FOREGROUND, DEFAULT_BACKGROUND)
        );
    }

    #[test]
    fn configured_palette_entries_color_the_cells() {
        let mut screen = styled(ScreenOptions {
            palette: vec![(1, Rgb::new(10, 20, 30)), (1, Rgb::new(11, 21, 31))],
            ..ScreenOptions::default()
        });
        screen.feed(b"\x1b[31mA\x1b[32mB");
        let frame = frame_of(&mut screen);
        let row = frame.rows.first().unwrap();
        let fg = |i: usize| row.cells.get(i).unwrap().style.fg;
        assert_eq!(fg(0), Some(Rgb::new(11, 21, 31)));
        // Entry 2 is libghostty-vt's default.
        assert_ne!(fg(1), Some(Rgb::new(11, 21, 31)));
    }

    #[test]
    fn configured_cursor_shape_is_the_start_and_reset_shape() {
        let mut screen = styled(ScreenOptions {
            cursor_shape: CursorShape::Bar,
            ..ScreenOptions::default()
        });
        assert_eq!(frame_of(&mut screen).cursor.shape, CursorShape::Bar);
        screen.feed(b"\x1b[4 q");
        assert_eq!(frame_of(&mut screen).cursor.shape, CursorShape::Underline);
        screen.feed(b"\x1b[0 q");
        assert_eq!(frame_of(&mut screen).cursor.shape, CursorShape::Bar);
        screen.feed(b"\x1b[2 q");
        assert_eq!(frame_of(&mut screen).cursor.shape, CursorShape::Block);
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
