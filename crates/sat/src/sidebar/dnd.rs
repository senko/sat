//! Drag and drop in the sidebar (docs/adr/0015-drag-and-drop.md).
//!
//! - Each row has a `GtkDragSource` (action MOVE). Its content is the row's
//!   widget name ([`row_name`]) as a string; the drag icon is a picture of
//!   the row (`GtkWidgetPaintable`), held where the pointer took it.
//! - The list has one `GtkDropTarget` for strings. It accepts only a drag
//!   that a row of this sidebar started ([`Drag::dragged`]); a string from
//!   another program is refused.
//! - A drop goes through two steps: [`Sidebar::hit_test`] turns the pointer
//!   position into the row under it and the half (the only step that
//!   depends on the layout), and [`Actions::drop`] plans the move with
//!   `sat_core::model::plan_drop` and applies it. The automation method
//!   `DropRow` calls the second step only.
//! - Drop line: the CSS class `drop-above` or `drop-below` on the row at
//!   whose edge the moved row lands ([`Actions::drop_line`]). A drop that
//!   the rules refuse or that changes nothing shows no line, and the motion
//!   handler then returns no action (the pointer shows "no drop").
//! - Autoscroll: within [`EDGE`] pixels of the top or bottom of the
//!   scrolled window, a tick callback moves the scroll position, faster
//!   closer to the edge (up to [`MAX_SPEED`]). It stops when the pointer
//!   leaves the edge or the list, at the drop and at the end of the drag.
//!   GTK 4.18 has no autoscroll for drop targets.
//!
//! GTK documentation: `GtkDragSource`, `GtkDropTarget`,
//! `GtkWidgetPaintable`, `gtk_widget_add_tick_callback`.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gtk::{gdk, glib, graphene, prelude::*};
use sat_core::model::{Half, Row};

use super::{DropLine, Sidebar, parse_row_name, row_name};

/// Distance from the top or bottom edge of the scrolled window, in logical
/// pixels, within which a drag scrolls.
pub(crate) const EDGE: f64 = 40.0;

/// The autoscroll speed at the edge, in logical pixels per second.
pub(crate) const MAX_SPEED: f64 = 900.0;

/// The longest time step of one autoscroll tick, in seconds: after a stall
/// (a slow frame) the list does not jump.
const MAX_TICK: f64 = 0.1;

/// The CSS class of the drop line at the upper edge of a row.
const LINE_ABOVE: &str = "drop-above";
/// The CSS class of the drop line at the lower edge of a row.
const LINE_BELOW: &str = "drop-below";

/// The state of a drag in the sidebar.
#[derive(Default)]
pub(super) struct Drag {
    /// The row that a drag source of this sidebar drags now.
    dragged: Cell<Option<Row>>,
    /// The row under the pointer at the last drag motion over the list.
    hover: Cell<Option<Row>>,
    /// The row with the drop line, and its edge.
    line: Cell<Option<DropLine>>,
    /// The pointer's y in the scrolled window at the last motion.
    pointer: Cell<Option<f64>>,
    /// The autoscroll speed in pixels per second; negative: up.
    speed: Cell<f64>,
    /// The autoscroll tick callback, while it runs.
    tick: RefCell<Option<gtk::TickCallbackId>>,
    /// The frame time of the last autoscroll tick, in microseconds.
    last_tick: Cell<Option<i64>>,
}

/// The drag state as the automation interface reports it.
pub(crate) struct DragInfo {
    /// The row that is dragged.
    pub(crate) dragged: Option<Row>,
    /// The row under the pointer.
    pub(crate) hover: Option<Row>,
    /// The row with the drop line, and its edge.
    pub(crate) line: Option<DropLine>,
}

/// True when the drop under `target` comes from a drag inside sat (GDK
/// gives the `GdkDrag` only for in-app drags). A drag from another program
/// gets no line, no autoscroll and no drop, even if its text names a row.
fn is_in_app(target: &gtk::DropTarget) -> bool {
    target
        .current_drop()
        .is_some_and(|drop| drop.drag().is_some())
}

impl Sidebar {
    /// Adds the drag source of `row` to its widget. The closures hold weak
    /// references only (ADR 0014 addendum "Lifetimes").
    pub(super) fn add_drag_source(&self, widget: &gtk::ListBoxRow, row: Row) {
        let source = gtk::DragSource::new();
        source.set_actions(gdk::DragAction::MOVE);
        // Where the pointer took the row: the hot spot of the drag icon.
        let grip: Rc<Cell<(f64, f64)>> = Rc::default();
        let weak = Rc::downgrade(&self.0);
        let at = Rc::clone(&grip);
        source.connect_prepare(move |_, x, y| {
            let inner = weak.upgrade()?;
            at.set((x, y));
            inner.drag.dragged.set(Some(row));
            Some(gdk::ContentProvider::for_value(&row_name(row).to_value()))
        });
        let weak_row = widget.downgrade();
        source.connect_drag_begin(move |source, _| {
            if let Some(widget) = weak_row.upgrade() {
                let icon = gtk::WidgetPaintable::new(Some(&widget));
                let (x, y) = grip.get();
                source.set_icon(Some(&icon), x as i32, y as i32);
            }
        });
        let weak = Rc::downgrade(&self.0);
        source.connect_drag_end(move |_, _, _| {
            if let Some(inner) = weak.upgrade() {
                inner.drag.dragged.set(None);
                Sidebar(inner).end_motion();
            }
        });
        widget.add_controller(source);
    }

