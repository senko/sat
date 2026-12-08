//! Maps GDK key events to libghostty-vt's key model (`sat_term::KeyEvent`).
//!
//! A real key press and a synthesized one (the automation method
//! `SendKeys`) both go through [`key_event`], so tests exercise the same
//! mapping as the keyboard:
//!
//! - The physical key comes from the hardware keycode. GDK on X11 and
//!   Wayland reports the evdev code plus 8, so `keycode - 8` is a Linux
//!   input event code (`linux/input-event-codes.h`), which [`physical_key`]
//!   maps to the W3C `UI Events` code that libghostty-vt uses
//!   (<https://www.w3.org/TR/uievents-code/>). Unknown codes map to
//!   [`Key::Unidentified`]; the text of the event is still sent.
//! - The text is the character of the keyval, without control characters
//!   (the encoder builds those from the key and the modifiers).
//! - The unshifted code point and the consumed modifiers come from the
//!   display's keymap ([`gdk::Display::translate_key`]), for the layout
//!   group of the event.
//! - Text that an input method commits (compose, dead keys, IME) is not
//!   mapped to keys; it goes to the shell as text.
//!
//! [`intercept`] is the one place where sat takes keys before they reach
//! the encoder.

use anyhow::anyhow;
use gtk::{gdk, prelude::DisplayExtManual as _};
use sat_term::{Action, Key, KeyEvent, Mods};

/// Offset between GDK hardware keycodes and Linux evdev codes on X11 and
/// Wayland.
const EVDEV_OFFSET: u32 = 8;

/// The longest text of one key event. Keys produce one character; this
/// guards against odd keymaps.
const MAX_KEY_TEXT: usize = 32;

/// What `SendKeys` and the key controller hand to the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Input {
    /// A key event for the encoder.
    Key(KeyEvent),
    /// Text that has no physical key here (committed by an input method,
    /// or a character that the current layout cannot type).
    Text(String),
    /// A key that sat takes ([`intercept`]), for `SendKeys`. When the
    /// shortcut does not apply (for example in the alternate screen), the
    /// view sends `fallback`, the key presses, to the program.
    Shortcut {
        /// What sat does with the key.
        shortcut: Shortcut,
        /// The key press and release for the program.
        fallback: Vec<Input>,
    },
}

/// What sat does with a key that it takes before the encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shortcut {
    /// Scroll the scrollback by this many pages (negative: up). Applies in
    /// the primary screen only: full-screen programs get the key.
    ScrollPages(isize),
    /// Copy the selection to the CLIPBOARD (Ctrl+Shift+C). Always taken:
    /// with no selection it does nothing, and the program does not get the
    /// key.
    Copy,
    /// Paste the text of the CLIPBOARD (Ctrl+Shift+V). Always taken.
    Paste,
}

/// Keys that sat handles itself, before the encoder. Returns the shortcut
/// when sat takes the key. Bindings: Shift+PageUp and Shift+PageDown
/// scroll the scrollback by one page (ground rules, decision of
/// 2026-12-07; plain `PageUp` and `PageDown` always go to the program);
/// Ctrl+Shift+C copies and Ctrl+Shift+V pastes (roadmap item 7, ADR 0011).
/// The modifiers must be exactly those; Caps lock and Num lock do not
/// count. Ctrl+= / Ctrl++ / Ctrl+- / Ctrl+0 (zoom) arrive with roadmap
/// item 9 and go here.
pub(crate) fn intercept(keyval: gdk::Key, state: gdk::ModifierType) -> Option<Shortcut> {
    use gdk::ModifierType as M;
    let held =
        state & (M::SHIFT_MASK | M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK | M::META_MASK);
    if held == M::SHIFT_MASK {
        return match keyval {
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => Some(Shortcut::ScrollPages(-1)),
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => Some(Shortcut::ScrollPages(1)),
            _ => None,
        };
    }
    if held == M::SHIFT_MASK | M::CONTROL_MASK {
        // With Shift held the keyval is the upper-case letter; an
        // accelerator string gives the lower-case one.
        return match keyval {
            gdk::Key::C | gdk::Key::c => Some(Shortcut::Copy),
            gdk::Key::V | gdk::Key::v => Some(Shortcut::Paste),
            _ => None,
        };
    }
    None
}

