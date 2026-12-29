//! A child process on a PTY, joined with its [`Screen`] (ADR 0007).
//!
//! The session does no waiting of its own. The PTY is non-blocking, and the
//! caller waits on [`Session::fd`] (a GLib fd watch in `sat`, [`Session::poll`]
//! in tests and tools):
//!
//! 1. when the fd is readable, call [`Session::read_available`];
//! 2. when [`Session::wants_write`] is true, also wait for writability and
//!    call [`Session::flush`];
//! 3. drain [`Screen::take_events`] through [`Session::screen_mut`];
//! 4. after [`ReadOutcome::eof`], or when the GUI's child watch fires, call
//!    [`Session::try_wait`] for the exit status.
//!
//! The child is a session leader with the PTY as its controlling terminal
//! (pty-process does this without `unsafe` code in sat).

use std::{
    collections::VecDeque,
    ffi::{OsStr, OsString},
    os::{
        fd::{AsFd, BorrowedFd},
        unix::ffi::OsStrExt as _,
    },
    path::{Path, PathBuf},
    process::{Child, ExitStatus},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    io::Errno,
};

use crate::{
    Error, MAX_PASTE_BYTES, Screen, ScreenOptions,
    env::{self, Env},
    input::{Action, KeyEvent, is_modifier_key},
    shell,
};

/// Bytes that one read call takes from the PTY.
const READ_CHUNK: usize = 64 * 1024;

/// The most bytes that wait for the PTY in the input buffer. A paste of
/// more than this fails with [`Error::InputBufferFull`].
const MAX_PENDING_INPUT: usize = 16 * 1024 * 1024;

/// Bytes of a paste that move into the input buffer at once. Small enough
/// that a long paste does not fill the 16 MiB buffer, large enough that the
/// PTY always has data.
const PASTE_CHUNK: usize = 1024 * 1024;

/// The most bytes that wait behind the input buffer (a paste, and the input
/// that came after it). [`MAX_PASTE_BYTES`] plus room for typing.
const MAX_DEFERRED_INPUT: usize = MAX_PASTE_BYTES + 1024 * 1024;

/// How to start a session.
#[derive(Debug, Clone)]
pub struct SessionOptions {
    /// The program. `None` means the user's shell: `$SHELL`, else the shell
    /// in `/etc/passwd`, else `/bin/bash` (non-login, with `args`).
    pub program: Option<OsString>,
    /// Arguments of the program.
    pub args: Vec<OsString>,
    /// The working directory. If it is not a directory, the session starts
    /// in `$HOME` (else the home in `/etc/passwd`; `/` when that is unset
    /// or not a directory either) and logs a warning. `None` keeps the
    /// directory of the caller.
    pub cwd: Option<PathBuf>,
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
    /// Cell size in pixels (width, height); `(0, 0)` when unknown.
    pub cell_px: (u32, u32),
    /// The environment that the child inherits. `None` means the
    /// environment of the caller. The session changes it (see [`env`]).
    pub base_env: Option<Env>,
    /// Overrides `TERM` (default: `xterm-ghostty` if its terminfo entry
    /// exists, else `xterm-256color`).
    pub term: Option<String>,
    /// The settings of the screen (scrollback, colors, cursor).
    pub screen: ScreenOptions,
}

impl SessionOptions {
    /// Makes the user's shell run `command` instead of showing a prompt:
    /// `<shell> -i -c <command>`. The shell is interactive, so that it reads
    /// its startup file (`~/.bashrc`): the aliases, functions and variables
    /// of the prompt work in `command`. The session ends when the command
    /// ends. bash, zsh, fish and dash take these options. For a simple
    /// command (and the last one of a list), bash replaces itself with the
    /// program, so the program is the session leader and
    /// [`Session::foreground_job`] finds no job.
    pub fn run_in_shell(&mut self, command: &str) {
        self.program = None;
        self.args = vec!["-i".into(), "-c".into(), command.into()];
    }
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            program: None,
            args: Vec::new(),
            cwd: None,
            cols: 80,
            rows: 24,
            cell_px: (0, 0),
            base_env: None,
            term: None,
            screen: ScreenOptions::default(),
        }
    }
}

