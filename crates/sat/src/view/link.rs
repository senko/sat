//! Links in the terminal view that are not clicks (ADR 0019, addendum "GUI
//! (M5 feature 3b)"): the hover while the link modifiers are held, and the
//! link menu of a right click. Ctrl+click is in [`super::pointer`].
//!
//! Hover (works item 5). While the pointer is over the view and the
//! modifiers of [`route::link_mods_held`] are held (Ctrl; Ctrl+Shift while
//! the program has the mouse), the link under the pointer is shown: its
//! cells are underlined (an overlay that the renderer draws after the cached
//! rows), the pointer is a hand, and a tooltip shows
//! [`sat_term::display_target`] of the target (next to the link, wrapped,
//! without pointer input, so that it never takes the pointer from the
//! view). The view runs the hit test
//! ([`Terminal::link_at`]) only while the modifiers are held: when they
//! become held, when the pointer moves to another cell, and at most once
//! per frame after the screen changed (output, scrolling, a resize). The
//! modifiers come from key events and from the state of pointer events, as
//! Shift for the pointer shape (ADR 0018, addendum "GUI (M4 feature 2b)").
//! The hover ends when the modifiers are released, the pointer leaves the
//! view, or the view loses the keyboard focus (a key release that goes to
//! another widget would not be seen).
//!
//! Menu (works items 4 and 6). A right press on a link where sat gets the
//! button ([`route::PointerTarget::LinkMenu`]) opens a `gtk::PopoverMenu`
//! at the pointer with "Open Link" and "Copy Link". The items act on the
//! target of the press, also when output changes the screen while the menu
//! is open. "Open Link" goes through [`crate::opener::open`] and is
//! insensitive when [`sat_term::check_open`] refuses the target; "Copy
//! Link" puts the raw target into the CLIPBOARD for every link. Escape or a
//! click outside closes the menu; the keyboard focus then goes back to the
//! view.

use gtk::{gdk, gio, glib, prelude::*, subclass::prelude::ObjectSubclassIsExt as _};
use sat_term::{Link, Mods, check_open, display_target, local_host_name};

use super::{TerminalView, route};
use crate::clipboard::{self, Kind};

/// The most characters of the escaped target that the tooltip shows; a
/// longer one ends with "…".
const MAX_TOOLTIP_CHARS: usize = 500;

/// The widest line of the tooltip in characters; a longer target wraps,
/// also inside a word, so the tooltip stays narrow.
const TOOLTIP_WIDTH_CHARS: i32 = 80;

/// The name of the view's action group of the link menu.
const ACTIONS: &str = "link";

/// The label and the action of the menu item that opens the link.
const OPEN: (&str, &str) = ("Open Link", "open");

/// The label and the action of the menu item that copies the link.
const COPY: (&str, &str) = ("Copy Link", "copy");

/// The link that the view shows under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Hover {
    /// The link at the last hit test.
    pub(super) link: Link,
    /// The text of the tooltip ([`tooltip_text`]).
    pub(super) tooltip: String,
}

/// One item of the open link menu, for the automation interface.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MenuItem {
    /// The label.
    pub(crate) label: String,
    /// The item can be activated.
    pub(crate) enabled: bool,
    /// The bounds of the item's label in the coordinates of the window's
    /// surface (logical pixels, as `WidgetBounds`): x, y, width, height.
    /// Zero when the item is not laid out.
    pub(crate) bounds: (f64, f64, f64, f64),
}

/// The text of the tooltip for `target`: the escaped form of
/// [`display_target`], at most [`MAX_TOOLTIP_CHARS`] characters, then "…".
pub(super) fn tooltip_text(target: &str) -> String {
    let shown = display_target(target);
    match shown.char_indices().nth(MAX_TOOLTIP_CHARS) {
        Some((cut, _)) => format!("{}…", shown.get(..cut).unwrap_or_default()),
        None => shown,
    }
}

