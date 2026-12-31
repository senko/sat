# Testing

How sat is tested, and the shared tools that agents use. The strategy is
in [ADR 0005](adr/0005-testing-strategy.md).

## Commands

- `just check`: dependencies, format check, clippy (warnings are errors),
  cargo-deny, the desktop file check, all tests. Must pass before each
  commit.
- `just test`: all tests (`cargo test --workspace --no-fail-fast`).
- `cargo test -p <crate>`: the tests of one crate (fix rounds).
- `just deps`: download (once) and link the pinned build inputs, and
  fetch the crates of `Cargo.lock` for all platforms (`cargo fetch`;
  cargo-deny reads the manifests of the Windows-only crates too). The
  recipes that build (`lint`, `test`, `build`, `run`, `check`) and `deny`
  run it first.
- `just audit`: security advisories of the dependencies (`cargo deny
  check advisories`; needs the network, so not part of `just check`).
- `tools/install-cargo-deny.sh DIR`: install the pinned cargo-deny.

CI ([ADR 0020](adr/0020-continuous-integration.md)):
`.github/workflows/ci.yml` runs `just check` in a Debian 13 container, as
a normal user, for each push to `main` and each pull request;
`.github/workflows/audit.yml` runs the advisory check weekly and when the
dependencies change. The package list in `ci.yml` is the complete list of
system packages that the build and the tests need; keep it in step when a
test needs a new program. With `CI=true` (set in `ci.yml`), `just test`
skips the tests in the justfile's `ci_skip`: tests that fail on the slow
CI runners because of timing that the test cannot control. Each one has
an entry in "Flaky tests" below.

Test binaries run with a memory limit of 8 GB (`.cargo/run-capped`, a
systemd scope; `SAT_MEMORY_MAX` changes it). Temporary files go to `tmp/`
in the checkout (cargo sets `TMPDIR`), because `/tmp` is in memory on the
development machine.

## Test layers

| Layer | Where | Needs a display |
|-------|-------|-----------------|
| Unit tests | `#[cfg(test)] mod tests` in each module | no |
| Terminal tests: recorded PTY streams fed into `sat-term`, checked by screen text and events | `crates/sat-term/tests/` | no |
| Session tests: a real `bash --norc --noprofile` on a PTY, with a fixed environment | `crates/sat-term/tests/` | no |
| GUI tests: sat under a virtual display with a private D-Bus session, driven through the automation interface | `crates/sat/tests/` | virtual |
| Golden screenshots: rendered with GTK's software renderer, compared with tolerance | `crates/sat/tests/render.rs`, goldens in `crates/sat/tests/golden/` | virtual |

Rules:

- No network in tests. No live programs or services that need the network
  (for example Claude Code): record their output once as a fixture
  (`fixtures/pty/`), then replay it.
- Shells in tests run with a fixed environment (`HOME` in `tmp/`,
  `bash --norc --noprofile`, fixed `PS1`), so that the output does not
  depend on the owner's configuration.
- The GUI test harness starts its own virtual display server and D-Bus
  session, and clears `DISPLAY`, `WAYLAND_DISPLAY` and
  `DBUS_SESSION_BUS_ADDRESS` for sat. `cargo test` therefore never opens
  windows on the owner's session, from any terminal. The display server
  is Xvfb; behaviour that needs Wayland or the GPU is an owner check
  ([ADR 0008](adr/0008-gui-test-backend.md)).
- GUI tests use a fixed set of fonts (their own fontconfig file) and an
  explicit sat config, so that screenshots do not depend on the fonts and
  settings of the machine.
- The owner confirms each new golden screenshot once. After that, a change
  in the image fails the test.

## Fixture recorder

`sat-record` runs a command on a PTY with sat's child environment and
records every output byte:

```sh
cargo run -p sat-term --bin sat-record -- --cols 80 --rows 24 \
    --out fixtures/pty/NAME.bin [--term T] [--cwd DIR] [--timeout S] \
    [--script FILE] -- CMD ARGS
```

It writes `NAME.bin` (raw bytes) and `NAME.bin.meta` (cols, rows, term,
command, exit status, date). A failing command still gives both files,
and `sat-record` then exits with status 1. On timeout it removes
`NAME.bin`. For deterministic output, unset `LS_COLORS` and similar
variables, and use files with fixed times.

Interactive recording (`--script FILE`, used for Claude Code): the
session answers the terminal queries as sat does (DA1, XTVERSION, modes,
kitty keyboard, OSC 7501 support, colours): `Session` writes the replies
to the PTY after every read. This section holds the full script grammar.
The script has one step per line (empty lines and lines that start with
`#` are skipped); a step may start with `timeout=SECS` (default 30)
and `optional`. Both apply only to `expect` and `expect-bytes`: such a step
that has not matched after the timeout fails the run, or, with `optional`,
is skipped. `send`, `focus` and `wait` ignore both (`wait` always sleeps
its full time):

| Step | Meaning |
|------|---------|
| `expect TEXT` | the visible screen text contains TEXT |
| `expect-bytes ESCAPED` | the output so far contains these bytes, for example `\e]7501;state=done` |
| `send ESCAPED` | input; escapes `\r \n \t \e \\ \xHH` |
| `wait SECONDS` | sleep (may be fractional) |
| `focus in` / `focus out` | focus report (`Session::send_focus`; sent only when the program enabled mode 1004, else a warning on stderr) |

On every way out (success, failed step, overall timeout, I/O error)
`sat-record` stops the program (SIGHUP to its process group, up to 2 s,
then SIGKILL) and reaps it. A failed step prints the screen, and
`sat-record` exits with status 1; the files stay for diagnosis. The
default `--timeout` is 600 s with a script and 60 s without one; after
the last step the program must exit within 15 s. A scripted run also writes
`NAME.bin.timing` (one line per read: `ms bytes`, ms since the start)
and `NAME.bin.steps` (one line per step: `start_ms end_ms step`, with
` (skipped)` after the text of a skipped optional step), so that a test
can replay the recording with its real timing.

Scrub mode: `sat-record --scrub IN OUT` makes a fixture from a recording
of a real session (it shows the owner's screen: names, paths,
organisation). The scrubber is allow-list based (default-deny): what is not
listed becomes filler, and the output has exactly the input's byte length,
so that the `.timing` byte counts stay valid. A public recording holds
control sequences and timing only: escape and CSI sequences, the
structure of DCS, APC and OSC sequences (colours, prompt marks, progress,
hyperlink keys, working directory, notification keys, program status
fields from known sets), and one filler character per printed character.
The full rules are in the module doc of
`crates/sat-term/src/bin/sat-record/scrub.rs`.

`IN.timing` is copied; `IN.steps` and `IN.meta` are copied with absolute
paths replaced by `<path>`. Never commit the raw recording: after
scrubbing, search all files for the login name, the full name, the home
directory, the host name, `@` addresses, `/home/` and organisation names.
The scrubber removes text that programs show in normal use; it keeps the
structure of sequences, so data that a program deliberately encodes in
kept parameters (for example APC `G` key values or OSC 7501 `app`) gets
through. That is why the manual search is required.

Replay (`crates/sat-term/tests/replay.rs`): feeds the chunks of a
scripted fixture to a `Screen` with the recorded timing and a fake clock,
runs the `Activity` deadlines in between, and compares the state changes
with the recording. `fixtures/pty/claude-code-trust.bin` (Claude Code
2.1.340, scrubbed; see `fixtures/pty/README.md`) covers the trust prompt,
one turn and the idle notification. A second replay without the OSC 7501
events shows where the reports act (needs you during the trust prompt,
done after the turn); the idle notification (OSC 777) gives needs you in
both.

