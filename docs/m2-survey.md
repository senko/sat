# M2 survey: projects sidebar, drag and drop, hidden terminals, dialog, state

Date: 2026-12-08. Base commit 36a3c8c (main). Spike code on the branch
`spike/m2-sidebar`, commit 8a7a5f2 (not merged; it does not follow all
code conventions; pedantic clippy warnings are not fixed). This file is the
record of the measurements and the proposals; the decisions go into ADRs
and the M2 plan in roadmap.md.

- Machine: as in the M1 survey (i5-13500, Debian 13, GTK 4.18, libadwaita
  1.7, gtk4-rs 0.11.5, libadwaita-rs 0.9.2). Other agents may have used
  the machine at the same time.
- GUI runs: only through the test harness (`crates/sat/tests/support`:
  private Xvfb, private dbus-daemon, cleared environment, private XDG
  directories). XTest events go only to the test's own Xvfb (the harness's
  `-displayfd` display). No new system packages.
- Spike tests: `cargo test -p sat --test m2spike` (9 tests, 1 ignored
  measurement: `cargo test --release -p sat --test m2spike spike_hidden --
  --ignored --nocapture --test-threads=1`), `cargo test -p sat-core --lib
  -- model state`, `cargo test -p sat-term --test session spike_`.

## 1. Sidebar widget: GtkListBox (recommended)

Spike: one flat `GtkListBox` (`crates/sat/src/sidebar.rs`): a header row
per project (name, "+" button, edit button), then one row per shell. Rows
are created once per item and kept; a sort function orders them by their
index in `Model::rows()`, so a reorder is `invalidate_sort()` and keeps
the row widgets, the focus and the selection. Selection mode single; the
selected row is the visible shell; `row-activated` shows the shell.

Results (Xvfb, real input through XTest, see 3):

| Check | Result |
|---|---|
| Click on a shell row shows the shell | works |
| Keyboard: focus on a row, Down, Return | shell 2 shown, focus moves to its terminal view |
| Drag a shell row within its project | works (real GTK drag) |
| Drag a project row (moves with its shells) | works |
| Reorder with 300 rows (last project to the top, debug build, D-Bus round trip included) | worst 20 ms of 10 |

GtkListView with a GtkTreeListModel was not prototyped. Reasons against it
at this size (about 20 projects, 100 shells):

- It needs a GObject subclass for the items, a list item factory with
  setup/bind/unbind, and expanders. Row widgets are recycled, so per-row
  state (title, activity color in M3, drag source data) must be re-bound
  on every bind; the drag source must read the item at drag time.
- A project move is remove + insert in the root `gio::ListStore`; the tree
  model then re-creates the child model of that project (its expanded
  state is lost unless rows auto-expand).
- Its advantage, widget recycling for thousands of rows, does not matter
  here: the ListBox reorder with 300 rows took at most 20 ms.

Recommendation: flat GtkListBox with widget rows. If the owner later wants
collapsible projects, hide the shell rows of a collapsed project with a
filter function (`set_filter_func`), not with nested lists. Nested
ListBoxes (one per project) would split keyboard navigation and selection
over several lists.

## 2. Drag and drop, indicator, autoscroll, scrollbar

Design in the spike:

- Model (`crates/sat-core/src/model.rs`): `Project { id, name, dir,
  shells: Vec<ShellId> }` in a `Vec` in sidebar order. One move operation
  for shells, `Move::Shell { shell, project, index }`: within the project
  now, into another project later without a model change. `plan_drop(model,
  dragged, target_row, half)` turns a drop into a move, or `None` (no
  change, or not allowed). Rules: a shell stays in its project (a drop on
  another project's rows is refused); a shell dropped on its project's
  header goes first; a project dropped on another project's header (upper
  half) goes before it, anywhere else on that project after it. Moving
  shells between projects later is a change in `plan_drop` only. 5 unit
  tests.
- One `GtkDragSource` per row (content: the string "p:ID" or "s:ID"; drag
  icon: a `GtkWidgetPaintable` of the row), one `GtkDropTarget` (type
  string, action MOVE) on the list. Local drags in GTK 4 need no
  serialization.
- Drop indicator: CSS classes `drop-above` / `drop-below` on the row under
  the pointer (`box-shadow: inset 0 ±2px 0 0 @accent_bg_color`). The motion
  handler returns no action (and shows no indicator) when `plan_drop` gives
  `None`, so a refused drop shows the "no drop" cursor. Checked: the class
  follows the half of the row (`s:2 below` / `s:2 above`).
