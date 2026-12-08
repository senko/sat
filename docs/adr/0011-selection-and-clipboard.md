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
  while dragging past the edge, Shift+click and rectangle selection.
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
