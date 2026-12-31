# ADR 0009: Automation interface

Date: 2026-12-08. Status: accepted.

## Context

ADR 0005 decided that sat exports a D-Bus interface for GUI tests, only
when it starts with `--automation`, and left the method list to M1.
ADR 0008 decided that GUI tests run on Xvfb with a private D-Bus session.

## Decision

- **Name and path.** Bus name `net.senko.Sat.Automation`, object
  `/net/senko/Sat/Automation`, interface `net.senko.Sat.Automation`, on
  the session bus. sat uses gio's D-Bus API (no extra crate).
- **Off by default.** Only with `--automation`. In that mode the
  application is `NON_UNIQUE`: it never attaches to another sat instance,
  and no other instance reaches it. A `NON_UNIQUE` GApplication has no bus
  connection of its own, so the automation module connects to the session
  bus itself and owns the name. When the name is owned and the object is
  exported, sat prints one line, `sat-automation-ready`, to stdout. If
  another instance owns the name already, sat quits with status 1.
- **Shell IDs** are `u64` and are not reused within one run. M1 has one
  shell, ID 1 (from M2 on, many; see the addenda).
- **Methods (M1; the addenda add more, and the introspection XML in
  `automation.rs` is the full list):**
  - `Shells() -> at`
  - `ScreenText(t id) -> s`: plain text of the visible screen.
  - `SendText(t id, s text)`: bytes to the PTY, as typed (no key
    encoding).
  - `WaitForText(t id, s needle, u timeout_ms) -> b`: replies `true` as
    soon as the screen contains the needle (checked at once and after each
    read), `false` at the timeout (at most 600 s) or when the shell ends.
    Tests wait on the server side; they do not poll.
  - `WindowTitle() -> s`
  - `Quit()`
- **Errors** are D-Bus errors: `net.senko.Sat.Error.UnknownShell`,
  `net.senko.Sat.Error.Failed`, `org.freedesktop.DBus.Error.InvalidArgs`.
- **Growth.** Later milestones add methods to the same interface
  (projects, shells, key events, screenshots, tab states). A method is not
  removed or changed without a new ADR.

## Consequences

- Other programs on the owner's session bus cannot send input to shells:
  the interface does not exist unless sat starts with `--automation`.
- The GUI test harness (`crates/sat/tests/support/`) starts Xvfb, a
  private `dbus-daemon` and sat with a cleared environment for each test.
  The tests need `Xvfb` and `dbus-daemon` installed.

## Addendum: methods for the renderer (2026-12-08)

Methods added for the renderer (M1 feature 3):

- `Screenshot(t id, s path)`: renders the terminal view of shell `id` at
  device resolution (the surface scale) and writes a PNG to `path`,
  which must be absolute (`org.freedesktop.DBus.Error.InvalidArgs`
  otherwise). An existing file at `path` is replaced. The image covers the whole view. Errors (no size yet, no
  renderer, write failure): `net.senko.Sat.Error.Failed`.
- `FeedOutput(t id, ay data)`: feeds `data` to the terminal as if the
  shell had written it (answers to queries go to the shell), then
  handles title, waiters and redraw as after a read. At most 16 MiB per
  call (`org.freedesktop.DBus.Error.LimitsExceeded`). For render tests
  that need exact screen content without a prompt.

Both exist only with `--automation`, like the other methods.

## Addendum: methods for keyboard input (2026-12-08)

- `SendKeys(t id, as accelerators)`: each string is a GTK accelerator
  (`<Control>c`, `Up`, `F1`, `ccaron`); each becomes a press and a release
  through the real key mapping and encoder, not through the input method
  (ADR 0010). A keyval without a key on the layout is sent as text. At
  most 1000 keys per call; an invalid string fails the whole call with
  `org.freedesktop.DBus.Error.InvalidArgs` and sends nothing.
- `SetFocus(t id, b focused)`: focuses the terminal view, or clears the
  window focus.

## Addendum: methods for resizing (2026-12-08)

- `GridSize(t id) -> (qq)`: columns and rows of the terminal.
- `ViewGeometry(t id) -> (uuuu)`: cell width and height, view width and
  height, in device pixels.
