//! Who gets a mouse button: the program (mouse reports) or sat (selection,
//! middle-click paste). No GTK here; [`super::pointer`] has the event
//! handling (ADR 0018, addendum "GUI").
//!
//! [`pointer_target`] is the one place that decides, at each press. The
//! decision holds until the release of the button ([`Held`]), so that the
//! drag and the release go to the same side even when Shift or the
//! program's modes change in between.

use gtk::gdk;
use sat_term::MouseButton;

/// Who gets the events of a button from its press to its release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PointerTarget {
    /// sat: the selection (left), the PRIMARY paste (middle), nothing
    /// (right). GTK's gestures handle these as before mouse reporting.
    Selection,
    /// The program: press, motion and release are reported to it.
    Report,
}

/// What the decision at a press depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PressContext {
    /// The program can get mouse events
    /// ([`crate::terminal::Terminal::program_has_mouse`]: a tracking mode
    /// is on, the view shows the bottom, the cell size is known).
    pub(super) program_has_mouse: bool,
    /// Shift is held: sat keeps its own mouse.
    pub(super) shift: bool,
}

/// Chooses who gets a button that went down.
pub(super) fn pointer_target(context: PressContext) -> PointerTarget {
    if context.program_has_mouse && !context.shift {
        PointerTarget::Report
    } else {
        PointerTarget::Selection
    }
}

/// The reported button of a GDK button number (1 left, 2 middle, 3
/// right). The back and forward buttons (8, 9) and others are not
/// reported. The wheel is not a button in GDK 4 (scroll events).
pub(super) fn button_from_gdk(number: u32) -> Option<MouseButton> {
    match number {
        gdk::BUTTON_PRIMARY => Some(MouseButton::Left),
        gdk::BUTTON_MIDDLE => Some(MouseButton::Middle),
        gdk::BUTTON_SECONDARY => Some(MouseButton::Right),
        _ => None,
    }
}

/// The buttons that are down, with the side that got each at its press.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Held {
    /// Left, middle, right.
    targets: [Option<PointerTarget>; 3],
}

/// The buttons that [`Held`] keeps, in the order of their index.
const BUTTONS: [MouseButton; 3] = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];

/// The index of a button in [`Held`]; `None` for the wheel.
fn index(button: MouseButton) -> Option<usize> {
    BUTTONS.iter().position(|b| *b == button)
}

impl Held {
    /// The side that got `button` at its press; `None` when it is up.
    pub(super) fn target(self, button: MouseButton) -> Option<PointerTarget> {
        index(button).and_then(|i| self.targets.get(i).copied().flatten())
    }

    /// Records the press of `button`. Returns the side that the button had
    /// when it was down already (its release was lost).
    pub(super) fn press(
        &mut self,
        button: MouseButton,
        target: PointerTarget,
    ) -> Option<PointerTarget> {
        let slot = index(button).and_then(|i| self.targets.get_mut(i))?;
        slot.replace(target)
    }

    /// Records the release of `button`; returns the side that got its
    /// press (`None`: the press did not reach this view).
    pub(super) fn release(&mut self, button: MouseButton) -> Option<PointerTarget> {
        index(button)
            .and_then(|i| self.targets.get_mut(i))
            .and_then(Option::take)
    }

    /// True when a button is down whose press went to the program.
    pub(super) fn any_reported(self) -> bool {
        self.targets.contains(&Some(PointerTarget::Report))
    }

    /// True when any button is down (either side).
    pub(super) fn any(self) -> bool {
        self.targets.iter().any(Option::is_some)
    }

    /// The button that a motion report names: the first reported button
    /// that is down (left, middle, right; xterm reports the lowest).
    pub(super) fn motion_button(self) -> Option<MouseButton> {
        BUTTONS
            .into_iter()
            .find(|b| self.target(*b) == Some(PointerTarget::Report))
    }