/// The result of [`Session::read_available`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadOutcome {
    /// Bytes that this call read and fed to the screen.
    pub bytes: usize,
    /// The child closed the PTY (end of file, or `EIO`, which Linux reports
    /// after the last process closed the slave side). Data that arrived
    /// before is already read.
    pub eof: bool,
}

/// What [`Session::poll`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Poll {
    /// A read will not block (data, or end of file).
    pub readable: bool,
    /// A write will not block. Only checked while input is pending.
    pub writable: bool,
}

/// One child process on a PTY, and its screen.
pub struct Session {
    // Declared before `child`: it is closed first, then `Reaper` tries to reap.
    pty: pty_process::blocking::Pty,
    child: Reaper,
    /// The program that runs on the PTY (as resolved at the start), and its
    /// arguments.
    program: OsString,
    args: Vec<OsString>,
    screen: Screen,
    pending: VecDeque<u8>,
    /// The rest of a paste, and input that came after it. Moves into
    /// `pending` in chunks as the PTY takes data, so that the order of
    /// bytes stays as the user made it and typing cannot land inside a
    /// bracketed paste.
    deferred: VecDeque<u8>,
    eof: bool,
    // `size` and `cell_px` repeat what `screen` holds. They change only
    // after the PTY resize and the screen resize both succeeded, so a failed
    // `resize` leaves the old values readable.
    size: (u16, u16),
    cell_px: (u32, u32),
    _live: Live,
}

/// The number of [`Session`] values that exist now.
static LIVE_SESSIONS: AtomicUsize = AtomicUsize::new(0);

/// The number of sessions that exist in this process (created and not yet
/// dropped). A leak check for the GUI: a closed shell must drop its
/// session, and with it the PTY.
pub fn live_sessions() -> usize {
    LIVE_SESSIONS.load(Ordering::Relaxed)
}

/// Counts one session in [`LIVE_SESSIONS`] while it exists.
struct Live;