- `WindowSize() -> (ii)`: the window's size.
- `SetSidebarWidth(i px)`: the position of the sidebar handle.
- `SetWindowSize(i w, i h)`: the default size of the mapped window. Under
  Xvfb without a window manager this resizes the window; GTK limits it to
  the monitor size.

## Addendum: methods for scrolling (2026-12-08)

- `Scroll(t id, d dy)`: a scroll of `dy` wheel steps (positive: down;
  fractions allowed; finite, at most 10,000 in size) through the code of
  the scroll controller.
- `ScrollPosition(t id) -> (ttt)`: offset of the viewport's top row,
  total rows (scrollback and visible), visible rows.
- `SendKeys` sends the keys that `input::intercept` takes (Shift+PgUp,
  Shift+PgDn) through the same shortcut code as the keyboard.
- Change: `ScreenText` and `WaitForText` see the viewport, not the
  scrollback. Tests use `Scroll` to look at older lines.

## Addendum: methods for selection and clipboard (2026-12-08)

- `MouseClick(t id, u col, u row, u button, u count)`: `count` (1 to 3)
  clicks with `button` (1 left, 2 middle, 3 right; right does nothing) at
  the middle of the cell, through the code of the real pointer events. A
  cell outside the grid, or a bad button or count: `InvalidArgs`.
- `MouseDrag(t id, u col0, u row0, u col1, u row1)`: press, drag and
  release with the left button; both cells are in the selection.
- `SelectionText(t id) -> s`: the selected text; empty without one.
- `ClipboardText(s which) -> s`: the text of the GDK clipboard
  `clipboard` or `primary` (empty when it holds no text).
  `SetClipboardText(s which, s text)`: sets it (at most 64 MiB,
  `LimitsExceeded`). A bad `which`: `InvalidArgs`.

## Addendum: font size (2026-12-08)

- `FontSize(t id) -> d`: the font size of the terminal's view in points.
- `SendKeys` sends the font size keys through `input::intercept` like
  the keyboard. Keypad keyvals are sent as with Num lock on (no Shift).

## Addendum: frame statistics (2026-12-08)

- `FrameStats(t id, b reset) -> (t, t)`: the number of draws of the
  terminal's view and the longest gap between two consecutive draws in
  microseconds, since the last reset (or the start). The first gap starts
  at the reset. With `reset` true, the counting starts again after the
  reply (the reply still has the old values). The view stamps each draw in
  its snapshot (one `Instant`); nothing requests a frame. Used by the
  throughput test (`crates/sat/tests/throughput.rs`).

## Addendum (2026-12-08): the full method list

The base text and the addenda add methods one feature at a time. The
introspection XML in `crates/sat/src/automation.rs` is the full list, and
each method has a test in `crates/sat/tests/`. `WindowSize` reports the
window without its frame: 10 px less than the size that `SetWindowSize`
sets (the test harness keeps this in `WINDOW_SHADOW`).

## Addendum (2026-12-08): projects, shells and the sidebar (M2)

The shell list is dynamic (ADR 0014). Every method with a shell ID works
for any live shell, and gives `net.senko.Sat.Error.UnknownShell` for an
ID that never existed or whose shell ended. `Shells()` lists the shells
in sidebar order. sat opens no shell at start: the test harness opens one
with `NewShell` (it gets ID 1).

- `Projects() -> a(tssat)`: per project in order: ID, name, start
  directory, shell IDs in order.
- `NewProject() -> (tt)`: as the "New Project" button: a project "New
  Project" in `$HOME` and a shell in it, shown. When the shell cannot
  start: `net.senko.Sat.Error.Failed` (the project stays).
- `NewShell(t project) -> t`: as the "+" button of the project: a shell
  at the end of the project, shown and focused. An unknown project:
  `net.senko.Sat.Error.UnknownProject`.
- `ShowShell(t id)`: as a click on the shell's row: shown and focused.
- `VisibleShell() -> (tb)`: the shell in the pane (0 when none; IDs start
  at 1) and whether its view has the keyboard focus.
- `ShellActivity(t id) -> s`: what the row of the shell shows (ADR 0017,
  "GUI"): `needs-you`, `error`, `done`, `working`, or an empty string
  (no state; always for the visible shell). An unknown shell:
  `net.senko.Sat.Error.UnknownShell`.
- `SidebarRows() -> a(ssb)`: the rows in the order that the list shows
  them (read from the widgets, not the model): widget name (`project-ID`,
  `shell-ID`), label text, selected.
