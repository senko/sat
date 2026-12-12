//! Pointer input of the terminal view: mouse reports to programs that ask
//! for the mouse (ADR 0018, addenda "GUI" and "GUI (M4 feature 2b)"), the
//! focus click, the pointer shape, selecting text with the left button,
//! opening links with Ctrl+click (ADR 0019), pasting with the middle
//! button, and the clipboard commands (ADR 0011).
//!
//! Routing: at each press of the left, middle or right button,
//! [`route::pointer_target`] decides who gets the button, and the view
//! keeps the decision until the release ([`route::Held`]):
//!
//! - The program, when it turned a tracking mode on, Shift is not held, the
//!   view shows the bottom, the cell size is known, and the press is not
//!   the focus click. The press, the motion while the button is down, and
//!   the release become reports (`Terminal::send_mouse`); the press clears
//!   sat's selection. A legacy event controller in the capture phase sees
//!   the raw button and motion events before the gestures below, and
//!   stops the press and the release of a reported button, so that the
//!   gestures never see them (no selection, no paste). GTK's implicit
//!   grab sends the motion and the release to the view also when the
//!   pointer is outside it.
//! - Nobody, for the focus click ([`route::FocusClick`]) while the program
//!   has the mouse and Shift is not held: a press on the view while it does
//!   not have the keyboard focus, or the press that activated the window.
//!   The press only focuses the view; the controller stops it and its
//!   release, and its motion is not reported.
//! - sat's link opener, for a left press with Ctrl on a link where sat gets
//!   the button (no program has the mouse, or Shift is held) and that is
//!   not the focus click (ADR 0019, addendum "GUI (M5 feature 3a)"), with
//!   a hit test ([`TerminalView::link_at`]). The controller stops the
//!   press and the release, so the selection does not change and the
//!   program gets no report. The release opens the link
//!   ([`crate::opener`]) when the pointer did not move beyond GTK's drag
//!   threshold and the link under the release position has the same
//!   target ([`route::LinkClick`]). A press of another button before the
//!   release cancels the link click.
//! - sat's link menu, for a right press on a link where sat gets the button
//!   and that is not the focus click, while no other button is down (ADR
//!   0019, addendum "GUI (M5 feature 3b)"; [`super::link`]). Only this case
//!   and the one above run a hit test at a press. The press opens the
//!   menu; the controller stops the press and the release.
//! - sat, otherwise. The gestures handle the button as before mouse
//!   reporting: left press, drag and release go to the selection gesture of
//!   libghostty-vt (`sat_term::Screen::selection_press` and friends): a
//!   drag selects cells, a double click a word, a triple click a line, a
//!   plain click clears the selection. A drag at the top or bottom edge of
//!   the view scrolls it (see "Autoscroll" below). When the button goes up
//!   and a selection exists, its text becomes the PRIMARY selection. The
//!   middle button pastes the PRIMARY selection. The right button
//!   elsewhere than on a link does nothing.
//!
//! Motion without a button goes to the program while it has the mouse (the
//! encoder sends it only in mode 1003). The back and forward buttons are
//! not reported. The wheel is in [`TerminalView::on_scroll`].
//!
//! Pointer shape (M4 works item 5): an arrow while the program has the
//! mouse and Shift is not held, else an I-beam ([`route::pointer_shape`]);
//! a hand over a link that is shown while Ctrl is held ([`super::link`]).
//! The view updates it at each pointer motion and each key event (with the
//! modifiers of the event), when the terminal reports a change of
//! `Terminal::program_has_mouse` (output, scrolling, the switch-off at the
//! prompt), and when the shown link changes.
//!
//! Autoscroll (M7): while sat's selection drag is at the top edge of the
//! view (its first [`AUTOSCROLL_EDGE`] pixels) or above it, or at the
//! bottom edge (its last [`AUTOSCROLL_EDGE`] pixels, or the strip under
//! the last row) or below it, a timer scrolls the view one row every
//! [`AUTOSCROLL_INTERVAL`] and extends the selection to the row under the
//! pointer (`sat_term::Screen::selection_autoscroll_tick`). It also runs
//! while the pointer does not move. libghostty-vt decides from the pointer
//! position whether the drag asks to scroll; its zones are 1 pixel of the
//! grid, so sat moves a position in its own zones past the edge of the
//! grid ([`TerminalView::drag_point`]). The timer stops when the drag no
//! longer asks (the pointer is back over the grid, the selection was
//! cleared), at the release, at a lost release, and when the view is
//! unmapped.
//!
//! Ctrl+Shift+C copies the selection to the CLIPBOARD, Ctrl+Shift+V pastes
//! the CLIPBOARD ([`crate::input::intercept`]).
//!
//! The same code runs for real pointer events and for the automation
//! methods `MouseClick` and `MouseDrag` ([`TerminalView::click_cell`],
//! [`TerminalView::drag_cells`]), which convert cells to view coordinates.
//! Gesture times come from a monotonic clock, not from GDK events.