impl Live {
    fn new() -> Self {
        LIVE_SESSIONS.fetch_add(1, Ordering::Relaxed);
        Self
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        LIVE_SESSIONS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn io_err(what: &'static str, errno: Errno) -> Error {
    Error::Io {
        what,
        source: errno.into(),
    }
}

fn pixels(cells: u16, cell_px: u32) -> u16 {
    u16::try_from(u32::from(cells).saturating_mul(cell_px)).unwrap_or(u16::MAX)
}

/// The name of a process (`/proc/<pid>/comm`), empty when unreadable.
fn process_name(pid: u32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .map(|s| s.trim_end().to_owned())
        .unwrap_or_default()
}

/// The home directory: `HOME` of the environment, else the one of the
/// passwd entry, if it is a directory; else `/`.
fn resolve_home(base: &Env, passwd_home: Option<PathBuf>) -> PathBuf {
    env::get(base, "HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .or(passwd_home)
        .filter(|h| h.is_dir())
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// The working directory of the child: `wanted` if it is a directory; else
/// `home`, with a warning. `None` keeps the directory of the caller.
fn resolve_cwd(wanted: Option<&Path>, home: PathBuf) -> Option<PathBuf> {
    match wanted {
        Some(dir) if dir.is_dir() => Some(dir.to_owned()),
        Some(dir) => {
            log::warn!(
                "working directory {} is not a directory; starting in {}",
                dir.display(),
                home.display()
            );
            Some(home)
        }
        None => None,
    }
}

/// Opens a PTY pair with the window size `size`.
fn open_pty(
    size: pty_process::Size,
) -> pty_process::Result<(pty_process::blocking::Pty, pty_process::blocking::Pts)> {
    let (pty, pts) = pty_process::blocking::open()?;
    pty.resize(size)?;
    Ok((pty, pts))
}

/// Opens a PTY of size `size` and starts `program` on it with exactly the
/// environment `child_env`, in `cwd` if given. The PTY is non-blocking.
fn start_child(
    program: &OsStr,
    args: &[OsString],
    child_env: Env,
    cwd: Option<PathBuf>,
    size: pty_process::Size,
) -> Result<(pty_process::blocking::Pty, Child), Error> {
    let spawn_err = |source| Error::Spawn {
        program: program.to_string_lossy().into_owned(),
        source,
    };
    let (pty, pts) = open_pty(size).map_err(spawn_err)?;
    let mut command = pty_process::blocking::Command::new(program)
        .args(args)
        .env_clear()
        .envs(child_env);
    if let Some(dir) = cwd {
        command = command.current_dir(dir);
    }
    let child = command.spawn(pts).map_err(spawn_err)?;

    let flags = fcntl_getfl(&pty).map_err(|e| io_err("fcntl(F_GETFL)", e))?;
    fcntl_setfl(&pty, flags | OFlags::NONBLOCK).map_err(|e| io_err("fcntl(F_SETFL)", e))?;
    Ok((pty, child))
}

impl Session {
    /// Starts the child on a new PTY.
    pub fn spawn(options: SessionOptions) -> Result<Self, Error> {
        let cols = options.cols.max(1);
        let rows = options.rows.max(1);
        let base: Env = options
            .base_env
            .unwrap_or_else(|| std::env::vars_os().collect());
        let passwd = shell::current_user_entry();
        let program = options.program.unwrap_or_else(|| {
            shell::resolve_shell(
                env::get(&base, "SHELL"),
                passwd.as_ref().and_then(|p| p.shell.as_ref()),
            )
        });
        let home = resolve_home(&base, passwd.and_then(|p| p.home));
        let cwd = resolve_cwd(options.cwd.as_deref(), home);
        let term = options
            .term
            .unwrap_or_else(|| env::choose_term(&base).to_owned());
        let child_env = env::child_env(base, &term);

        let (cw, ch) = options.cell_px;
        let size =
            pty_process::Size::new_with_pixel(rows, cols, pixels(cols, cw), pixels(rows, ch));
        let (pty, child) = start_child(&program, &options.args, child_env, cwd, size)?;

        let mut screen = Screen::with_options(cols, rows, options.screen.clone())?;
        if cw > 0 && ch > 0 {
            screen.resize(cols, rows, cw, ch)?;
        }
        Ok(Self {
            pty,
            child: Reaper {
                child,
                on_drop: true,
            },
            program,
            args: options.args,
            screen,
            pending: VecDeque::new(),
            deferred: VecDeque::new(),
            eof: false,
            size: (cols, rows),
            cell_px: options.cell_px,
            _live: Live::new(),
        })
    }

    /// The PTY file descriptor, for the caller's poll or fd watch.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.pty.as_fd()
    }

    /// The process ID of the child.
    pub fn pid(&self) -> u32 {
        self.child.child.id()
    }

    /// The program that runs in the foreground of the PTY, when it is not
    /// the shell itself: its process group ID and name (`/proc/<pgid>/comm`,
    /// empty when unreadable). `None` when the shell is in the foreground
    /// (at its prompt), or when the PTY has no foreground group.
    ///
    /// `tcgetpgrp` on the master side returns the foreground process group
    /// of the slave's session (`TIOCGPGRP`; see tcgetpgrp(3) and pty(7)).
    /// A shell with job control puts each job into its own group, so a
    /// group other than the shell's PID is a running program. A shell
    /// without job control (for example `sh -c`) never shows a job.
    #[must_use]
    pub fn foreground_job(&self) -> Option<(u32, String)> {
        let pgid = self.foreground_job_pgid()?;
        Some((pgid, process_name(pgid)))
    }

    /// The name of the child process now (`/proc/<pid>/comm`, empty when
    /// unreadable). Not always the name of [`Session::program`]: a shell
    /// that runs a command can replace itself with the command's program
    /// ([`SessionOptions::run_in_shell`]).
    #[must_use]
    pub fn child_name(&self) -> String {
        process_name(self.pid())
    }

    /// True when a program other than the shell runs in the foreground
    /// (`foreground_job` is `Some`). One `tcgetpgrp` call, no `/proc` read:
    /// cheap enough to call after each read of the PTY.
    #[must_use]
    pub fn program_running(&self) -> bool {
        self.foreground_job_pgid().is_some()
    }

    /// The foreground process group when it is not the shell's.
    fn foreground_job_pgid(&self) -> Option<u32> {
        let pgrp = rustix::termios::tcgetpgrp(self.fd()).ok()?;
        let pgid = u32::try_from(pgrp.as_raw_nonzero().get()).ok()?;
        (pgid != self.pid()).then_some(pgid)
    }

    /// True when the child has replaced itself with another program (`exec`)
    /// since the start: its command line (`/proc/<pid>/cmdline`,
    /// `proc_pid_cmdline(5)`) does not end with the arguments that the
    /// session gave it. The program is not compared: `$SHELL` can be a
    /// script that starts the shell with the same arguments. False when the
    /// command line is not readable, and after the end of the child; always
    /// false for a session without arguments.
    #[must_use]
    pub fn child_replaced(&self) -> bool {
        // Each argument ends with a NUL. The first NUL here is the end of
        // the argument before them.
        let mut given = vec![0];
        for arg in &self.args {
            given.extend_from_slice(arg.as_bytes());
            given.push(0);
        }
        std::fs::read(format!("/proc/{}/cmdline", self.pid()))
            .is_ok_and(|now| !now.is_empty() && !now.ends_with(&given))
    }

    /// The program that the session started (`$SHELL`, the passwd shell,
    /// `/bin/bash`, or the program of [`SessionOptions`]).
    pub fn program(&self) -> &OsStr {
        &self.program
    }

    /// The screen of the session.
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// The screen of the session, to drain events and to feed it directly.
    pub fn screen_mut(&mut self) -> &mut Screen {
        &mut self.screen
    }

    /// Returns true once the PTY reported end of file.
    pub fn is_eof(&self) -> bool {
        self.eof
    }

    /// Reads what is available, at most `max` bytes, and feeds it to the
    /// screen. Then writes the answers of the terminal to the PTY. Never
    /// blocks.
    pub fn read_available(&mut self, max: usize) -> Result<ReadOutcome, Error> {
        self.read_available_with(max, |_| {})
    }

    /// Like [`Session::read_available`]; `sink` also gets every chunk that
    /// was read (the fixture recorder uses it).
    pub fn read_available_with(
        &mut self,
        max: usize,
        mut sink: impl FnMut(&[u8]),
    ) -> Result<ReadOutcome, Error> {
        #[expect(
            clippy::large_stack_arrays,
            reason = "one 64 KiB read buffer; callers run on the main thread or a test thread (2 MiB)"
        )]
        let mut buf = [0u8; READ_CHUNK];
        let mut total = 0usize;
        while total < max && !self.eof {
            let want = (max - total).min(READ_CHUNK);
            let Some(window) = buf.get_mut(..want) else {
                break;
            };
            match rustix::io::read(self.fd(), window) {
                // End of file, or on Linux `EIO`: the slave side is closed.
                Ok(0) | Err(Errno::IO) => self.eof = true,
                Ok(n) => {
                    let Some(chunk) = buf.get(..n) else { break };
                    sink(chunk);
                    self.screen.feed(chunk);
                    total += n;
                }
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => break,
                Err(e) => return Err(io_err("read from the PTY", e)),
            }
        }
        self.answer_queries();
        Ok(ReadOutcome {
            bytes: total,
            eof: self.eof,
        })
    }

    /// Feeds `bytes` to the screen as if the child had written them, and
    /// writes the answers of the terminal to the PTY. For tests and the
    /// automation interface.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.screen.feed(bytes);
        self.answer_queries();
    }