/// The libghostty-vt key for a Linux evdev code.
#[expect(clippy::too_many_lines, reason = "a flat lookup table")]
pub(crate) fn evdev_key(code: u32) -> Key {
    match code {
        1 => Key::Escape,
        2 => Key::Digit1,
        3 => Key::Digit2,
        4 => Key::Digit3,
        5 => Key::Digit4,
        6 => Key::Digit5,
        7 => Key::Digit6,
        8 => Key::Digit7,
        9 => Key::Digit8,
        10 => Key::Digit9,
        11 => Key::Digit0,
        12 => Key::Minus,
        13 => Key::Equal,
        14 => Key::Backspace,
        15 => Key::Tab,
        16 => Key::Q,
        17 => Key::W,
        18 => Key::E,
        19 => Key::R,
        20 => Key::T,
        21 => Key::Y,
        22 => Key::U,
        23 => Key::I,
        24 => Key::O,
        25 => Key::P,
        26 => Key::BracketLeft,
        27 => Key::BracketRight,
        28 => Key::Enter,
        29 => Key::ControlLeft,
        30 => Key::A,
        31 => Key::S,
        32 => Key::D,
        33 => Key::F,
        34 => Key::G,
        35 => Key::H,
        36 => Key::J,
        37 => Key::K,
        38 => Key::L,
        39 => Key::Semicolon,
        40 => Key::Quote,
        41 => Key::Backquote,
        42 => Key::ShiftLeft,
        43 => Key::Backslash,
        44 => Key::Z,
        45 => Key::X,
        46 => Key::C,
        47 => Key::V,
        48 => Key::B,
        49 => Key::N,
        50 => Key::M,
        51 => Key::Comma,
        52 => Key::Period,
        53 => Key::Slash,
        54 => Key::ShiftRight,
        55 => Key::NumpadMultiply,
        56 => Key::AltLeft,
        57 => Key::Space,
        58 => Key::CapsLock,
        59 => Key::F1,
        60 => Key::F2,
        61 => Key::F3,
        62 => Key::F4,
        63 => Key::F5,
        64 => Key::F6,
        65 => Key::F7,
        66 => Key::F8,
        67 => Key::F9,
        68 => Key::F10,
        69 => Key::NumLock,
        70 => Key::ScrollLock,
        71 => Key::Numpad7,
        72 => Key::Numpad8,
        73 => Key::Numpad9,
        74 => Key::NumpadSubtract,
        75 => Key::Numpad4,
        76 => Key::Numpad5,
        77 => Key::Numpad6,
        78 => Key::NumpadAdd,
        79 => Key::Numpad1,
        80 => Key::Numpad2,
        81 => Key::Numpad3,
        82 => Key::Numpad0,
        83 => Key::NumpadDecimal,
        86 => Key::IntlBackslash,
        87 => Key::F11,
        88 => Key::F12,
        89 => Key::IntlRo,
        96 => Key::NumpadEnter,
        97 => Key::ControlRight,
        98 => Key::NumpadDivide,
        99 => Key::PrintScreen,
        100 => Key::AltRight,
        102 => Key::Home,
        103 => Key::ArrowUp,
        104 => Key::PageUp,
        105 => Key::ArrowLeft,
        106 => Key::ArrowRight,
        107 => Key::End,
        108 => Key::ArrowDown,
        109 => Key::PageDown,
        110 => Key::Insert,
        111 => Key::Delete,
        117 => Key::NumpadEqual,
        119 => Key::Pause,
        121 => Key::NumpadComma,
        124 => Key::IntlYen,
        125 => Key::MetaLeft,
        126 => Key::MetaRight,
        127 | 139 => Key::ContextMenu,
        183 => Key::F13,
        184 => Key::F14,
        185 => Key::F15,
        186 => Key::F16,
        187 => Key::F17,
        188 => Key::F18,
        189 => Key::F19,
        190 => Key::F20,
        191 => Key::F21,
        192 => Key::F22,
        193 => Key::F23,
        194 => Key::F24,
        _ => Key::Unidentified,
    }
}

