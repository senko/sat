# Development log

Newest entries first. One entry per commit or working session: what
changed, why, and what is next.

## 2026-12-31: M10 accepted

- The owner confirmed the project command (works item 12) and accepted
  M10. No details reported. T10 is done; M10 is closed.
- Open: the throughput limits were not checked for M10 on the i5-13500
  that they belong to (entry below). In the backlog: the slow output of a
  visible tab on the i5-4460.
- Next: the owner chooses the next target.

## 2026-12-29: M10 feature 2, maintenance pass and exit test

One read-only reviewer went through the M10 diff (d7bfa57..effd04a),
mapped the works list to its tests and read the code that was written
after the code review of feature 1.

- Bug fixed: a notice that opened when another notice or a dialog closed
  took input at once when its tab was then in the pane, so a double Return
  closed it unread. Now a notice ignores input for its first second unless
  it comes at once over the tab in the pane (ADR 0014). The new test fails
  without the fix.
- The message about a command that did not start names the reason first
  ("Command not started, no such directory: ..."): it has one line, and a
  long directory is cut at its end.
- Two limits documented in ADR 0014, not fixed: a last program that prints
  nothing leaves the mouse reporting of an earlier one on until a tab
  switch; a directory that the state file loader clears means `$HOME`,
  also for a command.
- Maintenance: `App::new_shell` shows no message while it holds the model
  (`App::check_command_dir`); `Sat::row_label` replaces two copies in the
  tests; architecture.md, ADR 0009 and comments name the new functions and
  the `toast` module.
- Tests for works items without one: a function and `PATH` of
  `~/.bashrc`, a full-screen program (item 4); a tab whose project lost
  its command (item 5); Escape closes the notice (item 7); a close of a
  command that is an idle shell (item 8).
- Throughput (works item 11), release, Xvfb, cairo. These runs were on
  another machine than all earlier ones: an i5-4460 with 4 cores and
  16 GB, not the i5-13500 of the M1 survey. The limit of 3.0 s does not
  hold there, before M10 either, so the runs are a comparison:

| 100 MB corpus | Runs | Longest gap |
|---|---|---|
| d7bfa57 (before M10) | 12.6, 13.0, 12.5, 12.9 s | 50 ms |
| effd04a (feature 1) | 12.2, 13.5, 13.7, 13.3, 13.2 s | 103 ms |
| This commit | 12.9, 12.2 s | 51 ms |
| This commit, in a command list (new case) | 13.7, 13.1 s | 64 ms |

- M10 does not change the corpus time beyond the differences between
  builds. A command list costs about 7 % (one `/proc` read for each read
  of the PTY). All gaps are within the limit of 150 ms. The case with Ctrl
  held took 24.3 s and the OSC 8 stream 6.5 s (one run each on effd04a).
  The limits themselves were not checked for M10: that needs the
  i5-13500.
- Found: on this machine the visible corpus takes ten times as long as
  the hidden one (12 s and 1.2 s). Backlog.
- All check steps pass on the final code: 834 tests, no failure (three
  parallel lanes).
- Next: the owner check (works item 12) and the acceptance of M10.

## 2026-12-29: M10 feature 1, project command

The owner asked for a command per project that runs instead of the default
shell (for example ssh). New target T10 and milestone M10; the owner
confirmed the works list with one change: a dialog after a command that
ended in less than 5 seconds, not a tab that stays open (ground rules,
"Decisions for M10").

- `sat-core`: `Project::command`, `text::clean_command`, the optional
  state field `command` (version stays 1), two hostile state files.
- `sat-term`: `SessionOptions::run_in_shell` starts
  `<shell> -i -c <command>`; `Session::child_name`. Measured with bash
  5.2: an alias of `~/.bashrc` needs `-i`; bash replaces itself with the
  command, so `foreground_job` finds no job.
- `sat`: the entry "Command" in the edit dialog; the close question always
  comes for a command; `app/command_end.rs` shows the notice and queues
  it behind an open dialog. `Terminal` reports the exit status and the
  run time (`Ended`); for a command it waits up to 1 s for the status
  when the PTY closes first.
- `App::ask` and the notice share `App::show_alert`.
- The review found two bugs, both fixed: the notice could stand over
  another tab, so that the output of the ended one was not visible; and in
  a list (`a && b`) the end of `a` counted as "back at the prompt", which
  switched the mouse off for `b` (and showed "done" in a hidden tab).
- The owner tried it and asked for two text changes: the entry is called
  "Command (default: shell)", and the notice has the command on a line of
  its own ("The process", the command, "ended in ...").
- A second review (`/code-review`, at the owner's request) found six more
  problems, all reproduced. Five are fixed: a command ran in the home
  directory when the project's directory did not exist (now it does not
  start, and a message says so); a Return typed for another tab closed the
  notice unread (now the notice ignores input for its first second in that
  case); without animations the notice came between the palette and its new
  tab; a shell at the end of a list (`ssh host; bash`) kept the mouse mode
  of the program before it; a script as `$SHELL` made sat think that the
  shell had replaced itself. The sixth is a documented limit: Ctrl+Z in a
  pipeline or in a program that is not the last of a list (ADR 0007).
- The toast code moved from `clipboard.rs` to `toast.rs`.
- Tests: `tests/project_command.rs` (17 GUI tests), five session tests,
  unit tests. Checked on pictures of the window: the message of a refused
  ssh connection is readable behind the notice.
- All check steps pass on the final code: 832 tests, no failure. They ran
  in three parallel lanes (67 s).
- Next: exit test and maintenance pass of M10, then the owner check.

## 2026-12-21: M9 accepted

- The owner ran the build of eaa1dd6 on the GNOME Wayland desktop and
  confirmed works items 1 (pi with real images) and 4 (fractional
  scaling). No details reported.
- The owner accepted M9. T9 is done; M9 is closed.
- Open in the backlog: the temporary-file medium (libghostty-vt opens
  the file with a blocking `open()`, so a FIFO freezes sat); report it
  upstream.
- Next: the owner chooses the next target.

## 2026-12-21: M9 exit test, throughput runs

Works item 10 and the M1 to M8 throughput limits (works item 14), on
f4beceb plus the test fix below, release, Xvfb, cairo renderer, three
runs:

| Case (limit: 3.0 s, gap 150 ms) | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| 100 MB corpus | 1.63 s, 34 ms | 1.40 s, 33 ms | 1.41 s, 33 ms |
| Corpus, image on the screen | 1.76 s, 50 ms | 1.49 s, 34 ms | 1.31 s, 34 ms |
| Corpus, Ctrl held over a link | 1.55 s, 33 ms | 1.61 s, 19 ms | 1.23 s, 33 ms |
| 100 MB OSC 8 stream | 1.72 s, 18 ms | 1.47 s, 18 ms | 1.40 s, 19 ms |
| 100 pi images, 1920x1080 (gap only) | 0.69 s, 47 ms | 0.58 s, 40 ms | 0.62 s, 48 ms |

- 2560x1440 PNG in a hidden shell (limit: 100 ms for the longest read
  and for the longest gap of the visible view): screenshot-like, longest
  read under 10, 13.3 and 10.6 ms, gap 16.1, 16.4 and 16.0 ms; random
  pixels (information), read 32.3, 34.7 and 35.0 ms, gap 38.8, 41.0 and
  45.6 ms. The same screenshot in the visible shell: gap 13.9, 12.0 and
  17.4 ms.
- Hidden flood: visible view longest gap 18.6, 18.4 and 19.0 ms; hidden
  view 0 frames. Ctrl+C to the next output: 0.60 to 0.66 ms.
- The corpus times are higher than in M8 (1.07 to 1.10 s). A Rust build
  of another project ran on the machine during these runs. The first
  run of the day, without it, gave 1.12 s for the corpus and 1.18 s with
  an image on the screen. The implementer's A/B run of M9 feature 2 (same
  machine, same load before and after) gave 1.47 s before and 1.50 s
  after. M9 does not change the corpus time.
- Test fix: the first run failed in
  `receiving_and_decoding_a_screenshot_takes_little_main_thread_time`,
  "the visible view did not draw". The screenshot stream is 30 KB: on a
  quiet machine the hidden shell's `cat` ends before the visible view
  draws again, and the measurement window ended with the text. The test
  now waits for the next draw of the visible view after the text, so the
  gap always includes the read. Not a fault in sat.
- `just check` on the final code: 804 tests pass, no failure.
- Next: the owner check (pi with real images on the desktop, fractional
  scaling), then M9 acceptance.

## 2026-12-20: M9 maintenance pass and exit-test gaps

Two read-only reviewers went through the M9 diff (c1f947b..bea0192), one
for sat-term and sat-core, one for the sat crate, and mapped the works
list to its tests. No bugs. One implementer made the changes.

- Behaviour change (works item 6): a selection across a placeholder image
  copied U+10EEEE and its row and column marks into the clipboard (found
  by the new test). `Screen::selected_text` and `Screen::plain_text` now
  give one space per placeholder cell, as the frame draws it (ADR 0021
  addendum). The table of marks is the protocol's list of 297 diacritics;
  the orchestrator checked it code point by code point against kitty's
  `rowcolumn-diacritics.txt`.
- Maintenance: one base64 helper per test crate (there were four copies),
  `fixture()` in sat-term's test helpers, `write_atomic` in the sat test
  support (three copies of "write `.partial`, then rename"), the view's
  `dispose` stops the animation timer (ADR 0014 addendum "Lifetimes"), a
  flood test renamed to what it checks, doc fixes (architecture.md,
  ADR 0006, the image module doc, a fixtures README).
- New tests for works items that had none: `a=c` frame composition and
  `a=q` with PNG and garbage (item 2); the cursor and the link underline
  over an image (item 3); ED 2 and a reset in the GUI (item 5); a drag
  across a placeholder image (item 6); the drawn pixels change between
  animation frames (item 7); the stored pixels after an image flood stay
  within the limit (item 12).
- Review of the changes: no bugs. The animation pixel test polled with a
  fixed 20 ms sleep; it now waits for the next frame of the window.
- The full run failed once, in the M4 test `mouse.rs`
  `a_program_that_keeps_running_keeps_the_mouse` (3 of 5 runs alone
  failed, with the machine under load). Two races in the test, not in
  sat: it waited for a `|` that an earlier step had left on the screen,
  and it typed a command right after Ctrl+C, which the terminal driver
  can flush. Fixed in the test; 10 of 10 runs passed under the same load
  (docs/testing.md, "Flaky tests").
- `gray` and `gray+alpha` pixel formats cannot come from a stream in
  libghostty-vt 1.0.2 (it takes `f=24`, `f=32`, `f=100`); they stay, with
  a comment.
- Open: the throughput runs of works item 10 (release, Xvfb, CPU only).
  The owner is using the machine; the runs wait until it is quiet.
- Next: the throughput runs, then the owner check (pi on the desktop,
  fractional scaling).

## 2026-12-20: M9 feature 2, images in the renderer

sat now draws the images that programs send. Design: ADR 0021 addendum
"GUI", ADR 0006 and ADR 0009 addenda.

- Layers: each cached row is two nodes (backgrounds; text and
  decorations), so that a frame draws the default background, images
  below backgrounds, row backgrounds, images below text, row text, images
  above text, the link underline, the cursor and the preedit. The cache
  rules are unchanged.
- Textures (`render/image.rs`): one cache per view, keyed by image ID and
  generation, GDK memory textures in the four pixel formats with checked
  sizes. Only images that reach the grid get a texture; a frame drops the
  textures that it did not draw, and an unmap drops all of them. The
  texture is scaled so that the source rectangle lands on the destination
  (linear filter) and clipped to the destination and the grid; geometry
  in 64-bit integers; a placement whose scaled texture would reach beyond
  ±4,000,000 device pixels is skipped (cairo's fixed-point limit).
- Animation: the draw ticks the screen's animations; one GLib timeout per
  view queues the next frame (at least 8 ms later); none while nothing
  plays or the view is unmapped.
- New automation method `Images` (drawn images with their clipped
  rectangles, the texture count, the animation timer). `terminal.rs` logs
  PTY reads of 10 ms or more at debug level (the decode measurement
  reads it).
- Tests: unit tests for geometry and textures; 14 GUI tests in
  `tests/images.rs` (pi's streams and scenario, scrolling and the
  scrollback, font size and resize, the alternate screen with vim, hidden
  shells, redraws without text changes, layers, the animation timer,
  hostile streams in a visible and a hidden shell, limit 0); 8 goldens
  that the owner confirmed (pi's image at scale 1 and 2, transparency,
  below text, below backgrounds, placeholders, source rectangle and
  offset, cut at the edges).
- Throughput (release, Xvfb, cairo; measured by the implementer while
  the machine was under load, 4 runs each): corpus 1.47 s mean before,
  1.50 s after, gaps 33-50 ms; corpus with pi's image on the screen
  1.41 s; 100 pi streams of 1920×1080 PNGs 0.55-0.62 s, longest gap
  46 ms; one 2560×1440 PNG: no read of 10 ms or more for screenshot-like
  content, 34.8 ms for noise (limit 100 ms). The exit test measures again
  on a quiet machine.
- Review: no bugs. Two robustness fixes: a frame that cannot be read now
  drops the textures (it draws no image), and a frame skipped because the
  terminal was busy re-arms the timer, so an animation does not stop.
  New backlog items: an animation frame is a full copy and a new texture;
  double-line box drawing hides an image below the text in its inner gap.
- Next: M9 item 3, exit test and maintenance pass.

## 2026-12-20: M9 feature 1, images in sat-term

`sat-term` now stores, lists and decodes kitty graphics images; the
renderer (feature 2) does not draw them yet. Design: ADR 0021.

- PNG: the bindings' `png` feature and `RustPngDecoder` (10 new MIT or
  Apache-2.0 crates, `THIRD_PARTY_NOTICES.md`). The bindings accept the
  decoder only before any other libghostty-vt call, so `sat_term::init()`
  runs first in `main` and in every sat-term constructor that creates an
  engine object. A wrapper refuses a PNG from its header when its RGBA
  pixels cannot fit in the storage limit: a 130 KB PNG that claims
  10,000×10,000 pixels otherwise cost about 0.9 s of `feed`.
- `image-storage-limit` (bytes, default 32,000,000, 0 turns images off) in
  the config file, `config.md` and `config.example`. File, temporary file
  and shared memory transfer are off.
- `Frame::images`: the placements to draw (image ID and generation,
  layer, z, cell, offset, size, source rectangle), read only when the
  engine's placement generation changes, in drawing order, at most 1,024.
  `Screen::image_pixels` copies the pixels of one image;
  `Screen::tick_animation` takes the caller's `Instant`. `needs_redraw`
  reports image changes. Cells of placeholder images (U+10EEEE) have no
  text.
