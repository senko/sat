//! One shell in the GTK main loop: a [`sat_term::Session`] plus the GLib
//! sources that drive it (ADR 0007).
//!
//! - A read watch on the non-blocking PTY fd at `DEFAULT_IDLE` priority. Each
//!   wakeup reads at most 64 KiB, so that drawing and input stay ahead of a
//!   fast producer.
//! - A write watch, only while the session has input that the PTY did not
//!   take.
//! - A child watch. GLib reaps the child; the code never calls
//!   `Session::try_wait`.
//!
//! The module has no widgets. The owner of a [`Terminal`] passes callbacks
//! ([`Callbacks`]) for the title, for the end of the shell and for a
//! clipboard write of the program; the widget that draws the screen sets a
//! redraw callback ([`Terminal::set_redraw`]), which runs after output that
//! changed the screen. M2 creates one `Terminal` per shell, each with its
//! own ID.

use std::{
    cell::RefCell,
    os::fd::AsRawFd,
    rc::{Rc, Weak},
    time::Duration,
};

use gtk::glib::{self, IOCondition, Priority, SourceId};
use sat_term::{
    ClipboardTarget, Event, KeyEvent, Pointer, Screen, ScrollPosition, Session, SessionOptions,
};

/// The ID of a shell. IDs are never reused within one run.
pub(crate) type ShellId = u64;

/// Bytes that one read wakeup takes from the PTY (ADR 0007).
const READ_CHUNK: usize = 64 * 1024;

/// After the child exited: at most this many reads of [`READ_CHUNK`] to
/// get the output that is still in the PTY (64 × 64 KiB = 4 MiB).
const MAX_DRAIN_READS: usize = 64;

/// Columns and rows until the view gets its first size allocation and
/// sizes the terminal ([`Terminal::resize`]).
const INITIAL_SIZE: (u16, u16) = (80, 24);

/// The window title when the shell sets none, or an unusable one.
pub(crate) const DEFAULT_TITLE: &str = "sat";

/// The most characters of a title that sat uses.
const MAX_TITLE_CHARS: usize = 200;

/// Called with the target and the text of an OSC 52 clipboard write.
pub(crate) type ClipboardWriteFn = Box<dyn Fn(ClipboardTarget, &str)>;

/// What the owner of a [`Terminal`] wants to hear about.
pub(crate) struct Callbacks {
    /// The shell set a new title. The text is sanitized
    /// ([`sanitize_title`]).
    pub(crate) title_changed: Box<dyn Fn(&str)>,
    /// The shell ended (the PTY closed, or the child exited). Called once.
    pub(crate) exited: Box<dyn Fn()>,
    /// The program wrote a clipboard (OSC 52). The text is untrusted and
    /// not empty, at most `sat_term::MAX_CLIPBOARD_BYTES`.
    pub(crate) clipboard_write: ClipboardWriteFn,
}

/// True for characters that a program must not put into a title that sat
/// shows: control characters (Cc), the bidi controls and other invisible
/// format characters (Cf: U+061C, U+200B–U+200F, U+202A–U+202E,
/// U+2060–U+206F, U+FEFF), and the line and paragraph separators (Zl, Zp:
/// U+2028, U+2029). Bidi controls can reorder the visible text and spoof
/// the title (Unicode TR #9, <https://www.unicode.org/reports/tr9/>).
pub(crate) fn is_hidden_or_control(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// Makes a title that the shell set safe to show: removes control and
/// invisible format characters, trims, and caps the length. An empty
/// result becomes [`DEFAULT_TITLE`].
pub(crate) fn sanitize_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !is_hidden_or_control(c))
        .take(MAX_TITLE_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        DEFAULT_TITLE.to_owned()
    } else {
        trimmed.to_owned()
    }
}

struct Waiter {
    id: u64,
    needle: String,
    done: Box<dyn FnOnce(bool)>,
    /// The timeout source. The timeout callback takes it (sets `None`)
    /// before it resolves the waiter, because GLib removes a once-source
    /// itself after the callback.
    timeout: Option<SourceId>,
}

struct State {
    session: Session,
    read_watch: Option<SourceId>,
    write_watch: Option<SourceId>,
    child_watch: Option<SourceId>,
    waiters: Vec<Waiter>,
    next_waiter: u64,
    exited: bool,
}

