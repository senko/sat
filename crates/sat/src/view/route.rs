//! Who gets a mouse button: the program (mouse reports) or sat (selection,
//! middle-click paste, opening a link, the link menu). No widgets and no
//! event loop here (only GDK constants and modifier types);
//! [`super::pointer`] and [`super::link`] have the event handling (ADR
//! 0018, addendum "GUI"; ADR 0019, addenda "GUI (M5 feature 3a)" and "GUI
//! (M5 feature 3b)").
//!
//! [`pointer_target`] is the one place that decides, at each press. The
//! decision holds until the release of the button ([`Held`]), so that the
//! drag and the release go to the same side even when Shift or the
//! program's modes change in between. [`FocusClick`] tells whether a press
//! is the click that brought the keyboard focus to the view (ADR 0018,
//! addendum "GUI (M4 feature 2b)"). [`LinkClick`] decides at the release
//! whether a Ctrl+click on a link opens it. [`link_mods_held`] tells
//! whether the modifiers that show links are held.

use std::time::{Duration, Instant};

use gtk::gdk;
use sat_term::{Mods, MouseButton};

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
    /// sat: a Ctrl+click with the left button on a link. Neither the
    /// program nor the selection sees the press, the motion or the
    /// release; the release may open the link ([`LinkClick`]).
    Link,
    /// sat: a right press on a link. The press opens the link menu; neither
    /// the program nor the selection sees the press, the motion or the
    /// release.
    LinkMenu,
}

/// What the decision at a press depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PressContext {
    /// The program can get mouse events
    /// ([`crate::terminal::Terminal::program_has_mouse`]: a tracking mode
    /// is on, the view shows the bottom, the cell size is known).
    pub(super) program_has_mouse: bool,
    /// The modifiers of the press. With Shift, sat keeps its own mouse; with
    /// Ctrl, a left press on a link opens it.
    pub(super) mods: Mods,
    /// The button that went down.
    pub(super) button: MouseButton,
    /// The press is the click that brings the keyboard focus to the view
    /// ([`FocusClick::press`]).
    pub(super) focus_click: bool,
    /// Another button is down at this press.
    pub(super) other_button_down: bool,
}

/// Chooses who gets a button that went down. `on_link` is the hit test:
/// true when a link is under the pointer. It runs only where sat gets the
/// button and the press is not the focus click, for a left press with
/// Ctrl (a link click) or a right press while no other button is down (the
/// link menu), so that other presses cost no hit test.
pub(super) fn pointer_target(
    context: PressContext,
    on_link: impl FnOnce() -> bool,
) -> PointerTarget {
    let target = match (
        context.program_has_mouse && !context.mods.contains(Mods::SHIFT),
        context.focus_click,
    ) {
        (true, false) => PointerTarget::Report,
        (true, true) => PointerTarget::Focus,
        (false, _) => PointerTarget::Selection,
    };
    if target != PointerTarget::Selection || context.focus_click {
        return target;
    }
    let link_target = match context.button {
        MouseButton::Left if context.mods.contains(Mods::CTRL) => PointerTarget::Link,
        MouseButton::Right if !context.other_button_down => PointerTarget::LinkMenu,
        _ => return target,
    };
    if on_link() { link_target } else { target }
}

/// True when the modifiers `mods` show links (M5 works item 5): Ctrl, and
/// while the program has the mouse also Shift (the keys of a link click
/// there). Without a program that has the mouse, Shift does not matter.
pub(super) fn link_mods_held(program_has_mouse: bool, mods: Mods) -> bool {
    mods.contains(Mods::CTRL) && (!program_has_mouse || mods.contains(Mods::SHIFT))
}

/// A Ctrl+click on a link, from the press to the release (ADR 0019,
/// addendum "GUI (M5 feature 3a)"). The release opens the link when the
/// pointer did not drag and the link under the release position has the
/// same target (output may have moved the link in between).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LinkClick {
    /// The target of the link at the press.
    target: String,
    /// The press position (view coordinates).
    start: (f64, f64),
    /// The pointer went further than the drag threshold from `start`.
    dragged: bool,
}

impl LinkClick {
    /// A press at `start` on a link to `target`.
    pub(super) fn new(target: String, start: (f64, f64)) -> Self {
        Self {
            target,
            start,
            dragged: false,
        }
    }

    /// The pointer moved to `point` with the button down. `threshold` is
    /// GTK's drag threshold in view coordinates.
    pub(super) fn moved(&mut self, point: (f64, f64), threshold: f64) {
        self.dragged |= beyond(self.start, point, threshold);
    }