- Fixtures: `tools/make-image-fixtures.mjs` imports pi's own encoder
  (pi-tui 1.10.0) and writes `fixtures/pty/pi-image.bin` and a scenario
  of seven streams (show, re-place, crop, delete); the reviewer
  regenerated them byte for byte. 12 new hostile files
  (`fixtures/hostile/pty/kitty-*.bin`).
- Tests: 44 in `crates/sat-term/tests/images.rs` (every protocol item of
  works item 2, pi's streams, scrolling, scrollback, resize, the
  alternate screen, clear and reset, the limit, the media, placeholders,
  animation), 3 new hostile tests in `terminal.rs`, unit tests.
- Engine behaviour pinned in tests: with limit 0 the engine sends no reply
  at all, so a detection query gets no answer; ED 2 and a reset delete
  placements, ED 3 does not; a new transmission of an image ID drops the
  old placements.
- Review: no bugs; two test fixes. An always-true assertion is removed,
  and the PNG bomb test no longer has a time limit (a unit test checks the
  header rule instead). While writing that unit test, the orchestrator
  found that the header check multiplied width × height × 4 without an
  overflow check (sizes near 2^32 wrapped in release builds); it is now
  checked. The engine's own limit had still applied.
- Open: an `o=z` zlib bomb of 100 MB costs about 80 ms before the engine
  refuses it; above 1,024 placements, which ones are left out is not
  defined.
- Next: M9 feature 2, images in the renderer.

## 2026-12-20: M9 survey, plan and works list

The owner asked for the kitty graphics protocol, so that pi and other
programs show images. New target T9 and milestone M9. Record:
[m9-survey.md](m9-survey.md).

- libghostty-vt 1.0.2 implements the whole protocol and lists what to
  draw; sat adds a PNG decoder (the bindings' `RustPngDecoder`, feature
  `png`), a storage limit, and the drawing in three layers.
- pi 1.10.0 already sends images to sat (it detects `xterm-ghostty`);
  today sat stores none and draws none.
- Two spikes (code in the git-ignored `tmp/m9/`): pi's bytes from pi's own
  encoder are stored and listed as expected once a decoder is installed;
  a 2560×1440 screenshot is over the default 10 MB limit; the temporary
  file medium blocks on a FIFO, which would freeze sat's main thread.
- The owner chose a 32 MB limit per screen (`image-storage-limit`), the
  stream only (after the FIFO finding), animation in M9, and fixtures from
  pi's encoder instead of a recording of a real pi session (ground rules,
  "Decisions for M9").
- Plan and works list in the roadmap; the owner confirmed the works list.
  The backlog item "Kitty graphics (images) in the renderer" is replaced
  by the M9 plan; a new backlog item keeps the temporary file medium.
- Next: M9 feature 1, images in `sat-term`.

## 2026-12-13: M8 accepted

- The owner accepted M8. T8 is done; M8 is closed.
- Next: the owner chooses the next target.

## 2026-12-13: M8 exit test and maintenance pass

A light version, as in M6 and M7: the whole codebase was reviewed at the
end of M5, and the palette is not on the output path.

- Works items 1 to 8: the unit tests and `tests/palette.rs`; they passed
  in the full run of ef2396e (710 tests). Item 10 passed at the owner
  check (entry below).
- Works item 9 (M1 to M7 still hold): the full run, and the throughput
  cases on ef2396e, release, Xvfb:

| Case (limit: 3.0 s, gap 150 ms) | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| 100 MB corpus | 1.10 s, 34 ms | 1.10 s, 33 ms | 1.07 s, 33 ms |
| Corpus, Ctrl held over a link | 1.12 s, 33 ms | 1.17 s, 34 ms | 1.17 s, 33 ms |
| 100 MB OSC 8 stream | 1.23 s, 19 ms | 1.25 s, 18 ms | 1.25 s, 18 ms |

- Hidden flood: visible view longest gap 17.5, 18.6 and 18.5 ms, 35
  frames; hidden view 0 frames. Ctrl+C to the next output: 0.62 to
  0.71 ms. All as in M7.
- Maintenance pass (the orchestrator read the M8 diff; no sub-agent):
  the doc comment of `App::dialog_open` now names the palette. The README
  (the new-shell line and the key table) and a new ADR 0010 addendum list
  Ctrl+Shift+O. No dead code or duplication found.
- `just check` on the final code: 710 tests pass, no failure.
- Next: the owner accepts M8 (T8).

## 2026-12-13: M8 owner check

- The owner ran the build of ef2396e on the GNOME Wayland desktop and
  confirmed works item 10: the palette looks good. No details reported.

## 2026-12-13: M8 feature 1, project palette

The owner asked for a key to open a shell in any project. New target T8
and milestone M8; the owner chose a palette over number keys per project,
and confirmed the works list (ground rules, "Decisions for M8").

- Survey: GTK 4.18 and libadwaita 1.7 have no palette widget; Ghostty
  builds its GTK command palette from standard parts. Ctrl+Shift+O is
  free in sat; Ctrl+Shift+P stays free for a command palette (Ghostty's
  key). Details in the roadmap, "M8: T8, project palette".
- `palette.rs`: an `AdwDialog` with a `GtkSearchEntry` in the header bar
  and a `GtkListBox` in a scrolled window. The list shows the projects in
  sidebar order whose name starts with the search text, ignoring case
  (`matching`); the first row is selected. Up and Down move the
  selection and keep it in view. Enter or a click on a row opens a shell
  in the project, with the keyboard focus. Escape, the key again and a
  click outside close it; the focus goes back to the visible shell. While
  it is open, the other window keys do nothing.
- GTK findings: while an `AdwDialog` is open, the window's key controller
  gets no keys, so a key controller on the dialog handles the palette's
  keys. libadwaita 1.7 does not close a floating dialog on a click outside
  it; the palette does that itself. Ctrl+Shift+P reaches programs as
  `CSI 112;6 u` (no legacy byte exists for Ctrl+Shift+letter).
- New automation method `PaletteState` (ADR 0009 addendum). 15 GUI tests
  in `tests/palette.rs` with real keys and clicks, 3 unit tests.
- Review: one bug. The palette's key controller was on the search field,
  so after Tab (the focus on a row) Ctrl+Shift+O did not close it and
  typing did not filter. Fixed: the controller is on the dialog, and the
  list cannot take the focus. Also fixed: the dialog's `closed` signal,
  which comes after the close animation, no longer moves the focus after a
  choice; the "at once" test now types right after Enter, before the
  shell has started.
- `just check` on the final code: 710 tests pass, no failure.
- Owner check (works item 10): the look on GNOME Wayland.
- Next: M8 item 2, exit test and maintenance pass on the M8 changes.

## 2026-12-13: M7 accepted

- The owner accepted M7. T7 is done; M7 is closed.
- `mouse.rs` `touchpad_amounts_add_up_to_whole_steps` left the
  known-flaky list (docs/testing.md): it passed in both full runs of M7,
  the condition that the M6 entry set.
- Next: the owner chooses the next target.

## 2026-12-13: M7 exit test and maintenance pass

A light version, agreed with the owner: the feature runs only during a
selection drag and is not on the output path.

- Works items 1 to 5: the unit tests and `tests/autoscroll.rs`; they
  passed in the full run of faf4493 (692 tests). Item 7 passed at the
  owner check (entry below).
- Works item 6 (M1 to M6 still hold): the full run, and the throughput
  cases on faf4493, release, Xvfb, a load of about 0.8:

| Case (limit: 3.0 s, gap 150 ms) | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| 100 MB corpus | 1.12 s, 50 ms | 1.10 s, 34 ms | 1.22 s, 22 ms |
| Corpus, Ctrl held over a link | 1.16 s, 32 ms | 1.18 s, 33 ms | 1.17 s, 19 ms |
| 100 MB OSC 8 stream | 1.29 s, 18 ms | 1.19 s, 17 ms | 1.30 s, 18 ms |

- Hidden flood: visible view longest gap 32.7, 18.5 and 18.5 ms, 34 to
  35 frames; hidden view 0 frames. Ctrl+C to the next output: 0.59 to
  0.72 ms. Runs 2 and 3 match M6; the higher gaps of run 1 did not come
  back.
- Maintenance pass (the orchestrator read the M7 diff; no sub-agent):
  `TerminalView::stop_autoscroll` is private now (only `pointer.rs`
  calls it); `drag_point` reuses `device_point`; the `sat-term` tests
  share a `BELOW` position, and their helpers have doc comments. No dead
  code; the docs match the code.

## 2026-12-13: M7 owner check

- The owner ran the release build of faf4493 on the GNOME Wayland desktop
  (`--automation`, temporary `XDG_CONFIG_HOME` and `XDG_STATE_HOME`) and
  confirmed works item 7: the selection autoscroll works, also at the
  bottom edge of a maximized window. No details reported.
- Next: M7 item 2, exit test and maintenance pass on the M7 changes.

## 2026-12-12: M7 feature 1, selection autoscroll

The owner asked for it: a mouse selection could not reach beyond the
visible screen. New target T7 and milestone M7; the owner confirmed the
works list and chose a fixed speed as in Ghostty (ground rules,
"Decisions for M7").

- Survey: libghostty-vt's selection gesture already has autoscroll. After
  a drag it says whether to scroll up or down; an `AutoscrollTickEvent`
  scrolls the viewport one row and continues the drag. The embedder runs
  the timer (Ghostty: 15 ms).
- `sat-term`: `Screen::selection_autoscroll` and
  `Screen::selection_autoscroll_tick`. A tick sets the new selection only
  when it differs from the set one (`Selection::equals`), so a pointer
  held past the top of the scrollback causes no redraws.
- `sat`: a 15 ms GLib timer in the view while the drag asks to scroll. It
  runs without pointer motion and stops when the drag no longer asks, at
  the release, at a press, at a lost release, when the view is unmapped
  and when the shell has ended. Edge zones of 2 logical pixels at the top
  and bottom of the view (`autoscroll_y`): libghostty-vt's own zone at the
  bottom is less than 1 pixel, which misses the last pixel row of a
  maximized window whose grid fills the view exactly. New automation
  method `SelectionAutoscroll` (ADR 0009 addendum). Design in the ADR 0011
  addendum "autoscroll".