struct Shared {
    id: ShellId,
    state: RefCell<State>,
    callbacks: Callbacks,
    /// Runs after output that changed the screen.
    redraw: RefCell<Option<Box<dyn Fn()>>>,
}

/// One running shell. Clones share the shell. When the last clone is
/// dropped, the sources are removed and the session is closed.
#[derive(Clone)]
pub(crate) struct Terminal {
    shared: Rc<Shared>,
}

impl Drop for State {
    fn drop(&mut self) {
        for source in [
            self.read_watch.take(),
            self.write_watch.take(),
            self.child_watch.take(),
        ]
        .into_iter()
        .flatten()
        {
            source.remove();
        }
        for waiter in self.waiters.drain(..) {
            if let Some(timeout) = waiter.timeout {
                timeout.remove();
            }
        }
    }
}

impl Terminal {
    /// Starts the user's shell in `$HOME`, 80x24, and attaches it to the
    /// main loop of the calling thread.
    pub(crate) fn start(id: ShellId, callbacks: Callbacks) -> Result<Self, sat_term::Error> {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let session = Session::spawn(SessionOptions {
            cwd: home,
            cols: INITIAL_SIZE.0,
            rows: INITIAL_SIZE.1,
            screen: crate::settings::get().screen.clone(),
            ..SessionOptions::default()
        })?;
        let pid = session.pid();
        let fd = session.fd().as_raw_fd();
        let shared = Rc::new(Shared {
            id,
            state: RefCell::new(State {
                session,
                read_watch: None,
                write_watch: None,
                child_watch: None,
                waiters: Vec::new(),
                next_waiter: 0,
                exited: false,
            }),
            callbacks,
            redraw: RefCell::new(None),
        });

        let weak = Rc::downgrade(&shared);
        let read_watch = glib_unix::unix_fd_add_local_full(
            fd,
            Priority::DEFAULT_IDLE,
            IOCondition::IN | IOCondition::HUP | IOCondition::ERR,
            move |_, _| {
                let Some(shared) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                on_readable(&shared)
            },
        );
        let weak = Rc::downgrade(&shared);
        let child_watch = glib::child_watch_add_local(
            glib::Pid(i32::try_from(pid).unwrap_or(0)),
            move |_, status| {
                log::debug!("shell exited, wait status {status}");
                if let Some(shared) = weak.upgrade() {
                    // GLib removes a child watch after it fired.
                    shared.state.borrow_mut().child_watch = None;
                    // The child watch runs before the read watch (which has
                    // a lower priority): read the last output first, so
                    // that it reaches the screen and the waiters.
                    drain_output(&shared);
                    finish(&shared);
                }
            },
        );
        {
            let mut state = shared.state.borrow_mut();
            state.read_watch = Some(read_watch);
            state.child_watch = Some(child_watch);
        }
        Ok(Self { shared })
    }

    /// The ID of this shell.
    pub(crate) fn id(&self) -> ShellId {
        self.shared.id
    }

    /// True once the shell has ended (end of file or child exit).
    pub(crate) fn has_ended(&self) -> bool {
        self.shared.state.borrow().exited
    }

    /// Sets the function that runs after output that changed the screen
    /// (the widget queues a redraw). Replaces an earlier one.
    pub(crate) fn set_redraw(&self, redraw: impl Fn() + 'static) {
        *self.shared.redraw.borrow_mut() = Some(Box::new(redraw));
    }

    /// The size of the terminal in columns and rows.
    pub(crate) fn size(&self) -> (u16, u16) {
        self.shared.state.borrow().session.size()
    }

    /// The cell size in pixels that the last resize set, `(0, 0)` before.
    pub(crate) fn cell_px(&self) -> (u32, u32) {
        self.shared.state.borrow().session.cell_px()
    }

    /// Resizes the PTY (with the cell size in pixels) and the terminal,
    /// which reflows its lines; the shell gets SIGWINCH. Handles events,
    /// waiters and the redraw as after output.
    pub(crate) fn resize(
        &self,
        cols: u16,
        rows: u16,
        cell_px: (u32, u32),
    ) -> Result<(), sat_term::Error> {
        self.shared
            .state
            .borrow_mut()
            .session
            .resize(cols, rows, cell_px)?;
        update_write_watch(&self.shared);
        after_output(&self.shared);
        Ok(())
    }