    /// Adds the drop target to the list.
    pub(super) fn add_drop_target(&self) {
        let target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
        let weak = Rc::downgrade(&self.0);
        target.connect_motion(move |target, _, y| match weak.upgrade() {
            Some(inner) if is_in_app(target) => Sidebar(inner).motion(y),
            _ => gdk::DragAction::empty(),
        });
        let weak = Rc::downgrade(&self.0);
        target.connect_leave(move |_| {
            if let Some(inner) = weak.upgrade() {
                Sidebar(inner).end_motion();
            }
        });
        let weak = Rc::downgrade(&self.0);
        target.connect_drop(move |target, value, _, y| {
            let Some(inner) = weak.upgrade() else {
                return false;
            };
            let sidebar = Sidebar(inner);
            sidebar.end_motion();
            if !is_in_app(target) {
                return false;
            }
            // Only a drag of this sidebar, and only the row that it drags.
            let Some(dragged) = sidebar.0.drag.dragged.get() else {
                return false;
            };
            let named = value
                .get::<String>()
                .ok()
                .and_then(|text| parse_row_name(&text));
            if named != Some(dragged) {
                log::debug!("drop of {named:?} refused: the drag is of {dragged:?}");
                return false;
            }
            let Some((target, half)) = sidebar.hit_test(y) else {
                return false;
            };
            let moved = (sidebar.0.actions.drop)(dragged, target, half);
            log::debug!("drop of {dragged:?} on {target:?} ({half:?}): moved {moved}");
            moved
        });
        self.0.list.add_controller(target);
    }

    /// The row under `y` (list coordinates) and the half of it that `y` is
    /// in. Above the first row: the first row's upper half; below the last
    /// row: the last row's lower half. `None` for an empty list or a `y`
    /// that is not finite. The only step of a drop that depends on the
    /// layout.
    pub(crate) fn hit_test(&self, y: f64) -> Option<(Row, Half)> {
        if !y.is_finite() {
            return None;
        }
        let list = &self.0.list;
        let widget = list.row_at_y(y.floor() as i32).or_else(|| {
            if y < 0.0 {
                list.row_at_index(0)
            } else {
                let count = self.0.order.borrow().len();
                list.row_at_index(i32::try_from(count).ok()?.checked_sub(1)?)
            }
        })?;
        let row = parse_row_name(widget.widget_name().as_str())?;
        let bounds = widget.compute_bounds(list)?;
        let middle = f64::from(bounds.y() + bounds.height() / 2.0);
        let half = if y < middle { Half::Above } else { Half::Below };
        Some((row, half))
    }

    /// The drag state, for the automation interface.
    pub(crate) fn drag_info(&self) -> DragInfo {
        let drag = &self.0.drag;
        DragInfo {
            dragged: drag.dragged.get(),
            hover: drag.hover.get(),
            line: drag.line.get(),
        }
    }

    /// A drag motion at `y` (list coordinates): the drop line and the
    /// autoscroll. Returns the action that a drop here would have. A drag
    /// from elsewhere (another program) gets neither, and no action.
    fn motion(&self, y: f64) -> gdk::DragAction {
        if self.0.drag.dragged.get().is_none() {
            return gdk::DragAction::empty();
        }
        self.autoscroll_at(y);
        if self.update_line(y) {
            gdk::DragAction::MOVE
        } else {
            gdk::DragAction::empty()
        }
    }

    /// Shows the drop line for a drop at `y` (list coordinates). True when
    /// a drop there would move a row.
    fn update_line(&self, y: f64) -> bool {
        let drag = &self.0.drag;
        let target = self.hit_test(y);
        drag.hover.set(target.map(|(row, _)| row));
        let line = match (drag.dragged.get(), target) {
            (Some(dragged), Some((row, half))) => (self.0.actions.drop_line)(dragged, row, half),
            _ => None,
        };
        self.show_line(line);
        line.is_some()
    }

    /// Moves the drop line to `line` (or removes it).
    fn show_line(&self, line: Option<DropLine>) {
        let old = self.0.drag.line.replace(line);
        if old == line {
            return;
        }
        let rows = self.0.rows.borrow();
        if let Some(widgets) = old.and_then(|(row, _)| rows.get(&row)) {
            widgets.row.remove_css_class(LINE_ABOVE);
            widgets.row.remove_css_class(LINE_BELOW);
        }
        if let Some((widgets, half)) = line.and_then(|(row, half)| Some((rows.get(&row)?, half))) {
            widgets.row.add_css_class(match half {
                Half::Above => LINE_ABOVE,
                Half::Below => LINE_BELOW,
            });
        }
    }

