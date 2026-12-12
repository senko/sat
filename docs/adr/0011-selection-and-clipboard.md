# ADR 0011: Selection and clipboard

Date: 2026-12-08. Status: accepted.

## Context

M1 works item 4: drag selects text, double click selects a word, triple
click a line; Ctrl+Shift+C copies, Ctrl+Shift+V pastes, middle click
pastes the primary selection; pasted text uses bracketed paste when the
program asks. Programs can also write to and read from the clipboard
with OSC 52.

## Decision

1. **Selection model:** libghostty-vt's. The terminal owns the selection
   and tracks its ends, so it follows scrolling; its gesture object turns
   presses, drags and releases into selections by cells, words (its
   default word boundaries) or lines. sat keeps no selection state of its
   own.
2. **Drawing:** selected cells are drawn inverted (foreground and
   background swapped; a cell that is already inverse turns normal), as
   in xterm and Ghostty. It is readable with any colors and needs no
   setting.
3. **Clipboards:** the selection goes to PRIMARY when the left button is
   released over it (also after a double or triple click). A plain click
   clears the selection and does not change PRIMARY. The middle button
   pastes PRIMARY. Ctrl+Shift+C copies to CLIPBOARD (nothing without a
   selection); Ctrl+Shift+V pastes CLIPBOARD (text only).
4. **Paste:** through libghostty-vt's paste encoder: bracketed when the
   program set mode 2004, otherwise newlines become carriage returns; ESC,
   the other C0 control bytes, DEL and the C1 control characters
   (U+0080–U+009F) become spaces, so pasted text cannot end a bracketed
   paste early or send a control sequence. At most 64 MiB: sat reads the
   clipboard as a stream and stops at that size, so a huge offer from
   another application never gets into memory. `Session::paste` queues it and
   moves it into the input buffer in 1 MiB chunks as the PTY takes it
   (this replaces the "GUI splits larger pastes" of ADR 0007).
5. **OSC 52:** writes are allowed for the clipboard and primary targets,
   up to 1 MiB, last write wins. Reads are denied: the program gets an
   empty clipboard. Any program that can print to the terminal (also
   output of a remote host or of `cat` on an untrusted file) could
   otherwise read what the user copied elsewhere.
6. **One decision point:** `pointer_target()` decides where a pointer
   event goes; mouse reporting to programs (T4) adds its case there.

## Consequences

- Registering the clipboard-read effect turns on kitty paste events
  (mode 5522) in the engine; sat does not use them.
- A setting for OSC 52 (ask, deny writes) is backlog, as are autoscroll
  while dragging past the edge (done in M7, see the addendum),
  Shift+click and rectangle selection.
- Real mouse input, the double and triple click timing, and PRIMARY and
  CLIPBOARD between applications are owner checks.

## Addendum (2026-12-08): when the selection clears

Owner decision (ground rules): the selection clears when the user types
and when output changes the selected cells. It stays after a copy and
when output goes to other cells.

- **Typing:** `Session::write_input` (keys and committed input-method
  text that send bytes) and `Session::paste` (Ctrl+Shift+V, the middle
  button; not an empty paste) clear the selection. Modifier keys alone,
  key releases, composing keys, focus reports, replies to terminal
  queries, sat's own shortcuts, copy and scrolling do not reach these
  functions and keep it.
- **Output:** libghostty-vt does not clear a selection when its cells are
  overwritten. `Screen::feed` checks after each write, in two bounded
  steps. First a gate: only the active area can change, so sat reads the
  engine's dirty flag of the active rows that the selection covers (at
  most one screen height). The flag is conservative (it is also set when
  the cursor leaves a row and when a write stores the same characters),
  so a dirty row leads to the second step: the selected text is compared
  with a hash taken when the selection was made. Only text counts; a
  change of colors alone keeps the selection. A selection of more than
  500 rows has no hash, and a dirty selected row clears it. When a
  selection is made, the dirty flags that are still set go to the render
  state (which keeps them for the next frame), so older output does not
  clear the new selection.
- Clearing the highlight does not change PRIMARY or CLIPBOARD.
- This changes point 1: sat now keeps one value of its own, the hash of
  the selected text (`Screen::selection_digest`). The selection itself is
  still libghostty-vt's.
