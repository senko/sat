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
//! The child is the user's shell, or the command of a project in that shell
//! ([`Terminal::start`], ADR 0007 addendum "project command"). For a
//! command the owner also learns how it ended and after what time
//! ([`Ended`]).
//!
//! The module has no widgets. The owner of a [`Terminal`] passes callbacks
//! ([`Callbacks`]) for the title, for the end of the shell and for a
//! clipboard write of the program; the widget that draws the screen sets a
//! redraw callback ([`Terminal::set_redraw`]), which runs after output that
//! changed the screen. The application ([`crate::app`]) creates one
//! `Terminal` per shell, each with the ID that the model gave the shell.
//!
//! Activity (ADR 0017): each terminal owns an [`Activity`], fed with the
//! events, the output and the foreground observations, and one timeout
//! from its next deadline. The owner hears about a change of the displayed
//! state (none while the shell is visible) through
//! [`Callbacks::activity_changed`].
//!
//! Mouse (ADR 0018, addendum "GUI (M4 feature 2b)"): when the observation
//! of the foreground program goes from running to not running (the shell
//! is back at its prompt), the terminal switches mouse reporting off
//! (`Screen::disable_mouse_reporting`), so that a program that crashed
//! leaves no mouse codes at the prompt. The widget hears about each change
//! of [`Terminal::program_has_mouse`] through the callback of
//! [`Terminal::set_mouse_changed`] (it updates the pointer shape).
//!
//! The closures of the GLib sources hold a weak reference to the terminal,
//! so the sources never keep it alive. When the last clone of a `Terminal`
//! is dropped, the read and write watches and the timeouts are removed and
//! the session closes the PTY, which hangs up a shell that still runs. The
//! child watch stays when the child has not exited yet: GLib reaps the
//! child when it exits, so that no zombie stays (ADR 0014 and its addendum
//! "Lifetimes").

use std::{
    cell::{Cell, RefCell},
    os::{fd::AsRawFd, unix::process::ExitStatusExt as _},
    path::{Path, PathBuf},
    process::ExitStatus,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gtk::glib::{self, IOCondition, Priority, SourceId};
use sat_core::model::ShellId;
use sat_term::{
    ClipboardTarget, Event, KeyEvent, Link, MouseEvent, Pointer, Screen, ScrollPosition, Session,
    SessionOptions,
    activity::{Activity, State as ActivityState},
};

/// Bytes that one read wakeup takes from the PTY (ADR 0007).
const READ_CHUNK: usize = 64 * 1024;

/// After the child exited: at most this many reads of [`READ_CHUNK`] to
/// get the output that is still in the PTY (64 × 64 KiB = 4 MiB).
const MAX_DRAIN_READS: usize = 64;

/// How long a command whose PTY is closed may take to exit, until sat
/// reports its end without an exit status. A process closes its files a
/// moment before its parent can read the status; only a program that closes
/// its terminal and goes on takes longer.
const EXIT_STATUS_WAIT: Duration = Duration::from_secs(1);

/// How a shell or a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ended {
    /// The exit status. `None` when the PTY closed first: always possible
    /// for a shell; for a command only when it did not exit within
    /// [`EXIT_STATUS_WAIT`].
    pub(crate) status: Option<ExitStatus>,
    /// The time from the start to the end.
    pub(crate) after: Duration,
}

/// The size of a new terminal: columns, rows and the cell size in device
/// pixels. The view sizes the terminal at each allocation
/// ([`Terminal::resize`]); a terminal that starts at the size of its pane
/// needs no resize then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StartSize {
    /// Columns.
    pub(crate) cols: u16,
    /// Rows.
    pub(crate) rows: u16,
    /// Cell width and height in device pixels; `(0, 0)` when unknown.
    pub(crate) cell_px: (u32, u32),
}

impl Default for StartSize {
    /// 80x24 without a cell size, until the view has a size.
    fn default() -> Self {
        Self {
            cols: 80,
            rows: 24,
            cell_px: (0, 0),
        }
    }
}

/// The window title when no shell is visible, or the visible shell has no
/// usable title.
pub(crate) const DEFAULT_TITLE: &str = "sat";

/// The most characters of a title that sat uses.
const MAX_TITLE_CHARS: usize = 200;