- Tests: unit tests for the tick (up, down, the ends of the autoscroll,
  the top of the scrollback, the alternate screen, word and line drags,
  output between ticks) and the edge zones; autoscroll ticks in the
  hostile-input replay; `tests/autoscroll.rs` with XTEST (9 cases, one per
  works item, Shift+drag while a program has the mouse, a switch of
  shells, typing, and the last pixel row of a view of exactly 20 rows,
  which fails without sat's zone). A first version of the downward test
  pressed in column 0 and resized the sidebar instead (the backlog item of
  M4); docs/testing.md now says so.
- Review: no bugs. Fixed: the tick took its position only from the
  legacy controller's motion events; `pointer_drag` now stores it too. A
  test assertion that a slow runner could fail (`offset > 0`) is gone.
  The reviewer's note on the skipped `set_selection` led to the
  `Selection::equals` check: the first version compared the scroll
  position before and after the tick, which missed output that moved the
  rows between two ticks, and a full scrollback, where output moves no
  scroll position. Not changed: after a lost release at the top of the
  scrollback the timer ticks without effect until the next motion or
  press (no redraws); Ghostty also ticks while the pointer is held past
  the edge.
- `just check` on the final code: 692 tests pass, no failure.
- Owner check (works item 7): the feel on GNOME Wayland, and the bottom
  edge of a maximized window.
- Next: M7 item 2, exit test and maintenance pass on the M7 changes.

## 2026-12-11: README screenshot

The README now shows a screenshot (`docs/screenshot.png`, 1402x922,
compressed with `optipng`, metadata removed). The owner took it on the
GNOME desktop. To keep private data out of the image, sat ran with
`--automation`, a demo `HOME` and private XDG directories under
`tmp/readme-demo/`. The projects came from a state file, and the
automation interface opened the shells:

- SWB: Claude Code after one short prompt. Its idle notification gave
  the orange dot (needs you).
- Cijene API: bash, a command that ended while the shell was hidden
  (green dot).
- Fun stuff: bash with `python3 -m rich` (Debian's python3-rich),
  scrolled to the top of the demo. This is the visible shell.
- Misc: bash.

The machine has no Korean font, so the Korean line of the Rich demo
shows boxes. The owner accepted this.

## 2026-12-11: CI skips one timing-sensitive test

The second CI run got to the tests: 674 of 675 passed in 7.5 min (empty
cache). `new_project.rs` `the_button_opens_the_dialog_with_the_name_selected`
failed: it typed `x` and `y` into the new project's name, and the name
was `"y"`.

- Reproduced locally: fails 6 of 6 on 1 CPU (`taskset -c 0`), passes
  6 of 6 on 4. Probes (removed again) showed that GDK receives the `x`
  press, but the key controllers on the name row never see it; the `y`
  arrives. A 1 s pause after the dialog opens makes the test pass. So a
  key that arrives while the dialog is still opening is lost in GTK or
  libadwaita. The exact cause is not known; it is in the backlog.
- The owner decided that CI can run a subset of the tests. The justfile
  has `ci_skip`; with `CI=true` (`ci.yml` sets it, GitHub sets it too)
  `just test` passes it to `cargo test`. Local runs are unchanged. The
  test is on the known-flaky list (docs/testing.md) with the evidence,
  and ADR 0020 has the rule for `ci_skip`.

## 2026-12-11: CI fix, `just deps` fetches all crates

The first CI run failed in `just deny`: `cargo deny --offline` runs
`cargo metadata`, which needs the manifests of all crates in
`Cargo.lock`, also the Windows-only ones (`windows-sys`,
`anstyle-wincon`). A Linux build does not download those. The
development machine had them from earlier, so the local checks passed;
any fresh machine failed. Reproduced with an empty `CARGO_HOME`.

- `just deps` now also runs `cargo fetch --locked` (all platforms), and
  `deny` depends on `deps`. With a warm cache the fetch takes about
  60 ms, prints nothing and makes no network access (checked with a dead
  proxy).
- The rest of the first CI run worked: packages, build user, rustup,
  `fetch-deps.sh`, `cargo fmt`, and a cold clippy build in 5 min 14 s.
  The tests did not run yet.

## 2026-12-11: README for users, CI

The owner plans to make the repository public and asked for a README for
users and for CI.

- A scan before publication found no secrets, keys or machine data in
  any commit of any branch (including binary fixtures and deleted files).
  The Claude Code fixture is scrubbed; the author email in the commits,
  the name in `LICENSE` and the app ID `net.senko.Sat` are public on
  purpose.
- README: features, requirements, quick start (Debian 13 packages,
  rustup, `just install`), the sidebar, keys and mouse, configuration,
  development (test packages, the pinned cargo-deny), how sat is made,
  a table of the docs, license.
- CI (ADR 0020): `ci.yml` runs `just check` in a `debian:trixie`
  container (`--init`) as a normal user, with caches for the
  `fetch-deps.sh` downloads, the cargo registry and the target
  directory. `audit.yml` runs `cargo deny check advisories` weekly and
  when the dependencies change. Actions are pinned by commit SHA;
  `tools/install-cargo-deny.sh` installs cargo-deny 0.20.2 after a
  SHA-256 check.
- Not run here: no container runtime on the development machine, so the
  workflows are untested until the first push. `just check` passed
  locally (675 tests, 52 s with a warm build).
- `just audit` passes, with a warning: `serde_derive` 1.0.229 is yanked
  (backlog).

## 2026-12-11: M6 accepted

- The owner did the M6 owner checks and accepted M6; the report named
  no details. T6 is done; M6 is closed.
- Open from M6: the flaky-list entry for
  `touchpad_amounts_add_up_to_whole_steps` leaves the list after the full
  runs of the next milestone pass (docs/testing.md).
- Next: the owner chooses the next target.

## 2026-12-11: M6 exit test

- Works items 1 to 3: GUI and unit tests (`new_project.rs`,
  `clipboard.rs`, `links.rs`, `settings.rs`); they pass in the full run
  on the final code (01c083b; 31 test targets, no failure).
- Works item 4 (M1 to M5 still hold): the full run, and the throughput
  cases on 01c083b, release, Xvfb, a 1-minute load of 1.0 to 1.6:

| Case (limit: 3.0 s, gap 150 ms) | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| 100 MB corpus | 1.15 s, 33 ms | 1.10 s, 34 ms | 1.22 s, 33 ms |
| Corpus, Ctrl held over a link | 1.07 s, 34 ms | 1.18 s, 33 ms | 1.14 s, 33 ms |
| 100 MB OSC 8 stream | 1.28 s, 18 ms | 1.38 s, 18 ms | 1.25 s, 18 ms |

- Hidden flood: visible view longest gap 18.2 to 18.3 ms, 34 to 36
  frames; hidden view 0 frames. Ctrl+C to the next output: 0.49 to 0.84
  ms. The same as at the end of M5: the toast overlay around the pane
  does not slow down the output.

Owner checks: how the copy notification looks on GNOME Wayland (works
item 2), and the new-project dialog on the desktop.

M6 is ready for the owner checks.

## 2026-12-11: M6 maintenance pass

One read-only reviewer on the M6 changes (the whole codebase was reviewed
at the end of M5, and nothing else changed since), one implementer, a
review of the result.

- `TerminalView::copy_to_clipboard` is the one view call for the copy
  notification (Ctrl+Shift+C and "Copy Link"); `clipboard::overlay_of` is
  gone. The `clipboard.rs` module comment describes the notification.
- `App::new_project_dialog` is now `App::new_project_with_dialog` (the
  feature 3 entry below uses the old name).
- The `toast_texts` comment and the ADR 0009 addendum say exactly which
  labels `Notification` reports.
- Tests: the New Project button helpers and the dialog widget names moved
  into `tests/support` (used by `new_project.rs` and `sidebar.rs`).
- Harness fix for the flaky `touchpad_amounts_add_up_to_whole_steps`: new
  automation method `PointerPosition(id)` (the view's stored pointer,
  ADR 0009), `Sat::wait_pointer_at` and `Xtest::move_into_view`, which
  waits until the view has stored the pointer at the target. The two
  tests that call `Scroll` after a pointer move use it. Tests that send
  XTEST keys or clicks after a move need no wait: X events stay in
  order. The test stays on the known-flaky list until the full runs of
  the next milestone pass (as `dnd.rs` did).
- Not changed: `shown_notice` (the binding returns `Option<GString>`);
  `project_dialog.rs` keeps its own widget-name constants.
- Review: no bugs. Two comment fixes: `move_into_view` states that its
  wait cannot tell a new position from an old one within 1.5 pixels, and
  two rewrapped comments.

## 2026-12-10: M6 feature 3, new project opens its edit dialog

- A click on "New Project" adds "New Project" (home directory) and opens
  its edit dialog at once (`App::new_project_dialog`). The name field has
  the focus with its text selected (the existing `grab_focus` already
  selects it); Enter saves.
- The first shell opens when the dialog closes by Save, Cancel or Escape,
  in the saved directory, shown and focused
  (`App::first_shell_after_dialog`, called from the dialog's `closed`
  handler). A confirmed Delete removes the project and opens no shell
  (`close_edit` takes the dialog out first). No shell opens when the
  window closes for good (`window_closing`, set in `close-request` when
  the close is not vetoed) or the project is gone. ADR 0016 addendum.
- Unchanged: the edit button of a project (no shell on close), the
  automation method `NewProject`, and Ctrl+Shift+T when there is no
  project at all (a project with a shell at once, no dialog).
- Tests: `tests/new_project.rs` (10 cases: no dialog at the first start,
  Enter and Save with a directory (`pwd`), Cancel, Escape, Delete
  confirmed and declined, the button while a dialog is open, the edit
  button, `NewProject`, Quit with the dialog open). `sidebar.rs`
  `the_buttons_open_shells_in_the_project_directory` now goes through
  the dialog. Not tested: a window close (not Quit) with the dialog open;
  the harness cannot send a close request while a dialog is up.
- Review: no bugs. docs/product.md item 3 now notes the M6 change; a
  misleading test comment fixed.
- Both M6 implementers left a shell loop that waited with `pgrep` and
  `sleep` and never ended; the orchestrator stopped the agents. The
  implementer agent definition now forbids such loops.

## 2026-12-10: M6 feature 2, copy notification

- An `AdwToastOverlay` around the terminal pane (the `GtkStack`, not the
  whole window) shows "N characters copied" ("1 character copied") for
  2 s. N is the number of Unicode code points.
- `clipboard::copy_with_notice` is the one place for sat's CLIPBOARD
  writes: Ctrl+Shift+C, "Copy Link", and OSC 52 writes with the target
  `c`, also from a hidden shell. The PRIMARY selection (mouse selections,
  OSC 52 `p` and `s`) and the automation method `SetClipboardText` show
  nothing.
- Replacing: a new copy dismisses the shown toast, then adds the new
  one. libadwaita queues toasts, and a new title on the shown toast would
  not restart its timeout. A flood of OSC 52 writes leaves at most two
  toasts (one leaving), with constant work per write (ADR 0011 addendum).
- New automation method `Notification` (ADR 0009 addendum): sat's record
  of the shown notification and the label texts in the overlay.
- Tests (clipboard.rs, links.rs): the counts (multi-byte text and a line
  break), "1 character", "Copy Link", OSC 52 from the visible and a
  hidden shell, nothing for PRIMARY, OSC 52 `p`/`s`, no selection and
  `SetClipboardText`, replacement, the timeout, the keyboard focus stays
  on the terminal, a flood of 3000 OSC 52 writes.
- Review: no bugs; one line-wrap nit in docs/architecture.md, fixed.
- Flaky test fixed in the same commit: `sat-term`
  `input_scrolls_the_viewport_to_the_bottom` timed out once in the
  implementer's full run under load. When the test thread is slow, the
  typed `y` and the paste reach the PTY while bash runs the previous
  command in canonical mode, and the line discipline echoes them before
  the prompt (`y^[[200~paste^[[201~$ ypaste`). The test waited for the
  line `$ ypaste`; it now waits for a line that ends with it. Reproduced
  with a delay in the test: the old check timed out with exactly that
  line, the new one passes, and Ctrl+U still reaches readline.
- The full run on the final code had one failure: `mouse.rs`
  `touchpad_amounts_add_up_to_whole_steps` (no M6 change in the pointer
  path) got its first wheel report at cell 1;1 instead of 5;3, at a load
  of about 10, and passed alone 3 times. The view had not seen the XTEST
  motion yet when the `Scroll` call came. It is now on the known-flaky
  list with the kept output (docs/testing.md); the harness fix is planned
  for the M6 maintenance pass.
- The implementer left two shell loops that waited for `just check` to
  end with `pgrep -f "just check"`, which matched the loops themselves;
  the orchestrator stopped the agent, and the loops ended with it.

## 2026-12-10: M6 feature 1, example config file

- `docs/config.example`: every key with a short explanation and its
  default. Every key line is a comment (`#key = value`, no space after
  the `#`), so a copy of the file as `~/.config/sat/config` changes
  nothing until a `#` is removed. For `font-family`, `font-size`,
  `palette` and `link-command` the default comes from GNOME, libghostty-vt
  or GIO; their key lines are examples, and the comment says so.
- Two unit tests in `crates/sat/src/settings.rs` (the defaults are in
  `sat-term`, so the test cannot be in `sat-core`): the file as it is
  parses to the empty config; its key lines without the `#` parse without
  a warning and give sat's defaults for `background`, `foreground`,
  `cursor-style` and `scrollback-lines`. The test destructures `Config`
  without `..`, so a new key does not compile until the test and the
  example handle it.
- docs/config.md links to the file.
- Review: one docs bug, also in docs/config.md since M1: the default
  palette is not the xterm colors. libghostty-vt's entries 0 to 15 are a
  Tomorrow Night set (1 is `#cc6666`); only 16 to 255 follow xterm. Fixed
  in both files. The reviewer's mutations of the example (a missing key,
  a wrong default, a bad value, a key line with a space after `#`) all
  make the test fail.
- The orchestrator wrote this feature (small change). Features 1 and 2
  run one after the other, not in parallel as planned, because the test
  is in the `sat` crate.

## 2026-12-10: M6 plan and works list

- The owner asked for three small improvements (T6, targets.md): a new
  project opens its edit dialog at once; a short notification after a
  copy says how many characters were copied (as in Ghostty); an example
  config file with every key and its default.
- Survey by reading the code (the record is in the roadmap): libadwaita
  1.7 has `AdwToastOverlay` for the notification; sat writes the
  CLIPBOARD in three places (Ctrl+Shift+C, "Copy Link", OSC 52).
- Plan and works list in the roadmap. The owner confirmed the works list
  on 2026-12-10, without changes (ground rules, "Decisions for M6").
  Next: features 1 (example config) and 2 (copy notification), in
  parallel.

## 2026-12-10: M5 accepted

- The owner did the M5 owner checks on the GNOME Wayland desktop in a
  second, separate sat instance (as for M4) and reported:
  - with Ctrl over a link: the underline, the hand pointer and the
    tooltip show on Wayland;
  - OSC 8 links are recognized;
  - Ctrl+right-click shows the menu, and "Copy Link" and "Open Link"
    work;
  - with `link-command = firefox --private-window %s`, links open in a
    private Firefox window.
- The report did not name works item 8 (Claude Code) or the window focus
  separately. The owner accepted M5. T5 is done; M5 is closed.
- Next: the owner chooses the next target.

## 2026-12-10: M5 exit test, measurements

Measured on e27d27e, release, Xvfb, cairo. Another project on the
machine raised the load at times; the runs below started at a 1-minute
load of 1.3 to 1.4. A run that another process disturbed (it started at
342% CPU during the run) was dropped and repeated; it was within the
limits too (corpus 2.32 s, gaps at most 50 ms).

| Case (limit: 3.0 s, gap 150 ms) | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| 100 MB corpus | 1.20 s, 50 ms | 1.12 s, 34 ms | 1.14 s, 32 ms |
| Corpus, Ctrl held over a link | 1.16 s, 34 ms | 1.17 s, 33 ms | 1.09 s, 33 ms |
| 100 MB OSC 8 stream | 1.27 s, 19 ms | 1.30 s, 22 ms | 1.25 s, 18 ms |

- Hidden flood: visible view longest gap 17.9 to 18.5 ms, 35 to 36
  frames; hidden view 0 frames.
- Ctrl+C to the next output: 0.59 to 0.86 ms.
- So works item 7 holds: links do not slow down the output, also while
  Ctrl is held over a link, and an OSC 8 flood is as fast as plain text.
  The M1 and M2 limits hold (works item 9).
- 1,000 random 1 MiB streams without a panic (74.7 s; the load rose to
  24 during this run; M4: 46.7 s at low load).
- GUI runs: `links.rs` 3 times (31 tests) and `mouse.rs` once (31 tests),
  all pass, at a load of about 22.
- The drag-and-drop test leaves the known-flaky list: it passed in all
  full runs of M5 (docs/testing.md).
- The measurer agent (Haiku) handed back twice without measuring while
  it waited for the load; the orchestrator ran the measurements.

Not tested automatically (owner checks): works item 8 (Claude Code:
Ctrl+click through Claude Code, Shift+Ctrl+click with sat's opener,
Shift+right-click to copy); on GNOME Wayland, whether the browser window
comes to the front with both openers, and whether the tooltip shows as on
X11.

M5 is ready for the owner checks.

## 2026-12-10: M5 maintenance pass

Two read-only reviewers (sat-term and sat-core; sat), one implementer, a
review of the diff (no behaviour change found). `just check` passes.

- sat-term: one `Screen::pointer_cell` for the selection (clamps) and the
  link hit test (rejects positions outside the grid); `owner_cell` for
  spacer tails in `link.rs`; one `well_formed` check for OSC 8 targets
  and `check_open`; two pieces of dead code removed.
- sat: the view keeps Shift and Ctrl in one `Cell<SeenMods>` instead of
  two flags; a local in `route.rs` renamed.
- Tests: harness helpers instead of copies (`Sat::wait_pointer_shape`,
  `Sat::wait_focus`, `Sat::start_cat_modes`, `Xtest::wait_popups`,
  `corpus_dir`, `cat_and_check`); `MAX_TARGET_BYTES` instead of the
  literal; a pointer-shape check right after an XTEST motion is a wait
  now (it could fail under load).
- Docs: architecture.md (the `sat` row up to M5, the hand pointer,
  `LinkClick`, `LinkCommand`), testing.md (helper names, the recorder
  token), comments.
- The reviewers found no bug and no outdated ADR text.

## 2026-12-10: M5 exit test, tests

- Coverage map of the M5 works list (one implementer): items 1 to 7 and
  9 have tests; item 8 (Claude Code) is an owner check. Gaps, now tested
  in `crates/sat/tests/links.rs`: a `link-command` whose program does not
  exist (a log warning with the program name, sat goes on, no fallback);
  a `link-command` that cannot be parsed (a config warning with the line
  number, the default opener runs); a `link-command` without `%s` (the
  link is the last argument); a soft-wrapped URL opened from its second
  row; `mailto:` and local `file:` links in the text.
- `crates/sat-term/tests/terminal.rs`: generated hostile OSC 8 streams
  (an unterminated and a closed 1 MiB target, a target over the limit,
  100,000 links, 100,000 link starts): no panic, valid links, a working
  terminal and reset.
- Found: libghostty-vt 1.0.2 stores at most about 2,000 different OSC 8
  links per page (a block of rows). After that, links on the same page
  are text only, also after `ESC [ 2 J`; they work again once the output
  has moved on to the next page (between 100 and 300 more rows at 80
  columns), or after `ESC [ 3 J` or a reset. No panic, no slowdown. ADR
  0019, backlog; an ignored test for the next engine upgrade and a test
  that links come back on the next page.
- Works item 7, output speed: two new throughput cases
  (`crates/sat/tests/throughput.rs`): the 100 MB corpus with Ctrl held
  and the pointer resting on a link, and a 100 MB stream in which every
  word starts a different OSC 8 link. One run each on a busy machine:
  1.22 s, longest gap 34 ms; 1.25 s, longest gap 21 ms (limits 3.0 s and
  150 ms). The measurements on a quiet machine (3 runs of all throughput
  cases, random streams, repeated GUI runs) are not done yet: another
  project kept the machine busy (load 5 to 23).
- Review of the tests: no defect; the missing-program test now also
  waits until no opener runs; clearer comments; the OSC 8 case says that
  the engine stores only part of the links.
- The full checks of all M5 commits passed, the drag-and-drop test of
  the known-flaky list included.

## 2026-12-10: M5 feature 3b, show and copy links

- Hover (works item 5; new `crates/sat/src/view/link.rs`, ADR 0019
  addendum): while Ctrl is held (Ctrl+Shift while a program has the
  mouse), the link under the pointer is underlined (an overlay after the
  cached rows), the pointer is a hand, and a tooltip shows
  `display_target` (cut after 500 characters). Ctrl is tracked from key
  and pointer events as Shift is in M4; focus loss, leaving the view and
  unmap end the hover. Hit tests only while the modifiers are held: on
  the press of the modifiers, a new cell, and at most once per frame
  after output.
- Right-click menu (works items 4 and 6): a new target
  `PointerTarget::LinkMenu`. A right press on a link where sat gets the
  button opens a `gtk::PopoverMenu` with "Open Link" (insensitive when
  `check_open` refuses) and "Copy Link" (the raw target into the
  CLIPBOARD), for the target of the press. Shift+right-click while a
  program has the mouse; the program gets nothing of it.
- Follow-ups of the 3a review: a second button cancels a held link
  click; the "nothing opened" checks wait until no opener runs.
- GTK problems that the GUI tests found, and their fixes: GTK hides
  tooltips after a key press (the query now runs from an idle callback);
  char wrapping added hyphens to the target (Pango `insert-hyphens` off);
  the tooltip window took pointer input on X11 (empty input region); the
  tooltip stayed when the link changed (tip area = the link's cells);
  GDK merged motions in a frame, so a fast drag away and back was missed
  under load (link clicks read the motion history).
- Automation (ADR 0009): `LinkHover` and `LinkMenu` (with the item
  bounds, so tests click the items with real input). 14 new GUI tests in
  `links.rs`; one 3a test changed (it right-clicked a link, which now
  opens the menu).
- Review: nothing that must change. Its finding that an open menu could
  come back after a shell switch does not happen: a new GUI test shows
  that GTK closes the menu when the view is hidden.
- For the maintenance pass: `mouse.rs` can use `Sat::wait_pointer_shape`;
  older tests that read state right after an XTEST event.
- Owner checks at the end of M5: the tooltip on GNOME Wayland.

## 2026-12-10: M5 feature 3a, Ctrl+click opens links

- The plan splits feature 3 in two, as M4 did: 3a opens links (works
  items 2, 3, 6), 3b shows and copies them (items 4, 5).
- Routing (ADR 0019 addendum, ADR 0018 addendum): a new target
  `PointerTarget::Link` for a left press with Ctrl on a link where sat
  gets the button and that is not the focus click. The hit test runs only
  then. The press starts no selection and reaches neither GTK's gestures
  nor the program. At the release the link opens when the pointer did
  not move beyond GTK's drag threshold and the same link is still under
  it. A program with the mouse keeps Ctrl+click (owner decision);
  Shift+Ctrl+click opens and the program gets nothing.
- Opener (`crates/sat/src/opener.rs`): `check_open` first (a refusal is
  a log warning); then `gtk::UriLauncher` (GNOME's default application)
  or the `link-command` program through `gio::SubprocessLauncher`: no
  shell, no inherited fds, reaped by GIO, sat's own environment, an
  activation token from GDK in `XDG_ACTIVATION_TOKEN` and
  `DESKTOP_STARTUP_ID`.
- Test harness: every GUI test now gets `XDG_DATA_DIRS` mirrors of the
  system data directories without `applications`, so GIO can never start
  an application of the machine in a test. Fake openers (a default
  handler for `https` and `mailto`, a `link-command` script) record each
  start. 11 GUI tests in `crates/sat/tests/links.rs`, one per case.
- Review: nothing that must change. Two remarks went into ADR 0019 (the
  press decision holds until the release; the X11 busy pointer after a
  `link-command` start). Two go to 3b: a second button pressed during a
  link click cancels it, and the "nothing opened" check also waits until
  no opener process runs.
- Owner check at the end of M5: whether the browser window comes to the
  front on GNOME Wayland, with both openers.
- Backlog: an opened program inherits sat's process group and `SIGPIPE`
  ignored.

## 2026-12-10: M5 feature 1, links in `sat-term`

- New module `crates/sat-term/src/link.rs` (ADR 0019), no GTK:
  - `Screen::link_at(pointer)`: the link under a pointer position, with
    the cells to underline. An OSC 8 URI wins over the text of its cell.
    It must be strict UTF-8, not empty, without control characters and
    at most 2,083 bytes, otherwise the cell has no link. The extent comes
    from comparing the URIs of neighbouring cells (libghostty-vt has no
    getter for the OSC 8 `id`). Plain-text URLs (`http://`, `https://`,
    `mailto:`, `file:`) come from a hand-written scanner on the logical
    line, with the end rules of the works list.
  - Only the viewport is read, in a window of rows around the pointer.
    A candidate that touches a cut edge is no link, so a target is never
    cut and the cost depends on neither the line length nor the
    scrollback size. A URL partly outside the viewport is not a link
    until it is whole in view (backlog).
  - `check_open`: sat opens `http` and `https` with a host, `mailto`
    with an address, and `file` on this machine only; other targets are
    refused with a reason for the log. `display_target` escapes
    invisible and bidi characters for the tooltip.
- Tests: 21 unit tests; a new hostile file `osc8-garbage.bin`; a test
  that replays every hostile file and hit-tests every cell with the
  invariants.
- Review: one bug. After a cut at the top of the viewport, a scheme
  inside the visible tail of a longer URL was found as a link
  (`https://a.org/?r=http://b.org/x` gave `http://b.org/x`). Fixed: no
  URL starts inside the first run of URL characters after a cut. Also
  from the review: `http:` and `https:` need `//` and a host, `mailto:`
  an address; more invisible characters escaped, and a backslash shown
  as `\\`.
- Backlog: a URL partly outside the viewport; an unclosed OSC 8 link
  that marks the prompt.

## 2026-12-10: M5 feature 2, the `link-command` key

- The plan has four features now: the `link-command` key moved out of the
  GUI feature into its own feature in `sat-core` (no GTK). Features 1
  (links in `sat-term`) and 2 change separate crates and ran in parallel;
  feature 2 finished first.
- `sat-core`: `Config.link_command: Option<LinkCommand>`. The value is
  split like a POSIX shell splits words, without a shell and without
  expansion (quotes and backslashes; `~`, `$VAR`, globs and shell
  operators are ordinary characters). `LinkCommand::args(target)` puts
  the link into every `%s` as one argument, or adds it at the end without
  `%s`. Bad values give a line-numbered warning and the default opener:
  an unclosed quote, a trailing backslash, no words or an empty program,
  `%s` in the program name, more than 8 `%s`.
- Tests: unit tests for the splitting, the bad values and `args` with
  hostile targets; a hostile config file and an invariant in the
  hostile-set test.
- Docs: docs/config.md (the key, the quoting rules and the traps of the
  config syntax, the safe `sh -c` form), ADR 0012 addendum. The review
  found no defect; its four doc remarks are in the docs.
- The key has no effect yet: the GUI uses it from feature 3.

## 2026-12-09: M5 survey, plan and works list

- The owner chose T5, clickable links: the GNOME default application by
  default, a command with `%s` from the config file instead
  (`firefox --private-window %s`), and a way to copy a link (targets.md).
- Two read-only research agents (libghostty-vt and sat's code; other
  terminals, the OSC 8 specification, Claude Code). Record:
  [m5-survey.md](m5-survey.md). libghostty-vt stores OSC 8 links per cell
  but does not check them; plain-text URLs are sat's job. Ghostty can copy
  a link only with an unbound key action while the link is hovered (since
  1.1.0); GNOME Terminal has a right-click "Copy Link".
- The owner chose: a right-click menu with "Open Link" and "Copy Link";
  Ctrl+click goes to a program that has the mouse (Shift for sat); only
  web, mail and local-file links are opened; the underline shows only
  while Ctrl is held (ground rules, "Decisions for M5").
- Plan and works list in the roadmap. The owner confirmed the works list
  on 2026-12-10, without changes. Next: feature 1, links in `sat-term`.

## 2026-12-09: M4 accepted

- The owner did the M4 owner checks on the desktop in a second, separate
  sat instance (the release build started with `--automation`, which
  makes it `NON_UNIQUE`, and its own `XDG_STATE_HOME`, so that the
  running sat and its saved state were not touched), and accepted M4.
  T4 is done; M4 is closed.
- Next: the owner chooses the next target.

## 2026-12-09: M4 maintenance pass

Two read-only reviewers (sat-term and sat-core; sat), one implementer, a
review of the diff. `just check` passes; behaviour is unchanged.

- sat-term: `Screen::with_options`, `Session::spawn`, `read_cells` and
  `sat-record`'s `advance` split into smaller functions (pure moves); the
  key encoder field is `key_encoder` next to the mouse encoder; imports
  instead of inline paths; `MouseEncoder::sync` private,
  `reportable_mods` instead of `engine_mods`; `MouseButton::is_wheel`,
  `input::is_modifier_key` and `env::child_env` crate-private.
- sat: view.rs `setup_input` split per controller (same order);
  `ROWS_PER_WHEEL_STEP` and `send_input` private.
- Tests: `Sat::run_marked_inline`, `Sat::at_bottom` and
  `Xtest::click_button` in the harness instead of copies in mouse.rs and
  scroll.rs. The flaky drag test (`dnd.rs`) now moves the pointer by a
  pixel while the drop target has not seen it; it stays on the flaky list
  until it has passed in the full runs of the next milestone.
- Docs: ADR 0018 (status, the stale plan text for feature 2b), ADR 0017
  (context), architecture.md (sat-term at M4, the routing module),
  testing.md (the exit-test mouse tests), the hostile README.

M4 is ready for the owner checks.

## 2026-12-09: M4 exit test

Measured on 054d825, release, Xvfb, cairo, load 0.15-0.5 (no build):

- M1 throughput, 3 runs: `cat` of the 100 MB corpus 1.10-1.16 s (limit
  3.0 s), longest gap 18-51 ms (limit 150 ms), Ctrl+C to the next output
  0.9-8.7 ms.
- M2 hidden flood, 3 runs: visible view longest gap 17.8-18.1 ms (limit
  150 ms), 34-35 frames; hidden view 0 frames.
- 1,000 random 1 MiB streams without a panic (46.7 s).
- Mouse GUI tests (25) and the vim test, 3 runs each: all pass.
- Coverage map of the M4 works list (read-only review): items 1 to 6, 8
  and 9 covered. Gaps, now tested in `crates/sat/tests/mouse.rs`:
  touchpad fractions add up to whole wheel steps and a reversal drops the
  remainder; SGR-pixels (1016) and urxvt (1015) end to end; the
  switch-off when the program ends or is killed with SIGKILL while the
  shell is hidden (the mouse is off before the shell is shown again) and
  when it is suspended with Ctrl+Z; a flood in one shell leaves another
  shell's mouse alone; a stricter "nothing reached the program" check
  with the view scrolled back. No product bug found.
- Review of the gap tests: the hidden-shell tests now check the pointer
  before the shell is shown again (showing it observes the program too);
  the pixel tolerance allows for scale 2; one shape helper instead of
  two.
- One run in ten of the mouse tests failed in the implementer's worktree;
  its output was not kept, so the test is unknown. Not reproduced in 8
  runs of the mouse tests, 2 full `just check` runs under load and 20
  runs of the most likely test (the isolation test with a flood in a
  hidden shell). If a mouse test fails again, keep the whole output.
- Not tested automatically (owner checks): Claude Code, htop, neovim,
  less, Midnight Commander and tmux with the mouse; Wayland (focus click
  order, Shift+wheel, touchpad units).

Next: the M4 maintenance pass.

## 2026-12-09: M4 feature 2b, focus click, pointer, switch-off, vim

ADR 0018, addendum "GUI (M4 feature 2b)". One implementer (hard), a
review (no bug; three small points fixed by the orchestrator). Works items
4, 5, 6 and 8; with 2a, plan item 2 is done.

- Focus click (owner decision): while a program has the mouse, the click
  that brings the focus to the terminal (from the sidebar or from another
  window) only focuses: no report, no selection, no paste. A test showed
  that GTK 4 on X11 handles the window manager's focus change before the
  click that caused it, so at the press the view already has the focus.
  sat therefore also treats the first press right after a window
  activation as the focus click (cleared by pointer motion to a new
  position, a key, a scroll, or 500 ms), and pairs a press on the
  inactive window with an activation that follows it (the other order).
  Wayland is an owner check.
- Pointer: an arrow while a program has the mouse, an I-beam otherwise
  and while Shift is held; updated on motion, buttons, Shift and when a
  program switches tracking. Automation method `PointerShape` (ADR 0009).
- Switch-off (owner decision): when the observation of the foreground
  program goes from running to not running, sat switches mouse reporting
  off (the deferred reset of feature 1). Limits (builtins, `exec`, very
  short programs, background jobs) in ADR 0018 and the backlog.
- Tests: 6 more GUI tests in `mouse.rs`; `mouse_vim.rs` runs vim 9.1 with
  `mouse=a` (a click moves the cursor, a drag makes a Visual selection,
  the wheel scrolls, `ttymouse=sgr`), skipped without vim or without
  `+mouse_sgr`. The harness's `exec_cat` now runs `exec sh -c`, so its
  `stty` is never a foreground program whose end switches the mouse off.
- The full run on the final code had one failure: the watched M2 test
  `dnd.rs` `a_shell_moves_within_its_project_with_a_real_drag` (a
  sidebar drag; no M4 change there) timed out for the third time and
  passed alone 3 times. It is now on the known-flaky list with the kept
  output (docs/testing.md); the fix is planned for the M4 maintenance
  pass.

## 2026-12-09: M4 feature 2a, mouse routing in the GUI

ADR 0018, addendum "GUI". One implementer (hard), a review (no bug), one
fix round for test gaps and small points. Works items 1, 2, 3 and 9; 2b
adds the focus click, the pointer shape, the switch-off at the prompt and
the vim test.

- `view/route.rs` decides at each press who gets the button: the program
  when it has the mouse, Shift is not held, the view shows the bottom and
  the cell size is known; otherwise sat. The decision holds until the
  release, also outside the view and the window. Buttons 8 and up are
  not reported.
- A raw event controller in the capture phase sends the reports and
  hides reported buttons from sat's gestures, so a reported click never
  selects or pastes. Motion with a reported button, and motion without a
  button in mode 1003, are reported.
- The wheel sends one step per notch, the touchpad one per cell height
  (remainder per axis), both axes; Shift+wheel goes to the program with
  the Shift bit. While a program has the mouse, the wheel neither
  scrolls the scrollback nor sends arrow keys. Without one, scrolling is
  as before.
- A reported press or wheel step clears the selection; a reported middle
  click does not paste; Shift keeps sat's selection and middle-click
  paste. A shell switch with a button down sends its release.
- The terminal view is named `view-ID`; `MouseClick`, `MouseDrag` and
  `Scroll` of the automation interface go through the same routing. The
  harness can hold modifiers during pointer events, press any button and
  find the window coordinates of a cell (`Sat::cells`).
- Tests: `crates/sat/tests/mouse.rs` (19, real XTEST events and a child
  that prints what it reads), 10 unit tests in `route.rs`.

## 2026-12-09: Activity tests: markers without a line break

`activity.rs` `a_failed_command_in_a_hidden_shell_is_an_error` failed
again in a full `just check` under load (with M4 feature 2a applied; it
passed alone 3 times): right after the switch the hidden shell showed
working. Likely cause: the test waited for `fail-42` from `echo`, but the
terminal driver can pass the text and its `\r\n` to sat in two pieces;
the line break arrived after the switch and counted as output of the
hidden shell. The markers are now printed without a line break. The M3
test `a_command_that_ends_while_hidden_is_done_after_the_debounce` had
the same race and a `sleep 3` that had to outlast the switch; it now uses
the same marker and `head -n1`. docs/testing.md records the rule.

## 2026-12-09: M4 feature 1, mouse encoding in sat-term

ADR 0018. One implementer, a review, one fix round, a review of the fix.

- `sat_term::mouse`: `MouseAction`, `MouseButton` (left, middle, right,
  four wheel directions; no buttons 8 to 11, works item 1) and
  `MouseEvent` (pixel position relative to the grid, modifiers, whether a
  button is held).
- `Screen` has one libghostty-vt mouse encoder. `encode_mouse` takes the
  mode and the format from the terminal before each event; the encoder
  drops motion within a cell, clamps positions and always reports a
  release. `mouse_tracking()` says whether a program has the mouse.
  `Session::send_mouse` writes each report as one write, in order with
  other input, without scrolling the view or clearing the selection.
- `disable_mouse_reporting` (for works item 6) resets the mouse modes and
  formats. The engine's mode setter does not update the encoder's
  tracking state, so the function feeds a reset sequence to the parser.
  The first version wrote a CAN byte first; the review measured that this
  turned a sequence or UTF-8 character split across two reads into
  visible text. Now the reset goes in only when the parser is between
  sequences (`is_vt_ground`); otherwise it waits for the first such point
  in the next output, before any later bytes. While it waits, no program
  has the mouse.
- Tests: exact bytes for modes 9, 1000, 1002, 1003 in every format; the
  deferred reset at split UTF-8, split escape sequences and strings; a
  session test with a real child (key, report, key arrive in order); the
  hostile set has `mouse-modes.bin`, an encode pass over every hostile
  file and a reset at every split point.

## 2026-12-09: Exit code test without a fixed sleep

`activity.rs` `a_failed_command_in_a_hidden_shell_is_an_error` failed in
a full `just check` under load: its command (`sleep 3; false`) ended
before the test had switched away, so the exit code arrived while the
shell was visible and left no mark (correct behaviour). The command now
waits for a line that the test sends after the switch (`head -n1`); the
test no longer depends on timing. docs/testing.md records the pattern and
a second timeout of the watched `dnd.rs` test.

## 2026-12-09: M4 survey, plan and works list

- The owner redefined T4: vim, less and htop already work; T4 is now
  "mouse in full-screen programs" (targets.md).
- Two read-only research agents (libghostty-vt and sat's code; other
  terminals and the programs). Record: [m4-survey.md](m4-survey.md).
  libghostty-vt's mouse encoder covers all modes and formats; the seven
  terminals agree on Shift for their own selection and on press-only
  wheel steps; the owner's programs use SGR with modes 1000-1003.
- The M3 recording shows that the owner's Claude Code runs in full-screen
  mode and asks for the mouse, so M4 changes how the mouse works in
  Claude Code. The owner chose: Claude Code like any program; the
  focusing click only focuses; mouse off when the shell is back at its
  prompt (ground rules, "Decisions for M4").
- Plan and works list in the roadmap; the owner confirmed the works list.
- Next: feature 1, mouse encoding in `sat-term`.

## 2026-12-09: M3 accepted

- The owner did the owner checks on the desktop after the fixes below:
  the dot in the indent looks right, Claude Code works. T3 is done; M3 is
  closed.
- T4 (full-screen programs): the owner uses vim, less and htop in sat
  and they work. Most of T4 came with M1: the alternate screen, cursor
  shapes (DECSCUSR), the wheel as arrow keys in the alternate screen
  (mode 1007) and the keyboard. Missing: mouse reporting to programs
  (clicks, drags and the wheel as mouse events, modes 1000-1006). The
  owner decides whether T4 stays as a target.

## 2026-12-09: M3 owner check fixes

The owner tried M3 on the desktop. Claude Code worked as planned. Three
changes (ground rules, 2026-12-09; ADR 0017):

- The activity dot is in the indent of the shell rows. The dot (8 px) and
  the space after it (4 px) replace the 12 px margin; without a state the
  dot is transparent, so the title no longer moves 12 px to the right when
  the dot appears.
- `sleep 10`, then a switch, showed working for a few seconds, then
  nothing, then done. The cause: the tracker counted output while the
  shell was visible, so the echo of the typed command kept the shell
  working for 5 s after the switch. Now only output while hidden counts,
  and showing a shell clears the output time.
- `sleep 5; false` showed done. Only bash knows the exit code. The owner
  chose an optional line in `~/.bashrc` (docs/config.md) that reports it
  at each prompt (OSC 133;D). A non-zero code that arrives while hidden
  is a mark: error, until the shell is shown. sat does not change the
  shell's setup.

Tests: unit tests for both tracker rules; real bytes for `133;D` with
codes, options, no code and a bad code; a GUI test that types the
documented `~/.bashrc` line into a real bash, starts a failing and a
passing command and switches away (error, then done); the GUI done test
now checks that the row shows nothing right after the switch.

Found while testing: a silent command that starts while the shell is
already hidden gives no done, because sat looks at the foreground program
only after output and before a switch. A user cannot type into a hidden
shell, so this needs a script that starts commands later; not changed.

## 2026-12-09: M3 maintenance pass

Two read-only reviewers (sat-term and sat-core; sat), one implementer, a
review of the diff. `just check` passes; behaviour is unchanged except a
debug log line when the screen drops events past its cap of 1,024 per
read (ADR 0017, "Consequences"; backlog).

- sat: one table for the four activity states (name, text, CSS class)
  instead of four; one "unknown shell" error helper for five automation
  methods; comments on the visibility observation and the output count of
  the drain.
- sat-term: `Activity::set_visible` lost its unused time parameter;
  `sat-record` split into smaller functions (`record_session`,
  `record_loop`, `read_output`), `StepAction` instead of a second
  `Action`, one `with_suffix` helper; the replay test's deadline loop is
  one helper; two status caps are crate-private.
- Tests: `support::fixtures()` and `support::sleep_until`; the activity
  helpers are in the main `impl Sat` block; the extra X window of
  `focus_other_window` is created once.
- Docs: architecture.md (sat-term at M3, the three `sat-record` modes,
  `program_running`, the sidebar dot), the screen module doc (all events,
  OSC 7501 and OSC 133 URLs), one full copy each of the script grammar
  (testing.md) and the scrub rules (scrub.rs), the fixture READMEs,
  ADR 0017 (`program_running`, the event cap), credits (OSC 133 proposal,
  kitty protocol pages, Howard Hinnant's date algorithm).

M3 is ready for the owner checks.

## 2026-12-09: M3 exit test

Measured on f0f5fb3 plus the gap tests (test-only), release, Xvfb, cairo;
the owner's light work ran on the machine (load 3.0-3.4 on 20 cores, no
build):

- M1 throughput, 3 runs: `cat` of the 100 MB corpus 1.11-1.15 s (limit
  3.0 s), longest gap 22-34 ms (limit 150 ms), Ctrl+C to the next output
  0.5 ms.
- M2 hidden flood, 3 runs: visible view longest gap 17.6-18.8 ms (limit
  150 ms), 34-36 frames; hidden view 0 frames.
- 1,000 random 1 MiB streams without a panic (46.9 s).
- Activity GUI tests (17) and replay tests (3), 3 runs each: all pass.
- Coverage map of the M3 works list (read-only review): items 1, 3 and 5
  covered. Gaps at the GUI level, now tested in
  `crates/sat/tests/activity.rs`: the 15 s progress timeout, a removed
  progress report, a working record that ends with its program, the
  Claude Code fixture replayed through the real PTY in a hidden shell
  (needs you, then done while the program runs), a hidden shell that
  exits with a timer pending, hostile OSC 7501 and OSC 9;4 streams in a
  hidden shell, and window focus changes that send nothing to hidden
  shells. No product bug found.
- Review of the gap tests: five tests made stricter (a working record
  shown only after the output window; done seen before checking that
  the record is gone; a stale focus report cleared; 3 s parts in the
  Claude Code replay; a done check that is armed for certain before the
  shell exits).
- Not tested (by design): "no desktop notifications" is the absence of
  code; the look of the colours, Claude Code on the desktop and tool
  permission prompts are owner checks.

Next: the M3 maintenance pass.

## 2026-12-09: M3 feature 3, Claude Code recording

Three implementer rounds (recorder; scrubber and replay; review fixes),
two reviews (the second on the fix delta, because the scrubber protects
personal data).

- `sat-record --script FILE`: interactive recording. The session answers
  the program's queries as sat does (including the OSC 7501 query); steps
  `expect`, `expect-bytes`, `send`, `wait`, `focus in|out`, with
  timeouts; `NAME.bin.timing` and `NAME.bin.steps` give the real timing.
  On every way out the recorder stops the child (SIGHUP, 2 s, SIGKILL,
  reap).
- `sat-record --scrub IN OUT`: an allow-list scrubber. It keeps control
  sequences and replaces all text (screen text, titles, notifications,
  OSC 7501 messages, paths, URIs) with filler of the same byte length.
- Recording: the owner's Claude Code 2.1.340 (haiku) ran twice in
  `tmp/cc-scratch`. It sends `OSC 7501 ; ?` at start, then `idle`,
  `working` 44 ms after a request, `done` at the end of the turn,
  `blocked` (kind permission) for the folder-trust prompt, and OSC 777
  "waiting for your input" 63 s after done. No OSC 9;4, no bell. A third
  run for a tool permission prompt was blocked by the agent permission
  check; the owner chose to use the trust-prompt run and to check tool
  permission prompts on the desktop, and to commit recordings as control
  sequences only (ground rules, 2026-12-09).
- Fixture `fixtures/pty/claude-code-trust.*` (scrubbed; no personal data,
  checked by the implementer, both reviewers and the orchestrator).
  Replay test with the recorded timing: needs you 81-2089 ms (trust
  prompt), working, done at 12651 ms, needs you at 75464 ms (idle
  notification). A second replay without the OSC 7501 reports shows no
  needs you at the trust prompt and no done: the reports matter.
- Review findings fixed: a length bug with non-canonical base64; DCS,
  APC, SOS, PM, OSC 8, 99, 133, 9;4 and 7501 content that passed
  unchanged; the child left running on the timeout path; a weak replay
  test. Backlog: parameters that a program could use on purpose to pass
  data through the scrubber (the manual check covers it); grandchildren
  that ignore SIGHUP.

Next: M3 exit test and maintenance pass.

## 2026-12-09: M3 feature 2, row states

One implementer (Sonnet), one reviewer; the orchestrator made the review
fixes. ADR 0017 has a "GUI" addendum.

- Each terminal owns an `Activity`. It gets the screen's events, every
  read with bytes, and a foreground observation after each read and just
  before a hide (`Session::program_running`: one `tcgetpgrp`, no /proc
  read). One glib timer per shell serves the next deadline; none while
  the shell is visible. The app hears only changes of the shown state.
- A shell row shows a dot before the title: needs you `--orange-3`,
  error `--error-color`, done `--success-color`, working `--blue-3`.
  Error and done follow the light and dark style; libadwaita has no
  orange state colour (`--warning-color` is amber and turns brown in the
  light style) and `--accent-color` follows the user's accent, so orange
  and blue are fixed palette colours. The row has a CSS class per state
  and the state's name as tooltip and accessible description.
- Automation: `ShellActivity(id)` returns what the row shows.
- Focus reports (works item 5) already held; the tests now prove them
  for a switch between shells and for the window losing the X focus.
- Tests: `crates/sat/tests/activity.rs`, 10 GUI tests for works items 1,
  2, 3 and 5. Release throughput: corpus 1.185 s, longest gap 49.6 ms;
  hidden flood: visible gap 18.1 ms, hidden view 0 frames; Ctrl+C
  0.7 ms.
- Review: no bugs. Fixed: the "ended while visible" test now has a
  program that the tracker sees running; a wider upper bound for the
  5 s output test (load); a comment.
- Known, by the owner's rule "output means working": a program that
  echoes or redraws on a focus-out report (`cat -vT` does) shows working
  for 5 s after the user switches away. Whether Claude Code does is a
  question for feature 3 and the owner check.

Next: M3 feature 3, the Claude Code recording.

## 2026-12-08: M3 feature 1, activity tracking

One implementer (Sonnet), one reviewer; the orchestrator made the review
fixes. ADR 0017 has the rules.

- `sat-term::activity::Activity`: a pure state machine per shell with an
  explicit clock. Inputs: the screen's events, "output arrived", the
  foreground observation, visibility. Outputs: the state (needs you,
  error, done, working, or none) and the next deadline for the GUI's
  timer. `on_output` stores one `Instant` (no allocation).
- `Screen` registers the program status (OSC 7501), semantic prompt
  (OSC 133) and reset callbacks; new events `ProgramStatus`, `Prompt`,
  `Reset`. sat now answers the OSC 7501 support query; the reply comes
  before the DA1 reply (tested with bytes and through a real PTY).
- Tests: 26 unit tests of the rules, 10 integration tests with real
  bytes, a PTY test of the query, three hostile fixtures (garbage
  OSC 7501 and OSC 9;4, 1,000 ids with nesting and clear storms).
- Review: no bug against the ADR or the works list. Fixed: eviction at
  the 256-record limit now keeps working and blocked records (a flood of
  done reports pushed out a blocked one); a text-cap test that could pass
  without an event now asserts one; the docs say that the caller observes
  the foreground program before it hides a shell. Works item 2 is
  clarified: a program that starts again, or a newer report, replaces
  done. Backlog: the 1,024-event cap of `Screen` per read.

Next: M3 feature 2, the row states in the sidebar.

## 2026-12-08: M3 survey, plan and works list

Two read-only research agents (Claude Code; other terminals and agent
CLIs) and a read of the libghostty-vt 1.0.2 headers. Record:
[m3-survey.md](m3-survey.md).

- libghostty-vt already reports bell, notifications (OSC 9, OSC 777),
  progress (OSC 9;4), program status (OSC 7501) and shell marks
  (OSC 133). OSC 7501 (Mitchell Hashimoto's proposal of 2026-10) has the
  states that the owner asked for; Claude Code, Codex CLI, OpenCode,
  Crush and Copilot CLI send it once the terminal answers its query,
  and libghostty-vt answers once sat registers the callback.
- Claude Code sends no progress in sat (it checks `TERM_PROGRAM`) and
  its notifications come 6 s or 60 s late, so OSC 7501 is its useful
  signal.
- The owner chose four states (needs you, error, done, working), output
  as working, done for a command that ends in a hidden shell (from the
  foreground process, no shell setup), and no desktop notifications
  ever. The backlog item for a GNOME notification is removed.
- The M3 works list is confirmed. T3 is now "Activity states" in
  targets.md. An agent records the Claude Code fixture with the owner's
  login (owner's choice).

Next: M3 feature 1, activity tracking in `sat-term`.

## 2026-12-08: M2 accepted

- The owner did the owner checks on the desktop: "this works". T2 is
  done; M2 is closed. The owner kept Ctrl+Shift+Q as the quit key and the
  relaxed directory check of the edit dialog (ground rules).
- M3 direction: activity colours from general terminal signals (bell,
  output, progress, notifications), a few states, chosen by the owner
  after a survey of Claude Code, other terminals and other agent CLIs.
- Owner question: sat does not show kitty graphics (images).
  libghostty-vt 1.0.2 parses the protocol and stores the images; the
  renderer does not draw them (backlog).
- Next: the M3 survey.

## 2026-12-08: M2 maintenance pass

Two read-only reviewers (sat-core and sat-term; sat), one implementer for
the code, the orchestrator for the docs. `just check` and every GUI test
binary pass; no behaviour change except one race: a state file that
disappears between the type check and the open now counts as "no file",
as the config loader already did.

- sat-core: one helper for the XDG file paths and one for the
  regular-file check with a capped read (config and state shared them as
  copies); one scratch-directory guard for its tests.
- sat-term: `Session::spawn` split (home, start directory, PTY);
  `Session::queue` picks buffer and cap once; one formatter helper for
  the screen text and the selected text; shared test helpers.
- sat: `automation.rs` dispatches each method with its own arm and ends
  in "unknown method", so that a method in one list but not the other
  fails instead of running another handler; `handle_call` bodies moved to
  functions; one error format. The `ShellId` alias is gone;
  `App::dialog_open`. GUI test helpers that 2 to 13 test binaries had as
  copies are in the support module, which allows dead code once.
- Docs: architecture.md (status, lists, the finished "Planned (M2)"
  section removed), pointers from ADR base texts to their addenda
  (0006, 0007, 0008, 0009, 0010, 0014), testing.md (environment list,
  `just audit`, shared helpers).

M2 is ready for the owner checks.


Measured on 1f6f956 (release, Xvfb, cairo, nothing else building):

- Works item 14, hidden flood, 3 runs: hidden `cat` of the 100 MB corpus
  0.58-0.60 s; the visible view drew 35-36 frames with a longest gap of
  18-19 ms (limit 150 ms); the hidden view drew 0 frames.
- Works item 16 (M1 still holds): `cat` of the corpus 1.14-1.18 s (limit
  3.0 s), longest gap 19-34 ms (limit 150 ms); Ctrl+C to the next output
  under 1.2 ms; 1,000 random 1 MiB streams without a panic (46 s).
- Coverage map of the M2 works list (read-only review): every claim has
  an asserting test except: "+" and Ctrl+Shift+T in a project directory
  other than `$HOME`, the "No shell open" page, a real drag of the
  sidebar edge, the shell keys as real keys and under the kitty keyboard
  protocol, and a large hidden output outside the release test.
- Gap tests (one implementer): "+" and a real Ctrl+Shift+T start in a
  project directory from the state file; the "No shell open" page shows
  with no shell and hides with one (widget name `status-page`;
  `WidgetState` now reports a hidden stack page as not visible); a real
  drag of the sidebar edge stops at 150 and 600 px and the grid follows;
  real Ctrl+PgUp and Ctrl+Shift+PgUp/PgDn, also while the program uses
  the kitty keyboard protocol (the program gets nothing); a hidden shell
  with 4.9 MB of output shows its end. No bugs found.
- Two test races, found under load (a second test process running next
  to the tests):
  - `keys.rs` tables failed in their first row (3 of 12 runs): the
    `ready-42` marker before `exec cat` was printed with `echo`, and its
    newline could arrive in a later read, after the test had cleared the
    screen; the output then sat one line lower. The marker is now printed
    without a newline (`Sat::exec_cat` and two copies). 10 of 10 green
    under the same load.
  - `render.rs` `hostile_output_renders_without_a_panic` failed once
    with "the terminal has no size yet": since M2 the first shell's prompt
    can come before its view's first size allocation. `Sat::start` now
    also waits until the view has a size. 8 of 8 green under load.
- Not a sat test bug: run as background jobs of a non-interactive shell
  (`&`), the tests start with SIGINT ignored, which is inherited down to
  the test shells, so the Ctrl+C test fails. docs/testing.md warns; the
  backlog has the sat side (shells inherit ignored signals).


- An edit button on each project row opens an AdwDialog (ADR 0016) with
  the name and the start directory (an entry and a folder chooser),
  Cancel and Save, and Delete. Save needs a name that is not empty after
  cleaning and an absolute, existing directory; `~` and `~/x` mean
  `$HOME` and are stored expanded. A folder that is not UTF-8 or not a
  local file is refused with a message.
- Delete is possible only while the project has no shells (it follows
  shells that open or end while the dialog is open) and asks first
  (owner decision of 2026-12-07). Deleting the last project leaves an
  empty sidebar, and the next start keeps it empty.
- The window keys do nothing while the dialog is open. Automation:
  `SetWidgetText`, `WidgetState`, `LiveDialogs`; `ActivateWidget` also
  finds widgets in dialogs. 10 GUI tests; the leak test edits one project
  and deletes another.
- Found: GTK 4.18's entry has no Ctrl+Shift+V binding (Ctrl+V pastes);
  without a window manager on the test display, printable keys reach an
  entry only after a click (a harness effect, docs/testing.md).
- Owner check: the folder chooser on the desktop.
- Review (clean context): no bugs. Fixed from it: a project whose
  directory was moved or deleted could not even be renamed, because Save
  needed an existing directory. Now the directory as stored, left
  unchanged, never blocks Save (warning style; new shells start in
  `$HOME`). This relaxes works item 5 for that case (ADR 0016); new GUI
  test. Kept: the window keys are swallowed while the dialog is open
  (Ctrl+Shift+Q does not quit then); the synchronous `stat` per keystroke
  is in the backlog.


- Drag and drop in the sidebar (ADR 0015): a drag source per row, one
  drop target on the list that takes only the sidebar's own drags. A
  shell moves within its project, a project with its shells; a shell
  dropped on another project does nothing (no line, no action). A drop
  is two steps: `Sidebar::hit_test(y)` (row and half, the only
  layout-dependent step) and `App::drop_on` (drop rules, model, rows,
  saved state); the automation method `DropRow` calls the second. The
  drop line is drawn where the row really lands (`Model::drop_line`).
  Autoscroll within 40 px of the edges, up to 900 px/s.
- Real input in tests through XTest (`x11rb`, a dev-dependency) on the
  test's own Xvfb: drags, the wheel, arrow keys, Tab and a window key.
  Paced by an X round trip and `WaitFrames` and by observable state
  (`DragState`, the order, the scroll position, the focus); no fixed
  pauses. This closes the test gaps of features 2 and 3 (keyboard in the
  list, the window key controller with real keys, sidebar wheel).
- Found: a new row has no bounds until the next layout; a click on a
  project row gives it the keyboard focus, which is the only keyboard
  way into the list now (backlog).
- Tests: `dnd.rs` (6), `sidebar_input.rs` (5), and the leak test with a
  dragged shell. Owner checks: the look of the drag icon and line,
  Wayland, the touchpad, Escape to cancel a drag (an XTest Escape did not
  end a drag in the review).
- Review (clean context): no bugs; x11rb is not in the sat binary.
  Fixed from it: the drop target now takes only in-app drags (GDK's
  `GdkDrop::drag`), so a remembered dragged row can never let another
  program's drag through. One unexplained timeout of a drag test (1 of
  14 review runs) did not come back in 15 more runs; it is on a watch
  list in docs/testing.md, not on the flaky list.


- Keys (owner decision, as GNOME Terminal): Ctrl+Shift+T new shell in the
  visible shell's project (else the first project, else a new project),
  Ctrl+Shift+W close the shell, Ctrl+PgUp/PgDn previous/next shell with
  wrap-around, Ctrl+Shift+PgUp/PgDn move the shell within its project,
  Ctrl+Shift+Q close the window. They are window actions, so they also
  work with the focus in the sidebar; plain Ctrl+Q and PgUp go to the
  program (ADR 0010 addendum).
- A close button on each shell row (shown on hover and on the selected
  row). Closing asks with an AdwAlertDialog when a program other than the
  shell is in the foreground (`Session::foreground_job`, `tcgetpgrp`);
  closing the window asks when a shell is open (ADR 0014 addendum).
  Automation: `CloseShell`, `Alert`, `AlertRespond`, `SendKeys(0, ...)`.
- Leak (found by the feature 3 implementer, fixed in a separate round):
  closed and ended shells kept their view, terminal state, PTY session
  and two fds. Every view was the client widget of its own input method,
  which holds a reference to its client (since M1; with one terminal it
  did not matter), and the window kept the last shell's view as its focus
  widget. The view now sets the client widget only while realized, and
  the focus is released before a focused view is removed. Measured with a
  new `LiveObjects` method: 7 shells, all closed or ended, left 8 objects
  of each kind and 27 fds before; now 0 and 14 (the start value). Closing
  the PTY hangs up the shell, so the explicit SIGHUP that hid the leak is
  gone (ADR 0014 addendum "Lifetimes").
- Known limits: a shell replaced with `exec prog` shares the shell's
  process group, so closing it does not ask; between fork and exec of a
  job the dialog can name "bash" for a moment.
- Review (clean context): no bugs; every close path and the last focused
  shell leave no live objects. Fixed from it: a shell that ended while its
  "program is running" dialog was open left the dialog, and the shell
  keys did nothing until it was answered; the dialog now closes with its
  shell (new test; it fails without the fix). ADR 0014 lists the
  processes that outlive a closed shell (`nohup`, `setsid`, `trap '' HUP`).


- The window has the sidebar and many shells (ADR 0014). `App` owns the
  model; a flat GtkListBox (project rows with "+", shell rows with the
  terminal title or the program name, sorted by `Model::rows()`) and a
  GtkStack of terminal views with a "No shell open" page follow it.
  Sidebar width 150-600 px, no scrollbar, a "New Project" button.
- sat opens no shell at start; the first run has one empty "New
  Project". Projects are saved when they change, never over a bad file
  that could not be moved aside. A shell exit removes its row and view
  and shows the next shell; the window stays (M1 works item 11 ends). The
  window title is the visible shell's title, or "sat".
- New terminals start at the pane's grid, so no SIGWINCH follows the
  start (before, bash redrew its prompt over test content). The GLib child
  watch outlives a dropped terminal, and the session no longer reaps on
  drop in the GUI (ADR 0007 addendum): no zombies.
- Automation (ADR 0009 addendum): `Projects`, `NewProject`, `NewShell`,
  `ShowShell`, `VisibleShell`, `SidebarRows`, `SidebarWidth`,
  `SidebarScroll`, `ActivateWidget`. The harness opens shell 1 through
  `NewShell`, so the M1 tests stay (except the exit test and two resize
  tests that set the sidebar over 600 px).
- Hidden flood (release, Xvfb, works item 14): hidden `cat` of 100 MB
  0.66-0.68 s, visible view longest gap 18-19 ms, hidden view 0 draws.
- Test harness: the private bus now has its own configuration without
  service directories. Before, D-Bus activation started the document
  portal on each test's bus; it mounted `doc` in the test's runtime
  directory, and for agents' worktrees (whose runtime directory is in
  `$XDG_RUNTIME_DIR`) empty `sat-test-*` directories stayed behind (19
  found, empty, no mounts or processes left). The old runs' runtime
  directories held 4454 such entries; the new runs have none.
- Review (clean context): no bugs in the model and widget sync, saving,
  reaping or automation. Fixed from it: `frame_stats_count_draws_and_reset`
  assumed the prompt was drawn when it was in the terminal model (1
  failure in 3 parallel runs; it now waits for the first draw); the "No
  shell open" page named Ctrl+Shift+T before feature 3; `ActivateWidget`
  now refuses rows that cannot be activated, widgets that do not react
  and widgets with GTK's default name; a new test ends two shells, one of
  them visible, with one `kill`.


- `sat_core::model` (ADR 0013): projects with stable IDs, name and start
  directory; shells per project (runtime IDs); one move operation per
  kind (a shell move names the project, so a move to another project
  later needs no model change). Pure functions for the GUI: sidebar rows,
  drop rules (`plan_drop`), the shell to show after a removal,
  previous/next with wrap-around, move up/down.
- `sat_core::state`: `state.json` with serde_json (new dependencies,
  licenses checked): at most 1 MiB and 1000 projects, repairs per entry,
  a bad file kept as `state.json.bad`, atomic save. First run and
  recovery give one empty "New Project" (the loader creates it).
- `sat_core::text`: one character filter for terminal titles and project
  names (it moved from the `sat` crate).
- Hostile set: 22 state files in `fixtures/hostile/state/` plus generated
  oversized ones.
- Review (clean context): no bugs, nothing panics or hangs. Fixed from
  it: when `state.json.bad` cannot be used (for example a directory), the
  bad file now goes to `.bad.1` to `.bad.9`, and if every rename fails the
  caller must not save in that run (before, the next save replaced the
  user's file); a stale temporary file no longer passes its mode on (the
  state file is always 0600); the state directory is created with 0700; a
  new project's directory is cleaned like an edited one. Kept: a read
  error (for example no permission) also moves the file aside; its
  content stays in the backup.
- Process: the hand-back patch was made without `--binary`, so its one
  binary fixture could not be applied, and the orchestrator had removed
  the worktree in the same step. The file came back from git's object
  store (the patch names its blob), and the staged result is identical
  to the patch. CLAUDE.md now asks for `--binary` patches and for removal
  only after the apply.

## 2026-12-08: M2 survey and plan

- Owner decisions for M2 (ground rules): GNOME Terminal's shell keys;
  ask before closing a shell only when a program runs in it; no shell at
  start (first run: one empty "New Project"); ask before closing the
  window whenever a shell is open. The quit key is Ctrl+Shift+Q, not
  Ctrl+Q, which programs use (flow control, quoted insert).
- Survey (one spike agent, branch `spike/m2-sidebar`, record
  docs/m2-survey.md): flat GtkListBox sidebar, GtkStack of views, real
  GTK drags under Xvfb with XTest, hidden floods do not disturb the
  visible view, serde for the state file, `tcgetpgrp` for the running
  program. Problems found for the plan: a y-position seam for drops is
  stale within one frame (split into hit test and drop); non-UTF-8 paths
  break a serde save; names need the title filter (bidi controls); a
  hidden view keeps its old grid until shown; GTK resets the sidebar's
  scroll position for 1-3 s after wheel input (cause unknown).
- Plan and works list in roadmap.md; the owner confirmed the works list.


- The owner did the owner checks on the desktop: "everything I tried
  works". T1 is done; M1 is closed.
- Next: M2 (T2, projects sidebar): survey, plan and works list for the
  owner to confirm.

## 2026-12-08: M1 maintenance pass

Two read-only reviewers (sat-term, sat-core and tools; sat), then one
implementer for the code and the orchestrator for the docs. No behaviour
change; `just check` and every GUI test binary pass.

- Code: `sat_core::config::load` (unused) now returns the path too and
  `settings.rs` uses it; one char-boundary helper; shared test helpers
  (`crates/sat/tests/support`, `crates/sat-term/tests/common`,
  `crates/sat-term/src/testutil.rs`) instead of copies in each test
  binary; the font size range and the config texts come from one
  constant; `automation.rs` `handle_call` split into helpers, error names
  as constants; one 64 MiB clipboard constant; `shell` and `terminfo`
  internal to sat-term; dropped input now logs a warning with the byte
  count; stale comments fixed.
- Docs: architecture.md (crate status, `ScreenOptions`, settings,
  automation, I/O; "Planned design" is now "Planned (M2)" with the model
  and the saved state only); status addenda in ADRs 0005, 0007 and 0009;
  testing.md (hostile-input checks, shared helpers, `just check` steps);
  the hostile-input README.
- Kept: `PointerTarget` with one variant (ADR 0011 names it as the place
  for mouse reports in T4); long functions in `Session::spawn`,
  `sat-record` and `Screen::with_options`.
- Found: the renderer timing unit test needs a display but cannot run
  under the test harness (it starts only sat), and its old command used a
  bare `xvfb-run`. It has no runner now (backlog); the throughput test
  covers the renderer end to end.

M1 is ready for the owner checks.


Measured on 8b37ad8, nothing else running, release build, Xvfb with
GTK's software renderer:

- Works item 12, throughput test, 3 runs: `cat` of the 100 MB corpus
  1.09 / 1.19 / 1.20 s (limit 3.0 s), longest gap between draws 23 ms in
  each run (limit 150 ms); Ctrl+C to the next output 0.6 / 0.8 / 1.3 ms
  (limit 0.5 s).
- Works item 14: 1,000 seeded random streams of 1 MiB each (now with
  selections), no panic, 48 s; the hostile-input set passes in
  `just check`.
- Works item 15: `just install` with a temporary home (docs/testing.md
  "Install check"): binary 755 and equal to the release build, desktop
  file 644 with `Exec=<absolute path>` and
  `StartupWMClass=net.senko.Sat`; a second install over it works;
  `just uninstall` removes both files. First attempt without
  `SAT_DEPS_CACHE` downloaded the dependencies again into the temporary
  home and linked `deps/` there; `just deps` restored the links, and the
  testing doc now gives the full command.
- All other automated works items: the tests in `just check` (coverage
  map in part 2).
- Renderer: the throughput numbers above are with cairo, the harness's
  renderer. ADR 0008 said performance tests use `ngl`; with `ngl` (Mesa
  llvmpipe) the same test gave 2.42-2.89 s and a longest gap of 62 ms,
  also within the limits but with a small margin. The test stays on cairo
  (stable numbers) with `SAT_TEST_GSK_RENDERER=ngl` as an option (ADR 0008
  addendum). The spike of the survey needed 1.2 s with `ngl`; why sat
  needs twice that is a backlog item. The GPU path is an owner check.
- Maintenance pass: two read-only reviewers (sat-term and sat-core; sat);
  cleanup in the next commit.


- Tests for the gaps of the coverage map: `infocmp "$TERM"` and
  `tput colors` = 256 (item 9); sat runs `$SHELL` (a wrapper script, not
  the `/bin/bash` fallback) in `$HOME`, interactive and not a login shell
  (item 1); tables of Ctrl, Alt and F1-F12 keys through `SendKeys` (item
  3); `scrollback-lines` from the config file (item 8); `font-family` from
  the config file, with a check that an unknown family falls back to the
  same cell, so that the test cannot pass by fallback (item 2); the
  desktop template's `StartupWMClass` equals the application ID (item 15).
- Found by the key tables: libghostty-vt's legacy encoder sends CSI u for
  Ctrl+[, Ctrl+i and Ctrl+m (`ESC[91;5u`, fixterms). bash does not
  understand that, so Ctrl+[ did not work as Escape or Meta prefix. sat
  now sends 0x1b, 0x09 and 0x0d (with ESC for Alt) when no kitty keyboard
  flags are set and `modifyOtherKeys` 2 is off, as xterm and VTE do. With
  the kitty protocol the encoder decides (ADR 0010 addendum). On the
  Croatian layout Ctrl+š (the `[` key) also sends ESC, as the encoder
  treats other Ctrl keys by their physical key.
- `just run` starts sat with the `PATH` that `just` got; before, the
  shells got the justfile's `PATH` with `~/.cargo/bin` in front.
- Review (clean context): no bugs; mutation checks showed that the new
  tests fail when their claim is false. Added from it: a unit test for
  Ctrl+š on the Croatian layout. Open nit: with `?1036l` (no ESC prefix
  for Alt) Ctrl+Alt+[ still gets the prefix (backlog).
- A test race, found by the review (1 failure in 20 runs):
  `input_scrolls_the_viewport_to_the_bottom` sent Ctrl+U while bash still
  ran the previous command. Then the terminal is in canonical mode, the
  line discipline takes Ctrl+U as its kill character and erases nothing
  (the text before it came in before the mode change), and bash ran
  `ypastetrue`. The test now waits for the text at the prompt; 100 runs
  green. The session helper prints the screen when bash exits with an
  error.


- `FrameStats` in the automation interface: draws of a view and the
  longest gap between two draws since a reset (ADR 0009 addendum). The
  view stamps each draw; it requests no frames.
- `crates/sat/tests/throughput.rs` (works item 12; ignored by default,
  release build, run alone, docs/testing.md): `cat` of the survey's 100 MB
  corpus (same generator, now in the test support code) in a 200x60 view
  with the default test font (DejaVu Sans Mono 11; the harness can now
  start a larger virtual screen, so that the grid fits). Second case:
  Ctrl+C during a flood of 10 corpus copies.
- First run under Xvfb (software rendering): 1.33 s total, 80 frames,
  longest gap 18 ms; Ctrl+C to the next output 0.8 ms (the kernel drops
  the pending PTY output on Ctrl+C). Limits: 3.0 s, 150 ms, 0.5 s.
- The implementer first used font size 8 so that the grid fit the
  1920x1080 virtual screen (0.96 s). Changed to the default size: smaller
  glyphs make painting cheaper than in daily use.
- The random-stream test (works item 14) now also makes selections, so
  that the per-write selection check gets random output.
- Review (clean context): one clippy error (fixed); its run gave 1.15 s,
  23 ms and 0.67 ms. It confirmed that the ported corpus generator gives
  the same 100,000,251 bytes as the spike's. Docs now say that the Ctrl+C
  time ends when the output is in the terminal model (the draw follows
  within a frame), and that the draw after the last output is not in the
  gap.
- Coverage map of the works list (read-only review): gaps in items 1, 2,
  3, 8, 9 and 15; tests for them come next.


- Owner decision after trying sat: the selection clears when the user
  types (keys that send bytes, input-method text, pastes) and when output
  changes the selected text. Copy, scrolling, modifier keys, sat's
  shortcuts and output in other cells keep it. PRIMARY and CLIPBOARD do
  not change. All in sat-term; the GUI needed no change (ADR 0011
  addendum).
- libghostty-vt has no check for this. After each write sat reads the
  engine's dirty flags of the selected rows in the active area (at most
  one screen height), and only for a dirty row compares a hash of the
  selected text (selections up to 500 rows; a longer one clears on a
  dirty row). Cost in a unit test with a selection over 100,000 lines of
  scrollback: about 70 ns per write.
- Tests: 13 in sat-term, 5 GUI tests in `clipboard.rs`; the selection
  golden is unchanged.
- Review (clean context): no bugs. It checked about 20 control sequences
  (erase, insert, delete, scroll regions, wide characters, reset, the
  alternate screen, resize) and confirmed that the frame still redraws
  every changed row. Added from it: a test that output that scrolls a
  200-row selection without changing its text keeps the selection (it
  fails when the hash comparison is removed), and the limits in the ADR
  addendum.
- Next: M1 exit test (plan item 11) and the maintenance pass.

## 2026-12-08: M1 features 9 and 10, font size keys and install

- Font size keys (works item 7): Ctrl+= / Ctrl++ / KP_Add larger, Ctrl+-
  / KP_Subtract smaller, Ctrl+0 / KP_0 back to the configured size; exact
  modifier sets (ADR 0010 addendum). 1-point steps, 1–200 pt. Only the
  terminal with focus changes (owner decision); the grid follows the new
  cell size, the window does not change. `FontSize` in the automation
  interface. Fixed with it: `SendKeys` sent keypad keys with Shift.
- `just install` (works item 15): the release binary to
  `~/.local/bin/sat` (copied under a temporary name and renamed, so that a
  running sat is not a problem) and `net.senko.Sat.desktop` (file name =
  application ID) to the user's applications directory; `just uninstall`.
  `just desktop-check` validates the template in `just check`. Tested
  with a temporary `HOME`. Review (clean context): no bugs; font size tests green in
  3 runs and 4 parallel runs. Fixed from it: `%` in the install path is
  rejected (it starts a field code in `Exec`); the desktop file is
  rendered and validated before anything is copied, so a path that it
  cannot hold leaves no binary without a launcher.
- Owner feedback after trying sat: the selection should clear when the
  user types and when output changes the selected cells (recorded in the
  ground rules; implemented next). Pasted text shown inverted in bash is
  readline's active region (bash 5.1+), not sat; `set
  enable-active-region off` in `~/.inputrc` turns it off.

## 2026-12-08: M1 feature 8, config file

- New crate `sat-core` (no GTK, no new dependency) with the config parser
  (ADR 0012): Ghostty's syntax; keys `font-family`, `font-size`,
  `background`, `foreground`, `palette`, `cursor-style`,
  `scrollback-lines`. Each problem is a diagnostic with its line number,
  logged with `warn!`; the default applies. Caps: file 1 MiB, line 4096
  bytes, 100 diagnostics. User reference: `docs/config.md`.
- sat reads the file once (`settings.rs`). Font family and size override
  GNOME's font separately; `ScreenOptions` carries colors, palette, the
  cursor shape (also what DECSCUSR 0 returns to) and scrollback lines.
- The GUI harness writes an explicit config (DejaVu Sans Mono 11); the 10
  existing goldens are pixel-identical. New golden `config-colors`,
  confirmed by the owner.
- Hostile config files in `fixtures/hostile/config/`, stored byte for
  byte (`-text`), plus generated oversized inputs.

Review (clean context): two bugs, fixed. A FIFO at the config path
blocked the start of sat (opening it waits for a writer); sat now reads
only a regular file. Comment lines longer than 4096 bytes gave a warning,
against the docs. Also: an unclosed quote is an error for `font-family`
too; docs/config.md states the number syntax, lone carriage returns and
the memory ceiling of `scrollback-lines`.

The review also saw a golden test fail once under load. Reproduced: 3 of
12 runs of the render tests failed with 4 copies in parallel. Cause:
`fit_view` waited for the output of its marker command, but bash prints
its prompt after it, and under load that prompt came after the content
that the test fed. `fit_view` now sets a fixed prompt and waits for it
after the marker: 0 failures in 16 parallel runs of the render tests and
16 of the keyboard and clipboard tests.

While checking the FIFO fix, the orchestrator started sat by hand under
`xvfb-run` without clearing the environment; the private bus then
started desktop helpers with the owner's runtime directory (the owner's
keyring daemon was only queried and is unchanged). CLAUDE.md and the
agent definitions now allow GUI runs only through the test harness.

## 2026-12-08: M1 feature 7, selection and clipboard

- Selection (ADR 0011) uses libghostty-vt's gesture and its
  terminal-owned selection, which follows scrolling: drag by cells,
  double click for a word, triple click for a line. Selected cells are
  drawn inverted. The selection goes to PRIMARY on release; the middle
  button pastes PRIMARY; Ctrl+Shift+C/V copy and paste CLIPBOARD.
- Paste uses libghostty-vt's encoder (bracketed with mode 2004; control
  bytes become spaces, so a paste cannot end the bracket early) and is
  queued in `Session` in 1 MiB chunks: a 20 MiB paste arrives complete
  while the UI answers.
- OSC 52: writes set the clipboard or primary (at most 1 MiB); reads are
  denied (an empty answer), so programs cannot read what the user copied.
- Automation: `MouseClick`, `MouseDrag`, `SelectionText`,
  `ClipboardText`, `SetClipboardText`. 16 GUI tests in `clipboard.rs` and
  unit and session tests; the hostile streams now also go through
  selection, copy and paste. A golden of a selection, confirmed by the
  owner.
- Found: GDK reports an empty clipboard as an error; a terminal in line
  mode hands a partial last line to the reader only at end of file; bash
  turns on bracketed paste at its prompt.

Review (clean context): no bugs; the paste-injection, OSC 52 and queue
bounds checks hold; clipboard tests green in 3 runs and 4 parallel runs.
Fixed from it: the clipboard is read as a stream and stops at 64 MiB
(before, a huge offer from another application was read whole); C1
control characters in a paste become spaces (libghostty-vt replaces only
C0 and DEL); the 20 MiB paste test allows 3 s for a call under load.

## 2026-12-08: M1 feature 6, scrollback

- Scrollback of at least 10,000 lines. Found in libghostty-vt: it prunes
  the scrollback by whole pages, so a limit of 10,000 lines kept
  9,900–9,980; its default byte limit is one page (a few hundred lines).
  sat gives the engine the line count + 10 % and 4 KiB per line; with
  limits of several thousand lines it keeps at least the asked count at
  20 columns and wider (measured for limits of 10,000–11,000 at 80–300
  columns).
- Wheel (3 rows per step) and touchpad (fractional rows accumulate) scroll
  the scrollback; Shift+PgUp/PgDn scroll one page; plain PgUp/PgDn go to
  the program (ground rules). Typing, text and paste return to the bottom;
  output while scrolled up keeps the viewport (libghostty-vt pins it). In
  the alternate screen the wheel sends Up/Down arrow keys (mode 1007).
- `ScreenText` and `WaitForText` now see the viewport only (the formatter
  without a selection returned the whole scrollback).
- Automation: `Scroll`, `ScrollPosition`. New tests, among them 12 GUI
  tests in `scroll.rs`. Owner check: touchpad feel on real hardware.

Review (clean context): no bugs; scroll tests green in 3 runs and 4
parallel runs. Documented from it: `WaitForText` sees only the viewport
(wait for the last line of a long output); the memory bound per terminal
(below).

## 2026-12-08: correction to the feature 5 entry

The feature 5 entry (and its commit message) reports a renderer artifact
in the attributes goldens: row 2 painting over row 1 above the word
"overline". That was a misreading of a zoomed image. The pixels show the
correct result: the "inverse" box of row 1 is complete (columns 36–42,
full cell height), and the white line at the first pixel row of row 2
(columns 41–48) is the overline of "overline". Where the two meet, the
box only looks one pixel taller. No fix is needed. Lesson: check pixel
values before reporting a rendering defect.

## 2026-12-08: M1 feature 5, resize

- The grid follows the size of the terminal view: window resize and
  dragging the sidebar handle (product requirement 7). floor(px / cell)
  in device pixels, clamped to 1×1…1000×500; `Session::resize` resizes
  the PTY (with pixel sizes) and reflows the terminal. At most one resize
  per frame. The view's natural size is 100×30 cells.
- Automation: `GridSize`, `ViewGeometry`, `WindowSize`,
  `SetSidebarWidth`, `SetWindowSize` (ADR 0009 addendum). Under Xvfb
  without a window manager, `set_default_size` on the mapped window
  resizes it.
- 7 GUI tests (sidebar and window resize with `tput`, reflow of a long
  line, no stale pixels, 51 quick resizes, a one-cell view) and 5 unit
  tests for the grid computation. The golden tests now fix the view size;
  the two scale-2 goldens were regenerated for the new view size. The box
  drawing golden is pixel-identical in the old area. The attributes golden
  now shows the full 80-cell 24-bit gradients: the old window cut them at
  78–79 columns.

Review (clean context): no bugs; resize, render and keyboard tests green,
also with 4 parallel runs. Fixed: the grid computation rounds the device
size down (at a fractional scale a column could overhang the widget by
less than a pixel).
- Found while checking the goldens: on row 2 of the attributes golden,
  something paints the background color over the bottom of row 1 at the
  columns of "overline" (it cuts the white "inverse" box). It is in the
  goldens that the owner confirmed in feature 3; fix next, as its own
  commit.

## 2026-12-08: M1 feature 4, keyboard input

- Keys reach the program (ADR 0010): an `EventControllerKey` with an
  `IMMulticontext`; committed text goes as raw text; other keys map from
  the GDK keycode (evdev code) to libghostty-vt's key model and through
  its encoder, with options from the terminal's modes (application cursor
  keys, kitty keyboard protocol, modifyOtherKeys). Focus reports (mode
  1004) and the hollow cursor without focus. The preedit text shows at the
  cursor.
- `input::intercept` is the one place for sat's own shortcuts (items 6,
  7, 9 add them).
- Automation: `SendKeys` and `SetFocus` (ADR 0009 addendum).
- 32 new tests, among them 12 GUI tests that read what `cat -vT`
  receives (control keys, navigation, F-keys, application mode, kitty
  flags 1 and 3, Croatian letters, Ctrl+C interrupting `sleep`, focus
  reports), and a golden of the hollow cursor.
- Owner checks: dead keys, compose, IME, the Croatian layout on a real
  keyboard, key repeat.
- The owner confirmed the golden of the hollow cursor.

Review (clean context): no panics, no double sending. Two GUI tests were
flaky under load (with 4 parallel runs, the Ctrl+C test failed 3 of 4
times). Fixed: the Ctrl+C test waits until its job is the terminal's
foreground process group before it prints the marker; the Croatian test
runs `od` as a child, not with `exec`. Found with it: the child watch
(higher priority) could end a session before the read watch read the
last output; the child watch now reads what the PTY still holds first.
Also fixed: a modifier key carries its own bit (kitty "report all keys":
Shift press is `CSI 57441;2u`); the unshifted code point ignores AltGr;
`SendKeys` to an ended shell is an error; preedit text loses control and
hidden characters and is capped. After the fixes: 0 failures in 12
parallel runs of the keyboard tests.

## 2026-12-08: M1 feature 3, renderer

- `TerminalView` draws the terminal as ADR 0006 says: Pango glyph runs on
  the cell grid (wide characters, emoji, combining marks and right-to-left
  text stay in their cells), colors and attributes (bold, italic, faint,
  five underline styles, strikethrough, overline, inverse, invisible),
  cursor shapes, a node cache per row. `sat-term` hands the render state
  over as plain data (`Frame`).
- Box drawing: with DejaVu Sans Mono the first goldens showed gaps
  between rows and smudged double lines, at scale 1 and 2. sat now draws
  U+2500–U+259F in code; the goldens show no gaps.
- Measured: full rebuild of a 200×60 screen 2.8 ms (median, release,
  software rendering), as in the survey; 5.7 ms with a color change on
  every word.
- Automation: `Screenshot` and `FeedOutput` (ADR 0009 addendum). Eight
  golden screenshots (attributes and colors at scale 1 and 2, wide
  characters, box drawing at scale 1 and 2, three cursor shapes) with a
  fixed font set from Debian packages; byte-identical over 6 runs.
- The harness moves the runtime directory to `$XDG_RUNTIME_DIR` when the
  checkout path is too long for Unix sockets (agent worktrees).
- The owner confirmed the 8 golden screenshots.

Review (clean context): render tests 3 of 3 runs green. Fixed: a change
of the default colors (OSC 10, OSC 11, as a theme switch in vim sends)
did not redraw and left stale rows in the cache; the frame reader now
reports it and marks every row dirty (new test). Glyph placement uses
saturating arithmetic. The harness checks the bitmap-scaling config
file, runs sat without gvfs and portals (their helpers recreated the
runtime directory after cleanup) and retries the removal.
`*.new.png` goldens are git-ignored. 109 tests.

## 2026-12-08: M1 feature 2, shell in the window and automation

- The window runs one shell session (`terminal.rs`) with the I/O of
  ADR 0007: read watch at `DEFAULT_IDLE`, write watch while input is
  pending, reaping only by the child watch. The window title follows the
  terminal title (control characters removed, at most 200 characters).
  When the shell exits, the window closes and sat quits (works items 10
  and 11). The terminal pane is still a placeholder: the renderer is
  item 3.
- Automation interface (ADR 0009), only with `--automation`: `Shells`,
  `ScreenText`, `SendText`, `WaitForText` (server-side wait),
  `WindowTitle`, `Quit`.
- GUI test harness: per test a private Xvfb, `dbus-daemon` and sat with a
  cleared environment; processes stopped by PID, also on a panic. 12 GUI
  tests run in about 1 s.

Review (clean context): 5 of 5 repeated GUI runs passed. Fixed: titles
also lose bidi controls and other invisible format characters (a program
could reorder the title with U+202E); a second `--automation` instance on
the same bus, or a shell that cannot start, now quits with status 1
instead of hanging; a write error on the PTY no longer makes the write
watch spin; waiter timers are always removed; the harness keeps its
socket paths short and checks the length.

## 2026-12-08: M1 feature 1, PTY sessions

`sat-term` can now run a shell on a PTY (ADR 0007). Still no GUI change.

- `Screen` registers libghostty-vt's effects and queues them as events
  (title, bell, working directory, desktop notification, progress
  report). Query answers (DSR, DA, XTVERSION, size reports) go back to the
  PTY. Grapheme clustering is on. Event and reply queues are capped.
- `Session`: child on a PTY with `pty-process`, non-blocking read and
  write, resize, exit status. Helpers for the shell, the terminfo check
  and the child environment.
- `sat-record`: records a command's PTY output as a fixture. First
  fixture: `ls --color` output.
- First hostile-input set: 19 handcrafted streams, generated 1 MiB
  streams, and seeded random streams.
- 48 tests, among them 11 with a real bash (echo, resize and `tput`, exit
  status, environment, working directory, title, bell, notification,
  progress, DSR answer).

Review (clean context) found no bugs. Fixed: a failed answer to a terminal
query no longer hides the end-of-file report of the same read; the start
directory falls back to `/` when `$HOME` is not a directory; dropped
answers are logged; `sat-record` rejects a zero size, records the exit
status in `.meta` and removes a partial recording on timeout; test
temporary directories are removed. Documented: the GUI reaps with the
child watch only, and splits pastes over 16 MiB.

Found: libghostty-vt answers DSR and DA itself; it drops titles that are
not valid UTF-8. The exit status is not an event in `sat-term`; the GUI's
child watch will report it (ADR 0007 corrected before its first commit).

## 2026-12-08: M1 survey

The owner confirmed the M1 works list. The survey answered the open design
questions; the record is `docs/m1-survey.md`, the spike code is on the
branch `spike/m1-renderer` (not merged).

- Renderer (ADR 0006): GtkSnapshot with Pango glyph runs placed on the
  cell grid, and a node cache per row. A full 200×60 rebuild costs 2.7 ms
  CPU; 60 fps hold with software rendering. No custom OpenGL.
- PTY and I/O (ADR 0007): `pty-process`; reading on the main thread at
  `DEFAULT_IDLE` priority keeps the UI at 60 fps during a 100 MB `cat`
  (1.2 s). At `DEFAULT` priority the UI froze for up to 480 ms; a reader
  thread did not help. `TERM=xterm-ghostty` when the terminfo entry
  exists.
- Test backend (ADR 0008): Xvfb. A headless gnome-shell gives Wayland and
  the GPU, but it contacts logind and GDM on the system bus and fails
  without it. The owner chose owner checks for the Wayland and GPU path,
  and confirmed the throughput limits (works item 12).
- libghostty-vt 1.0.2 marks all rows dirty on a scroll, so the row cache
  helps only between scrolls (backlog).

## 2026-12-07: M0, project setup

The owner described the product (now in `docs/product.md`) and the
workflow from an earlier project. Q&A results are in
`docs/ground-rules.md` ("Decisions from the initial Q&A").

Research on libghostty:

- The full libghostty embedding API (`ghostty.h`) supports only macOS and
  iOS upstream (checked in v1.4.0). Linux embedding exists only in forks;
  the most used one (manaflow-ai/ghostty) has diverged far from upstream
  (about 790 commits ahead, 2,450 behind).
- libghostty-vt reached 1.0 in November 2026 (stable C ABI); 1.0.2 is
  current. It has effect callbacks for bell, title, working directory,
  desktop notifications, progress reports and clipboard. These cover the
  activity indicators of product requirement 8.
- libghostty-rs (Rust bindings) at revision `89a9fb1` pins exactly the
  `vt-1.0.2` tag.

Decisions: Rust, GTK 4, libadwaita (ADR 0002); libghostty-vt 1.0.2 as the
engine, with sat's own renderer (ADR 0003); dependency policy (ADR 0004);
testing strategy with Xvfb and a D-Bus automation interface (ADR 0005).

Set up:

- Cargo workspace with `sat-term` (libghostty-vt wrapper, no GTK) and
  `sat` (libadwaita window with a resizable sidebar and an empty terminal
  pane).
- `tools/fetch-deps.sh`: downloads Zig 0.17.1 and the libghostty-vt 1.0.2
  source and deps tarballs once, checks SHA-256, unpacks into
  `~/.cache/sat/`, and creates `deps/` in the checkout with links to the
  pinned versions. The build of libghostty-vt then needs no network (the
  first build of the workspace took about 2 minutes).
- `just check`: format, clippy with warnings as errors, cargo-deny
  (licenses, banned terminal engines, sources), tests.
- Agent definitions in `.claude/agents/`; workflow in `CLAUDE.md`.

Checks: 3 unit tests in `sat-term` (plain text out of the terminal,
malformed bytes, engine version). `sat` starts under Xvfb with a private
D-Bus session.

Review (one reviewer, clean context) found no bugs in the code. Fixed:

- `fetch-deps.sh` was not safe when two worktrees ran it at once (the
  reviewer reproduced false checksum errors and half-unpacked directories
  that later runs accepted), and its shared links let one checkout switch
  the pinned versions of all others. Now: a lock on the cache, unique
  temporary names, a stamp with the archive's sum for each unpacked
  directory, and `deps/` as a directory per checkout. Two concurrent runs
  on a cold cache now give complete trees.
- The review worktree command failed (`main` is checked out already): now
  `--detach`, inside `.claude/worktrees/` (git-ignored).
- M1 works list: libghostty-vt's default scrollback is a byte limit, so
  the item now asks for at least 10,000 lines and the config key is
  `scrollback-lines` (Ghostty's `scrollback-limit` counts bytes). Items
  that the virtual display cannot test are marked as owner checks; the
  survey compares Xvfb with a headless Wayland compositor. New items for
  `TERM`, a clean child environment and `just install`. The plan now
  builds the test harness before the renderer.
- `just run` starts the release binary directly, so that shells do not
  inherit cargo's environment and the test memory limit.
- `vte4` banned in `deny.toml`; simdutf added to the notices (it is
  compiled into libghostty-vt); `indexing_slicing` lint on; agent
  definitions state which docs implementers may edit.
- The owner creates the GitHub repository and pushes; agents do neither.

Next: the M1 survey spikes (renderer throughput, PTY crate, main-thread
I/O), and the owner's confirmation of the M1 works list.
