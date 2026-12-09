# ADR 0018: Mouse reporting

Date: 2026-12-09. Status: accepted (the `sat-term` part; the GUI routing
is a separate feature and extends this ADR).

## Context

M4 gives programs that ask for the mouse (vim with `mouse=a`, htop, less,
Claude Code) the mouse events. The owner's choices are in the ground rules
("Decisions for M4"); the works list is in `docs/roadmap.md`; the survey is
`docs/m4-survey.md`. libghostty-vt has a mouse encoder with a safe Rust
API (all tracking modes and formats, motion deduplicated per cell, cell
clamping). This ADR records how `sat-term` uses it. It does not depend on
GTK, so its tests run without a display.

Protocol: <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>,
section "Mouse Tracking".

## Decision

**Types** (`sat_term::mouse`, re-exported at the crate root):
`MouseAction` (`Press`, `Release`, `Motion`), `MouseButton` (`Left`,
`Middle`, `Right`, `WheelUp`, `WheelDown`, `WheelLeft`, `WheelRight`) and
`MouseEvent { action, button: Option<MouseButton>, mods, x, y,
any_button_pressed }`. `button` is `None` for motion without a button.
`mods` is `Mods`; only Shift, Alt and Ctrl count (the encoder ignores the
rest). `x` and `y` are device pixels from the top-left corner of the grid;
they may be negative or beyond the grid (a drag out of the view).
`any_button_pressed` is true while any button is held, including the button
of a press. The type has no buttons 8 to 11 (works item 1: not reported).
The GUI maps GDK's numbers by name (1 left, 2 middle, 3 right); the
encoder's numbering differs (2 is right), and `sat-term` maps to it
explicitly.

**One encoder per `Screen`**, created with `set_track_last_cell(true)`: it
drops motion that stays in the same cell, and it forgets the cell when the
mode, the format or the size changes. `Screen::encode_mouse(&MouseEvent)`
takes the tracking mode and the format from the terminal before each event
(`set_options_from_terminal`; the encoder holds no reference to the
terminal). The size is the grid, not the widget: `cols * cell_w` by
`rows * cell_h` pixels with no padding. sat clamps its grid (`MAX_GRID`),
and the engine derives its clamp from this size, so the two agree. Because
of this, the strip of less than one cell at the right and bottom of the
view counts as outside the grid: a press there is dropped in mode 1000 and
reported (clamped to the edge cell) in 1002 and 1003. The result is empty
(and nothing is sent) when no tracking mode is on, when the cell size is
unknown (before the first resize), when a position is not a finite number,
when a wheel event is not a press, and in the cases that xterm drops too:
motion in the same cell, a position beyond column or row 223 in the X10
format, a press or motion outside the grid unless the mode sends motion
and a button is held. A release is always reported, clamped to the grid
(SGR-Pixels reports the raw pixels). Positions are cut to +-1,000,000
pixels before they reach the engine.

**Wheel.** A wheel step is a press of button 4 to 7 (codes 64 to 67) with
no release. `encode_mouse` returns nothing for a wheel release or wheel
motion, so the GUI cannot send them by mistake. Mode 9 has no wheel.

**Has the program the mouse?** `Screen::mouse_tracking()` is the OR of the
mode bits 9, 1000, 1002 and 1003 (`Terminal::is_mouse_tracking`). The
encoder uses a different notion: the mode that the program set last, which
any reset of one of the four modes switches off. The two differ only when a
program sets one mode, sets a second, and then resets the second while it
wants the first (1000, 1003, then `?1003l`). Then `mouse_tracking()` is
true and `encode_mouse` returns nothing: a click that the GUI gives to the
program is lost, and Shift+drag still selects. libghostty-vt 1.0.2 has no
getter for the effective mode. Real programs reset what they set, and
xterm and Ghostty behave the same, so this is documented and not worked
around.

