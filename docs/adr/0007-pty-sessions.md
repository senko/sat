# ADR 0007: PTY sessions, I/O on the main thread, child environment

Date: 2026-12-08. Status: accepted.

## Context

Each shell runs on a pseudo-terminal. sat must start the child as a
session leader with the PTY as its controlling terminal, read its output,
write input, resize it and notice when it exits, without `unsafe` code in
sat (ADR 0002). libghostty-vt handles are not `Send`, so the terminal
lives on one thread.

The M1 survey spike measured `cat` of a 100 MB file through a PTY in a GTK
window under Xvfb (release build):

| Variant | Total | Longest gap between frames |
|---|---|---|
| Main thread, fd watch at `DEFAULT` priority | 0.50 s | 217–482 ms (UI frozen) |
| Main thread, fd watch at `DEFAULT_IDLE`, 64 KiB per wakeup | 1.22 s | 31–47 ms |
| Reader thread, chunks to the main thread, `DEFAULT_IDLE` | 1.17–1.29 s | 47–52 ms |

The priority of the watch decides responsiveness, not the thread. Details:
[docs/m1-survey.md](../m1-survey.md).

## Decision

- **PTY crate:** `pty-process` (MIT; depends only on rustix), without
  default features (no tokio). Its `Command::spawn` makes the child a
  session leader with the controlling terminal; sat needs no `unsafe`.
- **I/O:** on the GTK main thread. The PTY is non-blocking. A
  `glib_unix::unix_fd_add_local_full` watch at `Priority::DEFAULT_IDLE`
  (below GTK's redraw priority) reads until `EAGAIN` or 64 KiB per wakeup,
  feeds each read to the terminal and queues one redraw. New dependency:
  `glib-unix` (MIT, gtk-rs).
- **Crate boundary:** `sat-term` stays free of GTK and GLib. Its session
  type exposes the PTY file descriptor and a "read what is available, up
  to N bytes" call; the `sat` crate installs the GLib watch and reaps the
  child with a GLib child watch.
- **Shell:** `$SHELL`; if it is not set, the shell of the user's entry in
  `/etc/passwd`; else `/bin/bash`. It runs as an interactive, non-login
  shell (as GNOME Terminal does by default), in the project directory, or
  in `$HOME` if that directory does not exist.
- **Child environment:** sat's own environment, with these changes:
  - `TERM=xterm-ghostty` when its terminfo entry exists on the machine (it
    matches libghostty-vt's behaviour; the Ghostty package installs it),
    else `TERM=xterm-256color`;
  - `COLORTERM=truecolor`, `TERM_PROGRAM=sat`,
    `TERM_PROGRAM_VERSION=<sat version>`;
  - removed: variables that describe another terminal that sat may have
    been started from (`VTE_VERSION`, `WINDOWID`, `GHOSTTY_*`, `KITTY_*`,
    `ALACRITTY_*`, `WEZTERM_*`, `TMUX`, `TMUX_PANE`).
- **Exit:** end of file or `EIO` on the PTY ends the session.
  `Session::try_wait` returns the exit status; the `sat` crate reaps the
  child with a GLib child watch and makes its own event from it. The GUI
  uses only the child watch, never `try_wait` too: both reap with
  `waitpid`, and the second one finds no child. When a session is dropped
  (sat quits), `Session` makes one last non-blocking reap after the GUI
  has removed its child watch; that does not conflict. (Replaced in M2:
  the GUI's child watch outlives the terminal and the session leaves
  reaping to it, see the addenda.)
- **Input:** `Session::write_input` buffers at most 16 MiB. The GUI splits
  larger pastes and queues the rest when the PTY takes input again.
  (Replaced: `Session::paste` queues pastes, see the addendum "paste".)
- **Dependencies:** `pty-process` and `rustix` (non-blocking mode, poll;
  safe API).
- **Queries:** libghostty-vt answers DSR and DA itself once sat writes its
  replies to the PTY. sat answers XTVERSION with `sat <version>`, and size
  reports from the cell pixel size (0 px while the size is unknown).
  libghostty-vt drops OSC 0/2 titles that are not valid UTF-8.

## Consequences

- All terminals share the main thread. Several busy terminals divide the
  parse time (228 MB/s in total). If a measurement shows the main thread
  as the limit, the next step is a terminal thread that owns the terminal
  and sends row data to the main thread; that needs a new ADR.
- `xterm-ghostty` is unknown on remote hosts without the entry; programs
  there may fail with "unknown terminal". A fallback for SSH is in the
  backlog.
- sat started with `cargo run` passes cargo's variables to its shells.
  `just run` and `just install` start the binary directly (CLAUDE.md).

## Addendum: paste (2026-12-08)

`Session::paste` queues encoded paste text (at most 64 MiB) and moves it
into the 16 MiB input buffer in 1 MiB chunks as the PTY takes data; the
GUI only keeps the write watch. Input typed during a paste waits behind
it. This replaces "the GUI splits larger pastes" above (ADR 0011).

## Addendum (2026-12-08): start directory

When the requested directory does not exist, the shell starts in `$HOME`;
when `HOME` is unset, empty or not a directory, it starts in `/`
(`Session::spawn`).

## Addendum (2026-12-08): reaping in the GUI, start size

With many shells (ADR 0014) a terminal can be dropped before its child
exits (the PTY reported the end of file first, or the shell is closed).
The GUI keeps the child watch of a dropped terminal, so that GLib reaps
the child when it exits, and calls `Session::leave_reaping_to_caller`, so
that the session's drop does not reap first (the child watch would then
find no child). This replaces "after the GUI has removed its child watch"
under "Exit" for the GUI; other users of `Session` (tests, `sat-record`)
keep the reap on drop.

A new terminal starts with the grid and cell size of the pane that will
show it (`SessionOptions::cols`, `rows`, `cell_px`), not 80x24, so that
the shell gets no SIGWINCH right after its start.