    /// The buttons that are down according to `self` but up according to
    /// the button masks of `state` (their release did not reach the view),
    /// with their sides. The caller releases them.
    pub(super) fn lost(self, state: gdk::ModifierType) -> Vec<(MouseButton, PointerTarget)> {
        let masks = [
            gdk::ModifierType::BUTTON1_MASK,
            gdk::ModifierType::BUTTON2_MASK,
            gdk::ModifierType::BUTTON3_MASK,
        ];
        BUTTONS
            .into_iter()
            .zip(masks)
            .filter(|(_, mask)| !state.contains(*mask))
            .filter_map(|(b, _)| self.target(b).map(|t| (b, t)))
            .collect()
    }

    /// Forgets all buttons; returns those whose press went to the program.
    pub(super) fn take_reported(&mut self) -> Vec<MouseButton> {
        let reported = BUTTONS
            .into_iter()
            .filter(|b| self.target(*b) == Some(PointerTarget::Report))
            .collect();
        *self = Self::default();
        reported
    }
}

/// A scroll as the scroll controller or the automation interface gives
/// it: positive `dx` right, positive `dy` down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ScrollAmount {
    /// Wheel notches (a high-resolution wheel gives fractions).
    Steps { dx: f64, dy: f64 },
    /// Rows of text (a touchpad, converted from pixels with the cell
    /// height).
    Rows { dx: f64, dy: f64 },
}

impl ScrollAmount {
    /// Vertical rows for sat's scrollback and the arrow keys:
    /// `rows_per_step` per notch.
    pub(super) fn rows_y(self, rows_per_step: f64) -> f64 {
        match self {
            Self::Steps { dy, .. } => dy * rows_per_step,
            Self::Rows { dy, .. } => dy,
        }
    }

    /// Wheel reports for the program, horizontal and vertical: one per
    /// notch, one per row (cell height) of touchpad movement.
    pub(super) fn report_steps(self) -> (f64, f64) {
        match self {
            Self::Steps { dx, dy } | Self::Rows { dx, dy } => (dx, dy),
        }
    }
}