**Switching reporting off** (works item 6): `Screen::
disable_mouse_reporting()` resets the modes 9, 1000, 1002, 1003 and the
formats 1005, 1006, 1015, 1016. The engine's mode setter (`set_mode`) only
changes the mode bit; the encoder reads the tracking mode and the format
that the parser sets (`flags.mouse_event`, `flags.mouse_format`), so the
setter is not enough. The function feeds `CSI ? 9;1000;1002;1003;1005;
1006;1015;1016 l` to the parser, but only when the parser is in the ground
state (`Terminal::is_vt_ground`). The last PTY read can end inside a
sequence or a UTF-8 character, and an out-of-band sequence there corrupts
the output (CAN does not help: it would cut the program's own sequence,
and ESC already aborts CSI, OSC, DCS and UTF-8 in the parser). If the
parser is not at ground, the reset is pending. The next `feed` applies it
at the first ground point of its input (`vt_write_until` with
`Boundary::GROUND`) and feeds the rest after it, so the reset comes before
an enable sequence of a new program in the same chunk. While a reset is
pending, `mouse_tracking()` is false and `encode_mouse` returns nothing.
Tests: a split UTF-8 character, a split colour sequence, an unterminated
OSC, a new enable in the same chunk, and a reset at every split point of
the hostile mouse stream. The function also forgets the remembered cell.
The engine forgets the cell itself when the mode, the format or the size
changes; `Screen::feed` also forgets it when the output changes
`mouse_tracking()` (on or off, also by a full reset), which covers a
switch off and on with no event in between.

**Sending.** `Session::send_mouse(&MouseEvent)` encodes the event and
queues the report as one write with `queue_and_flush`, in order with other
input (keys, pastes, focus reports; the report is never split by another
write). It does not scroll the viewport to the bottom and does not clear
the selection: unlike `write_input`, the report is not typing. The caller
decides whether a reported press clears the selection (works item 3 says it
does). An empty report sends nothing.

## What the GUI feature must do

- Decide at the press whether the program or sat gets a button, keep the
  decision until the release, and ask `mouse_tracking()` for it. Shift
  keeps sat's own mouse (XTSHIFTESCAPE is not in the C API, so a program
  cannot ask sat to capture Shift).
- Keep the held buttons itself and pass `any_button_pressed`.
- Pass the position in device pixels relative to the grid, also outside the
  view while a button is held, and send the release wherever it happens.
- Skip a report while the cell size is unknown (the function returns
  nothing then) and while the view is scrolled back (works item 3).
- Send one `Press` per wheel step; turn the touchpad into steps with a
  remainder before it calls `send_mouse`.
- Call `disable_mouse_reporting` when the shell is back at its prompt.
- Clear the selection when a press or wheel step goes to the program.

## Consequences

- No state of the mouse (held buttons, latch) lives in `sat-term`; the
  encoder has only the remembered cell.
- Pointer shapes (OSC 22) are a polled getter in libghostty-vt and are out
  of scope here (roadmap backlog).
- The X10 format cannot report columns or rows beyond 223 (same in xterm);
  a program that wants wide windows asks for 1006. A press that the X10
  format cannot encode still updates the engine's remembered cell.

## Addendum: GUI (M4 feature 2a, 2026-12-09)

Works items 1, 2, 3 and 9 in the GTK view. The focus click (item 4), the
pointer shape (item 5) and the switch-off at the prompt (item 6) are
feature 2b.

**Who gets a button.** `view/route.rs` (no GTK calls) has
`pointer_target(PressContext)`, the one place that decides at a press:
the program (`Report`) when `Terminal::program_has_mouse()` and Shift is
not held, else sat (`Selection`). `program_has_mouse` is
`Screen::mouse_tracking()`, the viewport at the bottom, and a known cell
size. `Held` keeps the decision per button (left, middle, right) until
the release, so that the drag and the release go to the same side when
Shift or the modes change in between. GDK button numbers map by name
(`gdk::BUTTON_PRIMARY`, `BUTTON_MIDDLE`, `BUTTON_SECONDARY`); others (8,
9 and up) are not reported and get no action except GTK's focus click.