- `SidebarWidth() -> i`: the allocated width of the sidebar.
  `SetSidebarWidth` is now limited to 150-600 px.
- `SidebarScroll() -> (dddb)`: the vertical adjustment of the sidebar
  (value, upper, page size) and whether a vertical scrollbar is visible.
- `ActivateWidget(s name)`: finds the widget with this name in the main
  window and acts as a click: a button is clicked at once (GTK's own
  `activate` of a button clicks after a delay), another widget is
  activated (a list row is selected and activated). No such widget:
  `org.freedesktop.DBus.Error.InvalidArgs`; a hidden or insensitive one,
  a row that cannot be activated (a project row), a widget that does not
  react to activation, or a widget whose name is still GTK's default (its
  class name, for example "GtkPaned"): `net.senko.Sat.Error.Failed`, so
  that a test cannot pass by acting on nothing or on the wrong widget.
  Feature 5 extends it to dialogs.

## Addendum (2026-12-08): closing shells, dialogs, window keys (M2 feature 3)

- `CloseShell(t id)`: as the close button of the shell's row: at the
  prompt the shell closes at once; with a program running in the
  foreground a dialog opens. An unknown ID:
  `net.senko.Sat.Error.UnknownShell`; another dialog is open:
  `net.senko.Sat.Error.Failed`. The close button is also reachable with
  `ActivateWidget("close-shell-ID")`.
- `Alert() -> (s heading, s body, as responses)`: the open dialog; empty
  strings and an empty array when none is open. The response IDs are in
  button order, Cancel first (`cancel`, then `close` or `quit`).
- `AlertRespond(s response)`: answers the open dialog as a click on that
  button, and closes it. No dialog open, or a response that the dialog does
  not have: `org.freedesktop.DBus.Error.InvalidArgs`. Feature 5 uses it for
  the delete confirmation of the edit dialog.
- `SendKeys(0, accelerators)`: shell ID 0 is the window: only sat's own
  window keys are valid (ADR 0010 addendum); any other accelerator gives
  `InvalidArgs` and nothing runs. It tests the keys when no shell is open.
  `SendKeys` with a shell ID runs a window key on the visible shell, not on
  the shell of the ID.
- `Quit` still quits at once, without the confirmation dialog.
- `LiveObjects() -> (t terminals, t views, t sessions)`: how many
  terminals, terminal views and PTY sessions exist in sat now (live-instance
  counters, ADR 0014 addendum "Lifetimes"). Tests use it to check that a
  closed or ended shell frees its terminal. Takes no arguments; it reads
  counters and changes nothing.

## Addendum (2026-12-08): drag and drop, real input (M2 feature 4)

Methods for drag and drop in the sidebar and for the tests with real
input through XTest (ADR 0015):

- `DropRow(s dragged, s target, s half) -> b moved`: drops the row
  `dragged` on the upper (`above`) or lower (`below`) half of the row
  `target`, through the same code as the drop handler after its hit test
  (`App::drop_on`: `plan_drop`, the model, the rows, the saved state).
  Row names as `SidebarRows` gives them. `moved` is false when the rules
  refuse the drop or it changes nothing. A name that is not a row of the
  sidebar now (also a shell that ended) or another half:
  `org.freedesktop.DBus.Error.InvalidArgs`.
- `DragState() -> (s dragged, s hover, s line, s half)`: the row that a
  drag of the sidebar drags, the row under the pointer at the last drag
  motion over the list, and the row with the drop line and its edge
  (`above`, `below`). Empty strings for what is not there. Tests wait for
  it before they release the button.
- `WidgetBounds(s name) -> (d x, d y, d width, d height)`: the bounds of
  the widget with this name in the main window, in logical pixels in the
  window's surface (the X window under Xvfb): its bounds in the window
  plus the shadow of the client-side decoration. No such widget:
  `InvalidArgs`; a widget whose name is GTK's default (its class name) or
  that is not mapped: `net.senko.Sat.Error.Failed`. The bounds are those
  of the last layout: read them after a frame (`Sat::widget_bounds` waits
  two).
- `FocusedWidget() -> s`: the name of the main window's focus widget
  (GTK's default name, the class name, when sat set none, for example
  `GtkText`); empty without a focus widget. Terminal views are `view-ID`
  (addendum of 2026-12-09).