use std::time::{Duration, Instant};

use anyhow::{anyhow, bail};
use gtk::{
    gdk,
    glib::{self, translate::IntoGlib as _},
    graphene,
    prelude::*,
    subclass::prelude::ObjectSubclassIsExt as _,
};
use sat_term::{Mods, MouseAction, MouseButton, MouseEvent, Pointer};

use super::{
    Terminal, TerminalView,
    route::{self, LinkClick, PointerTarget, PressContext},
};
use crate::{
    clipboard::{self, Kind},
    input,
};

/// The most clicks that one `click_cell` call makes (single, double,
/// triple).
const MAX_CLICKS: u32 = 3;

/// The time between two rows of the selection autoscroll: about 65 rows
/// per second, as in Ghostty (owner decision, M7).
const AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(15);

/// The height of the edge zones of the selection autoscroll at the top and
/// the bottom of the view, in logical pixels. In a maximized window the
/// pointer cannot go below the view, and libghostty-vt's own zone at the
/// bottom (less than 1 pixel of the grid) can miss the last pixel row.
const AUTOSCROLL_EDGE: f64 = 2.0;

/// The y of a selection drag for libghostty-vt, in device pixels from the
/// top of the grid: `y` (view coordinates, logical pixels) at `scale`.
/// In the top edge zone of a view of `height` logical pixels, the value
/// moves to the top edge of the grid or above it; in the bottom zone, to
/// the bottom edge of the view or below it (the grid is never taller than
/// the view). libghostty-vt then asks to scroll.
fn autoscroll_y(y: f64, height: f64, scale: f64) -> f64 {
    let device = y * scale;
    if y < AUTOSCROLL_EDGE {
        device.min(0.0)
    } else if y >= height - AUTOSCROLL_EDGE {
        device.max(height * scale)
    } else {
        device
    }
}