    /// The end of a drag motion over the list (leave, drop, drag end): no
    /// drop line, no autoscroll.
    fn end_motion(&self) {
        let drag = &self.0.drag;
        drag.hover.set(None);
        drag.pointer.set(None);
        self.show_line(None);
        self.stop_autoscroll();
    }

    /// Sets the autoscroll speed for a pointer at `y` (list coordinates),
    /// and starts or stops the tick callback.
    fn autoscroll_at(&self, y: f64) {
        let inner = &self.0;
        let point = graphene::Point::new(0.0, y as f32);
        let Some(view_y) = inner
            .list
            .compute_point(&inner.scrolled, &point)
            .map(|p| f64::from(p.y()))
        else {
            self.stop_autoscroll();
            return;
        };
        let speed = autoscroll_speed(view_y, f64::from(inner.scrolled.height()));
        inner.drag.pointer.set(Some(view_y));
        inner.drag.speed.set(speed);
        if speed == 0.0 {
            self.stop_autoscroll();
        } else if inner.drag.tick.borrow().is_none() {
            self.start_autoscroll();
        }
    }

    fn start_autoscroll(&self) {
        let weak = Rc::downgrade(&self.0);
        let id = self.0.scrolled.add_tick_callback(move |_, clock| {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let dt = inner
                .drag
                .last_tick
                .replace(Some(now))
                .map_or(0.0, |last| ((now - last) as f64 / 1e6).clamp(0.0, MAX_TICK));
            let adjustment = inner.scrolled.vadjustment();
            let max = (adjustment.upper() - adjustment.page_size()).max(0.0);
            let value = adjustment.value() + inner.drag.speed.get() * dt;
            adjustment.set_value(value.clamp(0.0, max));
            // The rows moved under the pointer: move the line with them.
            let sidebar = Sidebar(inner);
            if let Some(y) = sidebar.0.drag.pointer.get() {
                let point = graphene::Point::new(0.0, y as f32);
                if let Some(p) = sidebar.0.scrolled.compute_point(&sidebar.0.list, &point) {
                    sidebar.update_line(f64::from(p.y()));
                }
            }
            glib::ControlFlow::Continue
        });
        self.0.drag.tick.replace(Some(id));
    }

    fn stop_autoscroll(&self) {
        let drag = &self.0.drag;
        drag.speed.set(0.0);
        drag.last_tick.set(None);
        if let Some(id) = drag.tick.take() {
            id.remove();
        }
    }
}

/// The autoscroll speed in pixels per second for a pointer at `y` in a
/// scrolled window of height `height`: negative within [`EDGE`] of the top,
/// positive within [`EDGE`] of the bottom, faster closer to the edge (at
/// least a tenth of [`MAX_SPEED`]), 0 elsewhere. In a window lower than
/// three edges, each edge zone is a third of the height.
pub(crate) fn autoscroll_speed(y: f64, height: f64) -> f64 {
    if !(y.is_finite() && height.is_finite()) || height <= 0.0 {
        return 0.0;
    }
    let edge = EDGE.min(height / 3.0);
    if y < edge {
        -MAX_SPEED * ((edge - y) / edge).clamp(0.1, 1.0)
    } else if y > height - edge {
        MAX_SPEED * ((y - (height - edge)) / edge).clamp(0.1, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoscroll_only_near_the_edges() {
        assert_eq!(autoscroll_speed(300.0, 600.0), 0.0);
        assert_eq!(autoscroll_speed(40.0, 600.0), 0.0);
        assert_eq!(autoscroll_speed(560.0, 600.0), 0.0);
        assert!(autoscroll_speed(39.0, 600.0) < 0.0);
        assert!(autoscroll_speed(561.0, 600.0) > 0.0);
        // Faster closer to the edge, never over the maximum.
        assert!(autoscroll_speed(595.0, 600.0) > autoscroll_speed(570.0, 600.0));
        assert!(autoscroll_speed(5.0, 600.0) < autoscroll_speed(30.0, 600.0));
        assert_eq!(autoscroll_speed(-50.0, 600.0), -MAX_SPEED);
        assert_eq!(autoscroll_speed(900.0, 600.0), MAX_SPEED);
        // A low window: each zone is a third of it.
        assert_eq!(autoscroll_speed(45.0, 90.0), 0.0);
        assert!(autoscroll_speed(5.0, 90.0) < 0.0);
    }

    #[test]
    fn autoscroll_ignores_bad_values() {
        for (y, h) in [
            (f64::NAN, 600.0),
            (1.0, f64::NAN),
            (f64::INFINITY, 600.0),
            (1.0, 0.0),
            (1.0, -5.0),
        ] {
            assert_eq!(autoscroll_speed(y, h), 0.0, "{y} {h}");
        }
    }
}
