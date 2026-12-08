# ADR 0015: Drag and drop in the sidebar; real input in tests with XTest

Date: 2026-12-08. Status: accepted.

## Context

M2 works item 10: a shell row can be dragged to another place in its
project, a project row to another place among the projects (with its
shells); a line shows where the row will land; a shell dropped on another
project does nothing; near the top or bottom edge the sidebar scrolls
during a drag. ADR 0013 put the drop rules into `sat_core::model::plan_drop`
and ADR 0014 made the sidebar a flat `GtkListBox` that sorts its rows by
the model.

The M2 survey ([m2-survey.md](../m2-survey.md), sections 2 and 3) showed
that real GTK drags work under the test harness's Xvfb when the test sends
pointer events with the X extension XTEST, and that a drop seam that takes
a y coordinate depends on the layout: after a reorder the row allocations
are stale until the next frame, and a second drop in the same frame hit
the wrong row.

## Decision

**Drag sources and the drop target** (`crate::sidebar::dnd`).

- Each row has a `GtkDragSource` (action MOVE). The content is the row's
  widget name (`project-ID`, `shell-ID`) as a string. The drag icon is a
  `GtkWidgetPaintable` of the row, with the hot spot where the pointer
  took the row.
- The list has one `GtkDropTarget` (type string, action MOVE). It takes
  only a drag that a row of the same sidebar started, and only when the
  dropped string names that row: a string dragged from another program
  is refused.

**The seam: two steps.**

- `Sidebar::hit_test(y) -> (row, half)`: the row under the pointer (list
  coordinates) and its upper or lower half. Above the first row: the
  first row's upper half; below the last: the last row's lower half. The
  only step that depends on the layout.
- `App::drop_on(dragged, target, half)`: `plan_drop` decides the move or
  refuses it; `Model::apply` changes the model; the sidebar syncs (it only
  sorts again, so the row widgets, the selection and the focus stay); a
  project move is saved (ADR 0013; shells are not saved). The visible
  shell does not change.
- The drop handler calls both. The automation method `DropRow(dragged,
  target, half)` calls `drop_on` only: fast, deterministic tests of the
  rules with no layout in between. The XTest tests cover `hit_test` and
  the GTK plumbing.

**Drop line.** The motion handler hit-tests the pointer and asks the
application for the line: `plan_drop` gives the move, and
`Model::drop_line(move)` the row edge where the moved row lands (above the
row that will follow it, else below the row that will precede it). This is
not always the row under the pointer: a project dropped on a shell of
another project lands after that project, so the line is at the next
project's header. The line is the CSS class `drop-above` or `drop-below`
on that row (an inset box shadow of 2 px in `--accent-bg-color`). A drop
that the rules refuse or that changes nothing shows no line, and the
motion handler returns no action, so GTK shows the "no drop" pointer.

**Autoscroll.** GTK 4.18 has no autoscroll for drop targets. Within 40 px
of the top or bottom edge of the scrolled window (a third of its height
when it is lower than 120 px), a tick callback on the scrolled window
moves the vertical adjustment, at up to 900 px/s at the edge and at least
a tenth of that (linear in the distance). The time step of one tick is at
most 0.1 s, so that the list does not jump after a slow frame. While it
scrolls, the drop line follows the row under the pointer. It stops when
the pointer leaves the edge zone, when the drag leaves the list, at the
drop and at the end of the drag.

**Tests with real input: XTest through x11rb.**

- `x11rb` 0.13 (MIT OR Apache-2.0; pure Rust, no libX11 or libxcb; feature
  `xtest`, default features off) is a dev-dependency of the `sat` crate
  only. It brings `x11rb-protocol` (MIT OR Apache-2.0) and `gethostname`
  (Apache-2.0); `rustix` and `windows-link` were in the tree already.
  `cargo deny` passes. sat's binary does not contain them, so
  `THIRD_PARTY_NOTICES.md` does not change (ADR 0004).
- The harness module `support::xtest` connects to the Unix socket of the
  Xvfb display that the harness started for the test, without
  authorization data and without reading `DISPLAY` or `XAUTHORITY`, so it
  cannot reach another display. It finds sat's window by `_NET_WM_PID`
  (the largest mapped top-level window of sat's PID; a drag adds a small
  icon window), and maps a widget's bounds (`WidgetBounds`: the bounds in
  the window plus `GtkNative::surface_transform`, the client-side
  decoration's shadow) to screen coordinates with the window's position.
  Without a window manager the X focus follows the pointer.
- Pacing without fixed pauses: after each XTEST event, one X round trip
  (the server has handled the event), then `WaitFrames(1)`: a frame of
  sat's window first delivers the input that GDK has read (the frame
  clock's flush-events phase) and then runs the tick callbacks, where the
  reply is sent. Later state is waited for with `Sat::wait_for`: the drag
  state (`DragState`: dragged row, row under the pointer, drop line), the
  model order, the scroll position, the focused widget, the visible
  shell. `Sat::widget_bounds` waits two frames before it reads the
  bounds, so that the layout of the last change is done.
- Before the release of a drag, the test waits until `DragState` shows the
  expected row under the pointer and the expected line, plus one frame,
  so that the drop target's answer reaches the drag source.

## Consequences

- Real drags, the wheel on the sidebar, the list's keyboard navigation,
  the focus chain into a row's "+" button and the window's key controller
  are tested through GTK's own event handling (`tests/dnd.rs`,
  `tests/sidebar_input.rs`, the leak test in `tests/shell_keys.rs`).
- A click on a project row gives it the keyboard focus (GTK's list
  behaviour; the row cannot be selected or activated). From there the
  arrow keys move through the rows (a shell row that gets the cursor is
  selected and its shell shown) and Tab reaches the row's "+" button.
- Owner checks: the look of the drag icon and the drop line, the drag on
  Wayland (the tests use GDK's X11 backend; the Wayland data-device path
  is not tested), touchpad scrolling of the sidebar (XTEST has only wheel
  buttons 4 and 5, no smooth scrolling).
- The wheel quirk of the survey (for 1-3 s after wheel events GTK sets the
  sidebar's scroll position back each frame, so an autoscroll right after
  a wheel scroll may not move): tests do not mix wheel events and
  autoscroll in one run of sat. Users may see it; the cause is not known
  (backlog).
- Moving shells between projects later is a change in `plan_drop` (and
  `drop_line` handles a shell moved into an empty project already).
- Sources: GTK 4 documentation of `GtkDragSource`, `GtkDropTarget`,
  `GtkWidgetPaintable`, `GtkListBox` (`row_at_y`), `GtkNative`
  (`surface_transform`), `GdkFrameClock` (frame phases) and
  `gtk_widget_add_tick_callback`; the X11 XTEST extension protocol and the
  x11rb documentation; EWMH (`_NET_WM_PID`). The M2 survey spike (sat's
  own code, branch `spike/m2-sidebar`). No code from other projects.