/// Called with the target and the text of an OSC 52 clipboard write.
pub(crate) type ClipboardWriteFn = Box<dyn Fn(ClipboardTarget, &str)>;
/// Called with the new title of the terminal (`None`: no usable title).
pub(crate) type TitleFn = Box<dyn Fn(Option<&str>)>;

/// What the owner of a [`Terminal`] wants to hear about.
pub(crate) struct Callbacks {
    /// The shell set a new title. The text is sanitized
    /// ([`sanitize_title`]); `None` when nothing usable is left (the
    /// program set an empty title).
    pub(crate) title_changed: TitleFn,
    /// The shell ended (the PTY closed, or the child exited). Called once.
    pub(crate) exited: Box<dyn Fn(Ended)>,
    /// The program wrote a clipboard (OSC 52). The text is untrusted and
    /// not empty, at most `sat_term::MAX_CLIPBOARD_BYTES`.
    pub(crate) clipboard_write: ClipboardWriteFn,
    /// The state that the shell's row shows changed (`None`: no state; it
    /// is always `None` while the shell is visible). Not called from inside
    /// a terminal method that holds the state.
    pub(crate) activity_changed: Box<dyn Fn(Option<ActivityState>)>,
}

/// Makes a title that the shell set safe to show: removes control and
/// invisible format characters, trims, and caps the length. `None` when
/// the result is empty.
pub(crate) fn sanitize_title(raw: &str) -> Option<String> {
    // One character filter for titles and project names (sat-core).
    let cleaned = sat_core::text::strip_hidden(raw, MAX_TITLE_CHARS);
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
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

/// What the child of the session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Child {
    /// The user's shell, with a prompt.
    Shell,
    /// The shell that sat started for a project's command. It has no prompt,
    /// so the end of one of its programs means nothing (the next one of a
    /// list follows).
    CommandShell,
    /// The (last) program of a project's command, with which that shell
    /// replaced itself. It can be a shell with a prompt.
    Command,
}

struct State {
    session: Session,
    child: Child,
    started: Instant,
    /// When the PTY of a command closed, if it did before the exit.
    closed: Option<Instant>,
    read_watch: Option<SourceId>,
    write_watch: Option<SourceId>,
    child_watch: Option<SourceId>,
    waiters: Vec<Waiter>,
    next_waiter: u64,
    exited: bool,
    /// The activity tracker (ADR 0017).
    activity: Activity,
    /// The timeout for the next activity deadline, and that deadline. The
    /// timer may fire before a later deadline; it then arms again.
    activity_timer: Option<(SourceId, Instant)>,
    /// The state that the owner was last told.
    shown: Option<ActivityState>,
    /// The last observation of the foreground program: a program other
    /// than the shell runs.
    program_running: bool,
}

impl State {
    /// [`Terminal::program_has_mouse`] for this state.
    fn program_has_mouse(&self) -> bool {
        let screen = self.session.screen();
        screen.mouse_tracking()
            && screen
                .scroll_position()
                .is_none_or(|position| position.at_bottom())
            && self.session.cell_px() != (0, 0)
    }
}

struct Shared {
    id: ShellId,
    state: RefCell<State>,
    callbacks: Callbacks,
    /// Runs after output that changed the screen.
    redraw: RefCell<Option<Box<dyn Fn()>>>,
    /// Runs when [`Terminal::program_has_mouse`] changed.
    mouse_changed: RefCell<Option<Box<dyn Fn()>>>,
    /// [`Terminal::program_has_mouse`] when it was last checked.
    has_mouse: Cell<bool>,
    /// Counts this terminal in `live::TERMINALS`.
    _live: crate::live::Token,
}

/// One running shell. Clones share the shell. When the last clone is
/// dropped, the sources are removed and the session is closed.
#[derive(Clone)]
pub(crate) struct Terminal {
    shared: Rc<Shared>,
}

impl Drop for State {
    fn drop(&mut self) {
        // The child watch is not removed: GLib reaps the child when it
        // exits (its callback finds no terminal then and does nothing).
        // Removed, it would leave a child that is still alive (it gets
        // SIGHUP now) as a zombie until sat exits. The session does not
        // reap on drop (`leave_reaping_to_caller`), so the watch never
        // finds its child reaped by someone else.
        for source in [self.read_watch.take(), self.write_watch.take()]
            .into_iter()
            .flatten()
        {
            source.remove();
        }
        if let Some((timer, _)) = self.activity_timer.take() {
            timer.remove();
        }
        for waiter in self.waiters.drain(..) {
            if let Some(timeout) = waiter.timeout {
                timeout.remove();
            }
        }
    }
}