impl TerminalView {
    /// Connects the pointer controllers: the legacy controller of the mouse
    /// reports first (capture phase), then the click and drag gestures of
    /// sat's own mouse. The gestures are grouped, so that the focus click
    /// and the selection drag do not deny each other.
    pub(super) fn setup_pointer(&self) {
        let reports = gtk::EventControllerLegacy::new();
        reports.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = self.downgrade();
        reports.connect_event(move |_, event| {
            let Some(view) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            view.on_pointer_event(event)
        });
        self.add_controller(reports);

        let click = gtk::GestureClick::new();
        click.set_button(0);
        let weak = self.downgrade();
        click.connect_pressed(move |gesture, _, _, _| {
            let Some(view) = weak.upgrade() else { return };
            view.grab_focus();
            // A middle press that reaches the gesture is sat's.
            if gesture.current_button() == gdk::BUTTON_MIDDLE {
                view.paste_from(Kind::Primary);
            }
        });

        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.group_with(&click);
        let weak = self.downgrade();
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(view) = weak.upgrade() {
                view.pointer_press(x, y);
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |gesture, dx, dy| {
            if let (Some(view), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
                view.pointer_drag(x + dx, y + dy);
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_end(move |gesture, dx, dy| {
            if let (Some(view), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
                view.pointer_release(x + dx, y + dy);
            }
        });
        self.add_controller(click);
        self.add_controller(drag);
    }

    /// Handles a raw event of the legacy controller. Stops the press and
    /// the release of a button that goes to the program or is the focus
    /// click; everything else goes on to the gestures and the key
    /// controller.
    fn on_pointer_event(&self, event: &gdk::Event) -> glib::Propagation {
        let kind = event.event_type();
        if matches!(kind, gdk::EventType::KeyPress | gdk::EventType::KeyRelease) {
            self.key_seen(event);
            return glib::Propagation::Proceed;
        }
        if !matches!(
            kind,
            gdk::EventType::ButtonPress
                | gdk::EventType::ButtonRelease
                | gdk::EventType::MotionNotify
        ) {
            return glib::Propagation::Proceed;
        }
        let Some(point) = self.event_point(event) else {
            return glib::Propagation::Proceed;
        };
        let state = event.modifier_state();
        let mods = input::mods_from_gdk(state);
        let moved = self.imp().pointer.replace(Some(point)) != Some(point);
        // The hover follows the new position and modifiers (one hit test).
        self.set_mods(mods);
        if kind == gdk::EventType::MotionNotify {
            if moved {
                self.other_input();
            }
            self.release_lost(state, point);
            if self.imp().link_click.borrow().is_some() {
                for p in self.motion_history(event) {
                    self.link_click_moved(p);
                }
            }
            self.pointer_moved(point, mods);
            return glib::Propagation::Proceed;
        }
        let Some(button) = event
            .downcast_ref::<gdk::ButtonEvent>()
            .and_then(|e| route::button_from_gdk(e.button()))
        else {
            return glib::Propagation::Proceed;
        };
        let target = if kind == gdk::EventType::ButtonPress {
            // The state of a press does not have the pressed button yet.
            self.release_lost(state, point);
            let focus_click = self.is_focus_click();
            Some(self.button_pressed(button, point, mods, focus_click))
        } else {
            self.button_released(button, point, mods)
        };
        match target {
            Some(
                PointerTarget::Report
                | PointerTarget::Focus
                | PointerTarget::Link
                | PointerTarget::LinkMenu,
            ) => glib::Propagation::Stop,
            Some(PointerTarget::Selection) | None => glib::Propagation::Proceed,
        }
    }

    /// A key event reached the view (capture phase, before the input
    /// method): updates Shift and Ctrl for the pointer shape and the links.
    /// A key after a window activation means the activation was not a
    /// click.
    fn key_seen(&self, event: &gdk::Event) {
        self.other_input();
        let Some(key) = event.downcast_ref::<gdk::KeyEvent>() else {
            return;
        };
        // The state of a key event is the state before the key.
        let pressed = event.event_type() == gdk::EventType::KeyPress;
        let state = event.modifier_state();
        let mut mods = Mods::empty();
        for (keys, mask, flag) in [
            (
                [gdk::Key::Shift_L, gdk::Key::Shift_R],
                gdk::ModifierType::SHIFT_MASK,
                Mods::SHIFT,
            ),
            (
                [gdk::Key::Control_L, gdk::Key::Control_R],
                gdk::ModifierType::CONTROL_MASK,
                Mods::CTRL,
            ),
        ] {
            // The key itself is held when it was pressed.
            let held = if keys.contains(&key.keyval()) {
                pressed
            } else {
                state.contains(mask)
            };
            mods.set(flag, held);
        }
        self.set_mods(mods);
    }

    /// Sets the pointer shape for the current state: a hand over a link
    /// that is shown, an arrow while the program has the mouse and Shift is
    /// not held, else an I-beam.
    pub(super) fn update_pointer_shape(&self) {
        let imp = self.imp();
        let has_mouse = self.terminal().is_some_and(Terminal::program_has_mouse);
        let on_link = imp.hover.borrow().is_some();
        let shape =
            route::pointer_shape(has_mouse, imp.mods.get().0.contains(Mods::SHIFT), on_link);
        if imp.shape.replace(shape) != shape {
            self.set_cursor_from_name(Some(shape));
        }
    }

    /// The pointer position that the view stored from its last pointer
    /// event, in view coordinates. The leave of the pointer does not clear
    /// it; `on_scroll` without a position uses it. For the automation
    /// interface.
    pub(crate) fn pointer_position(&self) -> Option<(f64, f64)> {
        self.imp().pointer.get()
    }

    /// The name of the pointer shape over the view (empty when it has
    /// none). For the automation interface.
    pub(crate) fn pointer_shape(&self) -> String {
        self.cursor()
            .and_then(|cursor| cursor.name())
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    /// Follows the activations of the window (for the focus click). Runs
    /// when the view is realized; `unrealize` disconnects.
    pub(super) fn watch_window_active(&self) {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let weak = self.downgrade();
        let id = window.connect_is_active_notify(move |window| {
            let Some(view) = weak.upgrade() else { return };
            let imp = view.imp();
            let mut focus = imp.focus_click.get();
            if window.is_active() {
                focus.activated(Instant::now());
            } else {
                focus.deactivated();
            }
            imp.focus_click.set(focus);
        });
        if let Some(old) = self.imp().window_active.replace(Some(id)) {
            window.disconnect(old);
        }
    }

    /// Input other than a press reached the view: an activation of the
    /// window before it was not a click.
    pub(super) fn other_input(&self) {
        let imp = self.imp();
        let mut focus = imp.focus_click.get();
        focus.other_input();
        imp.focus_click.set(focus);
    }

    /// Tells whether a press now is the focus click: the view does not have
    /// the keyboard focus, the window is not active, or the window became
    /// active just before (see [`route::FocusClick`]).
    fn is_focus_click(&self) -> bool {
        let imp = self.imp();
        let window_active = self
            .root()
            .and_downcast::<gtk::Window>()
            .is_some_and(|w| w.is_active());
        let mut focus = imp.focus_click.get();
        let focus_click = focus.press(self.has_focus(), window_active, Instant::now());
        imp.focus_click.set(focus);
        focus_click
    }

    /// The position of a pointer event in view coordinates (logical
    /// pixels; outside the view during a grab). `None` for an event of
    /// another surface or without a position.
    pub(super) fn event_point(&self, event: &gdk::Event) -> Option<(f64, f64)> {
        let (x, y) = event.position()?;
        let native = self.native()?;
        if event.surface()? != native.surface()? {
            return None;
        }
        self.surface_point(&native, x, y)
    }

    /// A position in the surface of `native` (the view's native) in view
    /// coordinates.
    fn surface_point(&self, native: &gtk::Native, x: f64, y: f64) -> Option<(f64, f64)> {
        // Surface coordinates include the window's shadow; the native
        // widget's coordinates do not.
        let (dx, dy) = native.surface_transform();
        let point = graphene::Point::new((x - dx) as f32, (y - dy) as f32);
        let point = native.compute_point(self, &point)?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    /// The positions that GDK merged into the motion `event` (motions
    /// within one frame: `gdk_event_get_history`), in view coordinates,
    /// oldest first. Empty for an event of another surface.
    fn motion_history(&self, event: &gdk::Event) -> Vec<(f64, f64)> {
        let Some(native) = self.native() else {
            return Vec::new();
        };
        if event.surface() != native.surface() {
            return Vec::new();
        }
        let axis = |a: gdk::AxisUse| usize::try_from(a.into_glib()).unwrap_or(usize::MAX);
        let (ax, ay) = (axis(gdk::AxisUse::X), axis(gdk::AxisUse::Y));
        event
            .history()
            .iter()
            .filter(|c| c.flags().contains(gdk::AxisFlags::X | gdk::AxisFlags::Y))
            .filter_map(|c| {
                let (x, y) = (*c.axes().get(ax)?, *c.axes().get(ay)?);
                self.surface_point(&native, x, y)
            })
            .collect()
    }

    /// A button went down at `point` (view coordinates). Decides who gets
    /// it, keeps the decision until the release, and reports the press when
    /// it goes to the program; the focus click only focuses the view; a
    /// Ctrl+click on a link waits for the release. For
    /// [`PointerTarget::Selection`], the caller runs sat's action (the
    /// gestures do it for real events).
    fn button_pressed(
        &self,
        button: MouseButton,
        point: (f64, f64),
        mods: Mods,
        focus_click: bool,
    ) -> PointerTarget {
        let imp = self.imp();
        imp.pointer.set(Some(point));
        let Some(terminal) = self.terminal() else {
            return PointerTarget::Selection;
        };
        let mut link = None;
        let mut held = imp.held.get();
        let context = PressContext {
            program_has_mouse: terminal.program_has_mouse(),
            mods,
            button,
            focus_click,
            other_button_down: held.any(),
        };
        let target = route::pointer_target(context, || {
            link = self.link_at(point);
            link.is_some()
        });
        if button == MouseButton::Left {
            // A left press also ends a link click that lost its release.
            imp.link_click.replace(
                link.take()
                    .filter(|_| target == PointerTarget::Link)
                    .map(|target| LinkClick::new(target.target, point)),
            );
        } else if imp.link_click.take().is_some() {
            log::debug!("{button:?} pressed during a link click: it opens nothing");
        }
        // A press over a held button means its release was lost. The
        // release guard (`release_lost`) normally sends it before; log
        // what is left.
        if let Some(old) = held.press(button, target) {
            log::debug!("press of {button:?} replaces a held press ({old:?}) without a release");
        }
        imp.held.set(held);
        match target {
            PointerTarget::Report => {
                self.grab_focus();
                terminal.clear_selection();
                self.report(MouseAction::Press, Some(button), point, mods, true);
            }
            PointerTarget::Focus => {
                log::debug!("focus click with {button:?}: not reported");
                self.grab_focus();
            }
            PointerTarget::Link => log::debug!("Ctrl+click on a link"),
            PointerTarget::LinkMenu => {
                if let Some(link) = link {
                    self.open_link_menu(link.target, point);
                }
            }
            PointerTarget::Selection => {}
        }
        target
    }

    /// A button went up at `point`. Reports the release when the press
    /// went to the program, opens the link of a link click; returns the
    /// side that got the press (`None` when the press did not reach the
    /// view).
    fn button_released(
        &self,
        button: MouseButton,
        point: (f64, f64),
        mods: Mods,
    ) -> Option<PointerTarget> {
        let imp = self.imp();
        imp.pointer.set(Some(point));
        let mut held = imp.held.get();
        let target = held.release(button);
        imp.held.set(held);
        match target {
            Some(PointerTarget::Report) => self.report(
                MouseAction::Release,
                Some(button),
                point,
                mods,
                held.any_reported(),
            ),
            Some(PointerTarget::Link) => self.link_released(point),
            _ => {}
        }
        target
    }

    /// The left button of a link click went up at `point`: opens the link
    /// when the pointer did not drag and the same link is still there.
    fn link_released(&self, point: (f64, f64)) {
        let Some(click) = self.imp().link_click.take() else {
            return;
        };
        let opened = click.release(point, self.drag_threshold(), || {
            self.link_at(point).map(|link| link.target)
        });
        match opened {
            Some(target) => crate::opener::open(self, &target),
            None => log::debug!("link click ended without opening"),
        }
    }

    /// The link under `point` (view coordinates), `None` when there is
    /// none.
    pub(super) fn link_at(&self, point: (f64, f64)) -> Option<sat_term::Link> {
        self.terminal()?
            .link_at(self.device_point(point.0, point.1))
    }

    /// GTK's drag threshold in view coordinates (logical pixels).
    fn drag_threshold(&self) -> f64 {
        f64::from(self.settings().gtk_dnd_drag_threshold().max(0))
    }

    /// The pointer moved to `point`. Reports the motion while a reported
    /// button is down, or while no button is down and the program has the
    /// mouse (the encoder drops what the mode does not want and motion
    /// within one cell). Nothing while only sat's buttons are down. A
    /// link click notes a drag.
    fn pointer_moved(&self, point: (f64, f64), mods: Mods) {
        let imp = self.imp();
        imp.pointer.set(Some(point));
        self.link_click_moved(point);
        let held = imp.held.get();
        if let Some(button) = held.motion_button() {
            self.report(MouseAction::Motion, Some(button), point, mods, true);
        } else if !held.any() && self.terminal().is_some_and(Terminal::program_has_mouse) {
            self.report(MouseAction::Motion, None, point, mods, false);
        }
    }

    /// The pointer was at `point` while the left button of a link click is
    /// down: notes a drag.
    fn link_click_moved(&self, point: (f64, f64)) {
        let imp = self.imp();
        if imp.held.get().target(MouseButton::Left) == Some(PointerTarget::Link)
            && let Some(click) = imp.link_click.borrow_mut().as_mut()
        {
            click.moved(point, self.drag_threshold());
        }
    }

    /// Releases the buttons whose release the view did not get (the button
    /// masks of `state` say they are up): a reported one gets its release
    /// report at `point`.
    fn release_lost(&self, state: gdk::ModifierType, point: (f64, f64)) {
        let imp = self.imp();
        let mut held = imp.held.get();
        let lost = held.lost(state);
        if lost.is_empty() {
            return;
        }
        for (button, _) in &lost {
            held.release(*button);
        }
        imp.held.set(held);
        for (button, target) in lost {
            if target == PointerTarget::Link {
                log::debug!("lost release of a link click; nothing opens");
                imp.link_click.replace(None);
            }
            if target == PointerTarget::Report {
                log::debug!("lost release of {button:?}; reported now");
                self.report(
                    MouseAction::Release,
                    Some(button),
                    point,
                    Mods::empty(),
                    held.any_reported(),
                );
            }
        }
    }

    /// Forgets the buttons that are down, and reports the release of those
    /// that went to the program at the last pointer position. A link click
    /// opens nothing; the autoscroll stops. Runs when the view is unmapped
    /// (another shell is shown), which ends GTK's grab.
    pub(super) fn cancel_buttons(&self) {
        self.stop_autoscroll();
        let imp = self.imp();
        let mut held = imp.held.get();
        let reported = held.take_reported();
        imp.held.set(held);
        imp.link_click.replace(None);
        let point = imp.pointer.get().unwrap_or_default();
        for button in reported {
            self.report(
                MouseAction::Release,
                Some(button),
                point,
                Mods::empty(),
                false,
            );
        }
    }

    /// Sends one mouse event at `point` (view coordinates) to the program;
    /// logs a failure. Nothing after the end of the shell.
    pub(super) fn report(
        &self,
        action: MouseAction,
        button: Option<MouseButton>,
        point: (f64, f64),
        mods: Mods,
        any_button_pressed: bool,
    ) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        if terminal.has_ended() {
            return;
        }
        let p = self.device_point(point.0, point.1);
        let event = MouseEvent {
            action,
            button,
            mods,
            x: p.x as f32,
            y: p.y as f32,
            any_button_pressed,
        };
        if let Err(e) = terminal.send_mouse(&event) {
            log::warn!("cannot send a mouse report: {e}");
        }
    }

    /// A view coordinate (logical pixels) as a pointer position in device
    /// pixels from the top left of the grid.
    pub(super) fn device_point(&self, x: f64, y: f64) -> Pointer {
        let scale = self.scale();
        Pointer {
            x: x * scale,
            y: y * scale,
        }
    }

    /// The left button went down at view coordinates `x`, `y`, and the
    /// selection gets it.
    fn pointer_press(&self, x: f64, y: f64) {
        self.grab_focus();
        self.stop_autoscroll();
        let time = self.imp().epoch.get_or_init(Instant::now).elapsed();
        if let Some(terminal) = self.terminal() {
            terminal.selection_press(self.device_point(x, y), time);
        }
    }

    /// The pointer moved to `x`, `y` with the left button down. Starts or
    /// stops the autoscroll. Stores the position for the ticks of the
    /// autoscroll, so that they use the position of the last drag whatever
    /// events the legacy controller saw.
    fn pointer_drag(&self, x: f64, y: f64) {
        self.imp().pointer.set(Some((x, y)));
        if let Some(terminal) = self.terminal() {
            terminal.selection_drag(self.drag_point(x, y));
        }
        self.update_autoscroll();
    }

    /// The position of a selection drag at view coordinates `x`, `y`, in
    /// device pixels from the top left of the grid. A position in an edge
    /// zone of the view ([`AUTOSCROLL_EDGE`]) moves past that edge of the
    /// grid, so that libghostty-vt asks to scroll. The cell does not
    /// change: the zones are within the edge rows of the grid or under the
    /// grid, and positions outside the grid count as the nearest edge row.
    fn drag_point(&self, x: f64, y: f64) -> Pointer {
        let scale = self.scale();
        Pointer {
            x: x * scale,
            y: autoscroll_y(y, f64::from(self.height()), scale),
        }
    }

    /// Starts the autoscroll timer when the selection drag asks to scroll,
    /// and stops it when the drag no longer asks.
    fn update_autoscroll(&self) {
        if !self.terminal().is_some_and(Terminal::selection_autoscroll) {
            self.stop_autoscroll();
            return;
        }
        let imp = self.imp();
        if imp.autoscroll.borrow().is_some() {
            return;
        }
        let weak = self.downgrade();
        let source = glib::timeout_add_local(AUTOSCROLL_INTERVAL, move || {
            let Some(view) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if view.autoscroll_tick() {
                glib::ControlFlow::Continue
            } else {
                // The source ends with this return: forget its ID (removing
                // it again would fail).
                view.imp().autoscroll.replace(None);
                glib::ControlFlow::Break
            }
        });
        imp.autoscroll.replace(Some(source));
    }

    /// Stops the autoscroll timer when it runs.
    pub(super) fn stop_autoscroll(&self) {
        if let Some(source) = self.imp().autoscroll.take() {
            source.remove();
        }
    }

    /// One row of the autoscroll at the last pointer position (see
    /// [`TerminalView::pointer_drag`]). Returns
    /// whether the timer goes on: the left button is still down for the
    /// selection, the shell runs, and the drag still asks to scroll.
    fn autoscroll_tick(&self) -> bool {
        let imp = self.imp();
        if imp.held.get().target(MouseButton::Left) != Some(PointerTarget::Selection) {
            return false;
        }
        let (Some(terminal), Some((x, y))) = (self.terminal(), imp.pointer.get()) else {
            return false;
        };
        !terminal.has_ended() && terminal.selection_autoscroll_tick(self.drag_point(x, y))
    }

    /// Tells whether the autoscroll timer runs. For the automation
    /// interface.
    pub(crate) fn autoscroll_running(&self) -> bool {
        self.imp().autoscroll.borrow().is_some()
    }

    /// The left button went up at `x`, `y`. A selection that exists now
    /// becomes the PRIMARY selection.
    fn pointer_release(&self, x: f64, y: f64) {
        self.stop_autoscroll();
        let Some(terminal) = self.terminal() else {
            return;
        };
        terminal.selection_release(self.device_point(x, y));
        match terminal.selected_text() {
            Ok(Some(text)) if !text.is_empty() => {
                clipboard::set_text(&self.display(), Kind::Primary, &text);
            }
            Ok(_) => {}
            Err(e) => log::warn!("cannot read the selection: {e}"),
        }
    }

    /// Copies the selection to the CLIPBOARD. Does nothing without a
    /// selection.
    pub(super) fn copy_selection(&self) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        match terminal.selected_text() {
            Ok(Some(text)) if !text.is_empty() => {
                self.copy_to_clipboard(&text);
            }
            Ok(_) => {}
            Err(e) => log::warn!("cannot read the selection: {e}"),
        }
    }

    /// Copies `text` to the CLIPBOARD and shows the copy notification in
    /// the toast overlay that contains the view (ADR 0011 addendum).
    pub(super) fn copy_to_clipboard(&self, text: &str) {
        let overlay: Option<adw::ToastOverlay> = self
            .ancestor(adw::ToastOverlay::static_type())
            .and_downcast();
        clipboard::copy_with_notice(&self.display(), overlay.as_ref(), text);
    }

    /// Pastes the text of a clipboard into the shell. The read is
    /// asynchronous; a clipboard without text pastes nothing.
    pub(super) fn paste_from(&self, kind: Kind) {
        let weak = self.downgrade();
        clipboard::read_text(&self.display(), kind, move |result| {
            let Some(view) = weak.upgrade() else { return };
            match result {
                Ok(Some(text)) if !text.is_empty() => view.paste_text(&text),
                Ok(_) => {}
                Err(e) => log::debug!("cannot read the clipboard: {e}"),
            }
        });
    }

    /// Pastes `text` into the shell; logs a failure.
    fn paste_text(&self, text: &str) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        if terminal.has_ended() {
            return;
        }
        if let Err(e) = terminal.paste(text) {
            log::warn!("cannot paste: {e}");
        }
    }

    /// The selected text, `None` without a selection. For the automation
    /// interface.
    pub(crate) fn selection_text(&self) -> anyhow::Result<Option<String>> {
        let terminal = self
            .terminal()
            .ok_or_else(|| anyhow!("the view has no terminal"))?;
        Ok(terminal.selected_text()?)
    }

    /// The center of cell `col`, `row` and the cell size, as view
    /// coordinates (logical pixels). Fails for a cell outside the grid.
    fn cell_point(&self, col: u32, row: u32, fx: f64, fy: f64) -> anyhow::Result<(f64, f64)> {
        let (cols, rows) = self
            .grid_size()
            .ok_or_else(|| anyhow!("the view has no size yet"))?;
        if col >= u32::from(cols) || row >= u32::from(rows) {
            bail!("cell {col},{row} is outside the {cols}x{rows} grid");
        }
        let metrics = self
            .metrics()
            .ok_or_else(|| anyhow!("the renderer is busy"))?;
        let scale = metrics.scale.max(1.0);
        Ok((
            (f64::from(col) + fx) * f64::from(metrics.width) / scale,
            (f64::from(row) + fy) * f64::from(metrics.height) / scale,
        ))
    }

    /// A press without modifiers as the controllers handle it: reported
    /// to the program, or sat's action (selection, paste, focus). It is
    /// never the focus click: the automation methods click into a focused
    /// view (the focus click needs real events).
    fn automation_press(&self, button: MouseButton, (x, y): (f64, f64)) {
        if self.button_pressed(button, (x, y), Mods::empty(), false) != PointerTarget::Selection {
            // Reported to the program, or a right press on a link that
            // opened the link menu.
            return;
        }
        match button {
            MouseButton::Left => self.pointer_press(x, y),
            MouseButton::Middle => {
                self.grab_focus();
                self.paste_from(Kind::Primary);
            }
            _ => {
                self.grab_focus();
            }
        }
    }

    /// A release without modifiers as the controllers handle it.
    fn automation_release(&self, button: MouseButton, (x, y): (f64, f64)) {
        let target = self.button_released(button, (x, y), Mods::empty());
        if button == MouseButton::Left && target == Some(PointerTarget::Selection) {
            self.pointer_release(x, y);
        }
    }

    /// Clicks `count` times (1 to 3) with `button` (1 left, 2 middle, 3
    /// right) at the middle of cell `col`, `row`, through the routing of
    /// the real pointer events (without modifiers): a program that has the
    /// mouse gets the clicks; otherwise the left button selects, the middle
    /// button pastes PRIMARY and the right button only focuses. For the
    /// automation interface.
    pub(crate) fn click_cell(
        &self,
        col: u32,
        row: u32,
        button: u32,
        count: u32,
    ) -> anyhow::Result<()> {
        if !(1..=MAX_CLICKS).contains(&count) {
            bail!("the click count must be 1 to {MAX_CLICKS}, not {count}");
        }
        let Some(mouse_button) = route::button_from_gdk(button) else {
            bail!("the button must be 1, 2 or 3, not {button}");
        };
        let point = self.cell_point(col, row, 0.5, 0.5)?;
        for _ in 0..count {
            self.automation_press(mouse_button, point);
            self.automation_release(mouse_button, point);
        }
        Ok(())
    }

    /// Drags with the left button from cell `from` to cell `to` (column,
    /// row), through the routing of the real pointer events. sat's
    /// selection then has both cells and everything between them: the press
    /// is in the near part of the first cell and the release in the far
    /// part of the last one, in the direction of the drag. For the
    /// automation interface.
    pub(crate) fn drag_cells(&self, from: (u32, u32), to: (u32, u32)) -> anyhow::Result<()> {
        // Which part of a cell the pointer is in decides whether the
        // selection includes the cell (libghostty-vt: the cell is included
        // when the pointer is in the half that faces the selection).
        let forward = (to.1, to.0) >= (from.1, from.0);
        let (near, far) = if forward { (0.25, 0.75) } else { (0.75, 0.25) };
        let start = self.cell_point(from.0, from.1, near, 0.5)?;
        let end = self.cell_point(to.0, to.1, far, 0.5)?;
        self.automation_press(MouseButton::Left, start);
        self.pointer_moved(end, Mods::empty());
        if self.imp().held.get().target(MouseButton::Left) == Some(PointerTarget::Selection) {
            self.pointer_drag(end.0, end.1);
        }
        self.automation_release(MouseButton::Left, end);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_in_the_edge_zones_move_past_the_edges_of_the_grid() {
        // A view of 100 logical pixels; the edge zones are 2 pixels.
        for scale in [1.0, 1.25, 2.0] {
            let at = |y: f64| autoscroll_y(y, 100.0, scale);
            // Top: in the zone, the edge of the grid; above it, unchanged.
            assert_eq!(at(0.0), 0.0);
            assert_eq!(at(1.99), 0.0);
            assert_eq!(at(-7.0), -7.0 * scale);
            // Between the zones: unchanged.
            assert_eq!(at(2.0), 2.0 * scale);
            assert_eq!(at(97.99), 97.99 * scale);
            // Bottom: in the zone, the bottom of the view; below it,
            // unchanged.
            assert_eq!(at(98.0), 100.0 * scale);
            assert_eq!(at(99.0), 100.0 * scale);
            assert_eq!(at(130.0), 130.0 * scale);
        }
    }
}