    /// Writes the answers that the screen collected (DSR, DA and similar)
    /// to the PTY.
    fn answer_queries(&mut self) {
        let replies = self.screen.take_replies();
        if !replies.is_empty() && !self.eof {
            self.queue(&replies);
            // The bytes are in the screen already: go on even when the
            // answers cannot be written.
            if let Err(e) = self.flush() {
                log::warn!("cannot answer a terminal query: {e}");
            }
        }
    }

    /// Queues input for the child (keys, paste) and tries to write it
    /// without blocking. The viewport goes to the bottom first, so that the
    /// user sees what the input does. What the PTY does not take stays in
    /// the buffer; see [`Session::wants_write`] and [`Session::flush`].
    /// Fails without queueing anything when the buffer would pass 16 MiB.
    /// Pastes go through [`Session::paste`], which queues them in chunks.
    pub fn write_input(&mut self, data: &[u8]) -> Result<(), Error> {
        let (queued, cap) = if self.deferred.is_empty() {
            (self.pending.len(), MAX_PENDING_INPUT)
        } else {
            (self.deferred.len(), MAX_DEFERRED_INPUT)
        };
        if queued.saturating_add(data.len()) > cap {
            return Err(Error::InputBufferFull);
        }
        self.screen.scroll_to_bottom();
        // The user typed: the selection goes away (the one place for keys
        // and committed text; pastes do the same in `paste`).
        if !data.is_empty() {
            self.screen.clear_selection();
        }
        self.queue(data);
        self.flush()
    }

