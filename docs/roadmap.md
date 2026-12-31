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

## M2: T2, projects sidebar (done, accepted by the owner 2026-12-08)

Scope: product requirements 2, 3, 4, 5, 7 and 9, the decisions of
2026-12-07 and the M2 decisions in the ground rules.

### Survey (done, 2026-12-08)

Record: [m2-survey.md](m2-survey.md); spike code on the branch
`spike/m2-sidebar`.

- Sidebar: one flat GtkListBox (a header row per project, then its shell
  rows, ordered by a sort function); a reorder keeps the row widgets,
  focus and selection (300 rows: at most 20 ms). One GtkStack with a
  terminal view per shell; a hidden view does not draw.
- Drag and drop with a drop indicator and autoscroll works. Real GTK
  drags can be driven under the test harness's Xvfb with XTest
  (`x11rb`, a dev-dependency). `GTK_POLICY_EXTERNAL` hides the scrollbar
  and the wheel still scrolls.
- A hidden shell that prints the 100 MB corpus (0.61 s) keeps the visible
  one smooth (longest gap 17.5 ms). A full 10,000-line scrollback takes
  6.5 MiB at 80 columns and 16-22 MiB at 200 columns.
- Saved state: serde + serde_json (licenses pass `cargo deny`); atomic
  write; a bad file is kept as `state.json.bad`; no hostile case panicked.
- `tcgetpgrp` on the PTY tells whether a program other than the shell is
  in the foreground.

### Plan (ordered)

1. (done) Model and saved state in `sat-core`: projects and shells with stable
   IDs, order, one move operation that can later move a shell to another
   project, the drop rules; `state.json` with serde (new dependency, ADR);
   atomic write; hostile state files in the hostile-input set.
2. (done) **hard** Sidebar and many shells: the ListBox (project rows with "+"
   and edit buttons, shell rows with title and close button), the
   GtkStack of views, the "No shell" page, new project, new shell, shell
   exit (the window stays), window title, start and first run, saving on
   each change; the automation interface for projects and shells.
3. (done) Shell keys and confirmations: Ctrl+Shift+T, Ctrl+Shift+W,
   Ctrl+PgUp/PgDn, Ctrl+Shift+PgUp/PgDn, Ctrl+Shift+Q; the
   foreground-program check in `sat-term`; the confirmation dialogs for
   closing a shell and the window.
4. (done) **hard** Drag and drop: reorder of shells and projects, drop
   indicator, autoscroll; a seam that the drop handler and an automation
   method share; XTest tests of the real gesture (x11rb, ADR 0004 check),
   paced by frames, not sleeps.
5. (done) Project edit dialog: name and start directory (entry and folder
   chooser), Save and Cancel, Delete with confirmation; generic automation
   methods that set text in and click named widgets.
6. (done) Exit test, maintenance pass. Results in the devlog
   (2026-12-08, "M2 exit test" and "M2 maintenance pass").

### Works list (confirmed by the owner, 2026-12-08)

