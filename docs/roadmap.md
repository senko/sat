# Roadmap

Milestones, their works lists (acceptance criteria) and the backlog.

Each milestone works on one target ([targets.md](targets.md)). A large
target can take several milestones. The sequence of a milestone:

1. Survey: measure what fails and why (for early milestones: spikes that
   test the design).
2. Plan: an ordered list of features below, each scoped to the cases the
   target needs. Features that are hard are marked **hard** (agent type
   `implementer-hard`).
3. Works list: written acceptance criteria. The owner confirms them before
   implementation starts. Each item is either checked automatically, or
   marked **owner check** when automated tests cannot check it.
4. Features, one at a time (CLAUDE.md, "Workflow").
5. Exit test: automated checks of every item that is not an owner check.
6. Maintenance pass (CLAUDE.md, "Maintenance").
7. The owner does the owner checks and accepts the target.

Findings outside a milestone's scope go to the backlog at the end of this
file.

## M0: project setup (done, 2026-12-07)

Repository, docs, agent definitions, toolchain, checks. The workspace
builds libghostty-vt 1.0.2 offline from pinned sources, `sat` opens an
empty window with the sidebar layout, and `just check` passes.

## M1: T1, daily shell (next)

### Survey (spikes)

- Renderer: draw a 200×60 screen of mixed styled text with `GtkSnapshot`
  and Pango glyph runs. Measure frame time and throughput (`cat` of a
  100 MB file) with the release build and the GPU renderer, and compare
  the throughput with Ghostty 1.2.3. Decide: snapshot renderer, or custom
  OpenGL (ADR).
- PTY: open a PTY and start the shell with a controlling terminal, without
  `unsafe` code in sat (choose a crate; ADR).
- Main-thread I/O: measure whether reading the PTY on the main thread keeps
  the UI responsive during heavy output.