## Image tests

`crates/sat-term/tests/images.rs` (no display; ADR 0021) feeds real
kitty graphics bytes to a `Screen` and reads the result as the renderer
does (`Frame::images`, `Screen::image_pixels`, `Screen::tick_animation`
with fake `Instant`s). Cases: the detection query, replies and `q`, the
formats (RGB, RGBA, PNG, `o=z`), chunks, the actions `a=t/T/p/d/q`, every
delete target, `c`/`r`, `x`/`y`/`w`/`h`, `X`/`Y`, `C`, `z` layers,
placeholders (`U=1`, no glyph), relative placements, scrolling, the
scrollback, resize, a new cell size, the alternate screen, clear and
reset, the storage limit (a 2560×1440 image fits, the third evicts the
first; limit 0), the refused media (also a FIFO that must not block),
`needs_redraw`, the list cap, animation (also `a=c` composition, checked
with `image_pixels`, and its error replies), `a=q` with a PNG payload,
the text that a selection copies over placeholder cells and under an
image, the stored pixels after the image flood (within the limit), and
the PNG decoder set-up in parallel threads. The pi streams (`fixtures/pty/pi-*.bin`, README there)
are made by pi's own encoder with `tools/make-image-fixtures.mjs`
(node and the installed pi; the tests need neither).