1. The window shows the sidebar on the left and one terminal pane. The
   sidebar lists the projects in order, and under each project its shells
   in order. A shell row shows the terminal title (before a program sets
   one: the shell's name, for example "bash"). The row of the visible
   shell is highlighted. A click on a shell row shows that shell and gives
   it the keyboard focus.
2. Dragging the sidebar edge changes its width (150 to 600 px); the
   terminal grid follows. When the rows do not fit, the sidebar scrolls
   with the mouse wheel and the touchpad and shows no scrollbar. Touchpad
   scrolling: **owner check**.
3. A "New Project" button in the sidebar creates a project named "New
   Project" with the start directory `$HOME`, opens a shell in it, and
   shows that shell.
4. A "+" button on a project row, and Ctrl+Shift+T, open a new shell in
   the project (Ctrl+Shift+T: the project of the visible shell; with no
   shell visible, the first project). The shell starts in the project's
   directory (in `$HOME` if that directory does not exist) and is shown.
5. An edit button on a project row opens a dialog with the name and the
   start directory (a text entry and a folder chooser). Save applies the
   changes, Cancel discards them. Save is possible only with a non-empty
   name and a directory that exists. A new name shows at once; a new
   directory applies to new shells. The folder chooser on the desktop:
   **owner check**.
6. The dialog has a Delete button, enabled only when the project has no
   open shells. It asks for confirmation; then the project disappears from
   the sidebar and from the saved state.
7. When a shell exits, its row disappears and the window stays open. The
   next shell in the same project is shown (else the previous one, else a
   shell of another project). A project without shells stays. With no
   shell open, the pane shows a short hint ("No shell open", with the
   buttons and keys).
8. A close button on a shell row, and Ctrl+Shift+W for the visible shell,
   close a shell (the shell gets SIGHUP). When a program other than the
   shell runs in the foreground, sat first asks ("<program> is running.
   Close the shell?").
9. Ctrl+PgUp and Ctrl+PgDn show the previous and next shell in sidebar
   order, across projects, and wrap around at the ends. Ctrl+Shift+PgUp
   and Ctrl+Shift+PgDn move the visible shell up and down within its
   project. These keys do not reach the program; plain PgUp/PgDn and
   Shift+PgUp/PgDn keep their M1 meaning.
10. Drag and drop: a shell row can be dragged to another place in its
    project; a project row can be dragged to another place among the
    projects and takes its shells with it. A line shows where the row will
    land. A shell dropped on another project does nothing (moving shells
    between projects comes later; the model allows it). Near the top or
    bottom edge the sidebar scrolls during a drag. The look and feel, and
    drag and drop on Wayland: **owner check**.
11. Projects (name, directory) and their order are saved after every
    change in `~/.local/state/sat/state.json` and come back in the same
    order at the next start, without shells. A damaged state file never
    crashes sat: sat keeps it as `state.json.bad` and starts with one
    empty "New Project".
12. sat opens no shell at start. On the first run (no state file) the
    sidebar has one empty project "New Project".
13. Closing the window or Ctrl+Shift+Q asks for confirmation when at
    least one shell is open; with no shell open, sat quits at once.
14. Hidden shells keep running: their output is processed, and showing a
    shell shows its current screen. Each terminal keeps its own font size,
    scroll position and selection. A hidden shell gets the pane's size
    when it is shown (programs in it redraw then). While a hidden shell
    prints the 100 MB corpus, the visible view has no gap between draws
    over 150 ms (Xvfb).
15. The window title is the title of the visible shell, or "sat" when no
    shell is visible.
16. The M1 works list still holds, except M1 item 11 ("the window closes
    when the shell exits"), which items 7 and 13 replace.

## M3: T3, activity states (done, accepted by the owner 2026-12-09)

The owner's direction (2026-12-08): the row colours come from general
terminal signals (bell, output, progress reports, notifications and
similar), mapped to a few states. Claude Code is the main use, but sat
does not map Claude Code's behaviour one to one. The owner chooses the
supported signals and states after the survey.

### Survey (done, 2026-12-08)

Record: [m3-survey.md](m3-survey.md); the owner's choices are in the
ground rules ("Decisions for M3").

- libghostty-vt 1.0.2 reports bell, title, OSC 9 and OSC 777
  notifications, OSC 9;4 progress, OSC 7501 program status and OSC 133
  shell marks. It answers the OSC 7501 support query once sat registers
  the program status callback. It drops kitty's OSC 99.
- Claude Code (2.1.295 and later) reports working, blocked (waiting for a
  permission or an answer) and done with OSC 7501 when the terminal
  answers the query; nothing to configure. It sends no OSC 9;4 in sat
  (it checks `TERM_PROGRAM` for Ghostty, iTerm2, ConEmu). Its own
  notifications come late (6 s after a permission prompt, 60 s after the
  end of a turn). Codex CLI, OpenCode, Crush and Copilot CLI also send
  OSC 7501; cargo, systemd and dnf5 send OSC 9;4.
- Programs that notify only when unfocused (Codex CLI, Gemini CLI,
  OpenCode, Crush) need a focus-out report (DEC mode 1004) in hidden
  shells.

### Plan (ordered)

1. (done) Activity tracking in `sat-term` (no GTK): register the program status
   callback (this answers the OSC 7501 query); keep the program status
   records by the rules of the spec (a report replaces its record, a
   clear removes a subtree, at most 256 records, working and blocked end
   when the program exits); the last progress report and its age; the
   time of the last output; the end of a foreground program (the shell
   is back in front and stays there for 1 s). One function gives the
   state of a shell at a given time; tests use a fake clock. Hostile
   OSC 7501 and OSC 9;4 cases in the hostile-input set.
2. (done) Row states in `sat`: the state colour on the rows of hidden shells,
   marks that stay until the shell is shown, timers for the live states,
   focus-out for hidden shells, an automation method that returns the
   state of a shell; GUI tests for each works item.
3. (done) A recording of a real Claude Code session (interactive: a prompt that
   needs a permission, the answer, the end of the turn) with a recorder
   that answers the terminal queries as sat does; a fixture test that
   replays it in a hidden shell and checks the states.
4. (done) Exit test, maintenance pass. Results in the devlog
   (2026-12-09, "M3 exit test" and "M3 maintenance pass").
5. (done) Fixes from the owner check (2026-12-09): the dot in the indent,
   output counts only while hidden, red for a non-zero exit code that
   bash reports (works items 1 and 2 below; ground rules 2026-12-09).

### Works list (confirmed by the owner, 2026-12-08)

1. The row of a shell that is not visible shows one of four states as a
   colour, the first that applies:
   - **Needs you** (orange): a bell; a notification (OSC 9 or OSC 777);
     a program reports that it is blocked (OSC 7501: it waits for a
     permission, an answer or a login).
   - **Error** (red): a program reports an error (OSC 7501) or failed
     progress (OSC 9;4 state 2); bash reports a non-zero exit code
     (OSC 133;D, with the optional `~/.bashrc` line in docs/config.md;
     added at the owner check).
   - **Done** (green): a program reports done (OSC 7501); a program that
     ran in the shell ends and the shell is back at its prompt for 1 s.
   - **Working** (blue): a program reports working (OSC 7501) or
     progress (OSC 9;4 states 1, 3 and 4); the shell printed output in
     the last 5 seconds while hidden (owner check: output from before
     the switch does not count).
   Without any of these, the row has no colour. The colours are
   libadwaita's named colours, so they follow the light and dark style.
   The dot is in the indent of the shell rows (owner check). The look:
   **owner check**.
2. A bell, a notification, an error (also a failed command) and done
   stay until the shell is shown; showing it clears them. (Clarified in
   feature 1: done means "back at the prompt", so a newer report of the
   same program, or a program that starts again in the shell, replaces
   done.) A blocked or working report, progress and output are live:
   they end when the program reports another state,
   removes its progress, sends no progress update for 15 s, prints
   nothing for 5 s, or exits (the shell is back in front).
3. The visible shell's row shows no state colour (it is highlighted).
   Events that happen while a shell is visible leave no mark when the
   user switches away; a live state (working, blocked) shows as soon as
   the shell is hidden.
4. Claude Code in a hidden shell, with no settings: working while it
   works, needs you while it waits for a permission or an answer, done
   when the turn ends. A recording of a real session is a fixture and a
   test checks this sequence. (The fixture waits at the folder-trust
   prompt; a tool permission prompt is part of the owner check, ground
   rules 2026-12-09.) Claude Code on the desktop: **owner
   check**. Note: Claude Code sends its own notification 60 s after a
   turn ends, so a done row turns to needs you then (Claude Code's
   setting `preferredNotifChannel = notifications_disabled` stops that).
5. Hidden shells get a focus-out report (DEC mode 1004) and the visible
   shell gets a focus-in report, so that programs that notify only when
   unfocused (Codex CLI, Gemini CLI) do so in hidden shells.
6. sat shows no desktop notifications (owner decision); notifications
   only colour the row.
7. Hostile OSC 7501 and OSC 9;4 sequences (bad fields, long text, many
   records) cause no panic and do not affect other shells; the
   hostile-input set passes.
8. The M1 and M2 works lists still hold, including the throughput and
   hidden-flood limits.

## M4: T4, mouse in full-screen programs (done, accepted by the owner 2026-12-09)

The owner uses vim, less and htop in sat, and they work (2026-12-09): the
alternate screen, cursor shapes, the keyboard and the wheel came with M1.
The owner redefined T4 to the part that is missing: programs that ask for
the mouse get it.

### Survey (done, 2026-12-09)

Record: [m4-survey.md](m4-survey.md); the owner's choices are in the
ground rules ("Decisions for M4").

- libghostty-vt has a mouse encoder with a safe Rust API: all tracking
  modes and formats, motion deduplicated per cell, coordinates clamped.
  sat supplies the position, the sizes, the modifiers and the button
  state, and maps GDK's button numbers.
- All seven terminals surveyed use Shift for their own selection while a
  program has the mouse, report the wheel as press-only buttons 64-67,
  and send motion only when the cell changes.
- The owner's programs ask for modes 1000, 1002 or 1003 with SGR (1006).
  Vim 9.1 picks SGR from the terminfo entry. The owner's Claude Code runs
  in full-screen mode and asks for the mouse (1000, 1002, 1003, 1006).

### Plan (ordered)

1. (done) Mouse encoding in `sat-term` (no GTK): one encoder per screen that
   takes the modes from the terminal before each event, the grid size and
   the cell size; a query whether a program has the mouse; a function
   that switches mouse reporting off; `Session::send_mouse` writes each
   report as one write, in order with other input, without scrolling to
   the bottom. Tests with real bytes (a child that prints what it gets)
   for each mode and format; hostile cases (mode floods, contradictory
   modes) in the hostile-input set.
2. (done: 2a works items 1, 2, 3 and 9; 2b works items 4, 5, 6 and 8)
   Mouse routing in `sat` (hard): at each press, decide whether the
   program or sat gets the button, and send the release and drags the
   same way; motion for modes 1002 and 1003; the wheel and the touchpad;
   Shift for sat's selection; the focus click; the middle click; the
   pointer shape; mouse off when the shell is back at its prompt (the M3
   foreground observation). Test harness: pointer events with modifiers
   held, more buttons, cell coordinates. GUI tests for each works item;
   one with vim (`-u NONE`, `mouse=a`).
3. (done) Exit test, maintenance pass. Results in the devlog
   (2026-12-09, "M4 exit test" and "M4 maintenance pass").

### Works list (confirmed by the owner, 2026-12-09)

1. A program that asks for the mouse (modes 9, 1000, 1002, 1003; formats
   X10, 1005, 1006, 1015, 1016) gets:
   - press and release of the left, middle and right buttons;
   - motion with a button held (1002, 1003) and without (1003), only
     when the pointer enters another cell;
   - the wheel and the touchpad as up, down, left and right steps,
     press only: one step per wheel notch; for the touchpad, one step
     per cell height of movement, the remainder kept for the next one;
   - Shift, Alt and Ctrl as modifier bits.
   Positions are clamped to the grid. A release is always reported, also
   when the pointer is outside the terminal. A position beyond column
   223 in the X10 format gives no report. The back and forward buttons
   (8 to 11) are not reported. Each report is one write, in order with
   the other input.
2. Shift keeps sat's own mouse: Shift+drag selects text (double and
   triple click: word and line), Shift+middle click pastes the primary
   selection. sat decides at the press, and the drag and the release go
   to the same side. Shift+wheel goes to the program, with the Shift bit.
3. While a program has the mouse: a plain middle click goes to the
   program and does not paste; the wheel does not scroll sat's scrollback
   and sends no arrow keys; a press or wheel step that goes to the
   program clears sat's selection. While the view is scrolled back, the
   mouse is sat's (no reports for rows of the scrollback). When no
   program asks for the mouse, everything works as before (selection,
   middle-click paste, wheel scrollback, arrow keys in the alternate
   screen).
4. The click that gives the terminal the keyboard focus (from another
   window or from the sidebar) only focuses; the program does not get it
   (owner decision).
5. The pointer is an arrow while a program has the mouse, and an I-beam
   otherwise and while Shift is held.
6. When the program in the foreground ends and the shell is back at its
   prompt, sat switches mouse reporting off (owner decision). A crashed
   program or a dropped SSH connection leaves no mouse codes at the
   prompt.
7. Claude Code in full-screen mode gets the mouse like any program (owner
   decision): clicks, its own drag selection, the wheel scrolls its
   transcript; Shift gives sat's selection. Claude Code's setting
   `CLAUDE_CODE_DISABLE_MOUSE=1` gives today's behaviour. **Owner
   check**.
8. With the mouse: htop (click a column header to sort, click a
   process), vim and neovim with the mouse on (click moves the cursor,
   drag makes a visual selection, the wheel scrolls), less `--mouse`,
   Midnight Commander and tmux with `mouse on`. Automated: a GUI test
   with vim; the others are an **owner check**.
9. Hostile input: a program that floods mode changes or sets
   contradictory modes causes no panic and no stuck pointer, and does not
   affect other shells; the hostile-input set passes.
10. The M1 to M3 works lists still hold, including the throughput and
    hidden-flood limits.

## M5: T5, clickable links (done, accepted by the owner 2026-12-10)

### Survey (done, 2026-12-09)

Record: [m5-survey.md](m5-survey.md); the owner's choices are in the
ground rules ("Decisions for M5").

- libghostty-vt stores OSC 8 links per cell; sat reads the URI of a cell
  safely. It does not check URIs and has no getter for the link `id`.
- URLs in plain text: sat finds them itself, on the logical line under
  the pointer (the `regex` crate is already in the binary).
- Opening: `gtk::UriLauncher` (the GNOME default application); a command
  from the config file runs without a shell, the URL as one argument.
- Other terminals: Ctrl+click to open, Shift for the terminal while a
  program has the mouse, a right-click menu to copy (GNOME Terminal).

### Plan (ordered)

1. (done) Links in `sat-term` (no GTK): find the link at a cell. An OSC 8 link
   covers all neighbouring cells with the same URI, also on the next and
   previous rows. A plain-text URL is matched on the logical line (soft
   wraps joined). Check URIs (scheme, host of `file://`, length, control
   characters) and decide which links sat opens. Tests with real bytes;
   OSC 8 cases in the hostile-input set.
2. (done) The `link-command` key in `sat-core` (no GTK): split the command like
   a shell would, without a shell, with line-numbered config warnings;
   `%s` per argument, the link appended without `%s`. Hostile config
   cases. Features 1 and 2 change separate crates and run in parallel.
3. Links in `sat` (hard), in two parts. 3a (done), open (works items 2,
   3, 6): Ctrl+click and Shift+Ctrl+click, the opener (default application
   or the `link-command` key) behind the open check, the test harness
   for openers. 3b (done), show and copy (works items 4, 5): the hover
   underline, hand pointer and tooltip while Ctrl is held, the
   right-click menu with "Open Link" and "Copy Link". GUI tests for each
   works item.
4. (done) Exit test, maintenance pass. Results in the devlog
   (2026-12-10, "M5 exit test, tests", "M5 maintenance pass" and "M5
   exit test, measurements").

### Works list (confirmed by the owner, 2026-12-10)

1. Links that sat recognizes:
   - OSC 8 hyperlinks: all cells with the same target that touch, also
     across rows;
   - URLs in the text that start with `http://`, `https://`, `mailto:`
     or `file:`, on the logical line (a URL that the terminal wrapped
     onto the next row is one link). A URL ends at a space, a quote,
     `<`, `>` or a backtick. A `.`, `,`, `:`, `;`, `!` or `?` at its end
     is not part of it. A closing `)` or `]` at its end belongs to it
     only if the URL also contains the opening one. Ports and IPv6 hosts
     in brackets work (`http://[::1]:8000/`).
2. Ctrl+click on a link opens it when the button is released, if press
   and release are on the same link and the pointer did not drag.
   Ctrl+click elsewhere works as today. While a program has the mouse,
   Ctrl+click goes to the program (owner decision); Shift+Ctrl+click opens
   the link, and the program gets nothing of that click.
3. Opener: by default the GNOME default application for the link. The
   config key `link-command` replaces it, for example `link-command =
   firefox --private-window %s`. sat splits the command like a shell
   would, without running a shell; `%s` becomes the link as one argument;
   without `%s` the link is added at the end. A command that cannot be
   parsed gives a config warning; a command that cannot start gives a log
   warning.
4. Right-click on a link shows a menu with "Open Link" and "Copy Link"
   (owner decision). "Copy Link" puts the link target in the clipboard.
   Right-click elsewhere does nothing, as today. While a program has the
   mouse, right-click goes to the program and Shift+right-click shows the
   menu.
5. While Ctrl is held (Ctrl+Shift while a program has the mouse), the
   link under the pointer is underlined (all its cells), the pointer is a
   hand, and a tooltip shows the target, with control and invisible
   characters shown escaped (owner decision). This follows Ctrl presses
   and releases also without pointer motion.
6. Safety (owner decision): sat opens only `http`, `https`, `mailto` and
   `file` links, and `file` only on this machine (no host, `localhost` or
   the local host name). Other links are not opened (a log message says
   why), but "Copy Link" works for them. Targets with control characters
   or longer than 2,083 bytes are not links.
7. Hostile input: floods of OSC 8 sequences, unterminated links, very
   long or invalid targets cause no panic and do not slow down the output
   (links are looked up only on hover and click); the hostile-input set
   passes.
8. Claude Code: Ctrl+click opens a link through Claude Code;
   Shift+Ctrl+click opens it with sat's opener; Shift+right-click copies
   it. **Owner check.**
9. The M1 to M4 works lists still hold, including the throughput and
   hidden-flood limits.

## M6: T6, small improvements (done, accepted by the owner 2026-12-11)

### Survey (done, 2026-12-10)

The target is small; this section is the record.

- The "New Project" button adds "New Project" in the home directory and
  opens its first shell at once (M2). The edit dialog (ADR 0016) already
  puts the focus on the name, and Enter saves.
- libadwaita 1.7 (Debian 13) has `AdwToastOverlay`: a short message at
  the bottom center that goes away by itself, as in Ghostty. Its timeout
  is in whole seconds.
- sat writes the CLIPBOARD in three places: Ctrl+Shift+C, "Copy Link",
  and OSC 52 writes of programs (for example Claude Code, neovim, tmux).
  The end of a mouse selection writes the PRIMARY selection.
- docs/config.md describes every key and has a short example. There is no
  file with every key and its default.

### Plan (ordered)

1. (done) Example config file: `docs/config.example`, with a test that
   keeps it in step with the code. The test is in the `sat` crate (the
   defaults are in `sat-term`), so features 1 and 2 do not run in
   parallel.
2. (done) Copy notification (`sat`): an `AdwToastOverlay` over the
   terminal pane, an automation method that reads the shown notification,
   GUI tests.
3. (done) New project opens its edit dialog (`sat`): GUI tests through the
   real button.
4. (done) Exit test, maintenance pass on the M6 changes (the whole
   codebase was reviewed at the end of M5, and nothing else changed
   since). Includes the harness fix for the flaky
   `touchpad_amounts_add_up_to_whole_steps` (docs/testing.md, "Flaky
   tests"). Results in the devlog (2026-12-11, "M6 maintenance pass" and
   "M6 exit test").

### Works list (confirmed by the owner, 2026-12-10)

1. New project:
   - A click on "New Project" adds the project "New Project" (home
     directory) to the sidebar and opens its edit dialog at once. The name
     field has the focus and its text is selected, so typing replaces it.
     Enter saves.
   - The project's first shell opens when the dialog closes, in the
     directory that the dialog saved. Save or Enter: the new name and
     directory. Cancel or Escape: "New Project" in the home directory, as
     before. Delete (after the usual confirmation) removes the new project,
     and no shell opens.
   - The first project at the first start of sat (no saved state) opens
     no dialog, as before.
2. Copy notification:
   - After a copy to the clipboard, a notification at the bottom center
     of the terminal pane says "N characters copied" ("1 character
     copied") for about 2 seconds. N counts characters (Unicode code
     points); a line break counts as one.
   - It shows for Ctrl+Shift+C, "Copy Link", and a program that writes
     the clipboard (OSC 52), also from a hidden shell. It does not show
     for the PRIMARY selection, which every mouse selection sets.
   - A new copy while a notification shows replaces it; notifications do
     not queue.
   - How it looks on GNOME Wayland: **owner check**.
3. Example config file:
   - `docs/config.example` lists every key with a short explanation and
     its default. Every key line is a comment, so a copy of the file as
     `~/.config/sat/config` changes nothing until you remove the `#` of a
     line.
   - The defaults that come from GNOME (font family and size) or from
     libghostty-vt (the palette) are explained in a comment, not written as
     values.
   - A test fails when a key is missing from the file, when a default in
     the file differs from sat's, or when a key line without its `#` gives
     a config warning.
   - docs/config.md links to the file.
4. The M1 to M5 works lists still hold.

## M7: T7, selection autoscroll (done, accepted by the owner 2026-12-13)

### Survey (done, 2026-12-12)

The target is small; this section is the record.

- sat sends press, drag and release to libghostty-vt's selection gesture.
  A drag above or below the grid selects up to the edge row; nothing
  scrolls (backlog item since M1).
- libghostty-vt 1.0.2 has autoscroll in the gesture: after a drag,
  `Gesture::autoscroll()` says up or down when the pointer is at most
  1 pixel from the top of the grid or above it, or less than 1 pixel from
  the bottom or below it. An `AutoscrollTickEvent` scrolls the viewport
  one row and continues the drag at the cell under the pointer. The
  embedder runs the timer; Ghostty ticks every 15 ms.
- The 1-pixel zone at the bottom: in a maximized window whose grid fills
  the view exactly, the last pixel row of the screen may not count (X11
  positions are whole pixels). sat widens the zones to 2 pixels of the
  view.

### Plan (ordered)

1. (done) Autoscroll (`sat-term` and `sat`): the tick and the query in
   `Screen`; a 15 ms timer in the view that runs while the drag asks for
   autoscroll; the edge zones; an automation method that tells whether
   the timer runs; GUI tests with real pointer events (XTEST).
2. (done) Exit test, maintenance pass on the M7 changes. Results in the
   devlog (2026-12-13, "M7 exit test and maintenance pass").

### Works list (confirmed by the owner, 2026-12-12)

1. During sat's selection drag (the left button; Shift+left while a
   program has the mouse), when the pointer is at the top edge of the
   terminal area (its first 2 pixels) or above it, the view scrolls up
   into the scrollback and the selection grows to the row under the
   pointer. At the bottom edge (the last 2 pixels, or the strip under the
   last row) or below it, the view scrolls down. It keeps scrolling while
   the pointer stays there, also without motion and outside the window.
   Speed: one row every 15 ms (owner decision).
2. The scrolling stops when the pointer comes back over the text, the
   button goes up, the selection is cleared (typing, output over it),
   another shell is shown, or the shell exits. At the top of the
   scrollback or at the bottom there is nothing more to scroll.
3. A drag after a double or triple click grows by words or lines while
   it scrolls.
4. On release the whole selection, also the rows that are no longer
   visible, goes to PRIMARY; Ctrl+Shift+C copies all of it.
5. Alternate screen (vim, less): there is nothing to scroll; the
   selection stops at the edge row, as before.
6. The M1 to M6 works lists still hold.
7. **Owner check:** the feel on GNOME Wayland, and the bottom edge of a
   maximized window. (Passed, 2026-12-13.)

## M8: T8, project palette (done, accepted by the owner 2026-12-13)

### Survey (done, 2026-12-13)

The target is small; this section is the record.

- GTK 4.18 and libadwaita 1.7 have no palette widget. Ghostty's GTK
  command palette is built from standard parts: `AdwDialog`,
  `AdwToolbarView` with `AdwHeaderBar`, `GtkSearchEntry`, and a
  `GtkListView` over a `GtkFilterListModel` with `GtkStringFilter`. All of
  them are in sat's versions. `GtkStringFilter` matches exactly, by prefix
  or by substring, with an `ignore-case` property; no fuzzy match.
- `GtkShortcutLabel` is deprecated since GTK 4.18; `AdwShortcutLabel`
  needs libadwaita 1.8. The palette does not need either.
- Keys: Ctrl+Shift+O is free in sat. Ghostty (Linux) and Terminator use
  it for "split right" (sat has no splits); GNOME Console uses it to show
  all tabs. In the legacy key encoding programs get Ctrl+Shift+O as
  Ctrl+O, so they lose nothing. Ghostty uses Ctrl+Shift+P for its command
  palette; GNOME Terminal, Console, Ptyxis and Ghostty use Ctrl+Shift+N
  for a new window.
- `App::projects()` gives the projects in sidebar order;
  `App::new_shell(project)` opens a shell as the "+" button does.

### Plan (ordered)

1. (done) Palette (`sat`): the Ctrl+Shift+O action; an `AdwDialog` with a
   search entry and the project list; prefix filter; Enter, click and Escape;
   automation methods that read the palette (open or not, the rows, the
   selected row); GUI tests with real key presses. Ghostty's palette as
   the source of the layout idea in `docs/credits.md`.
2. (done) Exit test, maintenance pass on the M8 changes. Results in the
   devlog (2026-12-13, "M8 exit test and maintenance pass").

### Works list (confirmed by the owner, 2026-12-13)

1. Ctrl+Shift+O opens the palette over the window, with the keyboard
   focus in its search field. Ctrl+Shift+O again, or Escape, closes it.
   Ctrl+Shift+O does not reach the program; Ctrl+Shift+P still does.
   While another dialog is open (edit dialog, a confirmation),
   Ctrl+Shift+O does nothing.
2. With an empty search field the palette lists all projects in sidebar
   order. Each row shows the project name and, smaller, its start
   directory. The list scrolls when it does not fit. The first row is
   selected.
3. Typing filters the list to the projects whose name starts with the
   typed text, ignoring case. The order stays the sidebar order, and the
   first remaining row is selected. With no match the list is empty.
4. Up and Down move the selection, and the selected row stays in view.
5. Enter, or a click on a row, opens a new shell in that project (as its
   "+" button: in the project's start directory) and closes the palette.
   The new shell is shown and has the keyboard focus at once: the next
   key press goes to it, without a click. Enter with an empty list does
   nothing.
6. Escape, Ctrl+Shift+O or a click outside the palette closes it without
   a new shell; the keyboard focus goes back to the visible shell.
7. The palette has no "New Project" entry.
8. Names show as plain text (no markup); long names and directories are
   shortened with "…". With 200 projects all are listed and the list
   scrolls. With no projects the list is empty.
9. The M1 to M7 works lists still hold.
10. **Owner check:** the look on GNOME Wayland. (Passed, 2026-12-13.)

## M9: T9, inline images (done, accepted by the owner 2026-12-21)

### Survey (done, 2026-12-20)

Record: [m9-survey.md](m9-survey.md); the owner's choices are in the
ground rules ("Decisions for M9").

- libghostty-vt 1.0.2 implements the kitty graphics protocol and has it
  on by default: storage per screen, placements (at the cursor, Unicode
  placeholders, relative), deletes, replies and animation. The render
  state lists what to draw (layer, z-index, cell, offset, size, source
  rectangle); the storage gives decoded pixels. It has no PNG decoder:
  the bindings have one (`RustPngDecoder`, feature `png`, 10 MIT or
  Apache-2.0 crates).
- pi 1.10.0 picks the kitty protocol for `TERM=xterm-ghostty`, so it
  already sends images to sat. sat stores none (no PNG decoder) and draws
  none (no image layer).
- The default storage limit (10 MB per screen) is smaller than one
  decoded 2560×1440 screenshot (14.7 MB). Such a stream took 19 ms of
  `vt_write`.
- The temporary file medium blocks on a FIFO and would freeze sat's main
  thread; the owner chose the stream only.
- The layer "below text" needs the row backgrounds and the row text as
  separate render nodes.

### Plan (ordered)

1. (done) Images in `sat-term` (no GTK), with the config key. The `png` feature
   and `RustPngDecoder`, installed once per process (ADR 0004 check,
   `THIRD_PARTY_NOTICES.md`). `ScreenOptions` gets the storage limit; the
   key `image-storage-limit` in `sat-core` (bytes, default 32 MB, 0 turns
   images off; config.md, config.example). The file, temporary file and
   shared memory media stay off. `Frame` gets the image list (read again
   only when its generation changed): image ID and generation, layer,
   z-index, cell, offset, size, source rectangle. A `Screen` method copies
   the pixels of one image (ID, generation, size, format). An animation
   tick with an explicit clock that returns the next frame time.
   `needs_redraw` counts image changes. Cells with the placeholder
   character U+10EEEE have no text in the frame. Fixtures: streams made
   with pi's own encoder (a script in `tools/`; pi-tui 1.10.0 named in
   `fixtures/pty/README.md`). Hostile cases in `fixtures/hostile/pty/`.
   Tests with real bytes for each protocol item of the works list. A new
   ADR for the image design.
2. (done) **hard** Images in the renderer (`sat`). Each row as two cached nodes
   (backgrounds; text and decorations), so that the layers draw in order:
   images below backgrounds, row backgrounds, images below text, row
   text, images above text, link underline, cursor. A texture cache per
   terminal keyed by image ID and generation (GDK memory textures in the
   four formats); textures that a frame does not draw are dropped. Scaled
   texture nodes with a linear filter, clipped to the grid. A timer for
   the next animation frame while the view is visible. An automation
   method that lists the drawn images. Golden screenshots (scale 1 and
   2), GUI tests for each works item, the throughput cases with images.
3. (done) Exit test, maintenance pass on the M9 changes. The throughput
   runs of works item 10 passed (devlog, 2026-12-21). The owner checks
   of works items 1 and 4 passed (2026-12-21).

### Works list (confirmed by the owner, 2026-12-20)

1. pi shows images with no setting (it detects sat by
   `TERM=xterm-ghostty`): an image appears at its place in pi's output,
   scaled to the cells that pi asks for. pi's re-placements (`a=p`),
   crops (`y`, `h`, `r`) and deletes (`a=d`) work. Tests use byte streams
   made with pi's own image encoder (pi-tui 1.10.0) and a golden
   screenshot (owner decision: no recording of a real pi session). pi
   with real images on the desktop: **owner check**. (Passed,
   2026-12-21.)
2. Protocol (implemented by libghostty-vt 1.0.2; sat turns it on and
   draws it): data in the stream (`t=d`), also in chunks (`m=1`); PNG
   (`f=100`), RGB (`f=24`) and RGBA (`f=32`), also zlib-compressed
   (`o=z`); the actions transmit (`a=t`), transmit and show (`a=T`), put
   (`a=p`), delete (`a=d`, all targets), query (`a=q`) and animation
   (`a=f`, `a=a`, `a=c`). Placement at the cursor, with a size in cells
   (`c`, `r`), a source rectangle (`x`, `y`, `w`, `h`), an offset in the
   cell (`X`, `Y`), with or without cursor movement (`C`) and a z-index
   (`z`); Unicode placeholders (`U=1`, as tmux uses them); placements
   relative to another one (`P`, `Q`, `H`, `V`). The program gets `OK` or
   an error code, unless it asks for no reply (`q`). The detection
   queries of chafa, timg, yazi and `kitten icat` get `OK`.
3. Layers: an image with z ≥ 0 is drawn over the text; with z < 0, under
   the text and over the cell backgrounds; with z < −1,073,741,824, under
   the cell backgrounds (and over the default background). In a layer,
   lower z first. Transparent parts of an image show what is under them.
   The cursor and the link underline stay on top.
4. Size: without a size in cells, one image pixel is one device pixel;
   with `c` and `r`, the image is scaled to fill those cells, smoothed
   (linear filter). An image that reaches past the right or bottom edge
   is cut at the edge of the grid. At 200 % the image is drawn at device
   resolution (golden with `GDK_SCALE=2`). Fractional scaling: **owner
   check**. (Passed, 2026-12-21.)
5. Images move with the text: when output scrolls, in the scrollback
   (wheel, Shift+PgUp and Shift+PgDn), after a resize (reflow) and after a
   font size change (the size in cells follows the new cells). Clearing
   the screen and a reset remove images by the protocol's rules, as
   libghostty-vt applies them. The main and the alternate screen have
   separate images: a full-screen program (vim, less) does not show the
   shell's images, and they are back after it ends.
6. A cell of a placeholder image shows the image, not a glyph of the
   placeholder character. Selection and copy work as before; images are
   not copied.
7. Animation (owner decision: in M9): an animated image plays in the
   visible shell at the frame times that the program sets. A hidden
   shell has no animation timer and does not redraw; the animation goes
   on when the shell is shown. No timer runs when nothing plays.
8. Memory: each screen keeps at most `image-storage-limit` bytes of
   decoded images (new config key; default 32 MB, about two 2560×1440
   screenshots; owner decision). Above it, libghostty-vt deletes the
   oldest images first. `image-storage-limit = 0` turns images off (the
   program gets an error and nothing is stored). sat keeps its own copy
   (a texture) only of images on the screen. A value that sat cannot use
   gives a config warning, and the default applies.
9. Media (owner decision): only data in the stream. A file, a temporary
   file or shared memory gets an error reply, so clients that try them
   first (`kitten icat`) fall back to the stream. Temporary files are in
   the backlog (the survey's FIFO finding).
10. Speed: receiving and decoding a 2560×1440 PNG takes at most 100 ms of
    sat's main thread (release build). The M1 throughput limits still
    hold, also with an image on the screen at the start, and a `cat` of
    100 pi image streams of 1920×1080 PNGs has no gap between frames over
    150 ms (Xvfb).
11. Hidden shells receive and keep images like other output; they show
    when the shell is shown.
12. Hostile input: broken PNGs, PNG bombs, sizes over the limits,
    unfinished chunk sequences, floods of images, placements and
    deletes, bad placeholders and animation floods cause no panic and no
    hang, keep memory within the limits, and do not affect other shells;
    the hostile-input set passes.
13. Not in M9: sixel and iTerm2 images (libghostty-vt 1.0.2 has neither),
    the file, temporary file and shared memory media.
14. The M1 to M8 works lists still hold.

## M10: T10, project command (done, accepted by the owner 2026-12-31)

The owner's request (2026-12-28): a project can have a command that runs
instead of the default shell. Empty (the default) means the behaviour of
today. The command can be any program; `ssh` to another machine is one
example.

### Survey (done, 2026-12-28)

The target is small; this section is the record.

- `SessionOptions` already takes a program and arguments. `App::new_shell`
  is the only place that starts shells (the "+" button, Ctrl+Shift+T, the
  palette, the new-project flow).
- The state file can get an optional field without a new version
  (ADR 0013). An older sat ignores it, and drops it at its next save.
- Measured on a PTY with bash 5.2: `bash -c` does not know the aliases of
  `~/.bashrc` (status 127); `bash -i -c` does. For a single command, and
  for the last one of an `a && b` list, bash replaces itself with the
  program (`exec`) in both forms.
- So the program has the process group of the session leader, and
  `Session::foreground_job` finds no job: with today's rule, sat would
  close such a tab without a question.
- sat closes a tab as soon as its process ends. A command that fails at
  its start (`ssh` with connection refused, a program that does not
  exist) ended after 0.05 s: its error message would not be readable.

### Plan (ordered)

1. (done) The command in `sat-core` (model, state file, text rules,
   hostile state files), in the edit dialog, and at the start of a
   session; the close question; the notice after a command that ended
   soon. GUI tests with local commands (no network, no ssh). Addenda to
   ADR 0007, 0013, 0014 and 0016.
2. (done) Exit test, maintenance pass on the M10 changes (devlog,
   2026-12-29). Works item 12, the owner check, passed (2026-12-31).

### Works list (confirmed by the owner, 2026-12-29)

1. The edit dialog has a third entry, "Command", under the start
   directory. It is empty by default. It is saved with the project and is
   back after a restart. State files without the field load as before.
2. With an empty command (also only spaces), everything is as today.
3. With a command, every new tab of the project runs it instead of the
   shell: the "+" button, Ctrl+Shift+T, the palette, and the first tab of
   a new project. It starts in the project's start directory.
4. The command runs as if typed at the prompt of the user's shell
   (`$SHELL -i -c <command>`): arguments, quotes, variables, pipes, `&&`,
   and the aliases, functions and `PATH` of `~/.bashrc` work. It can be
   any program: a full-screen program, another shell, a server, `ssh`.
5. A change of the command applies to new tabs. Open tabs stay.
6. The tab shows the command until the program sets a title.
7. When the command ends, the tab closes, as for a shell. If the command
   ran for less than 5 seconds, a dialog first says "The process ...
   ended in ... with exit code ...", whatever the exit code is. The tab
   stays behind the dialog, with its output, until the dialog closes.
8. Closing a tab while its command runs always asks first, as for a
   program that runs in a shell today. sat cannot see whether the command
   is idle.
9. A command that sat cannot use (a control character such as a line
   break, more than 4096 characters) blocks Save in the dialog. In the
   state file it is dropped with a warning; the project stays.
   Added after the code review: a command does not start when the
   project's directory does not exist; a message says so. (A shell starts
   in the home directory, as before.)
10. Not in M10: a second command per project, a plain shell in a project
    that has a command, the command in the palette rows, a restart key.
11. The M1 to M9 works lists still hold.
12. **Owner check:** daily use with the owner's own commands. (Passed,
    2026-12-31.)

## Backlog

- Keybindings for a new shell, the next and previous tab, and others
  (product requirement 10; the owner decides which).
- `theme = <name>` that reads Ghostty's theme files
  (`/usr/share/ghostty/themes`).
- Reload the config file without a restart.
- Config: color names and `#rgb`; cursor blinking; a notice in the UI for
  config errors (now only in the log); check `font-family` against the
  installed fonts (Pango falls back silently); whether OSC 104 resets to
  the configured palette; memory with a very large `scrollback-lines`
  (1,000,000 lines allows a 4 GB byte limit).
- Search in the scrollback.
- Moving shells between projects (product requirement 5).
- Images (after M9): the temporary file medium of the kitty graphics
  protocol (faster for a local `kitten icat`), once libghostty-vt opens
  the file without blocking: today a FIFO with the right name freezes
  sat's main thread (m9-survey.md, spike 2). Report it upstream.
- Images: a zlib-compressed (`o=z`) stream that inflates to 100 MB costs
  about 80 ms before libghostty-vt refuses it (sat checks only PNG
  headers). With more than 1,024 placements on the screen, which ones
  `Frame::images` leaves out is not defined (ADR 0021).
- Images: each animation frame is a new image generation, so the renderer
  copies the whole frame and makes a new texture for it (bounded by the
  storage limit; costly only for large animations). Double-line
  box-drawing characters fill their inner gap with the cell background in
  the text layer, which hides an image below the text there (M9 feature
  2).
- Speed on slow machines: on an i5-4460 `cat` of 100 MB takes 12 s in the
  visible tab and 1.2 s in a hidden one (cairo, Xvfb; M10 exit test).
  Probably the draws leave little time for reads; not measured. Measure
  with the GL renderer on the desktop first.
- An application icon (the desktop file uses the generic
  `utilities-terminal` icon).
- Font size: not saved across restarts; Ctrl+scroll zoom; keypad keys
  with Num lock off (KP_Insert and similar).
- Mouse (after M4): pointer shapes that programs ask for (OSC 22,
  libghostty-vt has a getter); the number of wheel steps per notch as a
  config key; Ctrl+wheel when a program has the mouse (it goes to the
  program; decide before a Ctrl+scroll zoom); switching off other modes
  that a crashed program leaves on (kitty keyboard, bracketed paste,
  alternate screen) when the shell is back at its prompt.
- Sidebar: the resize handle of the sidebar reaches a few pixels into
  the terminal view; a press in column 0 there starts a sidebar resize
  instead of a selection or a mouse report (found in M4).
- Mouse: Shift+wheel and touchpad units on Wayland are not checked (the
  tests run on X11); the guard for a lost button release has unit tests
  only (Xvfb cannot produce a lost release).
- Mouse: the focus click on Wayland (order of keyboard focus and button,
  timing of `is-active`) is not tested (owner check). A click within
  500 ms after a keyboard activation (Alt+Tab), without a pointer motion
  before it, counts as the focus click.
- Mouse: the switch-off at the prompt misses a program that ends before
  sat reads its output (a few ms), a background job, `exec` of a program,
  and a builtin `printf` at the prompt (ADR 0018). A shell prompt mark
  (OSC 133 A, with the `~/.bashrc` line of M3 or shell integration) could
  be a second trigger.
- Mouse: Shift pressed while the view does not have the keyboard focus
  changes the pointer shape only at the next pointer motion.
- Mouse: libghostty-vt 1.0.2 has no getter for the effective tracking
  mode. `Screen::mouse_tracking()` ORs the mode bits, so after 1000,
  1003, `?1003l` it says yes while the encoder sends nothing (a click is
  lost; ADR 0018). Real programs do not do this.
- Links: a plain-text URL on a wrapped line that is partly outside the
  viewport is not a link until the whole URL is in view (`sat-term` reads
  only the viewport; ADR 0019).
- Links: a program that dies inside an OSC 8 link leaves the link open,
  so the prompt and the typed text become part of it. End the link at
  the next prompt (OSC 133), as the mouse switch-off does (ADR 0018).
- Links: libghostty-vt 1.0.2 stores at most about 2,000 different OSC 8
  links per page; further links on that page are text only until the
  output moves on to the next page (ADR 0019). Check after an engine
  upgrade; report it upstream if it stays.
- Links: an opened program (browser, `link-command`) inherits sat's
  process group and `SIGPIPE` ignored, so the Ctrl+C of a terminal that
  started sat reaches it (not an issue when GNOME starts sat; ADR 0019).
- `TERM` on SSH: hosts without the `xterm-ghostty` terminfo entry
  (ADR 0007).
- State file: two sat instances write the same `state.json.tmp` (fixed
  name; the last rename wins). Revisit if sat gets several windows or
  instances.
- GUI: turn the OSC 7 URI into a path (percent-decoding, host check); remove
  bidi and invisible control characters from titles before showing them.
- `Session` has no kill helper: a child that ignores SIGHUP stays a zombie
  until sat exits, unless the GUI's child watch reaps it.
- Effects not registered yet: color scheme query.
- Selection: Shift+click to extend; rectangle selection; whether output that changes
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
- Automation: a signal when a shell exits.
- Fixture scrubber (`sat-record --scrub`): tighten the kept parameters
  to known tokens (APC `G` key values, OSC 99 option values, OSC 8 and
  OSC 133 key names, ESC finals, CSI parameter length, digit runs, colour
  specs); today a program that deliberately encodes data there gets it
  through (the manual check covers this). The recorder does not signal
  the process group again after the leader exits, so a grandchild that
  ignores SIGHUP can survive; a panic in the recording loop skips the
  cleanup.
- Claude Code fixtures: a tool permission prompt and the reaction to a
  focus-out report are not recorded (the owner's Claude Code runs in auto
  mode); both are owner checks in M3.
- Events: `Screen` keeps at most 1,024 events between two
  `take_events` calls and drops later ones. A program that sends more
  than 1,024 OSC 7501 or OSC 133 sequences in one read can make the
  activity state of its own shell stale until its next report (no other
  shell is affected). Fix if seen: coalesce status events per id.
- Signals: a sat started with SIGINT or SIGQUIT ignored (`nohup sat`,
  `sat &` in a non-interactive script) passes that to its shells, so
  Ctrl+C does not interrupt programs there. Terminals reset signal
  dispositions in the child before exec; in Rust that needs `pre_exec`
  (unsafe code, an ADR under ADR 0002) or a safe API that does it. Not an
  issue when sat starts from GNOME or from an interactive shell.
- Closing a shell: a shell replaced with `exec prog` shows no foreground
  program, so sat closes it without asking.
- pty-process sets close-on-exec on the PTY master after `openpt`, not in
  one step; a fork in another thread in between would keep the master
  open (sat spawns only from the main thread).
- Sidebar: no key moves the focus from a terminal into the sidebar (now
  a click on a project row); no keyboard way to move a project.
- Edit dialog: no keyboard shortcut opens it; Ctrl+Shift+V does not
  paste in its entries (GTK's entry binds only Ctrl+V); the directory
  check runs `stat` on each keystroke, which would block on a hung
  network mount.
- Sidebar: the wheel quirk of the M2 survey (GTK sets the scroll position
  back for 1-3 s after wheel events; autoscroll then does not move);
  cause not known.
- The shell inherits sat's environment as is (including `GDK_*` and
  `GSK_*` when they are set); decide whether to remove toolkit variables.
- Dependencies: `just audit` warns that `serde_derive` 1.0.229 in
  `Cargo.lock` is yanked (found 2026-12-11); `cargo update -p
  serde_derive` and a check run.
- CI: GitHub runners have 4 CPUs; check the duration of the next runs
  and whether more GUI tests fail there (ADR 0020). The first run that got
  to the tests took 7.5 min with an empty cache; 674 of 675 tests passed.
  The failed one is now in the justfile's `ci_skip`.
- Edit dialog: a key typed while the dialog is still opening can be lost
  (found 2026-12-11 in CI; docs/testing.md, "Flaky tests",
  `the_button_opens_the_dialog_with_the_name_selected`). GDK receives the
  key, but the name entry does not. Reproduces with the test on 1 CPU.
  Find the cause (GTK or libadwaita; a debug build of libadwaita, or
  `GTK_DEBUG`), then decide whether sat can avoid it, and remove the test
  from `ci_skip`.
- Renderer: in libghostty-vt 1.0.2 a scroll marks all rows dirty, so the
  row cache does not help during output; a content check per row could
  (ADR 0006). Also check the survey result that a newline inside a scroll
  region kept no row IDs, even outside the region.