- GUI test backend: Xvfb (installed, GDK's X11 backend) or a headless
  Wayland compositor (for example `weston --backend=headless` or
  `gnome-shell --headless`). Find out what each can test (scaling, primary
  selection, input methods), and how to run the GPU renderer without
  windows on the owner's session (ADR).
- Terminal type: `TERM=xterm-ghostty` (its terminfo entry comes with the
  Ghostty package) or `xterm-256color`; which one matches libghostty-vt's
  behaviour, and what happens on remote hosts without the entry.

### Plan (draft, ordered)

1. PTY session in `sat-term`: start the shell in a directory, environment
   (`TERM`, `COLORTERM`, no variables from sat's own launch), read and
   write, resize, exit status, terminal effects as events. With it: the
   fixture recorder (records a program's PTY output into
   `fixtures/pty/`) and the first hostile-input set (`fixtures/hostile/`).
2. Automation API (`--automation`, D-Bus) and the GUI test harness. The
   harness starts its own display server and D-Bus session, and clears
   `DISPLAY`, `WAYLAND_DISPLAY` and `DBUS_SESSION_BUS_ADDRESS`, so that
   `cargo test` never opens windows on the owner's session. GUI tests use
   a fixed font set (own fontconfig file) and an explicit sat config, so
   that screenshots do not depend on the machine. First methods: start a
   shell, send input, read screen text, window title.
3. **hard** Terminal widget and renderer: font, cell size, colors, text
   attributes, wide characters, emoji, box drawing, cursor; dirty-row
   redraw; screenshot method in the automation API; golden screenshots.
   Window title from the terminal title; the window closes when the shell
   exits.
4. Keyboard input: libghostty-vt key encoder, input method (compose, dead
   keys).
5. Resize: widget size to rows and columns, PTY and terminal resize.
6. Scrollback: wheel and touchpad, Shift+PgUp/PgDn, back to the bottom on
   input.
7. Selection and clipboard.
8. Config file.
9. Font size keys.
10. `just install`: the release binary in `~/.local/bin` and a desktop
    file, so that the owner starts sat from GNOME, not from `cargo`.
11. Exit test (including the throughput measurement and the random-stream
    test), maintenance pass.

### Works list (draft, the owner must confirm)

1. `sat` opens one window with one terminal. It runs `$SHELL` (from the
   password database if `$SHELL` is not set; `/bin/bash` if neither
   exists) as an interactive, non-login shell in `$HOME`, as GNOME
   Terminal does by default. The sidebar stays a placeholder until M2.
2. Text uses the configured font (default: the GNOME monospace font).
   Bold, italic, underline, strikethrough and inverse text show correctly;
   16, 256 and 24-bit colors show correctly. CJK characters and emoji take
   two cells. Box-drawing characters connect without gaps. (Golden
   screenshots, which the owner confirms once.)
3. Keyboard: all printable characters, including Croatian letters (č ć š
   đ ž); Ctrl and Alt combinations; arrows, Home, End, PgUp, PgDn, Insert,
   Delete, F1–F12, Tab, Shift+Tab, Backspace. The kitty keyboard protocol
   works when a program asks for it. Dead keys and the compose key:
   **owner check**, unless the survey finds a way to test the input method
   automatically.
4. Selection and clipboard: drag selects text, double click selects a word,
   triple click selects a line. Ctrl+Shift+C copies, Ctrl+Shift+V pastes,
   middle click pastes the primary selection. Pasted text uses bracketed
   paste when the program asks for it.
5. Scrollback: the mouse wheel and the touchpad scroll; Shift+PgUp and
   Shift+PgDn scroll by one page; typing scrolls back to the bottom. By
   default sat keeps at least 10,000 lines (libghostty-vt's own default is
   a byte limit of about 400 KB; sat sets a line limit and a byte limit
   that fits it).
6. Resize: when the window size changes, lines reflow, the shell gets the
   new size (`tput cols` and `tput lines` are correct) and no old content
   stays on screen.
7. Font size: Ctrl+= and Ctrl++ make the text larger, Ctrl+- smaller,
   Ctrl+0 resets it to the configured size. The change applies to the
   terminal that has focus (as in Ghostty).
8. Config file `~/.config/sat/config`: `font-family`, `font-size`,
   `background`, `foreground`, `palette`, `cursor-style` (block, bar,
   underline), `scrollback-lines`. (Ghostty's `scrollback-limit` counts
   bytes; sat uses a different name because it counts lines.) A line that
   sat cannot use gives a warning in the log, and the default applies.
   Changes apply at the next start.
9. Terminal type: programs see `TERM` (value from the survey) and
   `COLORTERM=truecolor`; `tput colors` reports 256 and `infocmp` finds the
   entry. The shell does not see variables from sat's own launch (for
   example cargo's).
10. The window title is the terminal title.
11. When the shell exits, the window closes. (M1 has one terminal. From M2
    on, the tab closes and the project stays: ground rules, 2026-12-07.)
12. Throughput: while a program writes 100 MB of text, the UI stays
    responsive (it redraws, and Ctrl+C stops the program). Measured with
    the release build and the GPU renderer; the time limit comes from the
    survey measurement, and the owner confirms it.
13. Scaling: at 200 % the text is drawn at device resolution (golden
    screenshot at scale 2). Fractional scaling: **owner check**, unless the
    survey finds a test backend for it.
14. Robustness: the hostile-input set and 1,000 seeded random byte streams
    (1 MB each) pass without a panic or a hang.
15. `just install` installs sat so that it starts from the GNOME
    application overview.

## M2: T2, projects sidebar (planned)

The works list is written at the start of M2. Scope: product requirements
2, 3, 4, 5, 7 and 9, and the decisions of 2026-12-07 in the ground rules.

## M3: T3, Claude Code sessions (planned)

Survey first: record the output of a Claude Code session in sat once, and
find the signals it sends while it works and when it waits for the user
(bell, OSC 9 and OSC 777 notifications, OSC 9;4 progress, title changes),
and which environment variables (`TERM`, `TERM_PROGRAM`) change them. The
recording becomes a fixture. Proposal for the works list: a hidden tab has
three states: idle, busy (recent output or active progress report) and
needs attention (bell or notification; stays until the tab is shown).

## Backlog

- Keybindings for a new shell, the next and previous tab, and others
  (product requirement 10; the owner decides which).
- `theme = <name>` that reads Ghostty's theme files
  (`/usr/share/ghostty/themes`).
- A GNOME notification when a hidden shell needs attention and the window
  does not have focus.
- Links: OSC 8 hyperlinks and Ctrl+click on URLs.
- Reload the config file without a restart.
- Search in the scrollback.
- Moving shells between projects (product requirement 5).
- Kitty graphics (images) in the renderer.
- An application icon.
- T4 (full-screen programs): mouse reporting, cursor shapes.
