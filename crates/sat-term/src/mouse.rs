//! Mouse events and their encoding for programs that ask for the mouse
//! (ADR 0018).
//!
//! The GUI maps its pointer events to a [`MouseEvent`] (button, action,
//! modifiers, position in pixels relative to the top-left corner of the
//! grid). [`Screen::encode_mouse`](crate::Screen::encode_mouse) turns it
//! into the bytes for the program with libghostty-vt's mouse encoder, using
//! the terminal's current tracking mode (9, 1000, 1002, 1003) and format
//! (default X10, 1005, 1006, 1015, 1016).
//! [`Session::send_mouse`](crate::Session::send_mouse) writes them to the
//! PTY.
//!
//! Protocol: <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>,
//! section "Mouse Tracking".
//!
//! The crate does not depend on GTK; the types here are plain data.

use libghostty_vt::Terminal;
use libghostty_vt::mouse::{Action, Button, Encoder, EncoderSize, Event, Position};

use crate::Error;
use crate::input::Mods;

/// The longest report that the encoder writes (a few dozen bytes).
const MAX_REPORT: usize = 128;

/// Positions are cut to this range in pixels before they reach the engine,
/// so that huge or infinite values cannot overflow its conversion to cells.
const MAX_POSITION: f32 = 1.0e6;

/// What happened to a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    /// A button went down. Also a wheel step (the wheel has no release).
    Press,
    /// A button went up.
    Release,
    /// The pointer moved (with a button held, or without: `button` is
    /// `None`).
    Motion,
}

/// The buttons that sat reports. The back and forward buttons (GDK 8 and
/// 9, X11 8 to 11) are not reported, so the type does not have them.
///
/// The GUI maps GDK's numbers (1 left, 2 middle, 3 right) by name; the
/// numbering of libghostty-vt's encoder differs (2 is right).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    /// The primary button.
    Left,
    /// The middle button (the wheel button).
    Middle,
    /// The secondary button.
    Right,
    /// One wheel step away from the user (xterm button 4, code 64).
    WheelUp,
    /// One wheel step toward the user (button 5, code 65).
    WheelDown,
    /// One wheel step to the left (button 6, code 66).
    WheelLeft,
    /// One wheel step to the right (button 7, code 67).
    WheelRight,
}

impl MouseButton {
    /// True for the four wheel buttons, which are reported as presses only.
    pub(crate) fn is_wheel(self) -> bool {
        matches!(
            self,
            Self::WheelUp | Self::WheelDown | Self::WheelLeft | Self::WheelRight
        )
    }

    fn to_engine(self) -> Button {
        match self {
            Self::Left => Button::Left,
            Self::Middle => Button::Middle,
            Self::Right => Button::Right,
            Self::WheelUp => Button::Four,
            Self::WheelDown => Button::Five,
            Self::WheelLeft => Button::Six,
            Self::WheelRight => Button::Seven,
        }
    }
}

/// One mouse event, in the terms that the GUI knows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseEvent {
    /// Press, release or motion.
    pub action: MouseAction,
    /// The button of the event; `None` for motion without a button.
    pub button: Option<MouseButton>,
    /// The modifiers that are down. Only Shift, Alt and Ctrl are reported.
    pub mods: Mods,
    /// Horizontal position in device pixels from the left edge of the grid.
    /// May be negative or beyond the grid (a drag out of the view).
    pub x: f32,
    /// Vertical position in device pixels from the top edge of the grid.
    pub y: f32,
    /// True when any button is held, including the one of this event when
    /// it is a press. The encoder reports a press or a motion outside the
    /// grid only then (and only in modes 1002 and 1003).
    pub any_button_pressed: bool,
}

/// The libghostty-vt mouse encoder of one screen, with one reusable event.
pub(crate) struct MouseEncoder {
    encoder: Encoder<'static>,
    event: Event<'static>,
}

