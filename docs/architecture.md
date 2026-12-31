# Architecture

This file describes the structure of sat: crates, threads and data flow.
Update it in the same commit as each structural change. Planned parts of
later milestones are in docs/roadmap.md; the ADR of each feature records
the design when it is built.

## Overview

sat is a GTK 4 / libadwaita application in Rust. Each shell is a child
process on a PTY. Its output goes into a libghostty-vt terminal, which keeps
the screen and scrollback state. sat draws that state in a GTK widget and
encodes keyboard and mouse input with libghostty-vt's encoders.

```
 keyboard, mouse ──► terminal widget ──► key/mouse encoder ──► PTY ──► shell
                          ▲                                          │
                          │ render state                             │ output
                          └──────────── libghostty-vt terminal ◄─────┘
                                              │
                          effects (title, bell, notification, progress, pwd)
                                              ▼
                                     sidebar tab state
```

## Crates

| Crate | Depends on GTK | Purpose | Status |
|-------|----------------|---------|--------|
| `sat-term` | no | Terminal sessions: libghostty-vt terminal state, the PTY and child process, terminal effects as events, key and paste encoding, selection; the fixture recorder `sat-record`. | M1; M2 added the foreground-program check, the reaping hand-over to the GUI and live-session counts; M3 added the activity state machine, the program status, prompt and reset events, `Session::program_running`, and the scripted and scrubbing modes of `sat-record`; M4 added mouse encoding (`mouse`, `Screen::encode_mouse`, `Session::send_mouse`) and the switch-off of mouse reporting; M5 added link finding and checking (`link`); M7 added the selection autoscroll tick; M9 added inline images (`image`, `Frame::images`, `Screen::image_pixels`, `Screen::tick_animation`; the config key `image-storage-limit` in sat-core). |
| `sat` | yes | The binary: application, window, sidebar, terminal widget (renderer and input), D-Bus automation interface. | M1: terminal widget and renderer, keyboard, selection and clipboard, scrolling, resize, font size, config, automation. M2: sidebar with projects and shells, many shells, saved state, shell keys, drag and drop. M3: activity dot on the shell rows. M4: mouse reports, the focus click and the pointer shape (`view/route.rs`, `view/pointer.rs`). M5: links: `opener.rs`, `view/link.rs`, the hover with its underline and hand, and the link menu. M7: the selection autoscroll timer (`view/pointer.rs`). M9: inline images in the renderer (`render/image.rs`), the animation timer, `Images`. |
| `sat-core` | no | Config file (`config`), the projects model (`model`), the saved state (`state`), text rules (`text`). Depends on thiserror, log, serde and serde_json. | Config (M1); model, state and text rules (M2). |

Crates that do not need GTK stay free of it, so that their tests run
without a display (ground rules, requirement 14).

## sat-term

- `Screen` wraps the libghostty-vt terminal. It registers the terminal
  effects and turns them into plain-data `Event`s (title, bell, working
  directory, desktop notification, progress report, program status
  (OSC 7501), shell marks (OSC 133), full reset), drained with
  `take_events()`. Registering the program status callback makes
  libghostty-vt answer the OSC 7501 support query. Answers to queries (DSR, DA, XTVERSION, size reports)
  collect in a reply queue that the session writes to the PTY. Queues and
  texts are capped. Grapheme clustering (mode 2027) is on.
