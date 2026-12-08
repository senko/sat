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

## M1: T1, daily shell (done, accepted by the owner 2026-12-08)

### Survey (done, 2026-12-08)

Record: [m1-survey.md](m1-survey.md); spike code on the branch
`spike/m1-renderer`.

- Renderer: GtkSnapshot with Pango glyph runs on the cell grid and a
  per-row node cache; 2.7 ms CPU for a full 200×60 rebuild, 60 fps under
  software rendering. No custom OpenGL ([ADR 0006](adr/0006-renderer.md)).
- PTY: `pty-process`; I/O on the main thread with an fd watch at
  `DEFAULT_IDLE` priority, 64 KiB per wakeup: 100 MB in about 1.2 s, frame
  gaps under 50 ms ([ADR 0007](adr/0007-pty-sessions.md)).
- Terminal type: `TERM=xterm-ghostty` when its terminfo entry exists, else
  `xterm-256color` (ADR 0007).
- GUI test backend: Xvfb. Headless gnome-shell works with the GPU but
  contacts logind and GDM; the owner chose owner checks for the Wayland
  and GPU path ([ADR 0008](adr/0008-gui-test-backend.md)).

### Plan (ordered)

1. (done) PTY session in `sat-term`: start the shell in a directory, environment
   (`TERM`, `COLORTERM`, no variables from sat's own launch), read and
   write, resize, exit status, terminal effects as events. With it: the
   fixture recorder `sat-record` (records a program's PTY output into
   `fixtures/pty/`; util-linux `script` adds a header line to its log, so
   it does not fit) and the first hostile-input set
   (`fixtures/hostile/`).
2. (done) A shell session in the window (I/O and child watch as in ADR 0007),
   the automation API (`--automation`, D-Bus) and the GUI test harness.
   The harness starts its own Xvfb and D-Bus session and gives sat a
   cleared environment, so that `cargo test` never opens windows on the
   owner's session. First methods: list shells, send text, read screen
   text, wait for text, window title, quit. Window title from the
   terminal title; the window closes when the shell exits. The terminal
   pane stays a placeholder until item 3.
3. (done) **hard** Terminal widget and renderer: font, cell size, colors, text
   attributes, wide characters, emoji, box drawing, cursor; dirty-row
   redraw; screenshot method in the automation API; golden screenshots
   with a fixed font set (own fontconfig file) and an explicit sat
   config, so that they do not depend on the machine.
4. (done) Keyboard input: libghostty-vt key encoder, input method (compose, dead
   keys).
5. (done) Resize: widget size to rows and columns, PTY and terminal resize.
6. (done) Scrollback: wheel and touchpad, Shift+PgUp/PgDn, back to the bottom on
   input.
7. (done) Selection and clipboard.
8. (done) Config file. The GUI test harness then writes an explicit config
   (font, colors), so that the goldens no longer depend on the GNOME
   schema default "Monospace 11".
9. (done) Font size keys.
10. (done) `just install`: the release binary in `~/.local/bin` and a desktop
    file, so that the owner starts sat from GNOME, not from `cargo`.
11. (done) Exit test (including the throughput measurement and the
    random-stream test), maintenance pass. With it: selection clearing
    (owner decision), the throughput test, tests for the gaps of the
    coverage map (Ctrl+[, Ctrl+i, Ctrl+m now send C0 bytes). Results in
    the devlog (2026-12-08, "M1 exit test").

### Works list (confirmed by the owner, 2026-12-08)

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
   works when a program asks for it. Dead keys, the compose key, an IME,
   the Croatian layout on a real keyboard (with Shift and AltGr) and key
   repeat: **owner check**.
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
12. Throughput, with the 100 MB corpus of the survey (`cat`, 200×60
    terminal, release build): under Xvfb, at most 3.0 s, and no gap
    between frames longer than 150 ms (automated). On the owner's desktop
    (GPU): at most 2.0 s, the UI stays responsive, and Ctrl+C stops the
    output within 0.5 s (**owner check**).
13. Scaling: at 200 % the text is drawn at device resolution (golden
    screenshot under Xvfb with `GDK_SCALE=2`). Fractional scaling:
    **owner check**.
14. Robustness: the hostile-input set and 1,000 seeded random byte streams
    (1 MB each) pass without a panic or a hang.
15. `just install` installs sat so that it starts from the GNOME
    application overview.

## M2: T2, projects sidebar (next)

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
- Config: color names and `#rgb`; cursor blinking; a notice in the UI for
  config errors (now only in the log); check `font-family` against the
  installed fonts (Pango falls back silently); whether OSC 104 resets to
  the configured palette; memory with a very large `scrollback-lines`
  (1,000,000 lines allows a 4 GB byte limit).
- Search in the scrollback.
- Moving shells between projects (product requirement 5).
- Kitty graphics (images) in the renderer.
- An application icon (the desktop file uses the generic
  `utilities-terminal` icon).
- Font size: not saved across restarts; Ctrl+scroll zoom; keypad keys
  with Num lock off (KP_Insert and similar).
- T4 (full-screen programs): mouse reporting, cursor shapes.
- `TERM` on SSH: hosts without the `xterm-ghostty` terminfo entry
  (ADR 0007).
- GUI: turn the OSC 7 URI into a path (percent-decoding, host check); remove
  bidi and invisible control characters from titles and notifications
  before showing them.
- `Session` has no kill helper: a child that ignores SIGHUP stays a zombie
  until sat exits, unless the GUI's child watch reaps it.
- Effects not registered yet: color scheme query, kitty graphics.
- Selection: autoscroll while dragging past the top or bottom edge;
  Shift+click to extend; rectangle selection; whether output that changes
  only the colors of selected cells should clear the selection (now it
  stays); a
  setting for OSC 52 (ask, deny writes); a timeout for the
  clipboard read; a paste over 64 MiB is refused with only a log line
  (show it in the UI).
- When the shell cannot start, the window shows no message (M1 has the
  error only in the log).
- The renderer timing unit test (`snapshot_time_full_rebuild`) needs a
  display but cannot run under the test harness, which starts only sat:
  an automation method for it, or a harness entry point for unit tests.
- Throughput with GTK's GL renderer on llvmpipe: 2.4-2.9 s for the 100 MB
  corpus, the M1 spike 1.2 s (cairo: 1.1-1.2 s). Find the cause (window
  size with sidebar and header bar, node count of box drawing, other) if
  the owner's GPU check shows a problem (ADR 0008 addendum).
- Renderer: scale emoji and other wide fallback glyphs to the cell height
  (Noto Color Emoji is a little taller than the cell); a shaping cache for
  frames with many style runs (5.7 ms full rebuild with a color change on
  every word); shades as patterns and braille in code.
- Automation: a method to set or drop the widget focus (golden of the
  hollow cursor).
- Test fonts: a Hangul font if Korean text becomes part of a target
  (Droid Sans Fallback has none).
- Keyboard: set the IME cursor location (popups may appear at the
  widget origin); preedit with per-segment attributes; Num lock is not
  reported (no GDK 4 mask); JIS and Hangul/Hanja keys (evdev 85, 89–95,
  122, 123) map to `Unidentified` (their text is still sent) (ADR 0010).
  With `?1036l` (no ESC prefix for Alt), Ctrl+Alt+[ / i / m still get
  the prefix (sat's legacy C0 rule, ADR 0010 addendum).
- Resize: no debounce; a drag sends one SIGWINCH and one reflow per frame
  (check with a large scrollback). The window size is not saved.
  `ScreenText` shows soft-wrapped rows as separate lines. A D-Bus signal
  or a server-side wait for a finished resize would replace the polling
  in the resize tests.
- Scrollback: scroll to the previous or next prompt (libghostty-vt has
  `DeltaPrompt`); limits of a few hundred lines or terminals narrower than
  about 20 columns keep fewer rows than asked (libghostty-vt prunes whole
  pages). The line count becomes a config option in item 8. Memory: the
  byte limit allows up to about 41 MB per terminal (10,000 lines × 4 KiB);
  at 80 columns a line takes about 640 bytes (6–7 MB). For M2 with many
  tabs, check the real use and consider a smaller default.
- Reverse screen (DECSCNM, `CSI ? 5 h`) is ignored: libghostty-vt reports
  no change of the background for it.
- Automation: a signal when a shell exits; a mutable list of shells and
  create/close methods (M2).
- The shell inherits sat's environment as is (including `GDK_*` and
  `GSK_*` when they are set); decide whether to remove toolkit variables.
- Renderer: in libghostty-vt 1.0.2 a scroll marks all rows dirty, so the
  row cache does not help during output; a content check per row could
  (ADR 0006). Also check the survey result that a newline inside a scroll
  region kept no row IDs, even outside the region.