- Limits: a program that rewrites the same text keeps the selection. A
  selection of more than 500 rows that reaches the active area clears on
  the first output that makes one of its rows dirty, even when the text
  stays the same. A resize or a pruned scrollback can change the selected
  text without output; the next dirty row then clears the selection.
- A wheel turn in the alternate screen that sat sends as arrow keys
  (`less` without mouse reporting) counts as typing and clears the
  selection. The program redraws the screen anyway.

## Addendum (2026-12-10): the copy notification (M6 feature 2)

- After a write to the CLIPBOARD, a notification at the bottom center of
  the terminal pane says "N characters copied" ("1 character copied") for
  2 seconds. N is `str::chars().count()` of the text (a line break counts
  as one). It is libadwaita's `AdwToast` in an `AdwToastOverlay` around
  the pane's `GtkStack` (not around the window, so the sidebar stays
  free). A toast does not take the keyboard focus.
- Three writes show it, all through `clipboard::copy_with_notice`:
  Ctrl+Shift+C, "Copy Link", and an OSC 52 write with the target `c` from
  any shell, also a hidden one (the callback finds the overlay through
  `App`). An empty text shows nothing.
- The PRIMARY selection does not show it: every mouse selection sets it,
  and OSC 52 with `p` or `s` writes it. The automation method
  `SetClipboardText` does not show it either: tests act as another
  application there.
- Replacing: sat keeps the toast that shows (a thread-local, cleared by
  the toast's `dismissed` signal). A new copy dismisses it, then adds the
  new toast. libadwaita queues toasts, and updating the title of the
  shown toast would not restart its timeout. With dismiss and add, a
  flood of OSC 52 writes leaves at most two toasts (one leaving, one new)
  and no queue. Each write costs a constant amount of work.

## Addendum (2026-12-12): autoscroll (M7)

M7 works list: a selection drag at the top or bottom edge of the view, or
past it, scrolls the view and extends the selection.

- **Who decides:** libghostty-vt's gesture. After each drag it says
  whether the drag asks to scroll, up or down
  (`Screen::selection_autoscroll`): when the pointer is at most 1 pixel
  from the top of the grid or above it, or less than 1 pixel from the
  bottom or below it. A release, a new press and a clear of the selection
  (typing, output over it: `Screen::clear_selection` resets the gesture)
  end it. sat keeps no direction of its own.
- **Tick:** `Screen::selection_autoscroll_tick` sends the engine's
  autoscroll tick: it scrolls the viewport one row and continues the drag
  at the cell under the pointer. A selection equal to the one that is set
  (`Selection::equals`) is not set again: at the top of the scrollback,
  at the bottom and in the alternate screen, a pointer held past the edge
  causes no redraws. Output between two ticks can put another row under
  the pointer (a new line at the bottom, a pruned scrollback); the next
  tick then sets the new selection. The selection has its ends in the
  engine, so the text of rows that left the view stays selected
  (point 1).
- **Timer:** a GLib timeout of 15 ms in the view (owner decision: a fixed
  speed of about 65 rows per second, as in Ghostty). It starts when a drag
  asks to scroll and runs without pointer motion, at the last pointer
  position. It stops when a drag or a tick no longer asks, at the release
  of the button, when the left button is no longer held for the selection
  (a lost release), when the view is unmapped (another shell is shown),
  and when the shell has ended. A GLib timeout and not the frame clock:
  the speed does not depend on the refresh rate of the monitor, and the
  timer of a hidden view does not need the frame clock to stop.
- **Edge zones:** 2 logical pixels at the top and the bottom of the view.
  libghostty-vt's zone at the bottom is less than 1 pixel of the grid; in
  a maximized window whose grid fills the view exactly, the pointer stops
  at the last pixel row of the screen, which that zone misses when
  positions are whole pixels (X11). sat moves a drag position in its zones
  to the edge of the grid (top) or the bottom of the view (bottom)
  before the engine sees it (`view::pointer::autoscroll_y`). The cell does
  not change: the zones lie in the edge rows or under the grid. The strip
  under the last row (the view height that is not a whole row) is below
  the grid and asks to scroll down, as in Ghostty.
- **Limits:** the speed does not depend on the distance past the edge.
  A wheel scroll during a drag does not extend the selection; the next
  pointer motion does (as before M7).