impl Terminal {
    /// Starts the user's shell in `cwd` at `size`, and attaches it to the
    /// main loop of the calling thread. With a `command`, the shell runs it
    /// and ends with it (`SessionOptions::run_in_shell`). A `cwd` that is
    /// not a directory gives the home directory
    /// (`sat_term::Session::spawn`).
    pub(crate) fn start(
        id: ShellId,
        cwd: PathBuf,
        command: Option<&str>,
        size: StartSize,
        callbacks: Callbacks,
    ) -> Result<Self, sat_term::Error> {
        let mut options = SessionOptions {
            cwd: Some(cwd),
            cols: size.cols,
            rows: size.rows,
            cell_px: size.cell_px,
            screen: crate::settings::get().screen.clone(),
            ..SessionOptions::default()
        };
        if let Some(command) = command {
            options.run_in_shell(command);
        }
        let started = Instant::now();
        let mut session = Session::spawn(options)?;
        // The child watch below reaps the child, also after the terminal
        // is dropped.
        session.leave_reaping_to_caller();
        let pid = session.pid();
        let fd = session.fd().as_raw_fd();
        let shared = Rc::new(Shared {
            id,
            state: RefCell::new(State {
                session,
                child: if command.is_some() {
                    Child::CommandShell
                } else {
                    Child::Shell
                },
                started,
                closed: None,
                read_watch: None,
                write_watch: None,
                child_watch: None,
                waiters: Vec::new(),
                next_waiter: 0,
                exited: false,
                // The owner calls `set_visible(true)` for the shown shell.
                activity: Activity::new(false),
                activity_timer: None,
                shown: None,
                program_running: false,
            }),
            callbacks,
            redraw: RefCell::new(None),
            mouse_changed: RefCell::new(None),
            has_mouse: Cell::new(false),
            _live: crate::live::Token::new(&crate::live::TERMINALS),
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
                    finish(&shared, Some(ExitStatus::from_raw(status)));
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

    /// Tells the terminal that its shell is shown or hidden. Before every
    /// change it observes the foreground program (ADR 0017), so that a
    /// program that ended while the shell was shown does not count as
    /// ended while hidden. Showing clears the marks; hiding may show a
    /// state at once.
    pub(crate) fn set_visible(&self, visible: bool) {
        {
            let mut state = self.shared.state.borrow_mut();
            note_last_program(&mut state);
            observe_program(&mut state, Instant::now());
            state.activity.set_visible(visible);
        }
        refresh_activity(&self.shared);
        check_mouse(&self.shared);
    }

    /// The file name of the program that runs (for example "bash"); the
    /// name of a shell row until the program sets a title.
    pub(crate) fn program_name(&self) -> String {
        let state = self.shared.state.borrow();
        let program = Path::new(state.session.program());
        let name = program.file_name().unwrap_or(program.as_os_str());
        sat_core::text::strip_hidden(&name.to_string_lossy(), MAX_TITLE_CHARS)
    }

    /// True once the shell has ended (end of file or child exit).
    pub(crate) fn has_ended(&self) -> bool {
        self.shared.state.borrow().exited
    }

    /// The name of the program that a close of the terminal would end,
    /// cleaned for display: the program in the foreground when it is not the
    /// shell itself (`Session::foreground_job`), and for a project's command
    /// always the command's program (sat cannot see whether it is idle).
    /// `None` at the prompt of a shell and after the end. An unreadable name
    /// becomes "A program".
    pub(crate) fn running_program(&self) -> Option<String> {
        let state = self.shared.state.borrow();
        if state.exited {
            return None;
        }
        let name = match state.session.foreground_job() {
            Some((_, name)) => name,
            None if state.child != Child::Shell => state.session.child_name(),
            None => return None,
        };
        let name = sat_core::text::strip_hidden(&name, MAX_TITLE_CHARS);
        let name = name.trim();
        Some(if name.is_empty() {
            "A program".to_owned()
        } else {
            name.to_owned()
        })
    }

    /// Sets the function that runs after output that changed the screen
    /// (the widget queues a redraw). Replaces an earlier one.
    pub(crate) fn set_redraw(&self, redraw: impl Fn() + 'static) {
        *self.shared.redraw.borrow_mut() = Some(Box::new(redraw));
    }

    /// Sets the function that runs when [`Terminal::program_has_mouse`]
    /// changed: after output (a mode change, a reset), a scroll, a resize,
    /// and the switch-off at the prompt. Replaces an earlier one.
    pub(crate) fn set_mouse_changed(&self, changed: impl Fn() + 'static) {
        *self.shared.mouse_changed.borrow_mut() = Some(Box::new(changed));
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

    /// Tells whether mouse events can go to the program now (ADR 0018,
    /// "GUI"): a program has turned a tracking mode on, the viewport shows
    /// the bottom (no reports for rows of the scrollback), and the cell size
    /// is known.
    pub(crate) fn program_has_mouse(&self) -> bool {
        self.shared.state.borrow().program_has_mouse()
    }

    /// Encodes a mouse event with the terminal's current modes and sends
    /// the report to the program as one write. Sends nothing when the mode
    /// does not want the event. Neither scrolls nor clears the selection.
    pub(crate) fn send_mouse(&self, event: &MouseEvent) -> Result<(), sat_term::Error> {
        let result = self.shared.state.borrow_mut().session.send_mouse(event);
        update_write_watch(&self.shared);
        result
    }

    /// The link under `p` (device pixels from the top left of the grid;
    /// not clamped), `None` when there is none or the state is in use
    /// (ADR 0019).
    pub(crate) fn link_at(&self, p: Pointer) -> Option<Link> {
        let state = self.shared.state.try_borrow().ok()?;
        state.session.screen().link_at(p)
    }

    /// Clears the selection (when it exists) and redraws.
    pub(crate) fn clear_selection(&self) {
        self.select_with(|screen| {
            screen.clear_selection();
            Ok(())
        });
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

    /// Tells whether the selection drag asks to scroll the viewport (the
    /// pointer is at or past the top or bottom edge of the grid).
    pub(crate) fn selection_autoscroll(&self) -> bool {
        self.shared
            .state
            .borrow()
            .session
            .screen()
            .selection_autoscroll()
    }

    /// One step of the selection autoscroll with the pointer at `p`:
    /// scrolls one row and extends the selection, and redraws. Returns
    /// whether the drag still asks to scroll (`false` after an error).
    pub(crate) fn selection_autoscroll_tick(&self, p: Pointer) -> bool {
        let result = self
            .shared
            .state
            .borrow_mut()
            .session
            .screen_mut()
            .selection_autoscroll_tick(p);
        after_output(&self.shared);
        result.unwrap_or_else(|e| {
            log::warn!("selection autoscroll: {e}");
            false
        })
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

/// A read (with the parsing of its bytes) that holds the main thread at
/// least this long is logged at debug level (an image decode, for
/// example; the throughput test reads it).
const SLOW_READ: Duration = Duration::from_millis(10);

/// Runs when the PTY is readable (or hung up).
fn on_readable(shared: &Rc<Shared>) -> glib::ControlFlow {
    let start = Instant::now();
    let (bytes, eof) = {
        let mut state = shared.state.borrow_mut();
        note_last_program(&mut state);
        match state.session.read_available(READ_CHUNK) {
            Ok(outcome) => (outcome.bytes, outcome.eof),
            Err(e) => {
                log::warn!("shell {}: {e}", shared.id);
                (0, true)
            }
        }
    };
    let took = start.elapsed();
    if took >= SLOW_READ {
        log::debug!(
            "shell {}: slow read of {bytes} bytes: {:.1} ms",
            shared.id,
            took.as_secs_f64() * 1e3
        );
    }
    update_write_watch(shared);
    if bytes > 0 {
        note_output(shared, bytes);
        after_output(shared);
    }
    if eof {
        // Returning `Break` destroys this source.
        let is_command = {
            let mut state = shared.state.borrow_mut();
            state.read_watch = None;
            state.closed = Some(Instant::now());
            state.child != Child::Shell
        };
        if is_command {
            finish_without_status_later(shared);
        } else {
            finish(shared, None);
        }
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
        // The tracker only tests for "some byte arrived", so 1 stands for
        // "output arrived" here (`any` means at least one byte was read).
        note_output(shared, 1);
        after_output(shared);
    }
}

/// Feeds the activity tracker with output that came from the PTY (not
/// from the automation interface) and with an observation of the
/// foreground program.
fn note_output(shared: &Rc<Shared>, bytes: usize) {
    let mut state = shared.state.borrow_mut();
    let now = Instant::now();
    state.activity.on_output(bytes, now);
    observe_program(&mut state, now);
}

/// Feeds the tracker with the foreground state (one `tcgetpgrp` call);
/// nothing after the end of the shell. When the program has ended (the
/// shell is back at its prompt), switches mouse reporting off (works item
/// 6); the caller then runs [`check_mouse`]. While the shell of a command
/// runs a list, it observes nothing ([`Child::CommandShell`]).
fn observe_program(state: &mut State, now: Instant) {
    if state.exited || state.child == Child::CommandShell {
        return;
    }
    let running = state.session.program_running();
    state.activity.observe_program(running, now);
    let ended = state.program_running && !running;
    state.program_running = running;
    if ended {
        let screen = state.session.screen_mut();
        if screen.mouse_tracking() {
            log::debug!("the foreground program ended; mouse reporting off");
        }
        screen.disable_mouse_reporting();
    }
}

/// Checks whether the shell of a command has replaced itself with the last
/// program of the command (one read in `/proc`). The earlier programs of a
/// list have ended then: what they left goes, as at a prompt (mouse
/// reporting, working and blocked records; for example `ssh host; bash`
/// after the connection dropped).
///
/// Call it before a read, not after it: what the screen has now comes from
/// the earlier programs, and the next output can come from the last one,
/// which keeps the mouse that it asks for.
fn note_last_program(state: &mut State) {
    if state.exited || state.child != Child::CommandShell || !state.session.child_replaced() {
        return;
    }
    state.child = Child::Command;
    state.activity.remove_live_records();
    state.session.screen_mut().disable_mouse_reporting();
}

/// Runs the callback of [`Terminal::set_mouse_changed`] when
/// [`Terminal::program_has_mouse`] changed since the last check.
fn check_mouse(shared: &Rc<Shared>) {
    // A held borrow (a re-entrant call) skips this check; the next output,
    // resize or timer checks again, so the pointer shape can lag briefly.
    let Ok(state) = shared.state.try_borrow() else {
        return;
    };
    let has_mouse = state.program_has_mouse();
    drop(state);
    if shared.has_mouse.replace(has_mouse) == has_mouse {
        return;
    }
    if let Some(changed) = shared.mouse_changed.borrow().as_ref() {
        changed();
    }
}

/// Computes the displayed activity state and the timer, and tells the
/// owner when the state changed. The shown state is `None` while the shell
/// is visible.
fn refresh_activity(shared: &Rc<Shared>) {
    let now = Instant::now();
    let changed = {
        let mut state = shared.state.borrow_mut();
        let visible = state.activity.is_visible();
        let shown = if visible || state.exited {
            None
        } else {
            state.activity.state(now)
        };
        // A visible shell needs no timer: it shows nothing. The deadline
        // is computed again when it is hidden.
        let deadline = if visible || state.exited {
            None
        } else {
            state.activity.next_deadline(now)
        };
        arm_activity_timer(shared, &mut state, deadline, now);
        (shown != state.shown).then(|| {
            state.shown = shown;
            shown
        })
    };
    if let Some(shown) = changed {
        (shared.callbacks.activity_changed)(shown);
    }
}

/// Sets the activity timeout for `deadline`: removes it for `None`, keeps
/// an earlier one (it fires, observes and arms again), else replaces it.
fn arm_activity_timer(
    shared: &Rc<Shared>,
    state: &mut State,
    deadline: Option<Instant>,
    now: Instant,
) {
    let Some(deadline) = deadline else {
        if let Some((timer, _)) = state.activity_timer.take() {
            timer.remove();
        }
        return;
    };
    if state
        .activity_timer
        .as_ref()
        .is_some_and(|(_, at)| *at <= deadline)
    {
        return;
    }
    if let Some((timer, _)) = state.activity_timer.take() {
        timer.remove();
    }
    let delay = deadline
        .saturating_duration_since(now)
        .max(Duration::from_millis(1));
    let weak = Rc::downgrade(shared);
    let timer = glib::timeout_add_local_once(delay, move || {
        let Some(shared) = weak.upgrade() else { return };
        {
            let mut state = shared.state.borrow_mut();
            // GLib removes a once-source itself after the callback.
            state.activity_timer = None;
            note_last_program(&mut state);
            observe_program(&mut state, Instant::now());
        }
        refresh_activity(&shared);
        check_mouse(&shared);
    });
    state.activity_timer = Some((timer, deadline));
}

/// Handles what output did to the screen: title events, `WaitForText`
/// waiters, and a redraw when the screen changed.
fn after_output(shared: &Rc<Shared>) {
    let (events, changed) = {
        let mut state = shared.state.borrow_mut();
        let screen = state.session.screen_mut();
        (screen.take_events(), screen.needs_redraw())
    };
    if !events.is_empty() {
        let now = Instant::now();
        let mut state = shared.state.borrow_mut();
        for event in &events {
            state.activity.on_event(event, now);
        }
    }
    for event in events {
        match event {
            Event::TitleChanged(title) => {
                (shared.callbacks.title_changed)(sanitize_title(&title).as_deref());
            }
            Event::ClipboardWrite { target, text } if !text.is_empty() => {
                (shared.callbacks.clipboard_write)(target, &text);
            }
            // The other events (bell, notification, progress, program
            // status, shell marks, reset) went to the activity tracker.
            _ => {}
        }
    }
    refresh_activity(shared);
    check_waiters(shared);
    check_mouse(shared);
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

/// The PTY of a command closed: its child watch reports the end with the
/// exit status, usually at once. If it does not within
/// [`EXIT_STATUS_WAIT`], the end is reported without one.
fn finish_without_status_later(shared: &Rc<Shared>) {
    let weak = Rc::downgrade(shared);
    glib::timeout_add_local_once(EXIT_STATUS_WAIT, move || {
        if let Some(shared) = weak.upgrade() {
            finish(&shared, None);
        }
    });
}

/// The shell or command ended: fails the waiters and tells the owner, once.
fn finish(shared: &Rc<Shared>, status: Option<ExitStatus>) {
    let (ids, after) = {
        let mut state = shared.state.borrow_mut();
        if state.exited {
            return;
        }
        state.exited = true;
        if let Some((timer, _)) = state.activity_timer.take() {
            timer.remove();
        }
        let ids: Vec<u64> = state.waiters.iter().map(|w| w.id).collect();
        let end = state.closed.unwrap_or_else(Instant::now);
        (ids, end.saturating_duration_since(state.started))
    };
    for id in ids {
        resolve_waiter(shared, id, false);
    }
    // An ended shell has no activity state (its row can stay for a while).
    refresh_activity(shared);
    (shared.callbacks.exited)(Ended { status, after });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_without_control_characters_is_kept() {
        assert_eq!(sanitize_title("my title").as_deref(), Some("my title"));
    }

    #[test]
    fn title_loses_control_characters() {
        assert_eq!(
            sanitize_title("a\x1b[31mb\nc\u{7}d\u{9b}e").as_deref(),
            Some("a[31mbcde")
        );
    }

    #[test]
    fn title_loses_bidi_controls_and_separators() {
        assert_eq!(
            sanitize_title("ab\u{202e}cd\u{2029}x\u{2066}y\u{2069}\u{200f}z\u{feff}\u{061c}")
                .as_deref(),
            Some("abcdxyz")
        );
    }

    #[test]
    fn empty_or_blank_title_is_none() {
        assert_eq!(sanitize_title(""), None);
        assert_eq!(sanitize_title(" \t\x07 "), None);
    }

    #[test]
    fn long_title_is_capped() {
        let long = "x".repeat(10_000);
        let capped = sanitize_title(&long).expect("a title");
        assert_eq!(capped.chars().count(), MAX_TITLE_CHARS);
        let wide = "é".repeat(10_000);
        let capped = sanitize_title(&wide).expect("a title");
        assert_eq!(capped.chars().count(), MAX_TITLE_CHARS);
    }
}