    /// Runs `f` with the screen, for the renderer. Returns `None` when the
    /// state is in use (a call from inside a terminal callback).
    pub(crate) fn with_screen<R>(&self, f: impl FnOnce(&mut Screen) -> R) -> Option<R> {
        let mut state = self.shared.state.try_borrow_mut().ok()?;
        Some(f(state.session.screen_mut()))
    }

    /// Scrolls the viewport by `rows` (negative: up, to older rows), and
    /// redraws.
    pub(crate) fn scroll_rows(&self, rows: isize) {
        self.scroll_with(|screen| screen.scroll_rows(rows));
    }

    /// Scrolls the viewport by `pages` of the visible rows (negative: up),
    /// and redraws.
    pub(crate) fn scroll_pages(&self, pages: isize) {
        self.scroll_with(|screen| screen.scroll_pages(pages));
    }

    fn scroll_with(&self, f: impl FnOnce(&mut Screen)) {
        f(self.shared.state.borrow_mut().session.screen_mut());
        after_output(&self.shared);
    }

    /// The position of the viewport in the scrollback.
    pub(crate) fn scroll_position(&self) -> Option<ScrollPosition> {
        self.shared
            .state
            .borrow()
            .session
            .screen()
            .scroll_position()
    }

    /// Tells what the program does with the mouse wheel: `(alternate
    /// screen, alternate scroll)`.
    pub(crate) fn wheel_modes(&self) -> (bool, bool) {
        let state = self.shared.state.borrow();
        let screen = state.session.screen();
        (screen.is_alternate_screen(), screen.alternate_scroll())
    }

    /// Feeds `bytes` to the screen as if the shell had written them (for
    /// the automation interface), then handles events, waiters and the
    /// redraw as after a read.
    pub(crate) fn feed_output(&self, bytes: &[u8]) {
        self.shared.state.borrow_mut().session.feed(bytes);
        update_write_watch(&self.shared);
        after_output(&self.shared);
    }

    /// The left button went down at `p` (device pixels from the top left
    /// of the grid), `time` after a fixed start. See
    /// [`Screen::selection_press`].
    pub(crate) fn selection_press(&self, p: Pointer, time: Duration) {
        self.select_with(|screen| screen.selection_press(p, time));
    }

    /// The pointer moved to `p` with the left button down.
    pub(crate) fn selection_drag(&self, p: Pointer) {
        self.select_with(|screen| screen.selection_drag(p));
    }

    /// The left button went up at `p`.
    pub(crate) fn selection_release(&self, p: Pointer) {
        self.select_with(|screen| screen.selection_release(p));
    }

    fn select_with(&self, f: impl FnOnce(&mut Screen) -> Result<(), sat_term::Error>) {
        let result = f(self.shared.state.borrow_mut().session.screen_mut());
        if let Err(e) = result {
            log::warn!("selection: {e}");
        }
        after_output(&self.shared);
    }

    /// The selected text, `None` without a selection.
    pub(crate) fn selected_text(&self) -> Result<Option<String>, sat_term::Error> {
        self.shared.state.borrow().session.screen().selected_text()
    }

    /// Pastes `text` into the shell (bracketed when the program asked).
    /// The viewport goes to the bottom. The text goes out in chunks as the
    /// PTY takes it, so a large paste does not block.
    pub(crate) fn paste(&self, text: &str) -> Result<(), sat_term::Error> {
        let result = self.shared.state.borrow_mut().session.paste(text);
        update_write_watch(&self.shared);
        after_output(&self.shared);
        result
    }

    /// The plain text of the visible screen.
    pub(crate) fn screen_text(&self) -> Result<String, sat_term::Error> {
        self.shared.state.borrow().session.screen().plain_text()
    }

    /// Sends `text` to the shell as typed bytes. The viewport goes to the
    /// bottom.
    pub(crate) fn send_text(&self, text: &str) -> Result<(), sat_term::Error> {
        let result = self
            .shared
            .state
            .borrow_mut()
            .session
            .write_input(text.as_bytes());
        update_write_watch(&self.shared);
        after_output(&self.shared);
        result
    }