impl TerminalView {
    /// Connects the tooltip, the pointer's enter and leave, and the actions
    /// of the link menu.
    pub(super) fn setup_links(&self) {
        self.connect_query_tooltip(|view, _, _, _, tooltip| view.query_tooltip(tooltip));

        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(|controller, x, y| {
            if let Some(view) = controller.widget().and_downcast::<Self>() {
                let mods = crate::input::mods_from_gdk(controller.current_event_state());
                view.imp().inside.set(true);
                view.imp().pointer.set(Some((x, y)));
                view.set_mods(mods);
            }
        });
        motion.connect_leave(|controller| {
            if let Some(view) = controller.widget().and_downcast::<Self>() {
                view.imp().inside.set(false);
                view.refresh_hover(false);
            }
        });
        self.add_controller(motion);

        let group = gio::SimpleActionGroup::new();
        for (_, name) in [OPEN, COPY] {
            let action = gio::SimpleAction::new(name, None);
            let weak = self.downgrade();
            action.connect_activate(move |action, _| {
                if let Some(view) = weak.upgrade() {
                    view.menu_action(action.name().as_str());
                }
            });
            group.add_action(&action);
        }
        self.insert_action_group(ACTIONS, Some(&group));
        let _ = self.imp().actions.set(group);
    }

    /// Records the modifiers that a key or pointer event says are held
    /// (Shift for the pointer shape, Ctrl and Shift for links), and
    /// updates the hover and the pointer shape.
    pub(super) fn set_mods(&self, mods: Mods) {
        let imp = self.imp();
        imp.shift.set(mods.contains(Mods::SHIFT));
        imp.ctrl.set(mods.contains(Mods::CTRL));
        self.refresh_hover(false);
    }

    /// The modifiers that the view has seen held (Shift and Ctrl only).
    fn held_mods(&self) -> Mods {
        let imp = self.imp();
        let mut mods = Mods::empty();
        mods.set(Mods::SHIFT, imp.shift.get());
        mods.set(Mods::CTRL, imp.ctrl.get());
        mods
    }

    /// Finds the link under the pointer again, while the link modifiers
    /// are held and the pointer is over the view; else ends the hover.
    /// Without `force`, the hit test runs only when the pointer is in
    /// another cell than at the last one. Updates the pointer shape.
    pub(super) fn refresh_hover(&self, force: bool) {
        let imp = self.imp();
        let point = imp.pointer.get().filter(|_| imp.inside.get());
        let held = self
            .terminal()
            .is_some_and(|t| route::link_mods_held(t.program_has_mouse(), self.held_mods()));
        let point = point.filter(|_| held);
        imp.hover_active.set(point.is_some());
        let link = match point {
            None => {
                imp.hover_cell.set(None);
                None
            }
            Some(point) => {
                let cell = self.pointer_cell(point);
                if !force && cell.is_some() && imp.hover_cell.get() == cell {
                    self.update_pointer_shape();
                    return;
                }
                imp.hover_cell.set(cell);
                self.link_at(point)
            }
        };
        self.set_hover(link);
    }

    /// The cell under `point` (view coordinates), without a clamp: it can
    /// be outside the grid. `None` while the renderer is busy or for a
    /// position that is not a finite number.
    fn pointer_cell(&self, point: (f64, f64)) -> Option<(i64, i64)> {
        let metrics = self.metrics()?;
        let p = self.device_point(point.0, point.1);
        let cell = |v: f64, size: u32| {
            let c = (v / f64::from(size.max(1))).floor();
            // Saturating float to integer conversion.
            c.is_finite().then_some(c as i64)
        };
        Some((cell(p.x, metrics.width)?, cell(p.y, metrics.height)?))
    }

    /// Shows `link` under the pointer (`None`: no link): the underline,
    /// the tooltip and the pointer shape.
    fn set_hover(&self, link: Option<Link>) {
        let imp = self.imp();
        let changed = imp.hover.borrow().as_ref().map(|h| &h.link) != link.as_ref();
        if changed {
            let hover = link.map(|link| Hover {
                tooltip: tooltip_text(&link.target),
                link,
            });
            let shown = hover.is_some();
            imp.hover.replace(hover);
            self.set_has_tooltip(shown);
            self.query_tooltip_later();
            self.queue_draw();
        }
        self.update_pointer_shape();
    }

