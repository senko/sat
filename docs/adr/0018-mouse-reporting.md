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

## Addendum: GUI (M4 feature 2b, 2026-12-09)

Works items 4, 5, 6 and 8.

**Focus click (works item 4).** `PointerTarget::Focus`: while the program
has the mouse and Shift is not held, the press that brings the keyboard
focus to the view only focuses it. The legacy controller stops the press
and the release (no selection, no paste), the press is not reported, and
its motion and release are not reported either (`Held` keeps `Focus`;
only `Report` buttons give motion reports). Without a program that has
the mouse, or with Shift, the press goes to sat's gestures as before
(focus and selection, or paste).

What the view knows at the press, measured with XTEST on Xvfb (GTK 4,
X11; a debug log line at each press during the development of this
feature, in the focus click tests of `mouse.rs`):

| Case | `has_focus()` | window `is_active()` |
|------|---------------|----------------------|
| Focus in the sidebar | false | true |
| Press on the inactive window; the window manager activates it after the press | false | false |
| The window manager activates the window, then passes the press on (mutter on X11 sets the input focus, then replays the grabbed press) | true | true |

GTK 4 drops the widget focus when the window becomes inactive, and it
handles the X `FocusIn` before a press that comes after it. So neither
state tells the third case from a normal click. `route::FocusClick` adds
the order of events: an activation of the window (`notify::is-active`,
connected while the view is realized) arms a focus click; the next press
consumes it. Other input disarms it: a pointer motion to a new position
over the view, a key event, a scroll; also a deactivation, and
`FOCUS_CLICK_WINDOW` (500 ms). An activation less than 500 ms after a
press on the inactive window does not arm: that press was its focus
click. A press is the focus click when the view does not have the focus,
the window is not active, or the press consumed an armed activation.

The automation methods `MouseClick` and `MouseDrag` are never focus
clicks (they model clicks into a focused view). The test harness has
`Xtest::activate_with_press` for the third case: it sets the X input
focus and sends the press with no wait in between.

Limits: after an activation with the keyboard (Alt+Tab), a click within
500 ms without a pointer motion before it counts as the focus click.
Wayland (the order of `wl_keyboard.enter` and the button, and when
`is-active` changes) is not tested: owner check.

**Pointer shape (works item 5).** `route::pointer_shape`: the CSS cursor
name `default` (arrow) while `program_has_mouse()` and Shift is not
held, else `text` (I-beam). The view starts with `text` (before this
feature it set no cursor, which showed an arrow) and sets the cursor only
when the name changes. Updates:

- each button and motion event of the legacy controller, with Shift from
  the event's state;
- each key event, in the capture phase before the key controller and its
  input method: a press of `Shift_L` or `Shift_R` sets Shift, their
  release clears it; other keys take Shift from the event's state;
- the terminal's `set_mouse_changed` callback, which runs when
  `program_has_mouse()` changed: checked at the end of `after_output`
  (output with a mode change or a reset, scrolling back and to the bottom,
  a resize, input that scrolls to the bottom), after `set_visible` and at
  the activity timer (the switch-off below).

Limit: while the view does not have the keyboard focus, Shift does not
reach it; the shape follows at the next pointer motion. Shapes that
programs ask for (OSC 22) remain in the backlog.

**Switch-off at the prompt (works item 6).** `terminal.rs` keeps the last
observation of the foreground program (`State::program_running`). When
`observe_program` sees it go from running to not running, it calls
`Screen::disable_mouse_reporting()` (applied at once, or pending until the
parser is at the ground state). The observations are the ones of ADR 0017:
after each PTY read, before each visibility change, and at the activity
timer (which runs only while the shell is hidden). The shell prints its
prompt after a program ends, so the read of the prompt finds the program
gone; the observation runs before `after_output`, which then reports the
change to the view (pointer shape). A `Held` button of the program gets
its release report, which the encoder drops (no mode).

Limits:

- A shell builtin that sets the modes (`printf` typed at the prompt)
  starts no program: nothing is switched off.
- `exec` of a program: it runs in the shell's process and process group,
  so it never counts as running. Its modes stay; the shell ends with it.
  The same holds for programs that a non-interactive shell starts without
  job control (`exec sh -c '...; cat'` in the test harness).
- A program that ends before sat reads its output (a few milliseconds:
  `sh -c "printf ..."` with nothing after the `printf`) is not seen
  running; its modes stay, as for a builtin. A program that runs for a
  while and crashes, or an SSH connection that drops, is seen.
- A background job (`prog &`) never counts as the foreground program.
- Job control: Ctrl+Z gives the foreground back to the shell, so the mouse
  goes off; vim turns it on again when `fg` resumes it.
- Only the mouse modes are reset; other modes that a crashed program
  leaves on are in the backlog.
- Any observed change from running to not running counts, also a
  transient one. In `vim a; vim b`, the shell has the terminal for a
  moment between the two programs. If `b` enabled the mouse and sat read
  those bytes while the shell still had the terminal, the switch-off
  would remove `b`'s modes. bash sets the terminal's foreground group in
  the child before `exec`, so the window is microseconds; not seen in
  tests.

**vim (works item 8).** `crates/sat/tests/mouse_vim.rs` runs vim 9.1 with
`-u NONE -N` and `mouse=a` on a file of numbered lines: `ttymouse` is
`sgr` (from the `XM` entry of xterm-ghostty, ADR 0007); a click moves the
cursor; a drag starts Visual mode (so vim asked for drag reports); the
wheel scrolls three lines per notch; after `:q!` the pointer is an I-beam
again. The test is skipped with a message when `/usr/bin/vim` is
missing. htop is not automated (owner check).

**Automation.** `PointerShape(t id) -> s` (ADR 0009).