    /// Encodes a key event with the terminal's current modes and sends it
    /// to the shell.
    pub(crate) fn send_key(&self, event: &KeyEvent) -> Result<(), sat_term::Error> {
        let result = self.shared.state.borrow_mut().session.send_key(event);
        update_write_watch(&self.shared);
        // The viewport may have gone to the bottom.
        after_output(&self.shared);
        result
    }

    /// Reports a focus change to the shell if it asked for focus reports
    /// (mode 1004).
    pub(crate) fn send_focus(&self, gained: bool) -> Result<(), sat_term::Error> {
        self.shared.state.borrow_mut().session.send_focus(gained)?;
        update_write_watch(&self.shared);
        Ok(())
    }

    /// Calls `done(true)` as soon as the screen text contains `needle`
    /// (checked now and after each read), or `done(false)` after `timeout`
    /// or when the shell ends. `done` runs exactly once, possibly before
    /// this function returns.
    pub(crate) fn wait_for_text(
        &self,
        needle: String,
        timeout: Duration,
        done: impl FnOnce(bool) + 'static,
    ) {
        let shared = &self.shared;
        let (found, exited) = {
            let state = shared.state.borrow();
            (
                screen_contains(&state.session, &needle),
                state.exited || state.session.is_eof(),
            )
        };
        if found || exited {
            done(found);
            return;
        }
        let mut state = shared.state.borrow_mut();
        let id = state.next_waiter;
        state.next_waiter += 1;
        let weak = Rc::downgrade(shared);
        let timer = glib::timeout_add_local_once(timeout, move || {
            if let Some(shared) = weak.upgrade() {
                if let Some(waiter) = shared
                    .state
                    .borrow_mut()
                    .waiters
                    .iter_mut()
                    .find(|w| w.id == id)
                {
                    waiter.timeout = None;
                }
                resolve_waiter(&shared, id, false);
            }
        });
        state.waiters.push(Waiter {
            id,
            needle,
            done: Box::new(done),
            timeout: Some(timer),
        });
    }
}

fn screen_contains(session: &Session, needle: &str) -> bool {
    needle.is_empty()
        || session
            .screen()
            .plain_text()
            .is_ok_and(|text| text.contains(needle))
}

/// Ends the waiter `id` with `result`, and removes its timer if it still
/// has one.
fn resolve_waiter(shared: &Rc<Shared>, id: u64, result: bool) {
    let waiter = {
        let mut state = shared.state.borrow_mut();
        let Some(pos) = state.waiters.iter().position(|w| w.id == id) else {
            return;
        };
        state.waiters.remove(pos)
    };
    if let Some(timeout) = waiter.timeout {
        timeout.remove();
    }
    (waiter.done)(result);
}

/// Resolves the waiters whose needle is on the screen now.
fn check_waiters(shared: &Rc<Shared>) {
    let ready: Vec<u64> = {
        let state = shared.state.borrow();
        if state.waiters.is_empty() {
            return;
        }
        let Ok(text) = state.session.screen().plain_text() else {
            return;
        };
        state
            .waiters
            .iter()
            .filter(|w| text.contains(&w.needle))
            .map(|w| w.id)
            .collect()
    };
    for id in ready {
        resolve_waiter(shared, id, true);
    }
}

/// Runs when the PTY is readable (or hung up).
fn on_readable(shared: &Rc<Shared>) -> glib::ControlFlow {
    let (bytes, eof) = {
        let mut state = shared.state.borrow_mut();
        match state.session.read_available(READ_CHUNK) {
            Ok(outcome) => (outcome.bytes, outcome.eof),
            Err(e) => {
                log::warn!("shell {}: {e}", shared.id);
                (0, true)
            }
        }
    };
    update_write_watch(shared);
    if bytes > 0 {
        after_output(shared);
    }
    if eof {
        // Returning `Break` destroys this source.
        shared.state.borrow_mut().read_watch = None;
        finish(shared);
        return glib::ControlFlow::Break;
    }
    glib::ControlFlow::Continue
}