- Autoscroll: on drag motion, the pointer position in the scrolled
  window's coordinates sets a speed (within 40 px of the top or bottom
  edge, up to 900 px/s, faster closer to the edge); a tick callback on the
  scrolled window moves the vertical adjustment; leave, drop and drag end
  stop it. GTK 4.18 has no built-in autoscroll for drops.

Measured (40 projects, sidebar page 644 px, content 1532 px):

| Case | Result |
|---|---|
| Autoscroll through the motion seam, pointer 5 px above the bottom, 0.5 s | adjustment 0 -> 435 px |
| Real XTest drag held 8 px above the bottom, 0.8 s | adjustment 0 -> 606 px |
| 5 wheel steps down (XTest button 5) | 0 -> 373 px |
| Vertical scrollbar with `vscrollbar-policy = external` | not mapped |

`GTK_POLICY_EXTERNAL` gives what product requirement 7 asks: no scrollbar,
and the wheel scrolls. Touchpad scrolling cannot be produced with XTest
(only buttons 4/5, no smooth-scroll valuators): owner check.

Quirk found: for 1-3 s after wheel events (XTest buttons), GTK sets the
adjustment back each frame: a `set_value(100)` read back 0 after 100 ms
and after 1000 ms; after 3000 ms it held. Autoscroll in that time does
nothing. Cause not identified (an adjustment animation or the kinetic
scrolling of GtkScrolledWindow are candidates). Effect for users:
autoscroll may not start right after a wheel scroll; check on the desktop
(owner check). Tests must not check autoscroll within 3 s after wheel
events.

## 3. Testing drag and drop: real drags work under Xvfb with XTest

A real GTK drag can be driven from the test process: `x11rb` (pure Rust,
MIT OR Apache-2.0, no libX11/libxcb; feature `xtest`; a new crate, used
as a dev-dependency only) connects to the harness's Xvfb display (no
auth, as for sat itself) and sends XTest `FakeInput` events.

- Finding sat's window: the root's children with `_NET_WM_PID` = sat's
  PID, mapped, largest. Without a window manager it is at (0, 0).
- Screen position of a row = X window origin (`TranslateCoordinates`) +
  `GtkNative::surface_transform()` (the CSD shadow) +
  `compute_bounds(row, window)`. The spike method `SpikeRowBounds` returns
  the last two.
- Sequence: move to the row, press button 1, 20 motion steps to the
  target, hold with small moves, release; 20 ms pause after each event
  (GTK reads events asynchronously). Works for shell and project drags, a
  click on a row, wheel buttons and key presses (keycode from the server's
  keyboard mapping). The X focus follows the pointer (no window manager):
  move the pointer over the window before key events.
- Stable: the three XTest tests passed in 3 of 3 runs, in parallel with
  each other (about 3.5 s each).

The harness rule "no wait is a sleep" does not fit XTest pacing. Proposal:
pace XTest events with a frame wait (a count of the window's frames: wait
until one more frame is drawn) instead of a fixed 20 ms, or accept the
fixed pause for these tests only.

The seam is still needed (fast, deterministic tests of the drop rules):

- Spike: `Sidebar::drop_at(dragged, y)` (y in list coordinates), called by
  the drop handler and by `SpikeDropAt`; `Sidebar::motion(y)` for the
  indicator and autoscroll, called by the motion handler and by
  `SpikeDragMotion`.
- Problem found: a y-based seam depends on the layout. After a reorder the
  row allocations are stale until the next frame; a second `SpikeDropAt`
  with a y read in the same frame hit the wrong row (`changed = false`).
  A real drag cannot be that fast.
- Proposal: split the seam. `hit_test(y) -> (target row, half)` (the only
  layout-dependent step) and `drop_on(dragged, target, half)` (model
  change, sync, save). The drop handler calls both; an automation method
  `DropRow(dragged, target, half)` calls `drop_on`; the XTest tests cover
  `hit_test` and the GTK plumbing. The pure rules stay in
  `sat_core::model::plan_drop` with unit tests.