- `WaitFrames(u count)`: replies after `count` (1 to 1000, else
  `InvalidArgs`) frames of the main window's frame clock. A frame first
  delivers the input events that GDK has read, so after the reply sat has
  handled the input that reached it before the call. The XTest helper
  paces its events with it.
- The scrolled window of the sidebar has the widget name `sidebar-list`
  (for `WidgetBounds`).

## Addendum (2026-12-08): widgets in dialogs, entry text (M2 feature 5)

For the project edit dialog (ADR 0016):

- `ActivateWidget(s name)` now also finds widgets outside the main window's
  own content: it searches the main window's tree first (an `AdwDialog` is
  part of it) and then every other toplevel (for example a file chooser
  window). The strict rules stay: only a widget with a name that sat set
  (not GTK's default class name), shown and sensitive; a button is
  clicked; anything else must be activatable. An unknown name is
  `InvalidArgs`; an insensitive or hidden widget, or one without an own
  name, is `net.senko.Sat.Error.Failed`.
- `SetWidgetText(s name, s text)`: sets the text of a named `GtkEditable`
  (an `AdwEntryRow`, `GtkEntry`) as if the user typed it: the `changed`
  signal runs. Same lookup and strict rules as `ActivateWidget`; the
  widget must be shown, sensitive and editable, else `Failed` ("not an
  editable text" for a widget of another type). The text may have at most
  64 KiB (`LimitsExceeded`). Control and bidi characters are not filtered
  here: the dialog cleans them when it saves.
- `WidgetState(s name) -> (b visible, b sensitive, s text)`: read-only;
  the text of an editable, else empty. Same lookup rules. Tests use it to
  check that Save and Delete are sensitive or not without pressing them.
- `LiveDialogs() -> t`: the number of dialogs that sat opened (edit
  dialogs, confirmations) and that still exist as objects. Tests use it to
  check that a closed dialog is freed (ADR 0016, "Lifetimes").

## Addendum (2026-12-08): the status page (M2 gap tests)

`WidgetState` changes in two ways. `visible` is true when the widget is
visible and its parent shows it as a child (`gtk_widget_get_child_visible`):
the page of a `GtkStack` that is not the visible one reports false. For an
`AdwStatusPage`, `text` is its title, a newline and its description. The
"No shell open" page has the widget name `status-page`.

## Addendum (2026-12-09): mouse reports (M4 feature 2a)

No new methods. Changes (ADR 0018, addendum "GUI"):

- `MouseClick` and `MouseDrag` go through the routing of the real pointer
  events, without modifiers: while the program has the mouse, they are
  reported to it (press, motion, release) and clear the selection;
  otherwise they act as before (selection, PRIMARY paste). The right
  button gives the view the focus when sat gets it.
- `Scroll(id, dy)` sends wheel reports while the program has the mouse,
  at the last pointer position over the view (the top left cell when the
  pointer has not been over it).
- The terminal view has the widget name `view-ID` (ID of the shell), so
  `WidgetBounds("view-ID")` gives its bounds and `FocusedWidget` returns
  `view-ID` when a terminal has the focus. Tests with real pointer events
  aim at cells with `Sat::cells`.

## Addendum (2026-12-09): pointer shape and focus click (M4 feature 2b)

- `PointerShape(t id) -> s`: the name of the cursor that the terminal
  view has set (`default` for the arrow while the program has the mouse,
  `text` for the I-beam; ADR 0018, addendum "GUI (M4 feature 2b)"). An
  unknown shell: the usual error of the view methods.
- `MouseClick` and `MouseDrag` are never the focus click: they act as
  clicks into a focused view. The focus click needs real events (XTEST).

## Addendum (2026-12-10): links (M5 feature 3b)

Read-only methods for the link hover and the link menu (ADR 0019,
addendum "GUI (M5 feature 3b)"). An unknown shell: the usual error of the
view methods.

- `LinkHover(t id) -> (s target, a(qqq) spans, s tooltip)`: the link that
  the view shows under the pointer while the link modifiers are held:
  its target, its spans (viewport row, first column, last column, both
  inclusive) and the text of its tooltip (the escaped target, cut after
  500 characters). An empty target, no spans and an empty tooltip when it
  shows none.
- `LinkMenu(t id) -> (b open, s target, a(sbdddd) items)`: whether the
  link menu is open, the target that its items act on, and per item its
  label, whether it is enabled, and the bounds of its label (x, y,
  width, height) in the coordinates of the window's surface, as
  `WidgetBounds` gives them (the menu is a popup surface; its position
  relative to the window's surface is added). Closed: `false`, an empty
  target and no items.
- No method opens the menu or activates an item: tests use real input
  (`MouseClick` with button 3 goes through the same routing and opens
  the menu on a link; XTEST clicks at the bounds of an item, and Escape).
- `MouseClick` with button 3 on a link opens the link menu where sat gets
  the button; the right button elsewhere still only gives the view the
  focus.

## Addendum (2026-12-10): the copy notification (M6 feature 2)

- `Notification() -> (s, as)`: the text of the copy notification that
  shows now (empty for none; sat's own record, cleared when the toast is
  dismissed), and the texts of the labels under the children of the toast
  overlay other than the stack (what is really in the widget tree; a
  toast that is leaving can still be there for the length of its
  animation).
  See ADR 0011 addendum "the copy notification". Since M10 it reports
  each short message of the module `toast`, also the one about a command
  that did not start (ADR 0014).

## Addendum (2026-12-11): the stored pointer position (M6 maintenance)

- `PointerPosition(id) -> (b, dd)`: whether the view of shell `id` has a
  stored pointer position, and that position in view coordinates. The
  view stores it at each pointer event and at the enter of the pointer;
  the leave does not clear it. `Scroll` (and any code that calls
  `on_scroll` without a position) uses it.
- Why: `Scroll` is not ordered with XTEST events. After an
  `Xtest::move_to` the view can get the motion in a later frame, and a
  `Scroll` call then uses the old position. Tests wait with
  `Sat::wait_pointer_at` (through `Xtest::move_into_view`) before such a
  call.

## Addendum (2026-12-12): the selection autoscroll (M7)

- `SelectionAutoscroll(id) -> b`: whether the timer of the selection
  autoscroll of the view of shell `id` runs (ADR 0011 addendum
  "autoscroll"). Tests wait for it (`Sat::wait_autoscroll`) to show that
  the scrolling stopped: without the timer the view cannot scroll, so no
  fixed pause is needed.

## Addendum (2026-12-13): the project palette (M8 feature 1)

- `PaletteState() -> (b open, a(ss) rows, i selected, s query)`: whether
  the project palette (Ctrl+Shift+O) is open; the shown rows in order, each
  as the project name and its start directory; the index of the selected
  row (-1: none); the text of the search field. Closed: false, no rows,
  -1, empty.
- The widgets have names for `WidgetBounds`, `WidgetState` and
  `FocusedWidget`: `palette-search` (the entry), `palette-text` (the text
  widget inside, which holds the focus), `palette-list`, `palette-scroll`,
  `palette-row-ID` (ID: the project ID). `SendKeys(0, ...)` accepts
  `<Ctrl><Shift>o`. `LiveDialogs` counts the palette.
- Tests use real keys and clicks (XTest) and read the result with
  `PaletteState` (`crates/sat/tests/palette.rs`).

## Addendum (2026-12-20): Images (M9 feature 2)

- `Images(t id) -> (a(usiiiuub) images, u textures, b animating)`: the
  images of the last frame that the view of shell `id` drew, in drawing
  order. Each: image ID, layer (`below-background`, `below-text`,
  `above-text`), z-index, and the destination after the cut at the grid
  in device pixels from the top left of the grid (x, y, width, height;
  zero size when nothing of it is on the grid), and whether a texture was
  drawn (false when the image has no pixels). Then the number of image
  textures that the view keeps, and whether its animation timer runs.
  A view that never drew an image reports an empty list, 0 and false.
- The list changes only when the view draws, so a changed list proves a
  draw. The texture count and the timer are current (an unmap drops the
  textures and the timer at once).
- Errors: `UnknownShell` for an ID that names no shell, `InvalidArgs` for
  arguments of the wrong type, `Failed` while the view is drawing (not
  reachable from D-Bus in practice).
- Tests: `crates/sat/tests/images.rs` (works items of M9), and the
  checks of the image goldens and throughput cases.