/// The libghostty-vt key for a GDK hardware keycode.
pub(crate) fn physical_key(keycode: u32) -> Key {
    keycode
        .checked_sub(EVDEV_OFFSET)
        .map_or(Key::Unidentified, evdev_key)
}

/// The modifiers of a GDK state in libghostty-vt's model.
pub(crate) fn mods_from_gdk(state: gdk::ModifierType) -> Mods {
    let mut mods = Mods::empty();
    for (gdk_mod, mod_bit) in [
        (gdk::ModifierType::SHIFT_MASK, Mods::SHIFT),
        (gdk::ModifierType::CONTROL_MASK, Mods::CTRL),
        (gdk::ModifierType::ALT_MASK, Mods::ALT),
        (gdk::ModifierType::SUPER_MASK, Mods::SUPER),
        (gdk::ModifierType::LOCK_MASK, Mods::CAPS_LOCK),
    ] {
        if state.contains(gdk_mod) {
            mods |= mod_bit;
        }
    }
    mods
}

/// The text of a keyval: its character, unless that is a control
/// character or the text is too long.
fn keyval_text(keyval: gdk::Key) -> Option<String> {
    let c = keyval.to_unicode().filter(|c| !c.is_control())?;
    let text = c.to_string();
    (text.len() <= MAX_KEY_TEXT).then_some(text)
}

/// Builds the key event for a key that GDK reported (or that `SendKeys`
/// synthesized): the keyval and state as the key controller gives them,
/// the hardware keycode, and the layout group.
pub(crate) fn key_event(
    display: &gdk::Display,
    keyval: gdk::Key,
    keycode: u32,
    state: gdk::ModifierType,
    group: i32,
    action: Action,
) -> KeyEvent {
    let key = physical_key(keycode);
    // GDK reports the modifier state before the event. For the key of a
    // modifier itself, the kitty protocol wants the state after it: with
    // the modifier on a press, without it on a release.
    let mods = with_own_modifier(key, action, mods_from_gdk(state));
    let translated = display.translate_key(keycode, state, group);
    let consumed = translated.map_or_else(Mods::empty, |(_, _, _, consumed)| {
        mods_from_gdk(consumed) & (Mods::SHIFT | Mods::ALT)
    });
    // The base character: the key on level 0 of the event's layout group,
    // with no modifier at all (not Shift, Caps lock or AltGr).
    let unshifted = display
        .translate_key(keycode, gdk::ModifierType::empty(), group)
        .and_then(|(k, _, _, _)| k.to_lower().to_unicode())
        .filter(|c| !c.is_control());
    KeyEvent {
        key,
        action,
        mods,
        consumed_mods: consumed,
        text: keyval_text(keyval),
        unshifted,
        composing: false,
    }
}

/// `mods` (the state before the event) with the modifier of `key` itself:
/// set on a press or repeat, cleared on a release (kitty keyboard
/// protocol: the state after the event).
fn with_own_modifier(key: Key, action: Action, mods: Mods) -> Mods {
    let own = modifier_of(key);
    match action {
        Action::Release => mods - own,
        _ => mods | own,
    }
}

/// The modifier that `key` itself sets, if `key` is a modifier key.
fn modifier_of(key: Key) -> Mods {
    match key {
        Key::ShiftLeft | Key::ShiftRight => Mods::SHIFT,
        Key::ControlLeft | Key::ControlRight => Mods::CTRL,
        Key::AltLeft | Key::AltRight => Mods::ALT,
        Key::MetaLeft | Key::MetaRight => Mods::SUPER,
        _ => Mods::empty(),
    }
}