Owner checks: the look of the drag icon and the drop indicator, touchpad
scrolling of the sidebar, and drag and drop on Wayland (the tests use
GDK's X11 backend; the Wayland data-device path is not tested).

## 4. Hidden terminals: GtkStack of views (recommended)

Spike: a `GtkStack` (`hhomogeneous` and `vhomogeneous` false, so it
measures only the visible child) with one `TerminalView` per shell, plus
an `AdwStatusPage` "No shell" when no shell exists. Each view keeps its
own state (font size per terminal, selection gesture, input method, scroll
remainder, row cache), which the M1 code already keeps in the view. One
view with swapped sessions would have to move that state into `Terminal`
or reset it on every switch.

Memory per terminal, `Screen` only (`spike-mem`, release, RSS delta per
screen, default scrollback 10,000 lines):

| Grid | Content | Per terminal |
|---|---|---|
| 200x60 | empty | 55 KiB |
| 80x24 | empty | 52 KiB |
| 200x60 | 10,060 lines, plain ASCII | 15.8 MiB |
| 200x60 | 10,060 lines, truecolor + bold every 10 cells | 17.3 MiB |
| 200x60 | 10,060 lines, CJK (wide) | 15.8 MiB |
| 200x60 | 40,000 lines, styled (at the cap: 11,008 rows kept) | 22.1 MiB |
| 80x24 | 10,024 lines, plain | 6.5 MiB |

Whole sat process (release, Xvfb, cairo): 1 shell 174 MB RSS (GTK, fonts,
renderer); 20 idle shells: +6-8 MB (315-435 KiB per shell with its view);
after one shell printed the 100 MB corpus: +25-28 MB (its full
scrollback). Worst case, 100 shells at 200 columns with full scrollback:
about 1.6-2.2 GB.

Hidden flood (release, 3 runs): shell 2 hidden runs `cat` of the 100 MB
corpus; shell 1 visible (200x60) prints a line every 10 ms.

| Measurement | Runs |
|---|---|
| `cat` time of the hidden shell | 0.614, 0.610, 0.612 s |
| Visible view: longest gap between draws | 17.3, 17.8, 17.6 ms (36-37 frames in 0.6 s) |
| Hidden view: draws | 0 |
| Echo round trip in the visible shell during a 300 MB hidden flood, worst of 10 | 6.3, 5.8, 5.7 ms |
| Comparison: visible flood (M1 throughput test, spike branch) | 1.105 s, longest gap 23 ms |

A hidden view is not mapped: `queue_draw` does nothing and it never
snapshots. The flood costs only PTY reads and parsing (163 MB/s on the
main thread while the visible view draws at 60 Hz).

Finding: a hidden view gets no size allocation. Its terminal keeps its
last grid until it is shown: after a window resize, the visible shell had
72x24 and the hidden one still 80x24; it got 72x24 when shown. A shell
that is created and hidden before the first layout runs at the initial
80x24. Programs in hidden shells (for example Claude Code) lay out for the
old size and redraw on SIGWINCH when shown. Option: on each size change of
the pane, resize all terminals to the pane's grid (the grid must then be
computed outside the view, per font size, because the font size is per
terminal). Owner question 1.

## 5. Project edit dialog

Spike (`crates/sat/src/dialog.rs`): `AdwDialog` ("Edit Project", width
420) with an `AdwToolbarView`, a header bar with Cancel and Save (window
buttons off), an `AdwPreferencesGroup` with two `AdwEntryRow`s (name;
start directory with a folder button suffix), and a destructive "Delete
Project" button, insensitive while the project has shells. Delete asks
with an `AdwAlertDialog` (Cancel / Delete; Delete destructive; default and
close response Cancel). `AdwPreferencesDialog` was not used: it brings
pages, search and live-apply conventions that a two-field form does not
need.

- The `AdwDialog` is presented inside the main window (no new toplevel)
  at this window size.