    /// Encodes a key event with the terminal's current modes and queues the
    /// bytes for the child (see [`Session::write_input`]). Writes nothing
    /// when the encoding is empty. A modifier key alone, and a key release,
    /// leave the viewport where it is.
    pub fn send_key(&mut self, event: &KeyEvent) -> Result<(), Error> {
        let bytes = self.screen.encode_key(event)?;
        if bytes.is_empty() {
            return Ok(());
        }
        if event.action == Action::Release || is_modifier_key(event.key) {
            // Report the key without moving the viewport.
            return self.queue_and_flush(&bytes);
        }
        self.write_input(&bytes)
    }

    /// Reports the focus change to the child when it enabled focus
    /// reporting (mode 1004); does nothing otherwise.
    pub fn send_focus(&mut self, gained: bool) -> Result<(), Error> {
        match self.screen.encode_focus(gained) {
            Some(bytes) => self.queue_and_flush(&bytes),
            None => Ok(()),
        }
    }

    /// Encodes a mouse event with the terminal's current modes
    /// ([`Screen::encode_mouse`]) and queues the report for the child as one
    /// write, in order with the other input. Unlike
    /// [`Session::write_input`] it neither scrolls the viewport to the
    /// bottom nor clears the selection (the caller decides that). Writes
    /// nothing when the encoding is empty.
    pub fn send_mouse(&mut self, event: &crate::MouseEvent) -> Result<(), Error> {
        let bytes = self.screen.encode_mouse(event)?;
        if bytes.is_empty() {
            return Ok(());
        }
        self.queue_and_flush(&bytes)
    }

    /// Pastes `text`: encodes it for the program's modes
    /// ([`Screen::encode_paste`]: bracketed paste when the program asked,
    /// unsafe bytes replaced) and queues it behind earlier input. The
    /// viewport goes to the bottom. The text moves to the PTY in chunks of
    /// 1 MiB as the PTY takes it, so a paste larger than the 16 MiB input
    /// buffer works; keep calling [`Session::flush`] while
    /// [`Session::wants_write`] is true. Fails without queueing anything
    /// when the text is longer than [`MAX_PASTE_BYTES`] or the queue is
    /// full.
    pub fn paste(&mut self, text: &str) -> Result<(), Error> {
        let encoded = self.screen.encode_paste(text)?;
        if encoded.is_empty() {
            return Ok(());
        }
        if self.deferred.len().saturating_add(encoded.len()) > MAX_DEFERRED_INPUT {
            return Err(Error::InputBufferFull);
        }
        self.screen.scroll_to_bottom();
        self.screen.clear_selection();
        self.deferred.extend(encoded);
        self.flush()
    }

    fn queue_and_flush(&mut self, data: &[u8]) -> Result<(), Error> {
        self.queue(data);
        self.flush()
    }

    /// Adds `data` to the input buffers (keys, replies of the terminal,
    /// focus reports). Drops it when the buffer is full: the child does not
    /// read its input.
    fn queue(&mut self, data: &[u8]) {
        // Behind a paste in progress the data goes to the same buffer, to
        // keep the order. The cap protects against a child that never reads
        // its input.
        let (buffer, cap) = if self.deferred.is_empty() {
            (&mut self.pending, MAX_PENDING_INPUT)
        } else {
            (&mut self.deferred, MAX_DEFERRED_INPUT)
        };
        if buffer.len().saturating_add(data.len()) <= cap {
            buffer.extend(data);
        } else {
            log::warn!("input buffer full; dropped {} bytes of input", data.len());
        }
    }