- `Session` runs a child on a PTY (`pty-process`): non-blocking
  `read_available(max)` (feeds the screen, writes the replies, reports
  EOF), buffered non-blocking input, resize, `try_wait`. The caller owns
  the event loop: it watches `Session::fd()`, calls `read_available`,
  drains the events, and reaps the child with a child watch. Dropping a
  session closes the PTY (the child gets SIGHUP) and reaps a child that
  has exited, unless the caller reaps it itself
  (`leave_reaping_to_caller`, the GUI). `SessionOptions::run_in_shell`
  makes the shell run a command (ADR 0007 addendum "project command");
  `Session::child_replaced` tells whether that shell has replaced itself
  with the command's last program, and `Session::child_name` names the
  child as it is now (both read `/proc`). `Session::program` is the program
  that runs (the GUI's shell row name); `Session::foreground_job` names a
  program other than the shell in the foreground (`tcgetpgrp` on the PTY
  and a `/proc` read, for the close confirmation); `Session::program_running`
  answers only whether there is one (one `tcgetpgrp`, no `/proc`; the
  activity tracker calls it after every read); `live_sessions()` counts
  live sessions (the leak test).
- `activity` (ADR 0017): `Activity`, a pure state machine for one shell.
  The caller feeds it the screen events, "output arrived" (it counts only
  while the shell is hidden), foreground observations and visibility
  (`set_visible(visible)`), each with an explicit `Instant` where time
  matters. The events that it uses are the M3 events of `Screen`: program
  status (OSC 7501), prompt marks (OSC 133: the prompt start, and the
  command end with its exit code) and reset.
  `state(now)` gives needs you, error, done or working (or none);
  `next_deadline(now)` gives the next time that anything can change. No
  clock reads, no GTK.
- Pure helpers: `shell` (which shell to start) and `terminfo` (does
  `xterm-ghostty` exist), both internal to the crate; `env` (the child
  environment, ADR 0007).
- `sat-record` (binary) makes the PTY fixtures in `fixtures/pty/`. Three
  modes: plain recording of a command; interactive recording with
  `--script` (it drives the program, answers terminal queries as sat does,
  and writes `.timing` and `.steps` files); `--scrub IN OUT` (makes a
  fixture from a recording of a real session). The script grammar and the
  scrub rules are in docs/testing.md, "Fixture recorder", and in
  `crates/sat-term/src/bin/sat-record/scrub.rs`.
- `frame` (`Screen::read_frame`, `Screen::needs_redraw`): the render
  state as plain data for the renderer: default colors, cursor, and per
  row its identity (`RowKey`), dirty flag and cells (text, column, width,
  resolved colors and attributes). Cells are read only for the rows that
  the caller asks for and for the cursor row. `ScreenOptions` sets the
  default colors, palette entries, cursor shape and scrollback lines (from
  the config file, ADR 0012); without them the colors are #ffffff on
  #282c34 with libghostty-vt's palette. The `sat` crate does not use the
  libghostty-vt API.
- `image` ([ADR 0021](adr/0021-inline-images.md)): the kitty graphics
  protocol as plain data. `sat_term::init()` installs the PNG decoder
  (before any libghostty-vt call; `main` and every constructor call it).
  `ScreenOptions::image_storage_limit` (default 32 MB per screen; the
  file, temporary file and shared memory media are off).
  `Frame::images`: the placements on the viewport in drawing order, read
  only when the render state's placement generation changed, at most
  `MAX_IMAGE_PLACEMENTS`. `Screen::image_pixels(id)`: an owned copy of an
  image's decoded pixels. `Screen::tick_animation(now)`: plays animations
  with the caller's clock and returns the next frame time. Cells of
  placeholder images have no text. `needs_redraw` includes image changes.
- `Session::feed`: output as if the child wrote it (automation).
- Scrollback and viewport: `Screen` owns the scrollback (`ScreenOptions`,
  default 10,000 lines; the engine gets the line count + 10 % and a byte
  limit of 4 KiB per line, because libghostty-vt prunes whole pages and
  its default byte limit is one page) and the viewport API
  (`scroll_rows`, `scroll_pages`, `scroll_to_top`, `scroll_to_bottom`,
  `scroll_position`, `is_alternate_screen`, `alternate_scroll`).
  `plain_text` is the text of the viewport. `Session::write_input`
  scrolls to the bottom first, so typing and pasting return there; output
  while the user is scrolled up does not move the viewport.
- `selection` ([ADR 0011](adr/0011-selection-and-clipboard.md)):
  `Screen::selection_press/drag/release`, `clear_selection`,
  `selected_text`. The selection is libghostty-vt's (owned by the
  terminal, follows scrolling); its gesture object turns clicks and drags
  into cell, word and line selections. `selection_autoscroll` tells that a
  drag at or past an edge of the grid asks to scroll;
  `selection_autoscroll_tick` scrolls one row and extends the selection
  (M7, ADR 0011 addendum "autoscroll"). `Frame` rows carry the selected
  columns. `Screen::encode_paste` encodes pasted text (bracketed with mode
  2004; control bytes become spaces); `Session::paste` queues it in 1 MiB
  chunks. OSC 52 writes become `Event::ClipboardWrite`; reads are denied.
  The selection clears in three places (ADR 0011 addendum):
  `Session::write_input` and `Session::paste` (the user typed), and
  `Screen::feed` when output changed the selected text
  (`selection_touched_by_output`: dirty flags of the selected active
  rows, then a hash of the selected text).