    /// Asks GTK to query the tooltip again once the current event is
    /// handled. GTK hides tooltips at each key press after the handlers
    /// ran, so a query from the handler of a Ctrl press would be undone.
    fn query_tooltip_later(&self) {
        let imp = self.imp();
        if imp.tooltip_query.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(view) = weak.upgrade() {
                view.imp().tooltip_query.set(false);
                view.trigger_tooltip_query();
            }
        });
    }

    /// The screen changed (output, scrolling, a resize): redraws, and
    /// finds the link under the pointer again at the next frame while the
    /// link modifiers are held (one hit test per frame at most).
    pub(super) fn screen_changed(&self) {
        self.queue_draw();
        self.schedule_hover_refresh();
    }

    /// Runs [`TerminalView::refresh_hover`] (forced) at the next frame,
    /// while the link modifiers are held; once per frame at most.
    pub(super) fn schedule_hover_refresh(&self) {
        let imp = self.imp();
        if !imp.hover_active.get() || imp.hover_tick.borrow().is_some() {
            return;
        }
        let id = self.add_tick_callback(|view, _| {
            view.imp().hover_tick.replace(None);
            view.refresh_hover(true);
            glib::ControlFlow::Break
        });
        imp.hover_tick.replace(Some(id));
    }

    /// Answers GTK's tooltip query: the target of the shown link in a
    /// label that wraps.
    fn query_tooltip(&self, tooltip: &gtk::Tooltip) -> bool {
        let Some((text, area)) = self
            .imp()
            .hover
            .borrow()
            .as_ref()
            .map(|h| (h.tooltip.clone(), self.link_area(&h.link)))
        else {
            return false;
        };
        // GTK places the tooltip next to the link, not over it, and hides
        // it when the pointer leaves the link.
        if let Some(area) = area {
            tooltip.set_tip_area(&area);
        }
        let label = gtk::Label::new(Some(&text));
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_max_width_chars(TOOLTIP_WIDTH_CHARS);
        label.set_xalign(0.0);
        // A break inside a word must not add a hyphen that the target does
        // not have.
        let attrs = gtk::pango::AttrList::new();
        attrs.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
        label.set_attributes(Some(&attrs));
        // The tooltip lies over the grid. Without input, it never takes the
        // pointer from the view: the hover follows the pointer under it,
        // and the view sees each motion of a click (as GTK's drag icons).
        label.connect_realize(|label| {
            if let Some(surface) = label.native().and_then(|n| n.surface()) {
                surface.set_input_region(Some(&gtk::cairo::Region::create()));
            }
        });
        tooltip.set_custom(Some(&label));
        true
    }

    /// The rectangle around the cells of `link` in view coordinates (whole
    /// logical pixels); `None` without spans or cell metrics.
    fn link_area(&self, link: &Link) -> Option<gdk::Rectangle> {
        let metrics = self.metrics()?;
        let first = link.spans.iter().map(|s| s.first_col).min()?;
        let end = link
            .spans
            .iter()
            .map(|s| s.last_col.saturating_add(1))
            .max()?;
        let top = link.spans.iter().map(|s| s.row).min()?;
        let bottom = link.spans.iter().map(|s| s.row.saturating_add(1)).max()?;
        let (x0, x1) = (metrics.x(first), metrics.x(end));
        let (y0, y1) = (metrics.y(top.into()), metrics.y(bottom.into()));
        // Saturating float to integer conversions.
        let px = |v: f32| v.floor() as i32;
        Some(gdk::Rectangle::new(
            px(x0),
            px(y0),
            px(x1.ceil() - x0.floor()),
            px(y1.ceil() - y0.floor()),
        ))
    }

    /// The link that the view shows under the pointer and the tooltip
    /// text, `None` when it shows none. For the automation interface.
    pub(crate) fn hovered_link(&self) -> Option<(Link, String)> {
        self.imp()
            .hover
            .borrow()
            .as_ref()
            .map(|h| (h.link.clone(), h.tooltip.clone()))
    }

    /// Opens the link menu for `target` at `point` (view coordinates).
    pub(super) fn open_link_menu(&self, target: String, point: (f64, f64)) {
        let imp = self.imp();
        let allowed = check_open(&target, local_host_name().as_deref()).is_ok();
        if let Some(open) = self.link_action(OPEN.1) {
            open.set_enabled(allowed);
        }
        log::debug!("link menu for {}", display_target(&target));
        imp.menu_target.replace(Some(target));
        let menu = self.link_menu();
        // Whole logical pixels; a position far outside is GTK's to clamp.
        let at = |v: f64| v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
        menu.set_pointing_to(Some(&gdk::Rectangle::new(at(point.0), at(point.1), 1, 1)));
        menu.popup();
    }

    /// The link menu, created at its first use. It is a child of the view
    /// (the view presents it at each allocation and unparents it when it
    /// goes).
    fn link_menu(&self) -> gtk::PopoverMenu {
        let imp = self.imp();
        if let Some(menu) = imp.menu.borrow().as_ref() {
            return menu.clone();
        }
        let model = gio::Menu::new();
        for (label, action) in [OPEN, COPY] {
            model.append(Some(label), Some(&format!("{ACTIONS}.{action}")));
        }
        let menu = gtk::PopoverMenu::from_model(Some(&model));
        menu.set_has_arrow(false);
        menu.set_position(gtk::PositionType::Bottom);
        menu.set_halign(gtk::Align::Start);
        menu.set_parent(self);
        menu.connect_closed(|menu| {
            if let Some(view) = menu.parent().and_downcast::<Self>() {
                view.grab_focus();
            }
        });
        imp.menu.replace(Some(menu.clone()));
        menu
    }

    /// The action `name` of the link menu.
    fn link_action(&self, name: &str) -> Option<gio::SimpleAction> {
        self.imp()
            .actions
            .get()
            .and_then(|group| group.lookup_action(name))
            .and_downcast::<gio::SimpleAction>()
    }

    /// Runs the menu action `name` on the target of the menu's press.
    fn menu_action(&self, name: &str) {
        let Some(target) = self.imp().menu_target.borrow().clone() else {
            return;
        };
        if name == OPEN.1 {
            crate::opener::open(self, &target);
        } else if name == COPY.1 {
            log::debug!("copying the link {}", display_target(&target));
            clipboard::set_text(&self.display(), Kind::Clipboard, &target);
        }
    }

    /// The target and the items of the link menu while it is open, `None`
    /// while it is closed. For the automation interface.
    pub(crate) fn link_menu_state(&self) -> Option<(String, Vec<MenuItem>)> {
        let imp = self.imp();
        let menu = imp.menu.borrow().clone().filter(WidgetExt::is_visible)?;
        let target = imp.menu_target.borrow().clone().unwrap_or_default();
        let items = [OPEN, COPY]
            .into_iter()
            .map(|(label, action)| MenuItem {
                label: label.to_owned(),
                enabled: self.link_action(action).is_some_and(|a| a.is_enabled()),
                bounds: label_bounds(&menu, label).unwrap_or_default(),
            })
            .collect();
        Some((target, items))
    }
}