/// Reads what the PTY still holds, at most [`MAX_DRAIN_READS`] chunks,
/// after the child has exited.
fn drain_output(shared: &Rc<Shared>) {
    let mut any = false;
    for _ in 0..MAX_DRAIN_READS {
        let more = {
            let mut state = shared.state.borrow_mut();
            if state.read_watch.is_none() {
                // The read watch saw the end of file already.
                break;
            }
            match state.session.read_available(READ_CHUNK) {
                Ok(outcome) => {
                    any |= outcome.bytes > 0;
                    outcome.bytes > 0 && !outcome.eof
                }
                Err(_) => false,
            }
        };
        if !more {
            break;
        }
    }
    if any {
        after_output(shared);
    }
}

/// Handles what output did to the screen: title events, `WaitForText`
/// waiters, and a redraw when the screen changed.
fn after_output(shared: &Rc<Shared>) {
    let (events, changed) = {
        let mut state = shared.state.borrow_mut();
        let screen = state.session.screen_mut();
        (screen.take_events(), screen.needs_redraw())
    };
    for event in events {
        match event {
            Event::TitleChanged(title) => {
                (shared.callbacks.title_changed)(&sanitize_title(&title));
            }
            Event::ClipboardWrite { target, text } if !text.is_empty() => {
                (shared.callbacks.clipboard_write)(target, &text);
            }
            _ => {}
        }
    }
    check_waiters(shared);
    if changed && let Some(redraw) = shared.redraw.borrow().as_ref() {
        redraw();
    }
}

/// Adds the write watch while input waits for the PTY. The watch removes
/// itself when the buffer is empty.
fn update_write_watch(shared: &Rc<Shared>) {
    let mut state = shared.state.borrow_mut();
    if !state.session.wants_write() || state.write_watch.is_some() {
        return;
    }
    let weak: Weak<Shared> = Rc::downgrade(shared);
    let source = glib_unix::unix_fd_add_local_full(
        state.session.fd().as_raw_fd(),
        Priority::DEFAULT_IDLE,
        IOCondition::OUT | IOCondition::HUP | IOCondition::ERR,
        move |_, _| {
            let Some(shared) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let mut state = shared.state.borrow_mut();
            if let Err(e) = state.session.flush() {
                // Do not retry in a loop: the next input adds the watch
                // again.
                log::warn!("shell {}: {e}", shared.id);
                state.write_watch = None;
                return glib::ControlFlow::Break;
            }
            if state.session.wants_write() && !state.session.is_eof() {
                glib::ControlFlow::Continue
            } else {
                state.write_watch = None;
                glib::ControlFlow::Break
            }
        },
    );
    state.write_watch = Some(source);
}

/// The shell ended: fails the waiters and tells the owner, once.
fn finish(shared: &Rc<Shared>) {
    let ids: Vec<u64> = {
        let mut state = shared.state.borrow_mut();
        if state.exited {
            return;
        }
        state.exited = true;
        state.waiters.iter().map(|w| w.id).collect()
    };
    for id in ids {
        resolve_waiter(shared, id, false);
    }
    (shared.callbacks.exited)();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_without_control_characters_is_kept() {
        assert_eq!(sanitize_title("my title"), "my title");
    }

    #[test]
    fn title_loses_control_characters() {
        assert_eq!(sanitize_title("a\x1b[31mb\nc\u{7}d\u{9b}e"), "a[31mbcde");
    }

    #[test]
    fn title_loses_bidi_controls_and_separators() {
        assert_eq!(
            sanitize_title("ab\u{202e}cd\u{2029}x\u{2066}y\u{2069}\u{200f}z\u{feff}\u{061c}"),
            "abcdxyz"
        );
    }

    #[test]
    fn empty_or_blank_title_falls_back() {
        assert_eq!(sanitize_title(""), DEFAULT_TITLE);
        assert_eq!(sanitize_title(" \t\x07 "), DEFAULT_TITLE);
    }

    #[test]
    fn long_title_is_capped() {
        let long = "x".repeat(10_000);
        assert_eq!(sanitize_title(&long).chars().count(), MAX_TITLE_CHARS);
        let wide = "é".repeat(10_000);
        assert_eq!(sanitize_title(&wide).chars().count(), MAX_TITLE_CHARS);
    }
}
