//! Keyboard input in libghostty-vt's key model, and its encoding.
//!
//! The GUI maps its own key events to a [`KeyEvent`] (physical key, action,
//! modifiers, text). [`Screen::encode_key`](crate::Screen::encode_key)
//! turns it into the bytes for the program, using the terminal's current
//! modes (cursor keys, keypad, kitty keyboard flags, `modifyOtherKeys`,
//! Alt as ESC prefix). [`Session::send_key`](crate::Session::send_key) writes
//! them to the PTY. Focus reports (mode 1004) work the same way
//! ([`Screen::encode_focus`](crate::Screen::encode_focus)).
//!
//! Key encoding: <https://sw.kovidgoyal.net/kitty/keyboard-protocol/> (kitty
//! protocol), <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>
//! (legacy and xterm encodings, focus reports).
//!
//! The crate does not depend on GTK; the types here are plain data.

pub use libghostty_vt::key::{Action, Key, Mods};

/// One key event, as libghostty-vt's key encoder takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    /// The physical key (layout independent).
    pub key: Key,
    /// Press, repeat or release.
    pub action: Action,
    /// The modifiers that are down.
    pub mods: Mods,
    /// The modifiers that the layout used to produce `text` (for example
    /// Shift for an upper case letter). The encoder does not report them
    /// again.
    pub consumed_mods: Mods,
    /// The text that the key produced, without control characters. `None`
    /// for keys without text and for text that is a control character.
    pub text: Option<String>,
    /// The code point of the key without Shift (the layout's base
    /// character), when it has one.
    pub unshifted: Option<char>,
    /// The key is part of a composition (dead key, IME); the encoder then
    /// writes nothing.
    pub composing: bool,
}

impl KeyEvent {
    /// A press of `key` with no modifiers and no text.
    pub fn press(key: Key) -> Self {
        Self {
            key,
            action: Action::Press,
            mods: Mods::empty(),
            consumed_mods: Mods::empty(),
            text: None,
            unshifted: None,
            composing: false,
        }
    }
}

/// True for a key that only changes the state of the modifiers: Shift,
/// Control, Alt, Super (Meta) and the lock keys.
pub fn is_modifier_key(key: Key) -> bool {
    matches!(
        key,
        Key::ShiftLeft
            | Key::ShiftRight
            | Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::MetaLeft
            | Key::MetaRight
            | Key::CapsLock
            | Key::NumLock
    )
}

/// The most bytes that one key event may encode to. Real encodings are
/// below 64 bytes; text of an event is cut by the caller.
const MAX_ENCODED: usize = 4096;