/// The wheel buttons for `count` whole steps on one axis (positive: down
/// or right), at most `max` of them.
pub(super) fn wheel_buttons(
    count: isize,
    horizontal: bool,
    max: usize,
) -> impl Iterator<Item = MouseButton> {
    let button = match (horizontal, count < 0) {
        (false, true) => MouseButton::WheelUp,
        (false, false) => MouseButton::WheelDown,
        (true, true) => MouseButton::WheelLeft,
        (true, false) => MouseButton::WheelRight,
    };
    std::iter::repeat_n(button, count.unsigned_abs().min(max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(program_has_mouse: bool, shift: bool) -> PressContext {
        PressContext {
            program_has_mouse,
            shift,
        }
    }

    #[test]
    fn the_program_gets_the_button_without_shift() {
        assert_eq!(pointer_target(context(true, false)), PointerTarget::Report);
        assert_eq!(
            pointer_target(context(true, true)),
            PointerTarget::Selection
        );
        assert_eq!(
            pointer_target(context(false, false)),
            PointerTarget::Selection
        );
        assert_eq!(
            pointer_target(context(false, true)),
            PointerTarget::Selection
        );
    }

    #[test]
    fn gdk_buttons_map_by_name() {
        assert_eq!(button_from_gdk(1), Some(MouseButton::Left));
        assert_eq!(button_from_gdk(2), Some(MouseButton::Middle));
        assert_eq!(button_from_gdk(3), Some(MouseButton::Right));
        for other in [0, 4, 5, 6, 7, 8, 9, 10, 11, u32::MAX] {
            assert_eq!(button_from_gdk(other), None, "{other}");
        }
    }

    #[test]
    fn a_release_goes_where_its_press_went() {
        let mut held = Held::default();
        assert!(!held.any());
        assert_eq!(held.press(MouseButton::Left, PointerTarget::Report), None);
        assert_eq!(
            held.press(MouseButton::Right, PointerTarget::Selection),
            None
        );
        assert!(held.any_reported());
        assert_eq!(held.motion_button(), Some(MouseButton::Left));
        assert_eq!(held.release(MouseButton::Left), Some(PointerTarget::Report));
        assert!(!held.any_reported());
        assert!(held.any());
        assert_eq!(held.motion_button(), None);
        assert_eq!(
            held.release(MouseButton::Right),
            Some(PointerTarget::Selection)
        );
        // A release without a press.
        assert_eq!(held.release(MouseButton::Middle), None);
        assert!(!held.any());
    }

    #[test]
    fn a_second_press_returns_the_lost_one() {
        let mut held = Held::default();
        held.press(MouseButton::Middle, PointerTarget::Report);
        assert_eq!(
            held.press(MouseButton::Middle, PointerTarget::Selection),
            Some(PointerTarget::Report)
        );
        assert_eq!(
            held.target(MouseButton::Middle),
            Some(PointerTarget::Selection)
        );
    }

    #[test]
    fn the_wheel_is_never_held() {
        let mut held = Held::default();
        assert_eq!(
            held.press(MouseButton::WheelUp, PointerTarget::Report),
            None
        );
        assert!(!held.any());
        assert_eq!(held.release(MouseButton::WheelUp), None);
    }

    #[test]
    fn motion_names_the_lowest_reported_button() {
        let mut held = Held::default();
        held.press(MouseButton::Right, PointerTarget::Report);
        held.press(MouseButton::Middle, PointerTarget::Report);
        held.press(MouseButton::Left, PointerTarget::Selection);
        assert_eq!(held.motion_button(), Some(MouseButton::Middle));
    }

    #[test]
    fn lost_releases_come_from_the_button_masks() {
        let mut held = Held::default();
        held.press(MouseButton::Left, PointerTarget::Report);
        held.press(MouseButton::Right, PointerTarget::Selection);
        let state = gdk::ModifierType::BUTTON1_MASK | gdk::ModifierType::SHIFT_MASK;
        assert_eq!(
            held.lost(state),
            vec![(MouseButton::Right, PointerTarget::Selection)]
        );
        assert_eq!(
            held.lost(gdk::ModifierType::empty()),
            vec![
                (MouseButton::Left, PointerTarget::Report),
                (MouseButton::Right, PointerTarget::Selection)
            ]
        );
    }

    #[test]
    fn take_reported_forgets_everything() {
        let mut held = Held::default();
        held.press(MouseButton::Left, PointerTarget::Selection);
        held.press(MouseButton::Right, PointerTarget::Report);
        assert_eq!(held.take_reported(), vec![MouseButton::Right]);
        assert!(!held.any());
    }

    #[test]
    fn scroll_amounts_convert() {
        let wheel = ScrollAmount::Steps { dx: 1.0, dy: -2.0 };
        assert_eq!(wheel.rows_y(3.0), -6.0);
        assert_eq!(wheel.report_steps(), (1.0, -2.0));
        let touchpad = ScrollAmount::Rows { dx: 0.5, dy: 2.5 };
        assert_eq!(touchpad.rows_y(3.0), 2.5);
        assert_eq!(touchpad.report_steps(), (0.5, 2.5));
    }

    #[test]
    fn wheel_buttons_follow_the_sign_and_the_cap() {
        let up: Vec<_> = wheel_buttons(-2, false, 100).collect();
        assert_eq!(up, vec![MouseButton::WheelUp; 2]);
        let down: Vec<_> = wheel_buttons(1, false, 100).collect();
        assert_eq!(down, vec![MouseButton::WheelDown]);
        let left: Vec<_> = wheel_buttons(-1, true, 100).collect();
        assert_eq!(left, vec![MouseButton::WheelLeft]);
        let right: Vec<_> = wheel_buttons(3, true, 100).collect();
        assert_eq!(right, vec![MouseButton::WheelRight; 3]);
        assert_eq!(wheel_buttons(0, false, 100).count(), 0);
        assert_eq!(wheel_buttons(isize::MIN, false, 100).count(), 100);
        assert_eq!(wheel_buttons(isize::MAX, true, 100).count(), 100);
    }
}