- `GtkFileDialog.select_folder` with `GDK_DEBUG=no-portals`: GTK falls
  back to the in-process `GtkFileChooserDialog` (a toplevel "Start
  Directory" appeared); the log has no portal lines. So it works without
  portals; on the desktop it uses the portal (GNOME's file chooser). The
  tests do not drive the chooser's own UI: its result goes into the
  directory entry, and tests set that entry. Owner check: choosing a
  folder on the desktop.
- Tests fill and confirm the dialog through the widget tree: each widget
  that a test touches has a widget name (`project-name`, `project-dir`,
  `choose-folder`, `delete-project`, `dialog-save`, `dialog-cancel`).
  Generic automation methods find a widget by name in all toplevels (or a
  button by its label, for the alert's response buttons, which have no
  names) and act as the user does: `set_text` on an editable,
  `emit_clicked` on a sensitive button (an insensitive one is an error, so
  "Delete is refused while shells run" is testable). Checked: rename + new
  directory + Save updates the model and the state file, and a new shell
  starts in the directory; Delete of a project without shells goes
  through the alert and updates the state file. Recommendation: two
  generic methods (`ActivateWidget(name)`, `SetWidgetText(name, text)`)
  plus a `Widgets()` dump for failure messages, instead of one method per
  dialog field. Widget actions (`gtk_widget_activate_action`) would need
  an action for every button and still a D-Bus method to trigger them.

## 6. Saved state: serde + serde_json (recommended)

Spike (`crates/sat-core/src/state.rs`): `{"version":1,"projects":[{"id",
"name","dir"}]}`, pretty-printed.

- Licenses: `cargo deny` passes. New crates: serde, serde_core,
  serde_derive, serde_json, itoa (MIT OR Apache-2.0), memchr (Unlicense OR
  MIT), zmij (MIT; serde_json 1.0.157 uses it for floats). proc-macro2,
  quote and syn are already in the tree (thiserror).
  `THIRD_PARTY_NOTICES.md` needs the new crates.
- Read: at most 1 MiB (larger: rejected); `serde_json::from_slice`
  (recursion limit 128: deep nesting is an error, not a stack overflow);
  version check; at most 1000 projects; duplicate IDs dropped with a
  warning; unknown fields ignored (forward compatible); control characters
  removed from names; names capped at 200 characters. A file that cannot
  be used is renamed to `state.json.bad` (replacing an older one) and sat
  starts empty with a `warn!`; never a panic. Tested: empty, binary
  garbage, truncated, wrong types, negative ID, 1e400, other version,
  100,000 nested arrays, invalid UTF-8, a 2 MiB file; duplicate IDs and
  control characters; GUI tests: corrupt file -> backup kept, fresh start;
  saved projects come back in order without shells; a project whose
  directory is gone starts its shell in `$HOME`.
- Write: `state.json.tmp` in the same directory, `write_all`, `fsync`,
  `rename` over `state.json`, `fsync` of the directory. A stale temp file
  does not matter. Written after every change (reorder, rename, new,
  delete); about 100 bytes per project.
- Problems found: (a) serde refuses a `PathBuf` that is not UTF-8, so one
  such directory makes the whole save fail. Store the directory as a
  string and refuse non-UTF-8 paths in the dialog (the entry is UTF-8;
  `GtkFileDialog` can return other paths). (b) The loader removes only Cc
  control characters; a name with U+202E (bidi override) loads as is. Use
  the same filter as for titles (`terminal::is_hidden_or_control`).
- A hand-written format would need its own escaping for names and paths
  (tabs, newlines, quotes), its own parser and its own hostile-input
  surface (estimate: 150 lines). JSON is also readable for the owner.

## 7. Close a shell while a program runs: possible with tcgetpgrp

`Session::foreground_job()` (spike, sat-term): `rustix::termios::tcgetpgrp`
on the PTY master returns the foreground process group of the terminal;
at the prompt it equals the shell's PID (the shell is the session leader
and its own group). The name comes from `/proc/<pgid>/comm`. Needs the
rustix feature `termios`. Test with `bash --norc --noprofile` on a PTY:

| Shell state | Result |
|---|---|
| At the prompt | `None` |
| `sleep 30` running | `(pgid, "sleep")`, pgid != shell PID |
| `sleep 30 \| cat` | the pipeline's group, leader "sleep" |
| After Ctrl+C | `None` again |
| `sleep 30 &` (background) | `None` |
| `exec sleep 30` (program replaced the shell) | `None` (same group as the shell) |

Also through the GUI (`SpikeForegroundJob`). Limits: a program started
with `exec`, a loop in the shell itself (`while :; do :; done`) and shells
without job control look idle; `ssh`, `sudo` or `vim` show under their
own name. Enough for "A program is running (sleep). Close anyway?" (GNOME
Terminal asks in this case).

## Other findings (backlog candidates)

- A window size set right after the start, when the window has no
  terminal (projects restored without shells), was sometimes lost; the
  spike test sets it until it holds. Check whether `set_default_size`
  before the first map races with the initial size.
- M1 works item 11 ("the window closes when the shell exits") changes in
  M2 (ground rules: the tab closes, the project stays); `tests/gui.rs`
  must change with it. The spike shows the last shell of the same project
  after a shell exits, else any shell, else the "No shell" page.
- The automation interface needs: a mutable shell list (the spike uses
  `Rc<RefCell<Vec<TerminalView>>>`), project methods, a shell-exited
  signal (backlog), the visible shell and the focus.
- Keyboard access to the "+" and edit buttons inside a project row (Tab
  inside the list) was not checked. Alternatives: keyboard shortcuts, a
  context menu.

## Proposals for the plan (ordered)

1. Model and saved state in sat-core (serde; ADR for the format and the
   dependency; state files in the hostile-input set).
2. Sidebar ListBox + GtkStack + new project / new shell / shell exit (the
   window stays); automation methods for projects and shells.
3. Drag and drop reorder with indicator and autoscroll; the split seam;
   XTest tests (x11rb dev-dependency, ADR 0004 check, harness helper).
4. Project edit dialog (name, directory, delete with confirmation);
   generic widget automation methods.
5. Close-shell confirmation with `foreground_job` (if the owner wants it).
6. Exit test, maintenance pass.

## Questions for the owner, and the answers

1. Hidden shells: resize them when the pane changes, or when they are
   shown? Plan: when they are shown (GtkStack behaviour; a hidden view has
   no size). Works item 14 states it for the owner to confirm.
2. Memory: 10,000 lines of scrollback per shell (6.5 MiB at 80 columns,
   16-22 MiB at 200 columns when full). The default stays;
   `scrollback-lines` changes it.
3. Closing a shell while a program runs: owner decision (ground rules,
   M2): ask only when a program other than the shell is in the
   foreground. A close button on the row and Ctrl+Shift+W close a shell.
   Closing the window asks whenever a shell is open.
4. First start: owner decision: sat never opens a shell at start; the
   first run has one empty "New Project".
5. Edit dialog: explicit Save and Cancel (works item 5).
6. A shell dropped on another project: refused (works item 10).
7. Collapsible projects: not in M2.

## Sources for docs/credits.md

- GTK 4 API documentation: GtkListBox (sort function, `row_at_y`),
  GtkDragSource, GtkDropTarget, GtkScrolledWindow (`GTK_POLICY_EXTERNAL`),
  GtkStack, GtkFileDialog, GtkNative (`surface_transform`).
- libadwaita documentation: AdwDialog, AdwAlertDialog, AdwEntryRow,
  AdwToolbarView, AdwStatusPage; the GNOME HIG pattern for destructive
  confirmations.
- The X11 XTEST extension protocol and the x11rb documentation (test
  input); EWMH `_NET_WM_PID`.
- POSIX `tcgetpgrp(3)` and job control (foreground process groups).
- GNOME Terminal's behaviour (it asks before it closes a tab with a
  running program), as a product idea; no code read.