impl MouseEncoder {
    /// Creates the encoder with the per-cell motion dedupe on.
    pub(crate) fn new() -> Result<Self, Error> {
        crate::init();
        let mut encoder = Encoder::new()?;
        encoder.set_track_last_cell(true);
        Ok(Self {
            encoder,
            event: Event::new()?,
        })
    }

    /// Forgets the remembered cell: the next motion is reported.
    pub(crate) fn forget_cell(&mut self) {
        self.encoder.reset();
    }

    /// Takes the modes and the format from `terminal` (the encoder holds
    /// no reference to it, so this runs before every event).
    fn sync(&mut self, terminal: &Terminal<'_>) {
        self.encoder.set_options_from_terminal(terminal);
    }

    /// Encodes `event` for a grid of `cols` by `rows` cells of `cell_px`
    /// pixels. Empty when the program gets nothing: no mode, a skipped
    /// event (wheel release, same cell, outside the grid), a position that
    /// is not a number, or an unknown cell size.
    pub(crate) fn encode(
        &mut self,
        terminal: &Terminal<'_>,
        cell_px: Option<(u32, u32)>,
        cols: u16,
        rows: u16,
        event: &MouseEvent,
    ) -> Result<Vec<u8>, Error> {
        let Some((cell_w, cell_h)) = cell_px else {
            return Ok(Vec::new());
        };
        if !event.x.is_finite() || !event.y.is_finite() {
            return Ok(Vec::new());
        }
        // The wheel has no release and no motion.
        if event.button.is_some_and(MouseButton::is_wheel) && event.action != MouseAction::Press {
            return Ok(Vec::new());
        }
        self.sync(terminal);
        // The grid, not the widget: sat clamps its grid, and the engine
        // derives the cells (and the clamp) from this size.
        self.encoder
            .set_size(EncoderSize {
                screen_width: u32::from(cols).saturating_mul(cell_w),
                screen_height: u32::from(rows).saturating_mul(cell_h),
                cell_width: cell_w,
                cell_height: cell_h,
                ..EncoderSize::default()
            })?
            .set_any_button_pressed(event.any_button_pressed);
        self.event
            .set_action(match event.action {
                MouseAction::Press => Action::Press,
                MouseAction::Release => Action::Release,
                MouseAction::Motion => Action::Motion,
            })
            .set_button(event.button.map(MouseButton::to_engine))
            .set_mods(reportable_mods(event.mods))
            .set_position(Position {
                x: event.x.clamp(-MAX_POSITION, MAX_POSITION),
                y: event.y.clamp(-MAX_POSITION, MAX_POSITION),
            });
        let mut buf = [0u8; MAX_REPORT];
        let n = self.encoder.encode(&self.event, &mut buf)?;
        Ok(buf.get(..n).map(<[u8]>::to_vec).unwrap_or_default())
    }
}