/// The keycode, layout group and extra modifiers (Shift when the keyval
/// sits on the second level) that type `keyval` on this display, if any.
fn find_keycode(display: &gdk::Display, keyval: gdk::Key) -> Option<(u32, i32, gdk::ModifierType)> {
    let keys = display.map_keyval(keyval)?;
    let best = keys
        .iter()
        .filter(|k| k.level() <= 1 && k.keycode() >= EVDEV_OFFSET)
        .min_by_key(|k| (k.level(), k.group()))?;
    let extra = if best.level() == 1 {
        gdk::ModifierType::SHIFT_MASK
    } else {
        gdk::ModifierType::empty()
    };
    Some((best.keycode(), best.group(), extra))
}

/// Turns a GTK accelerator string ("<Control>c", "Up", "ccaron") into the
/// input of a key press and release (`SendKeys`). A keyval that no key of
/// the current layout types, but that has a character, becomes text.
pub(crate) fn from_accelerator(
    display: &gdk::Display,
    accelerator: &str,
) -> anyhow::Result<Vec<Input>> {
    let (keyval, state) = gtk::accelerator_parse(accelerator)
        .filter(|(keyval, _)| *keyval != gdk::Key::VoidSymbol)
        .ok_or_else(|| anyhow!("not a GTK accelerator: {accelerator:?}"))?;
    let Some((keycode, group, extra)) = find_keycode(display, keyval) else {
        // No key types it on this layout: the text, when the modifiers
        // leave it unchanged.
        let usable = (state - gdk::ModifierType::SHIFT_MASK).is_empty();
        return match keyval_text(keyval) {
            Some(text) if usable => Ok(vec![Input::Text(text)]),
            _ => Err(anyhow!("no key and no text for {accelerator:?}")),
        };
    };
    let state = state | extra;
    // The keyval that the keyboard would report with these modifiers (for
    // example `A` for Shift+a).
    let keyval = display
        .translate_key(keycode, state, group)
        .map_or(keyval, |(k, _, _, _)| k);
    let keys: Vec<Input> = [Action::Press, Action::Release]
        .into_iter()
        .map(|action| Input::Key(key_event(display, keyval, keycode, state, group, action)))
        .collect();
    Ok(match intercept(keyval, state) {
        Some(shortcut) => vec![Input::Shortcut {
            shortcut,
            fallback: keys,
        }],
        None => keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evdev_codes_map_to_keys() {
        assert_eq!(physical_key(9), Key::Escape);
        assert_eq!(physical_key(38), Key::A);
        assert_eq!(physical_key(36), Key::Enter);
        assert_eq!(physical_key(111), Key::ArrowUp);
        assert_eq!(physical_key(110), Key::Home);
        assert_eq!(physical_key(67), Key::F1);
        assert_eq!(physical_key(95), Key::F11);
        assert_eq!(physical_key(119), Key::Delete);
    }

    #[test]
    fn unknown_keycodes_do_not_panic() {
        for code in [0, 1, 7, 8, 8 + 255, 1000, u32::MAX] {
            assert_eq!(physical_key(code), Key::Unidentified, "{code}");
        }
    }

    #[test]
    fn every_evdev_code_maps_without_a_panic() {
        let known = (0..1024u32).filter(|c| evdev_key(*c) != Key::Unidentified);
        assert!(known.count() > 100);
    }

    #[test]
    fn modifiers_map() {
        use gdk::ModifierType as M;
        assert_eq!(mods_from_gdk(M::empty()), Mods::empty());
        assert_eq!(
            mods_from_gdk(M::SHIFT_MASK | M::CONTROL_MASK),
            Mods::SHIFT | Mods::CTRL
        );
        assert_eq!(
            mods_from_gdk(M::ALT_MASK | M::SUPER_MASK | M::LOCK_MASK),
            Mods::ALT | Mods::SUPER | Mods::CAPS_LOCK
        );
        // Button masks and unknown bits are ignored.
        assert_eq!(mods_from_gdk(M::BUTTON1_MASK), Mods::empty());
    }

    #[test]
    fn keyval_text_skips_control_characters() {
        assert_eq!(keyval_text(gdk::Key::a).as_deref(), Some("a"));
        assert_eq!(keyval_text(gdk::Key::ccaron).as_deref(), Some("č"));
        assert_eq!(keyval_text(gdk::Key::Return), None);
        assert_eq!(keyval_text(gdk::Key::Tab), None);
        assert_eq!(keyval_text(gdk::Key::BackSpace), None);
        assert_eq!(keyval_text(gdk::Key::Escape), None);
        assert_eq!(keyval_text(gdk::Key::Up), None);
        assert_eq!(keyval_text(gdk::Key::VoidSymbol), None);
    }

    #[test]
    fn shift_page_keys_scroll_by_pages() {
        use gdk::ModifierType as M;
        assert_eq!(
            intercept(gdk::Key::Page_Up, M::SHIFT_MASK),
            Some(Shortcut::ScrollPages(-1))
        );
        assert_eq!(
            intercept(gdk::Key::Page_Down, M::SHIFT_MASK | M::LOCK_MASK),
            Some(Shortcut::ScrollPages(1))
        );
        assert_eq!(
            intercept(gdk::Key::KP_Page_Up, M::SHIFT_MASK | M::BUTTON1_MASK),
            Some(Shortcut::ScrollPages(-1))
        );
    }

    #[test]
    fn ctrl_shift_c_and_v_copy_and_paste() {
        use gdk::ModifierType as M;
        let both = M::CONTROL_MASK | M::SHIFT_MASK;
        assert_eq!(intercept(gdk::Key::C, both), Some(Shortcut::Copy));
        assert_eq!(intercept(gdk::Key::c, both), Some(Shortcut::Copy));
        assert_eq!(
            intercept(gdk::Key::V, both | M::LOCK_MASK),
            Some(Shortcut::Paste)
        );
        assert_eq!(intercept(gdk::Key::v, both), Some(Shortcut::Paste));
        // Other modifier sets go to the program (Ctrl+C is the interrupt).
        assert_eq!(intercept(gdk::Key::c, M::CONTROL_MASK), None);
        assert_eq!(intercept(gdk::Key::C, M::SHIFT_MASK), None);
        assert_eq!(intercept(gdk::Key::C, both | M::ALT_MASK), None);
        assert_eq!(intercept(gdk::Key::C, both | M::SUPER_MASK), None);
        assert_eq!(intercept(gdk::Key::X, both), None);
    }

    #[test]
    fn other_keys_are_not_intercepted() {
        use gdk::ModifierType as M;
        assert_eq!(intercept(gdk::Key::Page_Up, M::empty()), None);
        assert_eq!(intercept(gdk::Key::Page_Down, M::CONTROL_MASK), None);
        assert_eq!(
            intercept(gdk::Key::Page_Up, M::SHIFT_MASK | M::ALT_MASK),
            None
        );
        assert_eq!(
            intercept(gdk::Key::Page_Up, M::SHIFT_MASK | M::CONTROL_MASK),
            None
        );
        assert_eq!(intercept(gdk::Key::Home, M::SHIFT_MASK), None);
        assert_eq!(intercept(gdk::Key::c, M::CONTROL_MASK), None);
    }

    #[test]
    fn modifier_keys_carry_their_own_bit() {
        let none = Mods::empty();
        assert_eq!(
            with_own_modifier(Key::ShiftLeft, Action::Press, none),
            Mods::SHIFT
        );
        assert_eq!(
            with_own_modifier(Key::ShiftRight, Action::Repeat, none),
            Mods::SHIFT
        );
        assert_eq!(
            with_own_modifier(Key::ShiftLeft, Action::Release, Mods::SHIFT),
            none
        );
        assert_eq!(
            with_own_modifier(Key::ControlLeft, Action::Press, Mods::SHIFT),
            Mods::SHIFT | Mods::CTRL
        );
        assert_eq!(
            with_own_modifier(Key::MetaRight, Action::Press, none),
            Mods::SUPER
        );
        assert_eq!(
            with_own_modifier(Key::AltRight, Action::Release, Mods::ALT),
            none
        );
        // Other keys keep the state as it is.
        assert_eq!(
            with_own_modifier(Key::A, Action::Press, Mods::CTRL),
            Mods::CTRL
        );
        assert_eq!(
            with_own_modifier(Key::A, Action::Release, Mods::CTRL),
            Mods::CTRL
        );
    }
}