GUI tests of images: `crates/sat/tests/images.rs` (M9 feature 2; ADR
0021 addendum "GUI"). They read what the view drew with `Images` (ADR
0009 addendum "Images"): per image of the last frame its layer, z, the
destination cut at the grid in device pixels and whether a texture was
drawn; the texture count; whether the animation timer runs. The list
changes only when the view draws, so `Sat::wait_images` (a poll every
20 ms) also waits for the draw. Cases: pi's stream through the shell
(`cat`) at its cells; pi's scenario stages (re-place, crop, deletes);
output that scrolls the image up and off (the texture goes), Shift+PgUp
and the wheel bring it back; Ctrl+= and a narrower view keep it at its
cell with the new cell size; vim (alternate screen) hides it until it
ends; a hidden shell receives an image, does not draw, draws it when
shown and drops its texture when hidden again; a new placement, a
re-placement and deletes alone lead to a draw; the layer order; the
animation timer runs only while an animation plays in the visible shell
(one sleep of 300 ms: a hidden view must not draw within three frame
times); the `kitty-*` hostile streams `cat` in a visible and a hidden
shell (through a reader loop, because the terminal's replies arrive on
the shell's input) leave sat responsive and a third shell unchanged;
`image-storage-limit = 0` shows nothing; argument errors; the pixels of
the two animation frames show in screenshots; ED 2 and RIS remove the
drawn images and their textures; a drag over placeholder cells copies
spaces (`SelectionText`); the cursor and a link underline (Ctrl held)
are drawn over an image above the text (screenshot pixels). The tests
cd into `fixtures/pty` through a link `~/fx`, so that prompts stay
short. `support/kitty.rs` makes the bytes: base64, graphics commands,
RGBA data, PNGs (GDK's writer, no display needed), pi's stream format
(`pi_stream`, checked byte for byte against `pi-image.bin`) and an
animation.

## Hostile inputs

Program output, config files and the saved state file are untrusted input:
they must never cause a panic. The hostile-input set (`fixtures/hostile/`)
holds malformed inputs; each feature that reads such input adds cases.

- `fixtures/hostile/pty/*.bin` (see its README):
  `crates/sat-term/tests/terminal.rs` feeds each file to a fresh `Screen`,
  whole and in small chunks, then checks frames, text, events, a resize,
  clicks and a drag with `selected_text`, autoscroll ticks past both
  edges (before and after output), and paste encoding; mouse events
  of every kind at positions inside, outside, negative and not finite
  (`encode_mouse`), and the switch off of mouse reporting
  (`mouse-modes.bin` also has its own test with encodes in the middle of
  the stream). `hostile_files_leave_valid_links` replays each file (also
  scrolled and at another size) and hit-tests every cell with `link_at`,
  checking the link invariants of ADR 0019.
  `crates/sat-term/tests/activity.rs` feeds each file through a `Screen`
  into an `Activity` (fake clock) and checks that the record count stays
  at or under 256.
  Images (ADR 0021): `terminal.rs` also reads the image list and the
  pixels of every listed image after each redraw
  (`check_images`: the cap, the drawing order, pixel sizes, source
  rectangles), and `hostile_files_leave_valid_images` replays each file
  with a cell size, with animation ticks, scrolled, at other sizes, on
  the alternate screen and after a reset, with a time bound for the
  `kitty-*` files (PNG and zlib bombs, dimensions over the limits,
  unfinished chunks, floods of images, placements, deletes and animation
  frames, placeholder garbage, file, temporary file and shared memory
  requests). The files are made by `tools/make-image-fixtures.mjs`
  (deterministic; `kitty-graphics-garbage.bin` is by hand).
- `fixtures/hostile/config/*.conf` (see its README; stored byte for byte,
  `-text` in `.gitattributes`) and generated oversized inputs:
  `crates/sat-core/tests/hostile.rs` parses each within a time bound.
- `fixtures/hostile/state/*.json` (see its README; `-text` in
  `.gitattributes`) and generated oversized inputs (2 MiB, 100,000 nested
  arrays, 1500 projects, huge names): the `state` module of
  `crates/sat-core/tests/hostile.rs` loads a copy of each within a time
  bound and checks the result against a table (rejected and renamed to
  `.bad`, or loaded with repairs). A new file needs a table entry.
- Seeded random streams in `crates/sat-term/tests/terminal.rs` (with
  resizes and selections): `SAT_RANDOM_STREAMS` streams (default 20) of
  `SAT_RANDOM_STREAM_BYTES` bytes (default 262144). The M1 exit test ran
  1000 × 1048576 (release build, 48 s).

## GUI tests

`crates/sat/tests/gui.rs`, with the harness in
`crates/sat/tests/support/mod.rs`. Helpers that several test binaries
use (`WAIT`, `SHELL`, `CLEAR`, `remote`, `layout`, `wait_gone`,
`expect_cwd`, `Sat::start_at_prompt`, `Sat::start_with_shells`,
`Sat::show`, `Sat::start_cat`, `Sat::start_cat_modes`, `Sat::run_marked`,
`Sat::wait_for`, `Sat::wait_focus`,
`Sat::wait_frames`, `Sat::widget_bounds`, `settle`, `expect_tput`,
`golden::pixel`, the opener records `Sat::opened` and `Sat::wait_log`,
and real input with `xtest::Xtest`) live in the support
module, which allows dead code once for all test binaries; add new shared
helpers there, not in one test file. The sat-term tests share
`crates/sat-term/tests/common/mod.rs` (integration tests) and
`crates/sat-term/src/testutil.rs` (unit tests); the sat-core unit tests
share `crates/sat-core/src/testutil.rs`. Each test starts its own `Xvfb`
(`-displayfd`), its own `dbus-daemon` (session policy, see below), and sat with
`--automation` and a cleared environment (private `HOME` and XDG
directories, `GDK_BACKEND=x11`, `GSK_RENDERER=cairo`,
`GSETTINGS_BACKEND=memory`, `GTK_A11Y=none`, `NO_AT_BRIDGE=1`,
`GIO_USE_VFS=local`, `GDK_DEBUG=no-portals`, `SHELL=/bin/bash`). A guard
stops the three
processes by PID when the test ends, also on a panic. Waits use the
server-side `WaitForText`, pipes with a deadline, a pidfd for process
exit, and the server-side `WaitFrames` (frames of sat's window); no
sleeps. The tests need `Xvfb` and `dbus-daemon`.

sat opens no shell at start (ground rules, M2). `Sat::start` and the
other `start*` helpers open one shell with `NewShell` in the first project
(the first run's "New Project") and wait for its prompt; it is `SHELL`
(ID 1), so the M1 tests work as before. `Sat::start_empty` starts without
a shell; `Sat::start_with_files` also writes files into the test's `HOME`
before the start (for example `STATE_FILE`, the state file under the
test's `XDG_STATE_HOME`).

Debian's `/etc/bash.bashrc` sets its own `PS1`, so tests do not depend on
the prompt text beyond `$`. `gui.rs` also checks the shell itself: sat starts
with `SHELL` set to a wrapper script that sets a marker and runs bash, and
the shell is in `$HOME`, interactive and not a login shell. `render.rs`
checks that the config `font-family` changes the cell size (and that an
unknown family gives the default font's cell, because Pango falls back
silently).

In a checkout with a long path (an agent's worktree), the runtime
directory with the bus socket moves to `$XDG_RUNTIME_DIR/sat-test-*`,
because Unix socket paths are limited to 108 bytes; the guard removes it.
The private bus runs with its own configuration (`bus.conf` in the
runtime directory): the policy of the standard session bus, but no
service directories, so it starts no service on demand (no document
portal, gvfs or accessibility bus; the devlog of M2 feature 2 has the
history).

No GUI test can start an application of the system (M5). The harness
sets `XDG_DATA_DIRS` to mirrors of `/usr/local/share` and `/usr/share` in
the test's directory: one symbolic link per entry, except
`applications`. GTK still finds the schemas, icons, themes and MIME data,
but GIO's application database holds only the fake handlers in the
private `XDG_DATA_HOME/applications`. The configuration directories
(`/etc/xdg`) stay; a default there that names a desktop file which GIO
cannot find starts nothing.

Opener records (`support::Opened`): the harness installs two recording
openers, shell scripts in the test's `bin/` directory that write a label,
`XDG_ACTIVATION_TOKEN`, `TERM` and each argument, each followed by a NUL
byte, into a new file in `opened/` (a temporary file, then a rename):

- the fake default handler (label `handler`): a desktop file with
  `Exec=<script> %u` for `x-scheme-handler/https` and `mailto`
  (`HANDLED_SCHEMES`), the default in `XDG_CONFIG_HOME/mimeapps.list`.
  Other schemes (`http` too) have no handler in the tests;
- the `link-command` program (label `command`): a config text for the
  `start_with_config` family names it with the token `@recorder@`
  (`support::RECORDER`), which the harness replaces with the script's
  absolute path (for example `link-command = @recorder@ --new %s`).

`Sat::opened` reads the records in order, `Sat::wait_opened(count)` and
`Sat::wait_opened_with(target)` wait for them, and `Sat::wait_log` waits
for a log line. To show that an action opened nothing, act, then open a
link with another target that must open, wait for its record, wait until
no opener runs (`Sat::wait_no_openers`), and check that its record is the
only one: sat handles input in order, so no fixed pause is needed, and an
opener that started wrongly has written its record by then.
`Sat::opener_processes` finds the openers by their environment (the
test's `HOME` without `TERM`: sat's own environment), because GIO starts
the default handler with a double fork, so it is not a child of sat. The
test directory name has plain characters only, because the paths go into
the desktop file and the config without quoting.

State that real input changes (the pointer shape, the shown link) is read
with a wait (`Sat::wait_pointer_shape`, `Sat::wait_link_hover`): one frame
after an XTEST event, GDK may not have delivered it yet (it holds motion
events until a frame's flush phase). A state that must not appear is
shown by a transition from a state that did appear (for example Ctrl and
Shift show a link, and the release of Shift alone hides it).

## Resize tests

`crates/sat/tests/resize.rs` changes the view size with `SetSidebarWidth`
and `SetWindowSize` and checks `GridSize`, `tput cols` and `tput lines`,
reflow, and that no stale pixels stay after a shrink and grow. There is
no D-Bus signal for a finished resize, so these tests poll `GridSize` and
`ViewGeometry` (every 20 ms, with the usual deadline). `Sat::fit_view`
gives the view an exact size; the golden tests use it, because the window
follows the natural size of the view. After a resize bash redraws its
prompt: run a command and wait for its output before feeding content.

## Sidebar and shell tests

`crates/sat/tests/sidebar.rs` (ADR 0014) checks the M2 lifecycle through
`Projects`, `NewProject`, `NewShell`, `ShowShell`, `VisibleShell`,
`SidebarRows` (the rows as the list shows them, with labels and the
selection), `SidebarWidth`, `SidebarScroll` and `ActivateWidget`, which
clicks a button or activates a row by its widget name (`new-project`,
`new-shell-ID`, `shell-ID`): rows and order after new projects and shells,
a row click shows and focuses its shell, a shell exit shows the next shell
and leaves no child process (zombie) of sat, the window title and the row
labels from terminal titles, hidden shells keep running and do not draw,
a hidden shell gets the pane's size when shown, a new shell starts at the
pane's size, font size, scroll position and selection per terminal, the
"No shell open" page (`status-page` in `WidgetState`: shown at start and
after the last shell ends or closes, hidden while a shell is open, its
text names the buttons and Ctrl+Shift+T), a hidden shell that prints
4.9 MB (`seq`) and then shows the end of the output with a bounded
history of at least 10000 lines, the sidebar width limits (150-600 px),
no scrollbar with 60 projects, the
first run, restored projects in order without shells, a project directory
that is gone (the shell starts in `$HOME`), a damaged state file (kept as
`state.json.bad`), and hostile arguments. State without a D-Bus signal
(layout, the end of a shell) is polled with `Sat::wait_for` (every 20 ms,
with the usual deadline). Real pointer, wheel and key input: see "Real
input (XTest) and drag and drop" below.

## Shell key and dialog tests

`crates/sat/tests/shell_keys.rs` (ADR 0010, 0014 and 0009 addenda) checks
the window keys with `SendKeys` (shell ID 0 is the window, for the cases
with no shell open), the close button with `ActivateWidget`, and the
dialogs with `Alert`, `AlertRespond` and `CloseShell`: new shell in the
right project (also with no shell and with no project), close at the
prompt and with `sleep 30` running (Cancel keeps it, Close ends the shell
and the program, no zombie), a background job does not ask, the quit
dialog with and without shells and with the window key (`Quit` quits
without a dialog), that the window keys do not reach `cat -vT` while
plain Ctrl+Q and PageUp do, wrap-around switching, the move rules, and
hostile arguments (unknown shells, responses, non-window keys for ID 0).
The key controller of the window by itself (with the focus in the
sidebar) is tested with real key events in `tests/sidebar_input.rs`. A
program started with `exec` shares the
shell's process group and shows no foreground job; use a plain command in
tests. Wait until `sleep` has the process (`start_sleep`): right after the
fork the job is a copy of `bash`.

Leak check: `closed_and_ended_shells_free_their_terminals` closes and ends
shells in every way (close button, key, `CloseShell`, the dialog, `exit`,
a shell moved with a real drag, and the last shell, which has the focus)
and waits until `LiveObjects`
(terminals, views, sessions) and the number of open file descriptors of
sat (`Sat::open_fds`, `/proc/PID/fd`) are back at the values for the
remaining shells. A shell has two file descriptors in sat (the PTY master
and the pidfd of the child watch). Add a case to it when a new way to
close or replace a shell comes (ADR 0014 addendum "Lifetimes"). It also
edits and deletes a project at the end and checks `LiveDialogs` (ADR 0016).

## Project edit dialog tests

`crates/sat/tests/project_dialog.rs` ([ADR 0016](adr/0016-project-edit-dialog.md))
drives the dialog with `ActivateWidget` (`edit-project-ID`, `dialog-save`,
`dialog-cancel`, `delete-project`), `SetWidgetText` (`project-name`,
`project-dir`) and `WidgetState` (visible, sensitive, text): rename and a
new directory (also `~/dir`), then the row label, `Projects`, the state file
and a new shell's working directory; Cancel discards; Save is insensitive
for an empty, blank or invisible-only name and for a missing directory, a
file, a relative path and `~user`; Delete follows the shells (insensitive
with one, usable when they end, and again after a new one); the delete
confirmation (Cancel keeps, Delete removes and updates the state, the next
start shows the remaining project, deleting the last project gives an
empty state that stays empty); typing, Ctrl+V, Return and Escape with real
keys; the window keys do nothing with the dialog open (real keys and
`SendKeys`); the dialog survives shells and projects that change under it;
hostile arguments (unknown, class-named and non-editable widgets, 64 KiB
limit, control characters in the text); and the leak check
(`closed_dialogs_are_freed`, `LiveDialogs`, and a segment of
`closed_and_ended_shells_free_their_terminals`). The folder chooser
(`choose-folder`) is not tested: it is an owner check on the desktop.

Notes for tests with real keys in the dialog: the test display has no window
manager, so a click on a widget of the window comes first (it gives the
window the keyboard; printable keys before the first click do not reach
an entry). After a real Ctrl+PageDown, GTK has a wrong modifier state for
printable keys until the next pointer event: click again before typing.

## Project command tests

`crates/sat/tests/project_command.rs` (M10; ADR 0014 addendum "The end of
a command"). All commands are local; a test `~/.bashrc` defines an alias
and the prompt. Cases: the "+" button, Ctrl+Shift+T and the palette run
the command in the project's directory, with the alias; the row label is
the command, then the title; the edit dialog sets, changes and clears the
command, blocks Save for an unusable one, and open tabs stay; the first
tab of a new project; the notice (exit code 0 and others, a signal, a
program that closes its terminal, Return and Escape close it, its tab with
the output is behind it, also when another tab was in the pane, and keys
typed for that tab or for the notice before it do not close it); a
full-screen program (vim); no notice after 5 s (this test takes 6 s),
after a close by the user and for a plain shell; closing always asks, also
when the command is a shell at its prompt, and after the command of the
project was cleared; the
notice replaces the close question of its tab; the last program of a list
keeps the mouse, a shell at the end of a list does not get the mouse or
the "blocked" record of an earlier program, and a hidden list is not
"done" before its end, while a nested shell at its prompt is; notices wait
for the edit dialog, the palette and each other (the palette also without
animations, `gtk-enable-animations=false` in the test's `settings.ini`);
a command does not start in a directory that does not exist; no terminal,
dialog or child process is left.
`crates/sat-term/tests/session.rs` tests `SessionOptions::run_in_shell`
without a display (alias, function and `PATH` of `~/.bashrc`, exit code,
missing program, process name, a script as `$SHELL`).

Real keys for a dialog that has just opened: wait for the focus first
(`wait_focus`; `GtkButton` for the notice, `palette-text` for the
palette). Until the dialog is mapped, for up to about 25 ms, the focus is
on nothing and the key is lost. Give the window the X focus before the
dialog opens. To check the focus after a confirmation or a notice, close
it with a real key: `AlertRespond` answers before the dialog closes, and
the focus then ends on a sidebar row. A notice over another tab takes no
keys for 1 s.

## Real input (XTest) and drag and drop

`crates/sat/tests/dnd.rs` and `crates/sat/tests/sidebar_input.rs`
([ADR 0015](adr/0015-drag-and-drop.md)) send real pointer and key events
with the X extension XTEST, so that GTK's own event handling runs: drags
(a shell to the first and the last place, both directions, onto its
project's header; a project with its shells; a refused drop of a shell on
another project: no line, no change; autoscroll near both edges of a list
of 40 projects, its stop in the middle and when the drag leaves the
list), a click on a shell row, arrow keys and Return in the list, Tab to
a project's "+" button and Space on it, Ctrl+PgDn with the focus in the
sidebar (only the window's key controller can take it) and from a
terminal view, and the wheel on the sidebar; a drag of the paned handle
below 150 px and beyond 600 px (`SidebarWidth` 150 and 600, the grid
follows); the "+" button and Ctrl+Shift+T in a project whose directory is
not `$HOME` (`$PWD` of the new shells); real Ctrl+PgUp, Ctrl+Shift+PgUp
and Ctrl+Shift+PgDn; and the same window keys while the shell's program
has turned on the kitty keyboard protocol (`CSI > 1 u`; Escape reaching
`cat -v` as `CSI 27 u` shows the mode is on), where the program receives
none of them. `DropRow` checks the drop
rules on edge cases without a pointer, and several drops in one frame.

The helper is `support::xtest::Xtest` (`x11rb`, a dev-dependency):

- `Xtest::connect(&sat)` connects to the Unix socket of the test's own
  Xvfb (never `DISPLAY`, no authorization data) and finds sat's window by
  `_NET_WM_PID`. Positions are window surface coordinates from
  `Sat::widget_bounds(name)` (`WidgetBounds`); `Bounds::at`, `upper` and
  `lower` pick a point in a widget.
- `move_to`, `press`, `release`, `click`, `wheel` (buttons 4 to 7; GDK
  makes 6 and 7 horizontal scrolling), `key(modifiers, keysym)` (keycodes
  from the server's keyboard map; the pointer must be over the window,
  because the X focus follows it), `key_down` and `key_up` (a modifier
  held during pointer events; the X server puts it into their state),
  `with_keys(modifiers, f)`, `drag(from, to)` (left button) and
  `drag_with(button, from, to)`, which leave the button down.
  `move_into_view(id, view_bounds, point)` moves and then waits until the
  view has stored the pointer there (`PointerPosition`,
  `Sat::wait_pointer_at`, 1.5 pixels tolerance). Use it before an
  automation call that reads the view's stored pointer (`Scroll`); keep
  `move_to` for the sidebar, targets outside a view, and steps that use
  real X events (their position is in the event, and XTEST events stay in
  order).
  `focus_window` and `focus_other_window` set the X input focus (the test
  display has no window manager); `activate_with_press(button)` sets it
  to sat's window and sends the press with no wait in between, as mutter
  does for a click on an inactive window. `focus_sidebar` clicks the row
  of project 1, which takes the keyboard focus from the view. Button
  constants: `LEFT`, `MIDDLE`, `RIGHT`, `WHEEL_UP`, `WHEEL_DOWN`,
  `WHEEL_LEFT`, `WHEEL_RIGHT`, `BACK` (8), `FORWARD` (9); keysyms include
  `SHIFT_L`, `CONTROL_L` and `ALT_L`.
- `popups()` lists the mapped override-redirect windows (GTK's tooltips
  and menus) with their screen rectangle and the number of rectangles of
  their input shape (SHAPE extension; 0: the window takes no pointer
  input). `origin()` is the screen position of sat's window surface.
- Terminal cells: `Sat::cells(id)` reads the bounds of the view
  (`view-ID`) and its cell size once; `Cells::center(col, row)` and
  `Cells::point(col, row, fx, fy)` give window coordinates (also outside
  the grid). A press in the first few pixels of a view goes to the handle
  of the sidebar's paned, which reaches into the view: aim at column 1 or
  later, or drag from right to left to reach column 0.

Pacing rules (no fixed pauses):

- Each XTEST event is followed by an X round trip and `WaitFrames(1)`:
  sat's next frame delivers the input that GDK has read, so sat has
  handled the event when the call returns.
- Anything that comes later is waited for with `Sat::wait_for`:
  `DragState` (dragged row, row under the pointer, drop line), the model
  order (`Projects`), the scroll position (`SidebarScroll`; "stopped" is
  the same value over 5 frames), `FocusedWidget`, `VisibleShell`.
- `Sat::widget_bounds` waits two frames before it reads the bounds: a new
  row or a reorder is laid out in the next frame, and a row that was just
  added has no bounds before it.
- Before a release, wait for the expected `DragState` and one more frame,
  so that the drop target's answer to the last motion reaches the drag
  source.
- Wheel events and autoscroll do not go into the same run of sat: for 1-3
  s after wheel events GTK sets the sidebar's scroll position back each
  frame (M2 survey, section 2).
- When a future case has no state to wait for, a fixed pause is allowed
  only with a comment that says why, and an entry here.

The XTest tests run in parallel with each other (each has its own Xvfb).
Not testable with XTEST: touchpad scrolling (no smooth-scroll events), the
Wayland drag path, and Escape to cancel a drag (an XTest Escape during a
drag did not end it within 30 s in the review of M2 feature 4; cause not
known). These are owner checks.

## Mouse tests

`crates/sat/tests/mouse.rs` (M4 works items 1 to 6 and 9; ADR 0018,
addenda "GUI" and "GUI (M4 feature 2b)") uses real pointer and key events
(XTest). The program is `cat -vT` (`Sat::exec_cat`) after a `printf` that
turns on the mouse modes. `exec_cat` runs `stty` under `exec sh -c`, in
the shell's process group: sat never sees a foreground program end there,
which would switch the modes off. Each check clears the screen with
`FeedOutput`, acts, types a
marker with `SendText` and compares what `cat -v` printed before the
marker (input and reports go through one queue in order, so no wait is
needed for "nothing was reported"). Cases: press and release of each
button in SGR and once in X10, buttons 8 and 9 not reported, a drag in
1002 (one motion per new cell, left and right button), motion without a
button in 1003 and not in 1002, the wheel in four directions (one report
per notch), Ctrl, Alt, Shift+wheel and Ctrl+wheel bits, a release over the
sidebar and outside the window; Shift+drag, double and triple click select
while tracking is on, a Shift press keeps its release, a plain press gets
its release with the Shift bit, Shift+middle pastes PRIMARY; a reported
middle click does not paste, the wheel neither scrolls nor sends arrow
keys (also in the alternate screen with 1007), a reported press and a
wheel step clear the selection, a scrolled-back view selects and scrolls,
tracking switched off again gives sat's mouse; the automation methods
follow the same routing; a shell switch with a button down releases it;
and a hostile flood (`mouse-modes.bin` in a loop while the test clicks,
drags and scrolls) leaves sat, the shell and a second shell working.

Feature 2b cases: the focus click from the sidebar (a drag, a middle and
a right click) and from another X window, in both orders of activation
and press (`activate_with_press`; a press on the inactive window, then
`focus_window`), is not reported, does not select and does not paste, and
the next click is reported; without tracking the focus click selects as
before. The pointer shape (`Sat::pointer_shape`, automation method
`PointerShape`; `Sat::wait_pointer_shape` waits for a shape after real
input) is an arrow with tracking on, an I-beam with it off, while Shift
is down (key and motion), while scrolled back, and after a
reset; bad arguments of `PointerShape`. The switch-off: a foreground
program (`sh -c "printf ...; read line"`: it waits, so that sat sees it
run) turns tracking on and ends; at the prompt the pointer is an I-beam
and a click types nothing. A program that keeps running keeps the mouse
across output and a visibility change; Ctrl+C ends it and the mouse goes
off.

Exit-test gap cases: touchpad amounts add up to whole steps
(`touchpad_amounts_add_up_to_whole_steps`: fractions through `Scroll`,
the remainder dropped on a change of direction); the pixel formats report
what the widget supplies (`the_pixel_formats_report_what_the_widget_supplies`,
mode 1016, a tolerance of 3 device pixels); the mouse goes off when the
foreground program ends in a hidden shell, is killed (`kill -9`) or is
suspended (Ctrl+Z); and a flood of mode changes in one shell leaves the
mouse of another shell alone.

`crates/sat/tests/mouse_vim.rs` (works item 8) runs `vim -u NONE -N` with
`mouse=a` on 200 numbered lines: `ttymouse=sgr`, a click moves the cursor
(`iX` inserts at the clicked cell), a drag starts Visual mode and yanks the
dragged cells, the wheel scrolls three lines per notch both ways, and
after `:q!` the pointer is an I-beam. It prints a message and passes when
`/usr/bin/vim` is missing.

## Link tests

`crates/sat/tests/links.rs` (M5 works items 2 to 6; ADR 0019,
addenda "GUI (M5 feature 3a)" and "3b") clicks links with real pointer and key
events (XTest) and checks the opener records (see "GUI tests"). A check
that clicks open nothing ends with a Ctrl+click on a sentinel link with
its own target, whose record must be the only one. Cases: Ctrl+click on a
plain URL opens it with the fake default handler and keeps the selection
elsewhere; with `link-command` the program gets the exact argument vector
(`%s` in two words; an OSC 8 target with spaces, quotes, `;` and `$( )`
stays one argument), sat's environment (no `TERM`), an activation token,
and no zombie remains; an OSC 8 link opens its target, not its text; a
release outside the link, a drag along the link, and a drag away and
back open nothing and select nothing; plain clicks on a link select as
before; Ctrl+drag and Ctrl+click without a link, and Ctrl with the middle
and right buttons, work as before; the focus click from the sidebar opens
nothing; a program with the mouse (`cat -vT`, modes 1000 and 1003) gets
Ctrl+click with the Ctrl bit, and Shift+Ctrl+click (also a drag) gives it
no report; refused targets (`ssh://x`, `file://otherhost/x`, a target
with U+202E, shown escaped in the log) start nothing, a `file://localhost`
target opens; an `http` link without a handler starts nothing and logs.

Exit-test cases: a `link-command` with a program that does not exist
logs a warning with the program name, and sat goes on (a second click
warns again, selection and shell input work); an unparsable
`link-command` (unclosed quote) gives a config warning with the line
number, and the default opener runs; a `link-command` without `%s` gets
the link as the last argument; a URL that the terminal wrapped opens
whole from its second row; a `mailto:` link opens through the handler
and a local `file:` link through the command.

Feature 3b (works items 4, 5 and 6; ADR 0019, addendum "GUI (M5 feature
3b)") uses the automation methods `LinkHover` and `LinkMenu`
(`Sat::link_hover`, `Sat::wait_link_hover`, `Sat::link_menu`,
`Sat::wait_link_menu`) and `Xtest::popups` and `Xtest::wait_popups`
(GTK's popup windows with their input shape). Cases: Ctrl pressed with the pointer resting on a
link (no motion) gives the spans, the hand pointer and a tooltip on the
screen (an escaped U+200B in its text), the release clears them; Shift
too; motion off the link, to another link, out of the view and back; a
program with the mouse (`cat -vT`, mode 1000): Ctrl alone gives no link,
Ctrl+Shift does, and the keys send nothing; output that inserts and
deletes a line above a resting pointer, and another link at its place;
a screenshot shows underline pixels only in the link's cells, and none
after the release; a target of 2,000 bytes gives a tooltip of 501
characters that wraps and stays on the screen; the tooltip takes no
pointer input and the link under it shows; a right click on a link
opens the menu with both items, "Copy Link" fills the CLIPBOARD with the
target of the press (output changed the screen meanwhile), "Open Link"
opens it through the fake handler, Escape and a click outside close it,
and the focus goes back to the view each time; a right click elsewhere
shows no menu and keeps the selection; with a program that has the
mouse, a right click is reported and Shift+right click opens the menu
with nothing reported (Escape stays in the menu); a refused target
(`ssh://` with U+200B) has an insensitive "Open Link" and copies the raw
target; a second button during a link click cancels it; a hostile OSC 8
stream (`osc8-garbage.bin` in a loop) under a moving pointer with Ctrl,
and right clicks, keep the shown links inside the limits; bad arguments
of `LinkHover` and `LinkMenu`.

## Scroll tests

`crates/sat/tests/scroll.rs` uses `Scroll` and `ScrollPosition`: wheel and
touchpad steps, Shift+PgUp/PgDn by one page, typing back to the bottom,
plain PgUp reaching the program, 12,000 lines keeping at least 10,000, the
alternate screen (arrow keys instead of scrolling), `scrollback-lines = 100`
from the config file limiting the history, output while scrolled
up, and hostile `Scroll` arguments. `ScreenText` and `WaitForText` see the
viewport only: a needle that scrolls out of view within one read is not
seen, and output does not move a viewport that was scrolled up. Wait for
the last line of a long output, or `Scroll` first.

## Clipboard tests

`crates/sat/tests/clipboard.rs` drives the pointer with `MouseClick` and
`MouseDrag` (in cells, through the code of the real pointer events), reads
and sets the GDK clipboards with `ClipboardText` and `SetClipboardText`,
and reads the selection with `SelectionText`; content comes from
`FeedOutput`. Paste tests run `cat -vT` on a terminal set with
`stty -icanon -echo -icrnl -isig`. The 20 MiB paste test writes with
`head -c N > file` on a terminal in line mode: N must be a multiple of the
line length (line mode hands a partial last line to the reader only at
end of file). Bash turns on bracketed paste at its prompt, so tests that
paste into a command wait until the command runs. Golden: `selection`.
The copy notification tests (`Notification`, ADR 0011 addendum) check
the counts for Ctrl+Shift+C, "Copy Link" (in links.rs) and OSC 52 (also
from a hidden shell), no notification for PRIMARY, OSC 52 `p`/`s`, no
selection and `SetClipboardText`, replacement, the timeout (`wait_for`
with the usual deadline), the focus, and a flood of 3000 OSC 52 writes.
The selection-clearing tests type, paste and feed output after a drag and
check `SelectionText`, and that PRIMARY and CLIPBOARD did not change.

Selection autoscroll (M7, ADR 0011 addendum "autoscroll"):
`crates/sat/tests/autoscroll.rs` drags with real pointer events (XTEST),
because the timer runs only for GTK's gesture. The content is `line 001`
to `line 100`, fed on a screen with an empty scrollback (`ESC [ 3 J`).
The tests move the pointer past the edge once and wait for the scroll
position (`ScrollPosition`) and for the timer (`SelectionAutoscroll`,
`Sat::wait_autoscroll`), never for a fixed time: a stopped timer shows that
nothing scrolls any more. Do not press in column 0: its first pixels
belong to the handle of the sidebar, and the press resizes the sidebar.
The last-pixel test makes the view an exact number of rows (`fit_view`)
and puts the pointer on its last pixel row; without sat's 2-pixel zone it
fails. The tick and the edge rules have unit tests in `sat-term`
(`selection.rs`) and `view/pointer.rs`.

## Font size tests

`crates/sat/tests/fontsize.rs`: the font size keys change `FontSize`, the
cell size, `GridSize` and `tput cols`/`tput lines`, not the window size;
other modifier sets do not zoom; bounds hold; the keys do not reach the
program; zoom works in the alternate screen. `just desktop-check` (part
of `just check`) validates the desktop file with `desktop-file-validate`.

## Keyboard tests

`crates/sat/tests/keys.rs` sends keys with `SendKeys` into `cat -vT` on a
terminal set with `stty -icanon -echo -icrnl -isig`; each case types `|`,
the keys and `|`, and looks for `|expected|`. Table-driven tests send many
keys to one sat (Ctrl with punctuation and digits, Alt with digits,
punctuation, Backspace, Enter and arrows, F1-F12) and list every wrong row.
Ctrl+[, Ctrl+i and Ctrl+m send 0x1b, 0x09 and 0x0d as in xterm: sat
overrides the encoder, which sends CSI u for them (fixterms; ADR 0010
addendum). `SetFocus` with
`FeedOutput` of `CSI ? 1004 h` tests focus reports. Xvfb has a US layout:
Croatian letters go through the text fallback of `SendKeys` (ADR 0010).

## Golden screenshots

`crates/sat/tests/render.rs` clears the screen, feeds escape sequences
with `FeedOutput`, takes a `Screenshot` and compares it with
`crates/sat/tests/golden/<name>.png`: a pixel differs when a channel
differs by more than 24 of 255; any differing pixel fails the test and
leaves `<name>.actual.png` in the test directory. A missing golden
writes `<name>.new.png` next to the goldens and fails: the owner
confirms new goldens, then the file is renamed to `<name>.png`.
`SAT_UPDATE_GOLDENS=1` rewrites all goldens (after an intended change;
the owner confirms the new images). Cases: text attributes and colors
(scale 1 and 2), wide characters and emoji, box drawing (scale 1 and 2),
cursor shapes (filled block, bar, underline, hollow block without focus),
a selection, other colors from the config file (`config-colors`).
Images (M9): pi's image (`image-pi`, scale 1 and 2), an image with
transparency over colored text (`image-transparency`), an image below
the text (`image-below-text`: over the cell backgrounds, under the
glyphs), an image below the cell backgrounds (`image-below-background`),
a Unicode placeholder image (`image-placeholder`), a source rectangle,
1:1 and with a cell offset (`image-source-offset`), an image cut at the
right and bottom edges of the grid (`image-cut-edges`). Each also checks
the `Images` report.

Fonts: the harness sets `FONTCONFIG_FILE` to
`crates/sat/tests/fonts/fonts.conf`, which loads only DejaVu Sans Mono
(4 styles, package `fonts-dejavu-mono`), Noto Color Emoji
(`fonts-noto-color-emoji`) and Droid Sans Fallback
(`fonts-droid-fallback`), maps every family to DejaVu Sans Mono, fixes
antialiasing and hinting, and keeps its cache in the test's
`XDG_CACHE_HOME`. It includes fontconfig's bitmap scaling rule
(`fontconfig-config`) for the emoji font. A missing font file fails the
test with the package name. The harness writes an explicit sat config
(`font-family = DejaVu Sans Mono`, `font-size = 11`) to the test's
`$XDG_CONFIG_HOME/sat/config` (`Sat::start_with_config` writes another
text), so the goldens do not depend on GNOME's default font.

Renderer timing: the ignored unit test `snapshot_time_full_rebuild`
(`crates/sat/src/render/mod.rs`) needs a display, and the test harness
starts only sat, so it has no runner now (backlog). The throughput test
measures the renderer end to end.

## Session tests

`crates/sat-term/tests/session.rs` runs `bash --norc --noprofile` with an
explicit environment. The tests need `bash`, `sh`, `tput` and `infocmp`
(ncurses) on `PATH`. Each test waits with `poll` and a 30 s deadline (no
sleeps), ends with exit, EOF and reap, and checks that the process is
gone.

## Activity tests

`crates/sat/tests/activity.rs` (M3, ADR 0017 addendum "GUI") checks the
activity states of the rows through `ShellActivity`. Helpers in
`support/mod.rs`: `Sat::shell_activity`, `Sat::wait_activity`,
`Sat::start_emitter` (a `bash -c` loop that prints each line that it reads,
a program in the foreground) and `Sat::emit` (sends one line). One test
per item:

- A bell and an OSC 777 notification give needs-you; showing the shell
  clears it, and an OSC 9 notification while visible leaves no mark.
- OSC 7501 working, blocked, error and done from a program in the
  foreground; the visible row shows nothing, and a switch from a working
  program shows working at once.
- OSC 9;4 active and error.
- Output in a hidden shell gives working for about 5 s.
- A command that ends while the shell is hidden gives done after 1 s.
- A command that ended while the shell was visible does not give done.
- Priority: needs-you wins over working.
- `ShellActivity` for an unknown shell is `UnknownShell`.
- Focus reports (`CSI O` / `CSI I`) go to a hidden shell that is switched
  away and back.
- The visible shell gets focus reports when the window loses the X focus
  (`Xtest::focus_other_window`, `Xtest::focus_window`). Without a window
  manager these set the X input focus; they do not activate a window as a
  window manager does. `focus_other_window` creates its 1x1 window once.
- An OSC 9;4;3 report without updates shows working at 6 s and ends by
  about 15 s with no new input (the timer is armed for the progress
  deadline).
- A removed report (9;4;0) ends with the output window, not after 15 s.
- A working record ends with its program (done; working does not return).
- The Claude Code fixture (`fixtures/pty/claude-code-trust.bin`, split at
  its OSC 7501 reports into three parts that one `sh -c` job prints with
  1 s pauses) shows needs-you, then not needs-you, then done while the
  program runs.
- A hidden shell that exits with an output window or a done check pending
  leaves no log warning and does not change another hidden shell.
- Hostile streams (`osc7501-garbage`, `osc7501-ids`, `osc9-4-garbage`,
  `bell-flood`) `cat` in a hidden shell give a valid state and leave the
  others alone (the command ends with ESC `\` so that a stream that ends
  inside a string does not swallow the marker).
- Window focus changes send no reports to hidden shells.

Real time passes where a timeout must pass: the 5 s output window, the
1 s debounce, the 15 s progress timeout, and 6 s waits that show that a
record or a progress report outlives the output window. These tests sleep
on purpose (`support::sleep_until`); the rest of the harness does not
(see the module doc of `support/mod.rs`). A freshly started hidden shell
shows working for 5 s (its prompt output): tests that need "no state" wait
for it with `Sat::wait_activity(id, "")`.

## Throughput test

`crates/sat/tests/throughput.rs` checks works item 12 (throughput and
latency, limits in docs/ground-rules.md). It is `#[ignore]`: it needs a
quiet machine and a release build, so `just check` does not run it, and it
must run alone:

    cargo test --release -p sat --test throughput -- --ignored --nocapture --test-threads=1

It writes the deterministic 100 MB corpus (same generator, seed and line
mix as the survey's; `support/corpus.rs`) to `tmp/` under a file name with
the generator version, and reuses a file of the right size. In a 200x60
view with the default test font (DejaVu Sans Mono 11, on a 2560x1440
virtual screen, `Sat::start_on_screen`), `cat corpus` must finish in
3.0 s of shell time with no gap between two draws over 150 ms
(`FrameStats`, ADR 0009; the draw after the last output is not measured).
In a second case Ctrl+C during a flood must bring the shell's next output
into the terminal within 0.5 s. A third case (M2 works item 14) opens a
second shell, hides it, and `cat`s the corpus in it while the visible
shell prints a line every 10 ms: the visible view must have no gap
between draws over 150 ms, and the hidden view must not draw. Works item
12 makes the Ctrl+C limit an owner check on the desktop; the second case
is an extra check under Xvfb. The test prints its numbers. Two cases for
M5 works item 7 use the limits of the first:
`cat_of_the_corpus_with_ctrl_held_over_the_grid_is_fast_and_smooth`
holds Ctrl (XTEST) with the pointer resting on the grid, so that the hover
hit test runs for the changing screen (it first shows a link under the
pointer to prove that the hover is active), and
`cat_of_an_osc8_stream_is_fast_and_smooth` `cat`s a 100 MB stream in which
every word starts a different OSC 8 link (about 1.4 million links;
generated into `tmp/corpus/osc8-v1-<size>.txt` and reused). libghostty-vt
stores at most about 2,000 different links per page and drops the rest
(ADR 0019), so this case measures the parsing of the sequences and full
link tables, not 1.4 million stored links. Three cases for M9 works
item 10 (images): `cat_of_the_corpus_with_an_image_on_the_screen_...`
(pi's image drawn first; the limits of the first case);
`cat_of_100_pi_images_has_no_long_gap` (100 streams in pi's format of
different screenshot-like 1920x1080 PNGs, generated with GDK's PNG
writer into `tmp/corpus/pi-images-v1-1920x1080x100.bin` and reused; no
gap over 150 ms; the last image must be drawn); and
`receiving_and_decoding_a_screenshot_takes_little_main_thread_time`: a
hidden shell `cat`s one 2560x1440 PNG stream (screenshot-like, and one of
random pixels for information) while the visible shell prints a line
every 10 ms. sat logs every PTY read that holds the main thread 10 ms or
more (`RUST_LOG=sat::terminal=debug`); the longest such read and the
longest gap between draws of the visible view must stay within 100 ms.
One case for M10 works item 11, `cat_of_the_corpus_in_a_command_list_...`:
the first program of a project's command list writes the corpus, while sat
checks before each read whether the last program has started (the limits
of the first case).

The limits belong to the machine of the M1 survey (i5-13500). On a slower
one, compare with a build of the commit before the change (in the review
worktree), in turn and with both orders: on an i5-4460 with 4 cores the
corpus takes about 13 s, before M10 too (devlog, 2026-12-29).

Run one with a name filter after `--test-threads=1`, for example
`ctrl_held`, `osc8` or `pi_images`. The
test uses the cairo renderer;
`SAT_TEST_GSK_RENDERER=ngl` selects GTK's GL renderer (ADR 0008
addendum).

## Install check

The exit test runs `just install`, a second `just install` over the
installed files, and `just uninstall` with a temporary home in `tmp/`, so
that the owner's `~/.local` does not change. Keep the dependency cache and
the toolchain of the real home; otherwise `just deps` downloads again and
links `deps/` into the temporary home:

    env HOME=$PWD/tmp/install-test XDG_DATA_HOME=$PWD/tmp/install-test/share \
        SAT_DEPS_CACHE=$HOME/.cache/sat RUSTUP_HOME=$HOME/.rustup \
        CARGO_HOME=$HOME/.cargo PATH=$HOME/.cargo/bin:/usr/bin:/bin just install

Check the modes (755 and 644), that the binary equals
`target/release/sat`, and the `Exec` and `StartupWMClass` lines.

## Flaky tests

A test that fails: run it alone up to 3 times. If it passes and it is in
the list below, the run counts as green. Any other failure is a real
failure until shown otherwise.

Known flaky tests:

- `new_project.rs` `the_button_opens_the_dialog_with_the_name_selected`
  (on the list since 2026-12-11; CI skips it, `ci_skip` in the justfile).
  Failed in the first CI run that got to the tests (4 CPUs): the name was
  `"y"`, not `"xy"`. Fails every time on 1 CPU (`taskset -c 0 cargo test
  -p sat --test new_project`, 6 of 6), passes on 4 (6 of 6). The test
  types `x` and `y` with XTEST right after the dialog opens. GDK receives
  the `x` press (`GDK_DEBUG=events`), but key controllers on the name row
  (capture and bubble phase) do not see it, and the entry gets no text;
  the `y` arrives normally. sat does not make the dialog insensitive or
  delay it. A pause
  of 1 s after the dialog opens, before the X focus moves to the window,
  makes the test pass. So GTK or libadwaita drops a key that arrives while
  the dialog is still opening (the window's size hints change on each
  frame then). The exact cause is not known (roadmap backlog).

Removed from the list: `dnd.rs`
`a_shell_moves_within_its_project_with_a_real_drag` (on the list from
2026-12-09 to 2026-12-10). It timed out three times in full runs, never
alone: the drag had started, but the drop target never saw a motion
(under load the last XTEST motions arrived while GTK was still setting
up the drag on X11). Fixed in the M4 maintenance pass (`drag_over` moves
the pointer by one pixel while the hover is missing); it passed in all
full runs of M5, several under high load.

Removed from the list: `mouse.rs` `touchpad_amounts_add_up_to_whole_steps`
(on the list from 2026-12-10 to 2026-12-13). It failed once in a full run
at a 1-minute load of about 10, never alone (3 of 3): the first wheel
report was `^[[<65;1;1M` instead of `^[[<65;5;3M`, so the view had not
seen the XTEST motion to cell (4, 2) when the `Scroll` call came.
`Xtest::move_to` waits for an X round trip and one frame; the view can get
the motion in a later frame. Fixed in the M6 maintenance pass
(`Xtest::move_into_view` waits until the view has stored the pointer); it
passed in the M6 exit test and in both full runs of M7.

Fixed (never on the list): `mouse.rs`
`a_program_that_keeps_running_keeps_the_mouse` failed in the M9 exit
test's full run and in 3 of 5 runs alone, on a machine under load (the
owner played a game). Two races in the test: `click_at_prompt` waited for
any `|`, and an earlier step had left one on the screen, so it could read
the screen before the shell echoed the new one (it now waits for the `|`
after the marker); and the test typed a command right after Ctrl+C, which
the terminal driver can flush when it handles the interrupt (the test now
waits until the mouse is off, so the shell is back). 10 of 10 runs alone
passed after the fix, under the same load.

Watched (not on the list): `mouse.rs`
`motion_without_a_button_is_reported_in_1003` failed once in a full run
of M9 feature 1 (an implementer's worktree) and passed alone and in the
next full run; the output was not kept. One run in ten of `cargo test -p sat --test
mouse` failed in the M4 exit test, in an implementer's worktree; the
output was not kept and the test is unknown. Not reproduced in 30 later
runs, nor in the full runs and the repeated mouse run of M5. If a mouse
test fails, keep the whole output.

Do not run GUI tests as a background job of a non-interactive shell
(`cargo test ... &` in a script): such a job starts with SIGINT and
SIGQUIT ignored, the ignored state is inherited down to the test's shell,
and `keys.rs` `ctrl_c_interrupts_a_running_command` then fails (Ctrl+C
does not stop `sleep`). Found in the M2 exit test.

Tests that wait for a command to end while its shell is hidden must not
rely on a fixed `sleep` outlasting the switch: opening a second shell
took more than 3 s under load (M4). Let the command wait for a line that
the test sends after the switch (`head -n1 >/dev/null`), as
`activity.rs` `a_failed_command_in_a_hidden_shell_is_an_error` does.
A marker that the test waits for before a switch must not end with a
line break (`printf 'go-%s ' 42`, not `echo`): the terminal driver can
hand over the text and its `\r\n` separately, and a line break that sat
reads after the switch is output of the hidden shell (working).

## Review worktree

The `reviewer` agent builds and runs in a persistent git worktree at
`.claude/worktrees/review` (git-ignored), with its own target directory.
Create it once from the main checkout:

```sh
git worktree add --detach .claude/worktrees/review
```

(`--detach`, because `main` is checked out in the main checkout already.)
Before each review: `git -C .claude/worktrees/review checkout --detach
<base commit>`, then `git reset --hard` and `git clean -fd` there (this
keeps the ignored `target/`), then `just deps` and apply the diff. After
the review, restore the clean state the same way.

Only one review runs in this worktree at a time. The reviewers of the
maintenance pass read code only and do not build.

## Processes

Agents stop only the processes that they started, by PID. Never use
`pkill` or `killall` with a name pattern: the owner's terminals (including
Ghostty and other sat instances) run on the same machine. No polling loops
with `pgrep` and `sleep`. At hand-back, check for leftover processes.

`crates/sat/tests/new_project.rs` (ADR 0016, addendum "The new-project
flow") tests the real "New Project" button (`ActivateWidget` on
`new-project`; the automation method `NewProject` still opens a project
with a shell and no dialog). Cases: no dialog at the first start; the
dialog is open with no shell, the focus in the name entry (`FocusedWidget`
reports the inner `GtkText`), and typing with XTest replaces the selected
name; Return and Save start one shell, shown and focused, in the saved
directory (`pwd` check); Cancel and Escape keep "New Project" in `$HOME`
with one shell; Delete removes the project and starts no shell, a declined
Delete keeps the dialog and a later Cancel starts the shell; the button is
ignored while the dialog is open; the edit button of an existing project
starts no shell; `LiveDialogs` is 0 after each case. Quit with the dialog
open: the process exits and the log shows no shell start. A window close
(not a quit) with the dialog open is not driven: the harness has no way to
send a close request that the window accepts while a dialog is up.

## Project palette tests

`crates/sat/tests/palette.rs` (M8 feature 1; ADR 0009 addendum "The project
palette") drives the palette with real keys and clicks (XTest) and reads it
with `PaletteState` (`Sat::palette`, `Sat::wait_palette`). Unit tests in
`palette.rs` cover the filter (`matching`) and the selection step. GUI
cases: open and close with Ctrl+Shift+O and Escape; rows in sidebar order
with directories; the case-insensitive prefix filter and its order; Enter
with no match does nothing; Up and Down stop at the ends; 200 projects
scroll and the selected row stays in view; Enter and a click on a row open
a shell in that project (`pwd` check), and the next key goes to the new
shell, also when typed right after Enter, and the end of the close
animation does not take the focus back; Tab keeps the focus in the search
field; Escape, the key again and a click outside close it and the keys go
back to the visible shell; the key does nothing while the edit dialog or a
confirmation is open, and other window keys do nothing while the palette is
open; Ctrl+Shift+P reaches the program (as `CSI 112;6 u`, there is no
legacy byte for it) and Ctrl+Shift+O does not; markup, very long names and
no projects. The look on GNOME Wayland is the owner's check.