/// The bounds of the label with `text` in `menu`, in the coordinates of
/// the surface of the window that the menu belongs to: the bounds in the
/// menu, plus the menu's offset in its popup surface, plus the position
/// of that surface relative to its parent surface. `None` when the menu
/// is not shown or has no such label.
fn label_bounds(menu: &gtk::PopoverMenu, text: &str) -> Option<(f64, f64, f64, f64)> {
    let label = find_label(menu.upcast_ref(), text)?;
    let bounds = label.compute_bounds(menu)?;
    let popup = menu.surface()?.downcast::<gdk::Popup>().ok()?;
    let (dx, dy) = menu.surface_transform();
    Some((
        f64::from(bounds.x()) + dx + f64::from(popup.position_x()),
        f64::from(bounds.y()) + dy + f64::from(popup.position_y()),
        f64::from(bounds.width()),
        f64::from(bounds.height()),
    ))
}

/// The first `gtk::Label` with `text` under `root` (depth first).
fn find_label(root: &gtk::Widget, text: &str) -> Option<gtk::Widget> {
    if root
        .downcast_ref::<gtk::Label>()
        .is_some_and(|l| l.label() == text)
    {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_label(&widget, text) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tooltip_shows_the_escaped_target() {
        assert_eq!(tooltip_text("https://a.example/x"), "https://a.example/x");
        assert_eq!(
            tooltip_text("https://a.example/\u{202e}x"),
            "https://a.example/\\u{202E}x"
        );
    }

    #[test]
    fn a_long_target_is_cut_with_an_ellipsis() {
        let long = format!("https://a.example/{}", "é".repeat(2000));
        let text = tooltip_text(&long);
        assert_eq!(text.chars().count(), MAX_TOOLTIP_CHARS + 1);
        assert!(text.ends_with("é…"), "{text}");
        // Exactly at the limit: nothing cut.
        let exact = "x".repeat(MAX_TOOLTIP_CHARS);
        assert_eq!(tooltip_text(&exact), exact);
        // Escapes count with their written length.
        let hidden = "\u{200b}".repeat(MAX_TOOLTIP_CHARS);
        let text = tooltip_text(&hidden);
        assert_eq!(text.chars().count(), MAX_TOOLTIP_CHARS + 1);
        assert!(text.starts_with("\\u{200B}\\u{200B}"), "{text}");
    }
}