- `input`: `KeyEvent` in libghostty-vt's key model. `Screen::encode_key`
  encodes it with the options of the terminal's current modes;
  `Screen::encode_focus` encodes focus reports (mode 1004);
  `Session::send_key` and `Session::send_focus` write them to the PTY
  ([ADR 0010](adr/0010-keyboard-input.md)). In the legacy encoding,
  Ctrl+[, Ctrl+i and Ctrl+m send C0 bytes, not the encoder's CSI u
  (ADR 0010 addendum).
- `mouse`: `MouseEvent`, `MouseButton`, `MouseAction`. One libghostty-vt
  mouse encoder per `Screen` (motion deduplicated per cell, size = the
  grid). `Screen::encode_mouse` encodes an event with the terminal's
  current tracking mode and format; `Screen::mouse_tracking` tells whether
  a program has the mouse; `Screen::disable_mouse_reporting` switches
  modes 9, 1000, 1002, 1003 and the formats off; `Session::send_mouse`
  writes a report as one write, without scrolling and without clearing the
  selection ([ADR 0018](adr/0018-mouse-reporting.md)). The GUI decides
  which side gets a button (`view/route.rs`, `view/pointer.rs`).
- `link`: `Screen::link_at(Pointer)` finds the OSC 8 hyperlink or the
  plain-text URL under a pointer position and the cells to underline
  (hand-written scanner; viewport only, bounded work). `check_open` is the
  policy for opening a target (`http`, `https`, `mailto`, local `file`);
  `display_target` makes a target visible for the tooltip
  ([ADR 0019](adr/0019-links.md)).
- I/O and threads ([ADR 0007](adr/0007-pty-sessions.md)): libghostty-vt
  handles are not `Send`, so each terminal lives on the GTK main thread.
  `sat-term` exposes the PTY descriptor and a bounded read; the `sat`
  crate owns the GLib watches (below).

## sat-core

No GTK, no environment reads except the path helpers. ADR 0012 (config),
[ADR 0013](adr/0013-projects-model-and-saved-state.md) (model, state).

- `config`: the config file parser, `Config`, diagnostics, and
  `LinkCommand`, the parsed `link-command` value (program and arguments,
  `%s` for the target; ADR 0012 addendum).
- `model`: `Model` holds the projects in order, each with a stable `u64`
  ID (saved), a name, a start directory (`String`), a command (`String`,
  empty for the user's shell) and its shells in order (runtime `u64` IDs,
  not saved). A shell belongs to one project. Moves are
  `move_shell(shell, project, index)` and `move_project(project, index)`
  (`Move` is the value for both), so moving a shell to another project
  needs no model change. Pure functions for the GUI: `rows()`,
  `plan_drop()` (drop rules, `None` for a no-op or a refused drop),
  `drop_line()` (the row edge where a move lands, for the drop line),
  `shell_after_removal()`, `adjacent_shell()` (wraps around),
  `plan_shift()`. The caller passes the defaults for a new project.
- `state`: `state.json` under `$XDG_STATE_HOME/sat/` (`state_path`,
  `default_path`). `load(path, default_dir)` reads it (1 MiB, version 1,
  1000 projects, duplicate IDs dropped, names cleaned) and returns the
  projects and where they came from: first run (no file), loaded, or
  recovered (a bad file is renamed to `state.json.bad`). First run and
  recovery give one project "New Project" in the caller's directory.
  `save(path, projects)` writes atomically (temporary file, fsync,
  rename, fsync of the directory). `Model::from_saved` and
  `Model::to_saved` convert.
- `text`: the character filter for titles and names
  (`is_hidden_or_control`, `strip_hidden`; `sat` uses it for terminal
  titles and input method text), `clean_name`, `clean_dir`,
  `clean_command`.

## sat

- `main.rs`: the application and the `--automation` flag; it creates the
  `App` and presents the window.
- `app.rs` ([ADR 0014](adr/0014-sidebar-and-shells.md)): `App` owns the
  window (header bar, `GtkPaned` with the sidebar and an
  `AdwToastOverlay` around the `GtkStack` of the views; the overlay shows
  short messages, module `toast`), the `sat_core::model::Model` (the source
  of truth for projects, shells and order), a map from shell IDs to views,
  titles and program names, the visible shell and the state writer. New project, new shell (in the
  project directory, else `$HOME`; at the pane's grid size), show a shell,
  shell end (`Model::shell_after_removal` picks the next shell; else the
  "No shell open" status page), the window title (visible shell's title,
  else "sat"). At the start it loads the state file and opens no shell; it
  saves after each change of the saved projects, and never when a bad
  state file could not be moved away. A hidden view is not mapped: it does
  not draw, and its terminal gets the pane's size only when it is shown
  (`GtkStack` allocates the visible child only).
- `sidebar.rs` (ADR 0014): one flat `GtkListBox` (project header rows
  with an edit button and a "+" button, shell rows with the title or the program name),
  ordered by a sort function over `Model::rows()`; rows are kept across
  syncs. Widget names `project-ID`, `shell-ID`, `new-shell-ID`,
  `edit-project-ID`, `close-shell-ID`, `new-project`, `sidebar-list`.
  A shell row has an activity dot in its indent, transparent without a
  state (ADR 0017): `set_activity(shell,
  state)` sets the state of the row (one CSS class `activity-needs-you`,
  `activity-error`, `activity-done` or `activity-working`, the tooltip
  and the accessible description) and `activity(shell)` reads it back
  (`ShellActivity` of the automation interface).
  The selected row is the visible shell. The scrolled window
  has no scrollbar (`EXTERNAL`). The paned keeps the sidebar at 150-600 px.
  The sidebar reports user actions to `App` through callbacks; it does not
  own the model.
- `app/command_end.rs` (ADR 0014 addendum "The end of a command"): the
  notice for a project's command that ended in less than 5 s, and the
  queue of notices that wait for an open dialog. `App::new_shell` passes
  the project's command to `Terminal::start`
  (`SessionOptions::run_in_shell`); `Terminal` reports the exit status
  and the run time (`Ended`).
- `toast.rs`: short messages over the pane, one at a time (the copy
  notification; a command that did not start).
- `app/dialog.rs` ([ADR 0016](adr/0016-project-edit-dialog.md)): the project
  edit dialog (`AdwDialog`: name, directory and command entries, folder
  chooser, Cancel, Save, Delete). `App.edit` owns it while it is open; Save
  is sensitive only for a valid name, an existing directory and a usable
  command; Delete only without shells, after a confirmation (`App::ask`). The window keys do
  nothing while it is open. The "New Project" button opens it for the new
  project; the first shell opens when it closes (ADR 0016, addendum).
- `palette.rs` (M8 feature 1, ADR 0009 addendum "The project palette"): the
  project palette, opened by Ctrl+Shift+O (`AppShortcut::Palette`). An
  `AdwDialog` with a `GtkSearchEntry` in the header bar and a `GtkListBox`
  in a scrolled window (libadwaita 1.7 has no palette widget; the list is
  short and rebuilt on each change of the search text, so no list model).
  The list shows the projects in sidebar order whose name starts with the
  search text (case-insensitive prefix, `palette::matching`). Up and Down
  move the selection and keep it in view; Enter or a click on a row calls
  `App::palette_chosen`, which closes the palette and opens a shell as the
  "+" button does; Escape, Ctrl+Shift+O and a click outside close it. The
  module knows no `App`; `App.palette` owns it while it is open, and
  `dialog_open()` counts it, so the other window keys do nothing then. The
  window's key controller gets no key while a dialog is open, so a key
  controller on the dialog handles Up, Down, Escape and the toggle key. The
  list cannot take the keyboard focus (Tab included), so typing always goes
  to the search field. When the dialog closes itself (Escape, the toggle
  key, a click outside), the focus goes to the visible shell
  (`App::palette_closed`); after a choice the new shell keeps it.
- `sidebar/dnd.rs` ([ADR 0015](adr/0015-drag-and-drop.md)): drag and drop.
  A `GtkDragSource` per row (content: the row name; icon: a paintable of
  the row), one `GtkDropTarget` on the list that takes only the sidebar's
  own drags. A drop is `Sidebar::hit_test(y)` (row and half; the only
  layout-dependent step), then `App::drop_on` (`plan_drop`,
  `Model::apply`, sync, save); `DropRow` in the automation interface calls
  `drop_on` only. The drop line is a CSS class at the edge that
  `Model::drop_line` names; autoscroll is a tick callback within 40 px of
  the scrolled window's edges.
- `terminal.rs`: `Terminal`, one per shell, with the model's `ShellId`. It
  owns a `sat_term::Session` and its GLib watches: the PTY read watch at
  `DEFAULT_IDLE`, a write watch while input is pending, and the child
  watch that reaps the shell. After each read it drains the screen events
  (the title goes through `sanitize_title`) and answers `WaitForText`
  waiters. EOF or the child watch ends the shell once (`exited` callback;
  `App` removes the shell in an idle callback). For a project's command,
  EOF waits up to 1 s for the child watch and its exit status. The child watch outlives a
  dropped terminal, so that GLib reaps the child (ADR 0007 addendum). A
  redraw callback runs after output that changed the screen
  (`Screen::needs_redraw`); a `clipboard_write` callback takes OSC 52
  writes. The read watch runs below GTK's redraw priority, so the frame
  clock keeps its rate during a flood of output. A read that holds the
  main thread 10 ms or more (an image decode) is logged at debug level.
  It also owns the shell's `sat_term::activity::Activity` (ADR 0017,
  addendum "GUI"): it feeds it the events, each read, and an observation
  of the foreground program (`Session::program_running`, one `tcgetpgrp`)
  after each read and before a hide, keeps one GLib timeout for
  `next_deadline`, and calls `activity_changed` when the displayed state
  changes. `App` tells it when it is shown or hidden
  (`Terminal::set_visible`) and passes the state to `Sidebar::set_activity`
  (dot, CSS class, tooltip).
- Lifetimes ([ADR 0014](adr/0014-sidebar-and-shells.md) addendum
  "Lifetimes"): `App` owns the views, each view owns its terminal, the
  terminal owns its session and sources. Closures that GLib, GTK or the
  terminal keep hold weak references only; the view is the input method's
  client widget only while realized, and `App` unsets the window focus
  before it removes a focused view. `live.rs` counts terminals and views
  (`LiveObjects` in the automation interface; `sat_term::live_sessions`
  counts sessions).
- `view.rs`: `TerminalView`, a `gtk::Widget` subclass that draws one
  terminal (ADR 0006): grid at the top left, background fill, focus
  (hollow cursor without it), screenshot to PNG. Images (ADR 0021,
  addendum "GUI"): one GLib timeout redraws for the next animation frame
  (at least 8 ms ahead) while the view is mapped; the unmap removes it
  and drops the image textures. It takes the focus on a
  click and handles keys with an `EventControllerKey` and an
  `IMMulticontext`; the preedit text is drawn at the cursor.
- Sizing: on each size allocation the view computes
  cols = floor(width / cell width) and rows = floor(height / cell height)
  in device pixels (at least 1×1, at most 1000×500) and calls
  `Terminal::resize` (PTY window size with pixels, and libghostty-vt's
  reflow) when the grid changes. GTK allocates once per frame, so dragging
  the window edge or the sidebar handle resizes at most once per frame.
  The pixels left at the right and bottom show the background. The
  renderer clears its row cache when the grid changes. The view's natural
  size is 100×30 cells; the window's default size fits it
  (`view::natural_size`, measured before any view exists). A new terminal
  starts at the grid that fits the pane (`view::grid_for`).
- `input.rs`: GDK key events to `sat_term::input::KeyEvent` (ADR 0010),
  and `intercept()`, the one place where sat takes keys for itself before
  the encoder (Shift+PgUp/PgDn, Ctrl+Shift+C/V, the font size keys, the window keys
  including Ctrl+Shift+O for the palette).
- Mouse ([ADR 0018](adr/0018-mouse-reporting.md), addenda "GUI" and
  "GUI (M4 feature 2b)"): `view/route.rs` (no widgets and no event
  loop; it only uses GDK constants) has
  `pointer_target`, the one place that decides at each press whether the
  program (mouse reports), sat (selection, paste) or nobody (the focus
  click) gets a button; `Held`, which keeps that decision per button until
  the release; `FocusClick`, which tells the focus click (the view has no
  keyboard focus, the window is not active, or a window activation came
  just before the press); `pointer_shape` (arrow, I-beam, or the hand over
  a shown link; Shift changes the arrow to the I-beam, and Ctrl shows a
  link); `LinkClick`, which pairs the press and the release of a Ctrl+click
  on a link; and `link_mods_held`, which tells whether the modifiers that
  show links are held.
  `view/pointer.rs`: an `EventControllerLegacy` in the capture phase sees
  the raw button, motion and key events first; it sends reports with
  `Terminal::send_mouse`, stops the press and release of a reported button
  and of the focus click, so that sat's gestures (left-button selection
  with `GestureDrag`, middle-button paste of PRIMARY with `GestureClick`)
  only see sat's buttons, and updates the pointer shape with Shift and Ctrl.
  A 15 ms GLib timer runs the selection autoscroll while the drag asks for
  it (M7; 2-pixel edge zones in `autoscroll_y`).
  `Terminal::program_has_mouse` (tracking on, view at the bottom, cell size
  known) is the input of these decisions; the terminal calls the view's
  `set_mouse_changed` callback when it changes, and switches mouse
  reporting off when its foreground observation sees the program end.
  `clipboard.rs`: the GDK clipboards (CLIPBOARD, PRIMARY). The renderer
  draws selected cells inverted.