/// Only Shift, Alt and Ctrl are mouse modifier bits.
fn reportable_mods(mods: Mods) -> Mods {
    mods & (Mods::SHIFT | Mods::ALT | Mods::CTRL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Screen;

    const CW: u32 = 10;
    const CH: u32 = 20;

    /// An 80x24 screen with 10x20 pixel cells, after feeding `modes`.
    fn screen(modes: &str) -> Screen {
        let mut s = Screen::new(80, 24).unwrap();
        s.resize(80, 24, CW, CH).unwrap();
        s.feed(modes.as_bytes());
        s
    }

    /// The pixel in the middle of the cell (`col`, `row`), 0-based.
    fn mid(col: u32, row: u32) -> (f32, f32) {
        ((col * CW + CW / 2) as f32, (row * CH + CH / 2) as f32)
    }

    fn ev(
        action: MouseAction,
        button: Option<MouseButton>,
        at: (f32, f32),
        mods: Mods,
    ) -> MouseEvent {
        MouseEvent {
            action,
            button,
            mods,
            x: at.0,
            y: at.1,
            any_button_pressed: action != MouseAction::Release && button.is_some(),
        }
    }

    fn press(b: MouseButton, at: (f32, f32)) -> MouseEvent {
        ev(MouseAction::Press, Some(b), at, Mods::empty())
    }

    fn release(b: MouseButton, at: (f32, f32)) -> MouseEvent {
        ev(MouseAction::Release, Some(b), at, Mods::empty())
    }

    fn motion(b: Option<MouseButton>, at: (f32, f32)) -> MouseEvent {
        ev(MouseAction::Motion, b, at, Mods::empty())
    }

    fn enc(s: &mut Screen, e: &MouseEvent) -> Vec<u8> {
        s.encode_mouse(e).unwrap()
    }

    #[test]
    fn nothing_without_a_mode() {
        let mut s = screen("");
        assert!(!s.mouse_tracking());
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))).is_empty(),
            "no report"
        );
        // A format alone does not turn reporting on.
        s.feed(b"\x1b[?1006h");
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))).is_empty(),
            "no report"
        );
    }

    #[test]
    fn nothing_while_the_cell_size_is_unknown() {
        let mut s = Screen::new(80, 24).unwrap();
        s.feed(b"\x1b[?1000h\x1b[?1006h");
        assert!(
            enc(&mut s, &press(MouseButton::Left, (5.0, 5.0))).is_empty(),
            "no report"
        );
    }

    #[test]
    fn mode_1000_with_sgr_reports_press_and_release() {
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        assert!(s.mouse_tracking());
        let at = mid(5, 3);
        assert_eq!(enc(&mut s, &press(MouseButton::Left, at)), b"\x1b[<0;6;4M");
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, at)),
            b"\x1b[<0;6;4m"
        );
        assert_eq!(
            enc(&mut s, &press(MouseButton::Middle, at)),
            b"\x1b[<1;6;4M"
        );
        assert_eq!(
            enc(&mut s, &release(MouseButton::Middle, at)),
            b"\x1b[<1;6;4m"
        );
        assert_eq!(enc(&mut s, &press(MouseButton::Right, at)), b"\x1b[<2;6;4M");
        assert_eq!(
            enc(&mut s, &release(MouseButton::Right, at)),
            b"\x1b[<2;6;4m"
        );
        // No motion in mode 1000.
        assert!(
            enc(&mut s, &motion(Some(MouseButton::Left), mid(9, 9))).is_empty(),
            "no report"
        );
        assert!(
            enc(&mut s, &motion(None, mid(10, 9))).is_empty(),
            "no report"
        );
    }

    #[test]
    fn modifiers_are_bits() {
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        let at = mid(0, 0);
        let m = |mods| ev(MouseAction::Press, Some(MouseButton::Left), at, mods);
        assert_eq!(enc(&mut s, &m(Mods::SHIFT)), b"\x1b[<4;1;1M");
        assert_eq!(enc(&mut s, &m(Mods::ALT)), b"\x1b[<8;1;1M");
        assert_eq!(enc(&mut s, &m(Mods::CTRL)), b"\x1b[<16;1;1M");
        assert_eq!(
            enc(&mut s, &m(Mods::SHIFT | Mods::ALT | Mods::CTRL)),
            b"\x1b[<28;1;1M"
        );
        // Super and Caps Lock are not mouse modifiers.
        assert_eq!(
            enc(&mut s, &m(Mods::SUPER | Mods::CAPS_LOCK)),
            b"\x1b[<0;1;1M"
        );
    }

    #[test]
    fn button_mode_reports_motion_with_a_button_once_per_cell() {
        let mut s = screen("\x1b[?1002h\x1b[?1006h");
        let b = Some(MouseButton::Left);
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[<0;6;4M"
        );
        // Same cell as the press: dropped.
        assert!(
            enc(&mut s, &motion(b, (52.0, 62.0))).is_empty(),
            "no report"
        );
        assert_eq!(enc(&mut s, &motion(b, mid(6, 3))), b"\x1b[<32;7;4M");
        assert!(enc(&mut s, &motion(b, mid(6, 3))).is_empty(), "no report");
        assert_eq!(enc(&mut s, &motion(b, mid(6, 4))), b"\x1b[<32;7;5M");
        // Motion without a button is dropped in 1002.
        assert!(
            enc(&mut s, &motion(None, mid(8, 8))).is_empty(),
            "no report"
        );
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, mid(6, 4))),
            b"\x1b[<0;7;5m"
        );
        // Another button: its code, plus 32 for motion.
        let r = Some(MouseButton::Right);
        enc(&mut s, &press(MouseButton::Right, mid(1, 1)));
        assert_eq!(enc(&mut s, &motion(r, mid(2, 1))), b"\x1b[<34;3;2M");
    }

    #[test]
    fn any_mode_reports_motion_without_a_button() {
        let mut s = screen("\x1b[?1003h\x1b[?1006h");
        assert_eq!(enc(&mut s, &motion(None, mid(1, 1))), b"\x1b[<35;2;2M");
        assert!(
            enc(&mut s, &motion(None, (15.0, 25.0))).is_empty(),
            "no report"
        );
        assert_eq!(enc(&mut s, &motion(None, mid(2, 1))), b"\x1b[<35;3;2M");
        let m = ev(
            MouseAction::Motion,
            None,
            mid(3, 1),
            Mods::SHIFT | Mods::CTRL,
        );
        assert_eq!(enc(&mut s, &m), b"\x1b[<55;4;2M");
    }

    #[test]
    fn a_change_of_mode_forgets_the_cell() {
        let mut s = screen("\x1b[?1003h\x1b[?1006h");
        assert!(
            !enc(&mut s, &motion(None, mid(1, 1))).is_empty(),
            "a report"
        );
        assert!(
            enc(&mut s, &motion(None, mid(1, 1))).is_empty(),
            "no report"
        );
        // Off and on again with no event in between (in two writes: a
        // pair inside one write is not seen, see `Screen::feed`).
        s.feed(b"\x1b[?1003l");
        s.feed(b"\x1b[?1003h");
        assert_eq!(enc(&mut s, &motion(None, mid(1, 1))), b"\x1b[<35;2;2M");
    }

    #[test]
    fn the_wheel_is_press_only() {
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        let at = mid(2, 2);
        assert_eq!(
            enc(&mut s, &press(MouseButton::WheelUp, at)),
            b"\x1b[<64;3;3M"
        );
        assert_eq!(
            enc(&mut s, &press(MouseButton::WheelDown, at)),
            b"\x1b[<65;3;3M"
        );
        assert_eq!(
            enc(&mut s, &press(MouseButton::WheelLeft, at)),
            b"\x1b[<66;3;3M"
        );
        assert_eq!(
            enc(&mut s, &press(MouseButton::WheelRight, at)),
            b"\x1b[<67;3;3M"
        );
        assert!(
            enc(&mut s, &release(MouseButton::WheelUp, at)).is_empty(),
            "no report"
        );
        assert!(
            enc(&mut s, &motion(Some(MouseButton::WheelUp), at)).is_empty(),
            "no report"
        );
        // The wheel with Shift.
        let m = ev(
            MouseAction::Press,
            Some(MouseButton::WheelUp),
            at,
            Mods::SHIFT,
        );
        assert_eq!(enc(&mut s, &m), b"\x1b[<68;3;3M");
        // Wheel steps in one cell are not deduplicated.
        assert!(
            !enc(&mut s, &press(MouseButton::WheelUp, at)).is_empty(),
            "a report"
        );
    }

    #[test]
    fn x10_mode_9_reports_only_presses_of_three_buttons() {
        let mut s = screen("\x1b[?9h");
        let at = mid(5, 3);
        assert_eq!(enc(&mut s, &press(MouseButton::Left, at)), b"\x1b[M &$");
        assert_eq!(enc(&mut s, &press(MouseButton::Middle, at)), b"\x1b[M!&$");
        assert_eq!(enc(&mut s, &press(MouseButton::Right, at)), b"\x1b[M\"&$");
        assert!(
            enc(&mut s, &release(MouseButton::Left, at)).is_empty(),
            "no report"
        );
        assert!(
            enc(&mut s, &motion(Some(MouseButton::Left), mid(6, 3))).is_empty(),
            "no report"
        );
        for w in [
            MouseButton::WheelUp,
            MouseButton::WheelDown,
            MouseButton::WheelLeft,
            MouseButton::WheelRight,
        ] {
            assert!(enc(&mut s, &press(w, at)).is_empty(), "{w:?}");
        }
        // No modifier bits in mode 9.
        let m = ev(MouseAction::Press, Some(MouseButton::Left), at, Mods::CTRL);
        assert_eq!(enc(&mut s, &m), b"\x1b[M &$");
    }

    #[test]
    fn the_default_format_has_bytes_and_a_limit() {
        let mut s = screen("\x1b[?1000h");
        let at = mid(5, 3);
        assert_eq!(enc(&mut s, &press(MouseButton::Left, at)), b"\x1b[M &$");
        // A release has code 3 whatever the button.
        assert_eq!(enc(&mut s, &release(MouseButton::Right, at)), b"\x1b[M#&$");
        // Column 223 (0-based 222) is the last that fits (byte 255);
        // columns beyond give nothing.
        let mut s = screen("\x1b[?1000h");
        s.resize(300, 24, CW, CH).unwrap();
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(222, 0))),
            b"\x1b[M \xff!"
        );
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(223, 0))).is_empty(),
            "no report"
        );
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(250, 0))).is_empty(),
            "no report"
        );
        s.resize(80, 300, CW, CH).unwrap();
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(0, 250))).is_empty(),
            "no report"
        );
    }

    #[test]
    fn utf8_format_encodes_large_values_as_code_points() {
        let mut s = screen("\x1b[?1000h\x1b[?1005h");
        s.resize(300, 24, CW, CH).unwrap();
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[M &$"
        );
        // Column 250 (1-based 251): 251 + 32 = 283 = U+011B = C4 9B.
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(250, 0))),
            b"\x1b[M \xc4\x9b!"
        );
    }

    #[test]
    fn urxvt_format_is_decimal() {
        let mut s = screen("\x1b[?1000h\x1b[?1015h");
        s.resize(300, 24, CW, CH).unwrap();
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[32;6;4M"
        );
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, mid(250, 3))),
            b"\x1b[35;251;4M"
        );
    }

    #[test]
    fn sgr_pixels_format_reports_pixels_without_dedupe() {
        let mut s = screen("\x1b[?1003h\x1b[?1016h");
        assert_eq!(enc(&mut s, &motion(None, (53.0, 62.0))), b"\x1b[<35;53;62M");
        assert_eq!(enc(&mut s, &motion(None, (54.0, 62.0))), b"\x1b[<35;54;62M");
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, (10.0, 20.0))),
            b"\x1b[<0;10;20M"
        );
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, (10.0, 20.0))),
            b"\x1b[<0;10;20m"
        );
        // Not clamped: a release outside reports the raw pixels. The
        // negative value is the engine's output; xterm's behaviour for
        // positions outside the grid is unverified.
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, (-7.0, 5000.0))),
            b"\x1b[<0;-7;5000m"
        );
    }

    #[test]
    fn positions_outside_the_grid() {
        let (width, height) = (800.0, 480.0);
        // Mode 1000: press outside is dropped, the release is always sent
        // and clamped.
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        let out = |x, y| press(MouseButton::Left, (x, y));
        assert!(enc(&mut s, &out(-1.0, 10.0)).is_empty(), "no report");
        assert!(enc(&mut s, &out(width + 1.0, 10.0)).is_empty(), "no report");
        assert!(
            enc(&mut s, &out(10.0, height + 1.0)).is_empty(),
            "no report"
        );
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, (-30.0, -30.0))),
            b"\x1b[<0;1;1m"
        );
        assert_eq!(
            enc(&mut s, &release(MouseButton::Left, (9000.0, 9000.0))),
            b"\x1b[<0;80;24m"
        );
        // Mode 1002: a drag outside reports the edge cell, once.
        let mut s = screen("\x1b[?1002h\x1b[?1006h");
        let left = Some(MouseButton::Left);
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(78, 5))),
            b"\x1b[<0;79;6M"
        );
        assert_eq!(
            enc(&mut s, &motion(left, (width + 50.0, 110.0))),
            b"\x1b[<32;80;6M"
        );
        assert!(
            enc(&mut s, &motion(left, (width + 90.0, 110.0))).is_empty(),
            "no report"
        );
        assert_eq!(enc(&mut s, &motion(left, (-5.0, -5.0))), b"\x1b[<32;1;1M");
        // Without a held button, motion outside is dropped.
        let mut idle = motion(None, (-5.0, -5.0));
        idle.any_button_pressed = false;
        let mut s = screen("\x1b[?1003h\x1b[?1006h");
        assert!(enc(&mut s, &idle).is_empty(), "no report");
        // The boundary itself is inside.
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        assert_eq!(enc(&mut s, &out(width, height)), b"\x1b[<0;80;24M");
    }

    #[test]
    fn hostile_positions_do_not_panic() {
        for modes in [
            "\x1b[?1000h",
            "\x1b[?1003h\x1b[?1006h",
            "\x1b[?1002h\x1b[?1015h",
            "\x1b[?1003h\x1b[?1016h",
            "\x1b[?1003h\x1b[?1005h",
        ] {
            let mut s = screen(modes);
            let values = [
                0.0,
                -0.0,
                1.0,
                -1.0,
                799.9,
                800.0,
                1.0e9,
                -1.0e9,
                f32::MAX,
                f32::MIN,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
            ];
            for &x in &values {
                for &y in &values {
                    for action in [
                        MouseAction::Press,
                        MouseAction::Release,
                        MouseAction::Motion,
                    ] {
                        for button in [None, Some(MouseButton::Left), Some(MouseButton::WheelUp)] {
                            let e = MouseEvent {
                                action,
                                button,
                                mods: Mods::all(),
                                x,
                                y,
                                any_button_pressed: true,
                            };
                            let _ = s.encode_mouse(&e).unwrap();
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn disabling_switches_every_mode_and_format_off() {
        let mut s = screen(
            "\x1b[?9h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1005h\x1b[?1006h\x1b[?1015h\x1b[?1016h",
        );
        assert!(s.mouse_tracking());
        s.disable_mouse_reporting();
        assert!(!s.mouse_tracking());
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(1, 1))).is_empty(),
            "no report"
        );
        // The format went back to the default: a new mode uses X10 bytes.
        s.feed(b"\x1b[?1000h");
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[M &$"
        );
    }

    #[test]
    fn disabling_inside_a_sequence_is_deferred() {
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        // The last read ended after `ESC [ ? 1`.
        s.feed(b"\x1b[?1");
        s.disable_mouse_reporting();
        // Pending: no tracking, no report.
        assert!(!s.mouse_tracking());
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(1, 1))).is_empty(),
            "no report"
        );
        // A chunk that ends inside the sequence keeps it pending.
        s.feed(b"0");
        assert!(!s.mouse_tracking());
        // The old sequence ends as `?1000h` (the old program's), then the
        // reset is applied; the following text is intact.
        s.feed(b"0hok");
        assert!(!s.mouse_tracking());
        assert!(s.plain_text().unwrap().ends_with("ok"));
        s.feed(b"\x1b[?1000h");
        assert!(s.mouse_tracking());
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[M &$"
        );
    }

    #[test]
    fn disabling_inside_a_string_waits_for_its_end() {
        let mut s = screen("\x1b[?1002h");
        s.feed(b"\x1b]0;title");
        s.disable_mouse_reporting();
        assert!(!s.mouse_tracking());
        s.feed(b"more\x07text");
        assert!(!s.mouse_tracking());
        assert_eq!(s.plain_text().unwrap(), "text");
    }

    #[test]
    fn disabling_does_not_corrupt_a_split_utf8_character() {
        let mut s = screen("\x1b[?1000h");
        s.feed(b"a\xc3");
        s.disable_mouse_reporting();
        s.feed(b"\xa9b");
        assert_eq!(s.plain_text().unwrap(), "a\u{e9}b");
        assert!(!s.mouse_tracking());
    }

    #[test]
    fn disabling_does_not_corrupt_a_split_colour_sequence() {
        let mut s = screen("\x1b[?1000h");
        s.feed(b"\x1b[3");
        s.disable_mouse_reporting();
        s.feed(b"1mred");
        assert_eq!(s.plain_text().unwrap(), "red");
        assert!(!s.mouse_tracking());
    }

    #[test]
    fn a_pending_reset_comes_before_a_new_enable_in_the_same_chunk() {
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        s.feed(b"\x1b[3");
        s.disable_mouse_reporting();
        s.feed(b"1mnew\x1b[?1000h\x1b[?1006h");
        assert!(s.mouse_tracking(), "the new program's mode stays on");
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[<0;6;4M"
        );
    }

    #[test]
    fn disabling_at_ground_applies_at_once() {
        let mut s = screen("\x1b[?1000h\x1b[?1006h");
        s.feed(b"text");
        s.disable_mouse_reporting();
        assert!(!s.mouse_tracking());
        // Not pending: a later enable is not undone.
        s.feed(b"\x1b[?1000h");
        assert!(s.mouse_tracking());
    }

    #[test]
    fn disabling_resets_the_remembered_cell() {
        let mut s = screen("\x1b[?1003h\x1b[?1006h");
        assert!(
            !enc(&mut s, &motion(None, mid(1, 1))).is_empty(),
            "a report"
        );
        s.disable_mouse_reporting();
        s.feed(b"\x1b[?1003h\x1b[?1006h");
        assert!(
            !enc(&mut s, &motion(None, mid(1, 1))).is_empty(),
            "a report"
        );
    }

    #[test]
    fn a_full_reset_clears_tracking() {
        let mut s = screen("\x1b[?1003h\x1b[?1006h");
        assert!(s.mouse_tracking());
        s.feed(b"\x1bc");
        assert!(!s.mouse_tracking());
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(1, 1))).is_empty(),
            "no report"
        );
        s.feed(b"\x1b[?1000h");
        assert_eq!(
            enc(&mut s, &press(MouseButton::Left, mid(5, 3))),
            b"\x1b[M &$"
        );
    }

    #[test]
    fn the_last_mode_wins_and_a_reset_of_any_mode_ends_it() {
        let mut s = screen("\x1b[?1000h\x1b[?1002h");
        assert_eq!(
            enc(&mut s, &motion(Some(MouseButton::Left), mid(1, 1))),
            b"\x1b[M@\"\""
        );
        // The documented contrived case: 1000 is still on, the encoder is
        // off.
        s.feed(b"\x1b[?1002l");
        assert!(s.mouse_tracking());
        assert!(
            enc(&mut s, &press(MouseButton::Left, mid(1, 1))).is_empty(),
            "no report"
        );
    }

    #[test]
    fn the_grid_is_the_clamp_not_the_widget() {
        // A 10x4 grid with 10x20 cells: 100x80 pixels.
        let mut s = Screen::new(10, 4).unwrap();
        s.resize(10, 4, CW, CH).unwrap();
        s.feed(b"\x1b[?1002h\x1b[?1006h");
        enc(&mut s, &press(MouseButton::Left, mid(0, 0)));
        assert_eq!(
            enc(&mut s, &motion(Some(MouseButton::Left), (400.0, 300.0))),
            b"\x1b[<32;10;4M"
        );
    }
}