- No code from other terminals or projects was read for this spike.

## Code pointers (branch spike/m2-sidebar)

- `crates/sat-core/src/model.rs`: `Model`, `Row`, `Move`, `plan_drop`.
- `crates/sat-core/src/state.rs`: `load`, `save`, hostile cases.
- `crates/sat-term/src/session.rs`: `Session::foreground_job`;
  `crates/sat-term/tests/session.rs`: `spike_foreground_job_*`.
- `crates/sat-term/src/bin/spike-mem.rs`: memory per screen
  (`spike-mem <count> <cols> <rows> <lines> <plain|styled|cjk>`).
- `crates/sat/src/sidebar.rs`: ListBox, DnD, indicator CSS, autoscroll.
- `crates/sat/src/app.rs`: projects, shells, GtkStack, state saving.
- `crates/sat/src/dialog.rs`: dialog, widget lookup, `click`, `set_text`.
- `crates/sat/src/spike_automation.rs`: `Spike*` D-Bus methods.
- `crates/sat/tests/m2spike.rs`: the GUI spike tests; `X` (XTest helper).
- `crates/sat/tests/support/mod.rs`: `start_with_files` (files in HOME
  before the start, for state files), `pid()`, `display_name()`.

## Checks

`just check` was not run (spike branch, not merged). `cargo deny` passes
with the new crates. The spike tests above pass; the M1 throughput test
passes on the spike branch (1.105 s, 23 ms gap). `tests/gui.rs` "window
closes when the shell exits" is expected to fail on the branch (not run).
No processes were left running.