**Controllers.** An `EventControllerLegacy` in the capture phase sees the
raw `ButtonPress`, `ButtonRelease` and `MotionNotify` events of the view
before sat's gestures (`GestureClick` for the focus and the middle paste,
`GestureDrag` for the selection; both unchanged in behaviour). For a
reported button it sends the report and stops the press and the release,
so the gestures never see that button (no selection, no paste). Motion
always goes on to the gestures. Positions: the event's surface position,
minus `Native::surface_transform`, through `compute_point` into the view;
then device pixels as for the selection. GTK's implicit grab sends the
motion and the release to the view also outside it: the tests release over
the sidebar and outside the window.

**Motion.** A motion is reported with the lowest reported button that is
down (left, middle, right; as xterm). With no button down, it is reported
without a button while the program has the mouse (the encoder sends it
only in mode 1003). Nothing while only sat's buttons are down (a Shift
drag). `any_button_pressed` is true for a press, a wheel step and a
motion with a reported button, and after a release while another reported
button is down.

**Lost releases.** A release that does not reach the view (the view is
unmapped during a drag: another shell is shown) would leave a button down
for the program. Two guards: when the view is unmapped, the reported
buttons get their release at the last position (`cancel_buttons`); and
each press and motion compares `Held` with the button masks of the event
state and releases the buttons that are up (`Held::lost`). The mask guard
has unit tests only (`lost_releases_come_from_the_button_masks`): on Xvfb
the harness cannot make X lose a release (an XTEST client cannot take the
implicit grab of another client, and GTK always gets the release). The
unmap guard has an end-to-end test (`a_shell_switch_with_a_button_down_
releases_it`). A press that finds its button still held is logged at debug
level; the guard normally sent the release before.

**Wheel and touchpad.** The scroll controller takes both axes.
`scroll_target` gets a `Report` case (before the screen cases): one wheel
press per notch (`ScrollUnit::Wheel`; fractions of a high-resolution
wheel add up), one per cell height of touchpad movement on both axes
(`ScrollUnit::Surface`), with a remainder per axis that a change of
direction drops; at most 100 per axis and event. Vertical steps go first.
No scrollback scroll and no arrow keys while the program has the mouse;
mode 1007 applies only without it. The position is the event's (the last
known position for the automation method `Scroll`). Modifiers come from
`current_event_state`. Shift+wheel stays vertical: GTK 4 on X11 does not
turn it into horizontal scrolling (test `modifiers_are_reported`); on
Wayland this is an owner check. sat's own scrolling stays vertical only.

**Selection.** A reported press or wheel step clears sat's selection
(`Terminal::clear_selection`); PRIMARY keeps its text. A reported middle
press does not paste. Shift+left drag, double and triple click select;
Shift+middle pastes PRIMARY (the gestures, as before).

**Automation.** `MouseClick`, `MouseDrag` and `Scroll` run through the same
routing without modifiers (ADR 0009 addendum of 2026-12-09). The view has
the widget name `view-ID`.

**Hooks for feature 2b.**

- Focus click: add a field (for example "the view or the window had no
  focus") to `PressContext` and a target (for example `Focus`) to
  `PointerTarget`. `TerminalView::button_pressed` stores it in `Held`; the
  legacy controller stops the press and the release of such a button
  (today it stops `Report` only) and grabs the focus. The reported press
  now calls `grab_focus` itself, because the gestures do not see it.
- Pointer shape: `Terminal::program_has_mouse()` and Shift. Call the
  update from the motion handler (`pointer_moved`), from the key
  controller for Shift down and up, and after output that changes
  `mouse_tracking()` (`Screen::feed` already notices the change).
- Switch-off at the prompt: in `terminal.rs`, where the foreground program
  is observed (`observe_program`), call `disable_mouse_reporting` when the
  program ends. `Held` needs nothing: a reported button that is down then
  gets its release report, which the encoder drops (no mode).

**Not covered.** A press in the first few pixels of the view goes to the
handle of the sidebar's `GtkPaned` (its input area reaches into the view),
not to the terminal; the tests press elsewhere. Touchpad scrolling cannot
be tested with XTEST (owner check).
