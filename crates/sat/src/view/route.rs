//! Who gets a mouse button: the program (mouse reports) or sat (selection,
//! middle-click paste). No widgets and no event loop here (only GDK
//! constants and modifier types); [`super::pointer`] has the event handling
//! (ADR 0018, addendum "GUI").
//!
//! [`pointer_target`] is the one place that decides, at each press. The
//! decision holds until the release of the button ([`Held`]), so that the
//! drag and the release go to the same side even when Shift or the
//! program's modes change in between. [`FocusClick`] tells whether a press
//! is the click that brought the keyboard focus to the view (ADR 0018,
//! addendum "GUI (M4 feature 2b)").

use std::time::{Duration, Instant};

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
    /// Nobody: the click that brought the keyboard focus to the view while
    /// the program has the mouse. The press only focuses the view; its
    /// motion and its release go nowhere (works item 4).
    Focus,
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
    /// The press is the click that brings the keyboard focus to the view
    /// ([`FocusClick::press`]).
    pub(super) focus_click: bool,
}

/// Chooses who gets a button that went down.
pub(super) fn pointer_target(context: PressContext) -> PointerTarget {
    match (
        context.program_has_mouse && !context.shift,
        context.focus_click,
    ) {
        (true, false) => PointerTarget::Report,
        (true, true) => PointerTarget::Focus,
        (false, _) => PointerTarget::Selection,
    }
}

/// The pointer shape over the view (CSS cursor names, works item 5): an
/// arrow while a press would go to the program, an I-beam while it would
/// select.
pub(super) fn pointer_shape(program_has_mouse: bool, shift: bool) -> &'static str {
    if program_has_mouse && !shift {
        "default"
    } else {
        "text"
    }
}

/// How long a window activation and the press that caused it may be apart
/// to count as one focus click. A window manager sends both at once (a few
/// milliseconds apart); after an activation with the keyboard, a click
/// this soon without a pointer motion is rare.
pub(super) const FOCUS_CLICK_WINDOW: Duration = Duration::from_millis(500);

/// Tells whether a press is the focus click: the click that brings the
/// keyboard focus to the view, from another window or from another widget
/// of sat's window.
///
/// A press finds the view without the focus when the focus is elsewhere in
/// the window (the sidebar), or when the window is not active and the
/// window manager activates it after the press. A window manager can also
/// activate the window before it passes the press on (mutter on X11 sets
/// the input focus, then replays the press): then the view has the focus
/// at the press. So an activation of the window arms a focus click, and
/// the next press consumes it, unless other input came first (a pointer
/// motion or a key: the user went on after a keyboard activation) or
/// [`FOCUS_CLICK_WINDOW`] has passed. An activation that follows a press
/// on the inactive window within that time does not arm: that press was
/// its focus click.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct FocusClick {
    /// The time of the activation that the next press may consume.
    armed: Option<Instant>,
    /// The time of the last press while the window was not active.
    inactive_press: Option<Instant>,
}

impl FocusClick {
    /// The window became active at `now`.
    pub(super) fn activated(&mut self, now: Instant) {
        let paired = self
            .inactive_press
            .take()
            .is_some_and(|at| within_window(at, now));
        self.armed = (!paired).then_some(now);
    }

    /// The window became inactive.
    pub(super) fn deactivated(&mut self) {
        self.armed = None;
    }

    /// Other input reached the view (a pointer motion to a new position,
    /// a key, a wheel step): a press after it is not the focus click.
    pub(super) fn other_input(&mut self) {
        self.armed = None;
    }

    /// A button went down at `now`. `view_focused`: the view has the
    /// keyboard focus; `window_active`: sat's window is the active one.
    /// Returns true for the focus click.
    pub(super) fn press(&mut self, view_focused: bool, window_active: bool, now: Instant) -> bool {
        let armed = self.armed.take().is_some_and(|at| within_window(at, now));
        if !window_active {
            self.inactive_press = Some(now);
        }
        !view_focused || !window_active || armed
    }
}

/// True when `later` is at most [`FOCUS_CLICK_WINDOW`] after `earlier`.
fn within_window(earlier: Instant, later: Instant) -> bool {
    later.saturating_duration_since(earlier) <= FOCUS_CLICK_WINDOW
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
            focus_click: false,
        }
    }

    #[test]
    fn a_focus_click_goes_nowhere_while_the_program_has_the_mouse() {
        let focus = |program_has_mouse, shift| {
            pointer_target(PressContext {
                focus_click: true,
                ..context(program_has_mouse, shift)
            })
        };
        assert_eq!(focus(true, false), PointerTarget::Focus);
        // Shift, or no program with the mouse: sat's mouse, as before.
        assert_eq!(focus(true, true), PointerTarget::Selection);
        assert_eq!(focus(false, false), PointerTarget::Selection);
        assert_eq!(focus(false, true), PointerTarget::Selection);
    }

    #[test]
    fn the_pointer_is_an_arrow_only_while_a_press_would_be_reported() {
        assert_eq!(pointer_shape(true, false), "default");
        assert_eq!(pointer_shape(true, true), "text");
        assert_eq!(pointer_shape(false, false), "text");
        assert_eq!(pointer_shape(false, true), "text");
    }

    #[test]
    fn a_press_without_the_focus_is_a_focus_click() {
        let now = Instant::now();
        let mut focus = FocusClick::default();
        // The focus is elsewhere in the active window (the sidebar).
        assert!(focus.press(false, true, now));
        // The window is not active.
        assert!(focus.press(true, false, now));
        // The view has the focus in the active window.
        assert!(!focus.press(true, true, now));
    }

    #[test]
    fn an_activation_arms_the_next_press_only() {
        let now = Instant::now();
        let mut focus = FocusClick::default();
        focus.activated(now);
        assert!(focus.press(true, true, now + Duration::from_millis(5)));
        assert!(!focus.press(true, true, now + Duration::from_millis(10)));
        // Too late: the user activated the window with the keyboard.
        focus.activated(now);
        assert!(!focus.press(true, true, now + FOCUS_CLICK_WINDOW * 2));
    }

    #[test]
    fn other_input_or_a_deactivation_disarms() {
        let now = Instant::now();
        let mut focus = FocusClick::default();
        focus.activated(now);
        focus.other_input();
        assert!(!focus.press(true, true, now));
        focus.activated(now);
        focus.deactivated();
        assert!(!focus.press(true, true, now));
    }

    #[test]
    fn an_activation_after_an_inactive_press_does_not_arm() {
        let now = Instant::now();
        let mut focus = FocusClick::default();
        // The press reaches the inactive window; the window manager
        // activates the window after it.
        assert!(focus.press(false, false, now));
        focus.activated(now + Duration::from_millis(20));
        assert!(!focus.press(true, true, now + Duration::from_millis(40)));
        // A press long before the activation does not count.
        assert!(focus.press(false, false, now));
        let later = now + FOCUS_CLICK_WINDOW * 2;
        focus.activated(later);
        assert!(focus.press(true, true, later));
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