    /// The button went up at `point`. Returns the target to open, or
    /// `None`. `link_at` is the hit test at `point` (the target there); it
    /// runs only when the pointer did not drag.
    pub(super) fn release(
        mut self,
        point: (f64, f64),
        threshold: f64,
        link_at: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        self.moved(point, threshold);
        if self.dragged {
            return None;
        }
        link_at().filter(|now| *now == self.target)
    }
}

/// True when `point` is further than `threshold` from `start` on either
/// axis (GTK's rule for the start of a drag, `gtk_drag_check_threshold`).
/// A position that is not a finite number counts as a drag.
fn beyond(start: (f64, f64), point: (f64, f64), threshold: f64) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= threshold;
    !(near(start.0, point.0) && near(start.1, point.1))
}

/// The pointer shape over the view (CSS cursor names; M4 and M5 works item
/// 5): a hand over a link that is shown (`on_link`), else an arrow while a
/// press would go to the program, an I-beam while it would select.
pub(super) fn pointer_shape(program_has_mouse: bool, shift: bool, on_link: bool) -> &'static str {
    if on_link {
        "pointer"
    } else if program_has_mouse && !shift {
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
            mods: if shift { Mods::SHIFT } else { Mods::empty() },
            button: MouseButton::Left,
            focus_click: false,
            other_button_down: false,
        }
    }

    /// [`context`] with Ctrl held.
    fn with_ctrl(program_has_mouse: bool, shift: bool) -> PressContext {
        let c = context(program_has_mouse, shift);
        PressContext {
            mods: c.mods | Mods::CTRL,
            ..c
        }
    }

    /// [`pointer_target`] without a link under the pointer.
    fn target(context: PressContext) -> PointerTarget {
        pointer_target(context, || false)
    }

    /// [`pointer_target`] with a link under the pointer; also tells
    /// whether the hit test ran.
    fn target_on_link(context: PressContext) -> (PointerTarget, bool) {
        let mut tested = false;
        let target = pointer_target(context, || {
            tested = true;
            true
        });
        (target, tested)
    }

    #[test]
    fn a_focus_click_goes_nowhere_while_the_program_has_the_mouse() {
        let focus = |program_has_mouse, shift| {
            target(PressContext {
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
        assert_eq!(pointer_shape(true, false, false), "default");
        assert_eq!(pointer_shape(true, true, false), "text");
        assert_eq!(pointer_shape(false, false, false), "text");
        assert_eq!(pointer_shape(false, true, false), "text");
    }

    #[test]
    fn the_pointer_is_a_hand_over_a_shown_link() {
        for (has_mouse, shift) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(pointer_shape(has_mouse, shift, true), "pointer");
        }
    }

    #[test]
    fn links_show_with_ctrl_and_with_shift_too_while_the_program_has_the_mouse() {
        let ctrl = Mods::CTRL;
        let both = Mods::CTRL | Mods::SHIFT;
        assert!(link_mods_held(false, ctrl));
        assert!(link_mods_held(false, both));
        assert!(link_mods_held(false, ctrl | Mods::ALT));
        assert!(!link_mods_held(true, ctrl));
        assert!(link_mods_held(true, both));
        for mods in [Mods::empty(), Mods::SHIFT, Mods::ALT, Mods::SUPER] {
            assert!(!link_mods_held(false, mods), "{mods:?}");
            assert!(!link_mods_held(true, mods), "{mods:?}");
        }
    }

    #[test]
    fn a_right_press_on_a_link_opens_the_menu_where_sat_gets_the_button() {
        let right = |program_has_mouse, mods| PressContext {
            program_has_mouse,
            mods,
            button: MouseButton::Right,
            ..context(false, false)
        };
        // No Ctrl needed; Ctrl does not hurt.
        for mods in [Mods::empty(), Mods::CTRL, Mods::SHIFT] {
            assert_eq!(
                target_on_link(right(false, mods)),
                (PointerTarget::LinkMenu, true),
                "{mods:?}"
            );
            assert_eq!(target(right(false, mods)), PointerTarget::Selection);
        }
        // The program has the mouse: its own right click, no hit test;
        // Shift bypasses.
        assert_eq!(
            target_on_link(right(true, Mods::empty())),
            (PointerTarget::Report, false)
        );
        assert_eq!(
            target_on_link(right(true, Mods::SHIFT)),
            (PointerTarget::LinkMenu, true)
        );
        // Not with another button down, and not for the focus click.
        let busy = PressContext {
            other_button_down: true,
            ..right(false, Mods::empty())
        };
        assert_eq!(target_on_link(busy), (PointerTarget::Selection, false));
        let focus = PressContext {
            focus_click: true,
            ..right(false, Mods::empty())
        };
        assert_eq!(target_on_link(focus), (PointerTarget::Selection, false));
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
        assert_eq!(target(context(true, false)), PointerTarget::Report);
        assert_eq!(target(context(true, true)), PointerTarget::Selection);
        assert_eq!(target(context(false, false)), PointerTarget::Selection);
        assert_eq!(target(context(false, true)), PointerTarget::Selection);
    }

    #[test]
    fn ctrl_and_the_left_button_on_a_link_go_to_the_link_where_sat_gets_the_button() {
        // No program has the mouse (Shift or not), or Shift bypasses it.
        for (has_mouse, shift) in [(false, false), (false, true), (true, true)] {
            assert_eq!(
                target_on_link(with_ctrl(has_mouse, shift)),
                (PointerTarget::Link, true),
                "{has_mouse} {shift}"
            );
            assert_eq!(
                target(with_ctrl(has_mouse, shift)),
                PointerTarget::Selection
            );
        }
        // The program has the mouse: Ctrl+click is its own, no hit test.
        assert_eq!(
            target_on_link(with_ctrl(true, false)),
            (PointerTarget::Report, false)
        );
    }

    #[test]
    fn no_hit_test_without_ctrl_for_the_middle_button_or_the_focus_click() {
        assert_eq!(
            target_on_link(context(false, false)),
            (PointerTarget::Selection, false)
        );
        let ctrl = with_ctrl(false, false);
        assert_eq!(
            target_on_link(PressContext {
                button: MouseButton::Middle,
                ..ctrl
            }),
            (PointerTarget::Selection, false),
        );
        // The focus click does what it did before links.
        let focus = PressContext {
            focus_click: true,
            ..ctrl
        };
        assert_eq!(target_on_link(focus), (PointerTarget::Selection, false));
        assert_eq!(
            target_on_link(PressContext {
                program_has_mouse: true,
                ..focus
            }),
            (PointerTarget::Focus, false)
        );
        assert_eq!(
            target_on_link(PressContext {
                program_has_mouse: true,
                mods: Mods::CTRL | Mods::SHIFT,
                ..focus
            }),
            (PointerTarget::Selection, false)
        );
    }

    #[test]
    fn a_link_click_opens_at_a_release_on_the_same_link_without_a_drag() {
        let a = || Some("https://a.example/".to_owned());
        let click = LinkClick::new("https://a.example/".to_owned(), (10.0, 10.0));
        assert_eq!(click.clone().release((12.0, 9.0), 8.0, a), a());
        // The threshold itself is not a drag (as in GTK).
        assert_eq!(click.clone().release((18.0, 2.0), 8.0, a), a());
        // Another link, or none, at the release.
        let b = || Some("https://b.example/".to_owned());
        assert_eq!(click.clone().release((10.0, 10.0), 8.0, b), None);
        assert_eq!(click.clone().release((10.0, 10.0), 8.0, || None), None);
        // Released too far away: no hit test.
        let mut tested = false;
        let far = click.release((18.5, 10.0), 8.0, || {
            tested = true;
            a()
        });
        assert_eq!((far, tested), (None, false));
    }

    #[test]
    fn a_drag_and_back_opens_nothing() {
        let a = || Some("https://a.example/".to_owned());
        let mut click = LinkClick::new("https://a.example/".to_owned(), (10.0, 10.0));
        click.moved((11.0, 10.0), 8.0);
        assert!(!click.dragged);
        click.moved((10.0, 40.0), 8.0);
        click.moved((10.0, 10.0), 8.0);
        assert_eq!(click.release((10.0, 10.0), 8.0, a), None);
    }

    #[test]
    fn positions_that_are_not_numbers_count_as_a_drag() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(beyond((0.0, 0.0), (bad, 0.0), 8.0), "{bad}");
            assert!(beyond((0.0, 0.0), (0.0, bad), 8.0), "{bad}");
            assert!(beyond((bad, 0.0), (0.0, 0.0), 8.0), "{bad}");
        }
        assert!(!beyond((0.0, 0.0), (0.0, 0.0), 0.0));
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
