# ADR 0010: Keyboard input

Date: 2026-12-08. Status: accepted.

## Context

libghostty-vt encodes key events for the program (legacy sequences,
modifyOtherKeys, the kitty keyboard protocol), from its own key model: a
physical key (W3C code names), an action (press, repeat, release),
modifiers, consumed modifiers, text and the unshifted code point. sat must
turn GTK key events into that model. Input methods (compose, dead keys,
IMEs) must work, and the owner types Croatian letters (č ć š đ ž).

## Decision

1. A `gtk::EventControllerKey` with a `gtk::IMMulticontext` on the
   terminal view. The input method sees every key first. Text that it
   commits goes to the PTY as raw text.
2. Other keys are mapped to libghostty-vt's model: the physical key is the
   evdev code (GDK hardware keycode − 8, valid on Wayland and X11); text is
   the keyval's character without control characters (the encoder builds
   Ctrl combinations from key and modifiers); the consumed modifiers
   (Shift, Alt) come from `gdk::Display::translate_key` with the event's
   state and layout group; the unshifted code point is the key's level 0
   in that group with no modifiers at all (so AltGr does not change it).
   For the key of a modifier itself, the modifiers are the state after the
   event (the kitty protocol: Shift on for a Shift press, off for its
   release). Unknown keycodes become `Unidentified`; their text is still
   sent.
3. The encoder takes its options from the terminal's modes before each
   event. A release reaches the encoder only for a press that sat saw; the
   encoder writes it only when the kitty protocol asks for releases. A
   second press of a key that is down is a repeat.
4. One function, `input::intercept`, runs before the encoder. It is the
   only place where sat takes keys for itself (copy and paste, font size,
   scrollback: M1 items 6, 7 and 9).
5. Focus changes go to the input method, to the program (focus reports,
   mode 1004) and to the cursor (hollow without focus).
6. The automation method `SendKeys` sends accelerators through the same
   mapping and encoder, but not through the input method: GTK cannot feed
   synthetic events to an input method.

## Consequences

- Dead keys, compose, IMEs, the Croatian layout on a real keyboard and
  key repeat are owner checks (ADR 0008).
- Xvfb has a US layout. A keyval without a key on the layout (for example
  `ccaron`) is sent as text, so the GUI tests check the Croatian letters
  through that fallback, not through the keymap.
- Num lock is not reported: GDK 4 has no modifier mask for it.
- Text that an input method commits is raw text, also when the kitty
  protocol asks to report all keys as escape codes.

## Addendum: shortcuts (2026-12-08)

`input::intercept(keyval, state)` returns an optional `Shortcut`. The view
runs the shortcut; when it does not apply (Shift+PgUp/PgDn in the
alternate screen), the key goes to the program as a normal key. Only
exact modifiers match (Shift+PgUp, not Ctrl+Shift+PgUp).

## Addendum: copy and paste keys (2026-12-08)

`input::intercept` also takes Ctrl+Shift+C (copy) and Ctrl+Shift+V
(paste), with exactly the modifiers Ctrl and Shift; both are always
consumed. Plain Ctrl+C still goes to the program (ADR 0011).

## Addendum: font size keys (2026-12-08)

`Shortcut::FontSize` (larger, smaller, reset). Exact modifier sets: Ctrl
alone with `=`, `+` or KP_Add (larger), `-` or KP_Subtract (smaller), `0`
or KP_0 (reset); Ctrl+Shift only with `+` or KP_Add (Shift+`=` gives `+`
on a US layout; Ctrl+Shift with `=`, `-`, `_` or `0` does not match,
because on a German layout Shift+0 gives `=`). Alt, Super and Meta never
match. The keys are taken in the alternate screen too.

## Addendum: Ctrl+[, Ctrl+i and Ctrl+m (2026-12-08)

libghostty-vt's legacy encoder leaves these three keys out of its C0 table
on purpose (fixterms) and sends CSI u (`ESC [ 91 ; 5 u`, `ESC [ 105 ; 5 u`,
`ESC [ 109 ; 5 u`). bash and readline do not understand this: Ctrl+[ does
not work as Escape or as the Meta prefix, and Ctrl+i and Ctrl+m do not work
as Tab and Enter. xterm, VTE and kitty (legacy mode) send 0x1b, 0x09 and
0x0d. Rule (`sat-term` `input::legacy_c0_override`, after the encoder
call): in the legacy mode sat sends the C0 byte for Ctrl+[, Ctrl+i and
Ctrl+m, with an ESC prefix when Alt is down too. Ctrl+Shift, Super and
releases stay as the encoder makes them. The character comes from
single-byte text, else from the physical key, as in the encoder's
`ctrlSeq`.

Legacy mode means: no kitty keyboard flags, and `modifyOtherKeys` state 2
off. The terminal API (libghostty-rs) reads the kitty flags
(`Terminal::kitty_keyboard_flags`) but not the `modifyOtherKeys` state. So
sat applies the rule only when the encoder output is the plain CSI u form;
with `modifyOtherKeys` 2 the encoder writes `ESC [ 27 ; 5 ; 91 ~`, which
stays (as in xterm).

## Addendum: shell keys (2026-12-08)

M2 adds window keys that sat takes in `input::intercept` and that never
reach the program, also not in the alternate screen. The modifier sets are
exact (Caps lock, Num lock and buttons do not count; Alt, Super and Meta
never match):

| Key | Action |
|-----|--------|
| Ctrl+Shift+T | New shell at the end of the visible shell's project; with none visible, in the first project; with no project, a new "New Project" with a shell |
| Ctrl+Shift+W | Close the visible shell (ADR 0014 addendum) |
| Ctrl+PageUp / Ctrl+PageDown | Show the previous / next shell in sidebar order, across projects, with wrap-around (`Model::adjacent_shell`) |
| Ctrl+Shift+PageUp / Ctrl+Shift+PageDown | Move the visible shell up / down within its project (`Model::plan_shift`); at the end nothing happens |
| Ctrl+Shift+Q | Close the window (ADR 0014 addendum) |

Plain PageUp/PageDown and Shift+PageUp/PageDown keep their meaning (the
program; scrollback). Plain Ctrl+Q goes to the program. Letters match
upper and lower case (Shift changes the keyval).

Implementation: `Shortcut::App(AppShortcut)`. Each `AppShortcut` is a
window action `win.<name>` (`new-shell`, `close-shell`, `previous-shell`,
`next-shell`, `move-shell-up`, `move-shell-down`, `quit`). A key controller
of the window (capture phase) runs them, so they work with the focus in the
sidebar too; the terminal view also runs them (`activate_action`), which is
the path of `SendKeys`. While a confirmation dialog or the project edit
dialog is open, the keys do nothing (ADR 0016).

## Addendum: palette key (2026-12-13, M8)

Ctrl+Shift+O (`AppShortcut::Palette`, action `win.palette`) opens the
project palette (`palette.rs`), with the same exact-modifier rule; it
never reaches the program. Ctrl+Shift+P stays free for a command palette
later and goes to the program (as `CSI 112;6 u`: Ctrl+Shift with a letter
has no legacy byte). While an `AdwDialog` is open, the window's key
controller gets no keys, so a key controller on the palette dialog
handles Ctrl+Shift+O (close), Escape, Up and Down. While the palette is
open, the other window keys do nothing; while another dialog is open,
Ctrl+Shift+O does nothing.