/// Encodes `event` with `encoder`, whose options are set already.
pub(crate) fn encode(
    encoder: &mut libghostty_vt::key::Encoder<'_>,
    event: &KeyEvent,
) -> Result<Vec<u8>, crate::Error> {
    let mut e = libghostty_vt::key::Event::new()?;
    e.set_action(event.action)
        .set_key(event.key)
        .set_mods(event.mods)
        .set_consumed_mods(event.consumed_mods)
        .set_composing(event.composing)
        .set_utf8(event.text.as_deref());
    if let Some(c) = event.unshifted {
        e.set_unshifted_codepoint(c);
    }
    let mut out = Vec::with_capacity(32);
    encoder.encode_to_vec(&e, &mut out)?;
    out.truncate(MAX_ENCODED);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Screen;

    fn screen() -> Screen {
        Screen::new(80, 24).unwrap()
    }

    fn enc(screen: &mut Screen, event: &KeyEvent) -> Vec<u8> {
        screen.encode_key(event).unwrap()
    }

    fn key(k: Key, mods: Mods) -> KeyEvent {
        KeyEvent {
            mods,
            ..KeyEvent::press(k)
        }
    }

    fn letter(k: Key, c: char, mods: Mods) -> KeyEvent {
        KeyEvent {
            mods,
            text: Some(c.to_string()),
            unshifted: Some(c.to_ascii_lowercase()),
            consumed_mods: mods & Mods::SHIFT,
            ..KeyEvent::press(k)
        }
    }

    #[test]
    fn letters_and_control_letters() {
        let mut s = screen();
        assert_eq!(enc(&mut s, &letter(Key::A, 'a', Mods::empty())), b"a");
        assert_eq!(enc(&mut s, &letter(Key::A, 'A', Mods::SHIFT)), b"A");
        assert_eq!(enc(&mut s, &letter(Key::A, 'a', Mods::CTRL)), b"\x01");
        assert_eq!(enc(&mut s, &letter(Key::C, 'c', Mods::CTRL)), b"\x03");
    }

    #[test]
    fn alt_letter_has_an_escape_prefix() {
        let mut s = screen();
        assert_eq!(enc(&mut s, &letter(Key::X, 'x', Mods::ALT)), b"\x1bx");
    }

    #[test]
    fn arrows_follow_the_cursor_key_mode() {
        let mut s = screen();
        assert_eq!(enc(&mut s, &key(Key::ArrowUp, Mods::empty())), b"\x1b[A");
        assert_eq!(enc(&mut s, &key(Key::ArrowLeft, Mods::CTRL)), b"\x1b[1;5D");
        s.feed(b"\x1b[?1h");
        assert_eq!(enc(&mut s, &key(Key::ArrowUp, Mods::empty())), b"\x1bOA");
        assert_eq!(enc(&mut s, &key(Key::ArrowDown, Mods::empty())), b"\x1bOB");
        s.feed(b"\x1b[?1l");
        assert_eq!(enc(&mut s, &key(Key::ArrowDown, Mods::empty())), b"\x1b[B");
    }

    #[test]
    fn navigation_keys() {
        let mut s = screen();
        for (k, want) in [
            (Key::Home, &b"\x1b[H"[..]),
            (Key::End, b"\x1b[F"),
            (Key::PageUp, b"\x1b[5~"),
            (Key::PageDown, b"\x1b[6~"),
            (Key::Insert, b"\x1b[2~"),
            (Key::Delete, b"\x1b[3~"),
        ] {
            assert_eq!(enc(&mut s, &key(k, Mods::empty())), want, "{k:?}");
        }
    }

    #[test]
    fn function_keys() {
        let mut s = screen();
        let table: [(Key, &[u8]); 12] = [
            (Key::F1, b"\x1bOP"),
            (Key::F2, b"\x1bOQ"),
            (Key::F3, b"\x1bOR"),
            (Key::F4, b"\x1bOS"),
            (Key::F5, b"\x1b[15~"),
            (Key::F6, b"\x1b[17~"),
            (Key::F7, b"\x1b[18~"),
            (Key::F8, b"\x1b[19~"),
            (Key::F9, b"\x1b[20~"),
            (Key::F10, b"\x1b[21~"),
            (Key::F11, b"\x1b[23~"),
            (Key::F12, b"\x1b[24~"),
        ];
        for (k, want) in table {
            assert_eq!(enc(&mut s, &key(k, Mods::empty())), want, "{k:?}");
        }
    }

    #[test]
    fn editing_keys() {
        let mut s = screen();
        assert_eq!(enc(&mut s, &key(Key::Tab, Mods::empty())), b"\t");
        assert_eq!(enc(&mut s, &key(Key::Tab, Mods::SHIFT)), b"\x1b[Z");
        assert_eq!(enc(&mut s, &key(Key::Backspace, Mods::empty())), b"\x7f");
        assert_eq!(enc(&mut s, &key(Key::Enter, Mods::empty())), b"\r");
        assert_eq!(enc(&mut s, &key(Key::Escape, Mods::empty())), b"\x1b");
    }

    #[test]
    fn release_writes_nothing_in_the_legacy_encoding() {
        let mut s = screen();
        let release = KeyEvent {
            action: Action::Release,
            ..letter(Key::A, 'a', Mods::empty())
        };
        assert_eq!(enc(&mut s, &release), b"");
    }

    #[test]
    fn composing_key_writes_nothing() {
        let mut s = screen();
        let ev = KeyEvent {
            composing: true,
            ..letter(Key::A, 'a', Mods::empty())
        };
        assert_eq!(enc(&mut s, &ev), b"");
    }

    #[test]
    fn non_ascii_text_is_utf8() {
        let mut s = screen();
        let ev = KeyEvent {
            text: Some("č".into()),
            unshifted: Some('č'),
            ..KeyEvent::press(Key::Semicolon)
        };
        assert_eq!(enc(&mut s, &ev), "č".as_bytes());
    }

    #[test]
    fn kitty_flag_one_disambiguates() {
        let mut s = screen();
        s.feed(b"\x1b[>1u");
        assert_eq!(enc(&mut s, &key(Key::Escape, Mods::empty())), b"\x1b[27u");
        assert_eq!(enc(&mut s, &letter(Key::C, 'c', Mods::CTRL)), b"\x1b[99;5u");
        // Plain text keys stay text.
        assert_eq!(enc(&mut s, &letter(Key::A, 'a', Mods::empty())), b"a");
    }

    #[test]
    fn kitty_full_reports_releases_and_all_keys() {
        let mut s = screen();
        s.feed(b"\x1b[>31u");
        let a = enc(&mut s, &letter(Key::A, 'a', Mods::empty()));
        assert_eq!(a, b"\x1b[97;;97u", "{}", a.escape_ascii());
        let release = KeyEvent {
            action: Action::Release,
            ..key(Key::Escape, Mods::empty())
        };
        assert_eq!(enc(&mut s, &release), b"\x1b[27;1:3u");
        assert_eq!(enc(&mut s, &key(Key::Enter, Mods::empty())), b"\x1b[13u");
    }

    #[test]
    fn kitty_flags_reset_with_the_pop_sequence() {
        let mut s = screen();
        s.feed(b"\x1b[>1u");
        s.feed(b"\x1b[<u");
        assert_eq!(enc(&mut s, &key(Key::Escape, Mods::empty())), b"\x1b");
    }

    #[test]
    fn focus_reports_follow_mode_1004() {
        let mut s = screen();
        assert_eq!(s.encode_focus(true), None);
        assert_eq!(s.encode_focus(false), None);
        s.feed(b"\x1b[?1004h");
        assert_eq!(s.encode_focus(true).as_deref(), Some(&b"\x1b[I"[..]));
        assert_eq!(s.encode_focus(false).as_deref(), Some(&b"\x1b[O"[..]));
        s.feed(b"\x1b[?1004l");
        assert_eq!(s.encode_focus(true), None);
    }

    #[test]
    fn every_key_encodes_without_error() {
        let mut s = screen();
        for raw in 0..200 {
            let Ok(k) = Key::try_from(raw) else { continue };
            for mods in [Mods::empty(), Mods::all()] {
                for action in [Action::Press, Action::Repeat, Action::Release] {
                    let ev = KeyEvent {
                        action,
                        ..key(k, mods)
                    };
                    assert!(s.encode_key(&ev).is_ok(), "{k:?}");
                }
            }
        }
    }
}