- Links ([ADR 0019](adr/0019-links.md), addendum "GUI (M5 feature 3a)"):
  `pointer_target` gives a left press with Ctrl on a link the target
  `Link`, where sat gets the button (no program has the mouse, or Shift
  is held) and the press is not the focus click; only that press runs the
  hit test (`Terminal::link_at`, which calls `sat_term::Screen::link_at`).
  The legacy controller stops its press and release, so neither the
  selection nor the program sees them. `route::LinkClick` decides at the
  release: no drag beyond GTK's drag threshold, and the same target under
  the release position. `opener.rs` opens the target: `check_open` first,
  then `gtk::UriLauncher` (GNOME's default application) or the
  `link-command` program through `gio::SubprocessLauncher` (no shell,
  sat's own environment, an activation token from the display's launch
  context). Addendum "GUI (M5 feature 3b)", `view/link.rs`: while the
  link modifiers are held (`route::link_mods_held`: Ctrl; Ctrl+Shift while
  the program has the mouse) and the pointer is over the view, the view
  keeps the link under the pointer (`Hover`): a hit test when the
  modifiers become held, when the pointer enters another cell, and at most
  once per frame after the screen changed (a tick callback that the
  redraw callback schedules). The renderer draws its underline over the
  cached rows (`DrawParams::link`), the pointer shape is `pointer`, and a
  GTK tooltip (a wrapping label) shows `display_target`. Ctrl comes from
  key and pointer events as Shift does; losing the keyboard focus or the
  pointer, or an unmap, ends the hover. A right press on a link where
  sat gets the button (`PointerTarget::LinkMenu`, no other button down)
  opens a `gtk::PopoverMenu` (a child of the view) with the actions
  `link.open` (insensitive when `check_open` refuses) and `link.copy`
  (CLIPBOARD), on the target of the press.
- Scrolling: an `EventControllerScroll` on the view, both axes.
  `scroll_target` is the one place that decides where a scroll goes: wheel
  reports when the program has the mouse (one per notch, one per cell
  height of touchpad movement, both axes); else the scrollback in the
  primary screen (3 rows per wheel step; touchpad deltas accumulate) or
  Up/Down arrow keys in the alternate screen when mode 1007 is on
  (full-screen programs). sat's own scrolling is vertical only. No
  scrollbar (product requirement 7).
- The terminal view has the widget name `view-ID` (for `WidgetBounds`).
- `render/` ([ADR 0006](adr/0006-renderer.md)): the renderer builds
  render nodes in `snapshot()`: `model` (cell metrics in device pixels,
  color resolution, run merging), `text` (Pango glyph runs on the grid),
  `boxdraw` (U+2500–U+259F in code), `mod` (two cached nodes per row,
  backgrounds and text with decorations, keyed by the libghostty-vt row
  ID and reused while the row is not dirty; the link underline and the
  cursor over the cached rows), `image` ([ADR 0021](adr/0021-inline-images.md),
  addendum "GUI": the texture cache per terminal, keyed by image ID and
  generation, with memory textures only for images that a frame draws;
  the destination of a placement and the scaled texture bounds, cut at
  the grid). One frame draws the default background, images below the
  backgrounds, the row backgrounds, images below the text, the row text,
  images above the text, the link underline, the cursor and the preedit.
  `Renderer::draw` first advances the image animations
  (`Screen::tick_animation`) and returns the next frame time.
- `settings.rs` ([ADR 0012](adr/0012-config-file.md), user reference
  [config.md](config.md)): sat reads `$XDG_CONFIG_HOME/sat/config` once in
  `main` (`settings::init`) and logs each diagnostic with `warn!`;
  `settings::get()` gives the effective settings (font overrides,
  `ScreenOptions` and the `link-command`) to every terminal and to the
  opener. No live reload. sat-core's `Rgb` and
  `CursorStyle` are converted here to sat-term's types: sat-core does not
  depend on sat-term, so both crates have their own.
- `font.rs`: the terminal font: the GNOME monospace font, with
  `font-family` and `font-size` from the config; `next_size` for the font
  size keys (1-point steps, 1–200 pt). Each view keeps its own size
  override (product: font size per terminal); Ctrl+0 returns to the
  configured size.
- `data/net.senko.Sat.desktop.in` and `tools/render-desktop.sh`: the
  desktop file for `just install` (the file name equals the application
  ID, so GNOME matches the window to the launcher).
- `automation.rs` ([ADR 0009](adr/0009-automation-interface.md)): with
  `--automation`, sat is `NON_UNIQUE` and exports the D-Bus interface
  `net.senko.Sat.Automation` at `/net/senko/Sat/Automation`, under its own
  bus name `net.senko.Sat.Automation`. The introspection XML in
  `automation.rs` is the full method list. Without the flag, the
  interface does not exist.

## External components

- **libghostty-vt 1.0.2** (ADR 0003): built from the pinned source tarball
  with Zig 0.17.1 by the build script of `libghostty-vt-sys`, and linked
  statically. `tools/fetch-deps.sh` downloads the inputs once into
  `~/.cache/sat/` and creates `deps/` in the checkout, with links to the
  pinned versions; `.cargo/config.toml` points
  the build script there, so builds need no network.
- **libghostty-rs** (`libghostty-vt` crate, git revision pinned in
  `Cargo.toml`): the safe Rust API over the C API.
- **GTK 4.18, libadwaita 1.7** (system libraries, Debian 13) through
  gtk4-rs and libadwaita-rs.