    /// Writes pending input until the PTY would block. Never blocks.
    pub fn flush(&mut self) -> Result<(), Error> {
        loop {
            if self.pending.is_empty() {
                let n = self.deferred.len().min(PASTE_CHUNK);
                self.pending.extend(self.deferred.drain(..n));
                if self.pending.is_empty() {
                    break;
                }
            }
            let (front, _) = self.pending.as_slices();
            match rustix::io::write(self.fd(), front) {
                Ok(n) if n > 0 => {
                    self.pending.drain(..n);
                }
                Ok(_) | Err(Errno::AGAIN) => break,
                Err(Errno::INTR) => {}
                Err(Errno::IO | Errno::PIPE) => {
                    // The child is gone; nobody will read this.
                    self.pending.clear();
                    self.deferred.clear();
                    break;
                }
                Err(e) => return Err(io_err("write to the PTY", e)),
            }
        }
        Ok(())
    }

    /// True while input waits for the PTY. The caller then watches for
    /// writability and calls [`Session::flush`].
    pub fn wants_write(&self) -> bool {
        !self.pending.is_empty() || !self.deferred.is_empty()
    }

    /// Changes the size of the PTY (with pixels) and of the terminal. The
    /// child gets SIGWINCH from the kernel.
    pub fn resize(&mut self, cols: u16, rows: u16, cell_px: (u32, u32)) -> Result<(), Error> {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let (cw, ch) = cell_px;
        // The PTY first: if the terminal resize then fails, `self.size`
        // keeps the old size, and the caller's next resize tries again.
        self.pty
            .resize(pty_process::Size::new_with_pixel(
                rows,
                cols,
                pixels(cols, cw),
                pixels(rows, ch),
            ))
            .map_err(Error::Resize)?;
        self.screen.resize(cols, rows, cw, ch)?;
        self.size = (cols, rows);
        self.cell_px = cell_px;
        // A resize can trigger a report (in-band size reports, mode 2048).
        self.answer_queries();
        Ok(())
    }

    /// The size in columns and rows.
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// The cell size in pixels, `(0, 0)` when unknown.
    pub fn cell_px(&self) -> (u32, u32) {
        self.cell_px
    }

    /// Tells the session not to reap the child when it is dropped: the
    /// caller's child watch (GLib) reaps it, also after the drop. Without
    /// this, a drop just after the child exited would reap it before the
    /// child watch, which then finds no child.
    pub fn leave_reaping_to_caller(&mut self) {
        self.child.on_drop = false;
    }

    /// Returns the exit status if the child has exited, and reaps it. Never
    /// blocks. Later calls return the same status.
    ///
    /// Use either this or a child watch of the event loop (GLib), not both:
    /// both reap with `waitpid`, and the second one finds no child.
    pub fn try_wait(&mut self) -> Result<Option<ExitStatus>, Error> {
        self.child.child.try_wait().map_err(|source| Error::Io {
            what: "wait for the child",
            source,
        })
    }

    /// Waits until the PTY is readable (or writable, while input is
    /// pending), or until `timeout` passes (`None` waits without limit).
    pub fn poll(&self, timeout: Option<Duration>) -> Result<Poll, Error> {
        let mut flags = PollFlags::IN;
        if self.wants_write() {
            flags |= PollFlags::OUT;
        }
        let fd = self.fd();
        let mut fds = [PollFd::new(&fd, flags)];
        let spec = timeout.map(|t| Timespec {
            tv_sec: i64::try_from(t.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(t.subsec_nanos()),
        });
        match poll(&mut fds, spec.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(e) => return Err(io_err("poll", e)),
        }
        let revents = fds.first().map_or(PollFlags::empty(), PollFd::revents);
        Ok(Poll {
            readable: revents.intersects(PollFlags::IN | PollFlags::HUP | PollFlags::ERR),
            writable: revents.intersects(PollFlags::OUT),
        })
    }
}

/// Tries a non-blocking reap when the session is dropped, after the PTY is
/// closed (the child got SIGHUP), unless the caller reaps the child itself
/// ([`Session::leave_reaping_to_caller`]). A child that is still alive at
/// this moment stays a zombie until the program exits.
struct Reaper {
    child: Child,
    on_drop: bool,
}

impl Drop for Reaper {
    fn drop(&mut self) {
        if self.on_drop {
            let _ = self.child.try_wait();
        }
    }
}
