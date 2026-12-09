//! The sidebar: the projects and their shells as one flat `GtkListBox`
//! (docs/adr/0014-sidebar-and-shells.md).
//!
//! - Rows: a header row per project (its name, an edit button and a "+"
//!   button), then one row per shell (the terminal title, or the shell's
//!   name). Each row is
//!   created once and kept; [`Sidebar::sync`] adds and removes rows so that
//!   they match the model, and a sort function orders them by their index
//!   in [`Model::rows`]. A change of order is `invalidate_sort()`: the row
//!   widgets, the focus and the selection stay.
//! - Activity (ADR 0017): a shell row shows the state of a hidden shell as
//!   a small dot in the indent before the title, a CSS class on the row
//!   (`activity-needs-you`, `activity-error`, `activity-done`,
//!   `activity-working`) and a tooltip and accessible description with the
//!   state's name. Without a state the dot is transparent.
//!   [`Sidebar::set_activity`] sets it, [`Sidebar::activity`] reads what the
//!   row shows.
//! - Widget names: `project-ID`, `shell-ID`, `new-shell-ID` (the "+"
//!   button), `edit-project-ID` (the edit button), `close-shell-ID` (the
//!   close button of a shell row) and `new-project`. The sort function
//!   reads the row from the name; the automation interface finds widgets
//!   by it.
//! - Selection: the row of the visible shell is the selected row. Selecting
//!   a shell row (keyboard) shows its shell; activating it (click, Enter)
//!   also gives its terminal the focus. Project rows cannot be selected or
//!   activated.
//! - No scrollbar: the vertical scrollbar policy is `EXTERNAL`; the wheel
//!   and the touchpad still scroll (product requirement 7). The scrolled
//!   window has the widget name [`LIST_NAME`].
//! - Drag and drop (docs/adr/0015-drag-and-drop.md, module [`dnd`]): a drag
//!   source on each row, one drop target on the list, a drop line and
//!   autoscroll.
//!
//! The sidebar does not own the model. The application calls
//! [`Sidebar::sync`] after each model change and gets user actions through
//! [`Actions`]; the drop rules come from the application too.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gtk::prelude::*;
use sat_core::model::{Half, Model, ProjectId, Row, ShellId};
use sat_term::activity::State as Activity;

mod dnd;

/// The narrowest sidebar, in logical pixels.
pub(crate) const MIN_WIDTH: i32 = 150;
/// The widest sidebar, in logical pixels.
pub(crate) const MAX_WIDTH: i32 = 600;

/// Space between the widgets of a row, in logical pixels.
const ROW_SPACING: i32 = 4;

/// Size of the activity dot, in logical pixels ([`CSS`] rounds it with half
/// of it). A shell row has no other indent: the dot and the space after it
/// indent the title under its project. The dot is always in the layout
/// (transparent without a state), so the title does not move when the dot
/// appears.
const DOT_SIZE: i32 = 8;

/// The widget name of the "New Project" button.
pub(crate) const NEW_PROJECT_BUTTON: &str = "new-project";

/// The widget name of the scrolled window around the rows (tests find the
/// edges of the scrolled area by it).
pub(crate) const LIST_NAME: &str = "sidebar-list";

/// The widget name of a row: `project-ID` or `shell-ID`.
pub(crate) fn row_name(row: Row) -> String {
    match row {
        Row::Project(id) => format!("project-{id}"),
        Row::Shell(id) => format!("shell-{id}"),
    }
}

/// The widget name of the close button of a shell row.
pub(crate) fn close_button_name(shell: ShellId) -> String {
    format!("close-shell-{shell}")
}

/// The widget name of the edit button of a project row.
pub(crate) fn edit_button_name(project: ProjectId) -> String {
    format!("edit-project-{project}")
}

/// The widget name of the "+" button of a project row.
pub(crate) fn new_shell_button_name(project: ProjectId) -> String {
    format!("new-shell-{project}")
}

/// All activity states, for removing the CSS classes of the old state.
const ACTIVITY_STATES: [Activity; 4] = [
    Activity::NeedsYou,
    Activity::Error,
    Activity::Done,
    Activity::Working,
];

/// The stable name and the display text of an activity state: the name is
/// what the automation interface reports (`ShellActivity`) and what the CSS
/// class derives from; the text goes to the tooltip and the accessible
/// description.
fn activity_info(state: Activity) -> (&'static str, &'static str) {
    match state {
        Activity::NeedsYou => ("needs-you", "Needs you"),
        Activity::Error => ("error", "Error"),
        Activity::Done => ("done", "Done"),
        Activity::Working => ("working", "Working"),
    }
}

/// The stable name of an activity state (used by the automation interface).
pub(crate) fn activity_name(state: Activity) -> &'static str {
    activity_info(state).0
}

/// The CSS class that a shell row has for an activity state.
fn activity_class(state: Activity) -> String {
    format!("activity-{}", activity_name(state))
}

/// Style of the activity dot (the colors are libadwaita's CSS variables:
/// ADR 0017, "GUI"), of the close buttons (small, and visible only on the
/// hovered and the selected row) and of the drop line (a line in the
/// accent color at the upper or lower edge of a row, [`dnd`]).
const CSS: &str = "
.activity-dot { border-radius: 4px; }
row.activity-needs-you .activity-dot { background-color: var(--orange-3); }
row.activity-error .activity-dot { background-color: var(--error-color); }
row.activity-done .activity-dot { background-color: var(--success-color); }
row.activity-working .activity-dot { background-color: var(--blue-3); }
button.close-shell { min-width: 0; min-height: 0; padding: 2px; opacity: 0; }
row:hover button.close-shell, row:selected button.close-shell { opacity: 1; }
row.drop-above { box-shadow: inset 0 2px 0 0 var(--accent-bg-color); }
row.drop-below { box-shadow: inset 0 -2px 0 0 var(--accent-bg-color); }
";

/// Adds [`CSS`] for the display of `widget` (once per display is enough;
/// a second call only adds the same rules again).
fn install_css(widget: &impl IsA<gtk::Widget>) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(
        &widget.display(),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// Parses [`row_name`]. `None` for any other text.
pub(crate) fn parse_row_name(name: &str) -> Option<Row> {
    if let Some(id) = name.strip_prefix("project-") {
        return parse_id(id).map(Row::Project);
    }
    name.strip_prefix("shell-")
        .and_then(parse_id)
        .map(Row::Shell)
}

/// A decimal `u64` without sign or leading `+` (`str::parse` accepts `+`).
fn parse_id(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The place of the drop line: a row and the edge of it.
pub(crate) type DropLine = (Row, Half);

/// What the sidebar asks of the application.
pub(crate) struct Actions {
    /// Show this shell; with `true`, also give its terminal the focus.
    pub(crate) show_shell: Box<dyn Fn(ShellId, bool)>,
    /// The edit button of a project: its edit dialog.
    pub(crate) edit_project: Box<dyn Fn(ProjectId)>,
    /// The "+" button of a project: a new shell in it.
    pub(crate) new_shell: Box<dyn Fn(ProjectId)>,
    /// The "New Project" button.
    pub(crate) new_project: Box<dyn Fn()>,
    /// The close button of a shell row.
    pub(crate) close_shell: Box<dyn Fn(ShellId)>,
    /// Where the drop line goes for a drop of the first row on the upper
    /// or lower half of the second: a row and its edge. `None` when the
    /// drop changes nothing or the rules refuse it.
    pub(crate) drop_line: Box<dyn Fn(Row, Row, Half) -> Option<DropLine>>,
    /// A drop of the first row on the upper or lower half of the second.
    /// True when the order changed.
    pub(crate) drop: Box<dyn Fn(Row, Row, Half) -> bool>,
}

/// One row as the automation interface reports it.
pub(crate) struct RowInfo {
    /// The widget name ([`row_name`]).
    pub(crate) name: String,
    /// The text of the row's label.
    pub(crate) label: String,
    /// Whether the row is selected.
    pub(crate) selected: bool,
}

struct RowWidgets {
    row: gtk::ListBoxRow,
    label: gtk::Label,
    /// The state that a shell row shows.
    activity: Cell<Option<Activity>>,
}

struct Inner {
    root: gtk::Box,
    scrolled: gtk::ScrolledWindow,
    list: gtk::ListBox,
    rows: RefCell<HashMap<Row, RowWidgets>>,
    /// The index of each row in [`Model::rows`], for the sort function.
    order: Rc<RefCell<HashMap<Row, usize>>>,
    /// The shell whose row the application selected (the visible shell).
    selected: Cell<Option<ShellId>>,
    /// True while the sidebar changes the selection itself: the selection
    /// signal then calls no action.
    quiet: Cell<bool>,
    /// The state of a drag ([`dnd`]).
    drag: dnd::Drag,
    actions: Actions,
}

/// The sidebar. Clones share it.
#[derive(Clone)]
pub(crate) struct Sidebar(Rc<Inner>);

impl Sidebar {
    /// Creates the sidebar, without rows.
    pub(crate) fn new(actions: Actions) -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(true)
            .css_classes(["navigation-sidebar"])
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .name(LIST_NAME)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .vexpand(true)
            .child(&list)
            .build();
        let new_project = gtk::Button::builder()
            .name(NEW_PROJECT_BUTTON)
            .child(
                &adw::ButtonContent::builder()
                    .icon_name("list-add-symbolic")
                    .label("New Project")
                    .build(),
            )
            .css_classes(["flat"])
            .focus_on_click(false)
            .margin_start(6)
            .margin_end(6)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .width_request(MIN_WIDTH)
            .build();
        root.append(&scrolled);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        root.append(&new_project);

        let order: Rc<RefCell<HashMap<Row, usize>>> = Rc::default();
        let positions = Rc::clone(&order);
        list.set_sort_func(move |a, b| {
            let positions = positions.borrow();
            let at = |r: &gtk::ListBoxRow| {
                parse_row_name(r.widget_name().as_str())
                    .and_then(|row| positions.get(&row).copied())
            };
            at(a).cmp(&at(b)).into()
        });
        let sidebar = Self(Rc::new(Inner {
            root,
            scrolled,
            list,
            rows: RefCell::default(),
            order,
            selected: Cell::new(None),
            quiet: Cell::new(false),
            drag: dnd::Drag::default(),
            actions,
        }));
        sidebar.connect_signals(&new_project);
        sidebar.add_drop_target();
        install_css(&sidebar.0.root);
        sidebar
    }

    fn connect_signals(&self, new_project: &gtk::Button) {
        let weak = Rc::downgrade(&self.0);
        self.0.list.connect_row_activated(move |_, row| {
            let Some(inner) = weak.upgrade() else { return };
            if let Some(Row::Shell(id)) = parse_row_name(row.widget_name().as_str()) {
                (inner.actions.show_shell)(id, true);
            }
        });
        let weak = Rc::downgrade(&self.0);
        self.0.list.connect_row_selected(move |_, row| {
            let Some(inner) = weak.upgrade() else { return };
            if inner.quiet.get() {
                return;
            }
            match row.and_then(|r| parse_row_name(r.widget_name().as_str())) {
                Some(Row::Shell(id)) if inner.selected.get() != Some(id) => {
                    (inner.actions.show_shell)(id, false);
                }
                Some(_) => {}
                // The selection must stay on the visible shell.
                None => {
                    let visible = inner.selected.get();
                    Self(inner).select_shell(visible);
                }
            }
        });
        let weak = Rc::downgrade(&self.0);
        new_project.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                (inner.actions.new_project)();
            }
        });
    }

    /// The widget to put into the window.
    pub(crate) fn widget(&self) -> &gtk::Box {
        &self.0.root
    }

    /// Makes the rows match `model`: removes the rows of projects and
    /// shells that are gone, adds rows for new ones (a new shell row gets
    /// `shell_label`), updates the project names, and sorts.
    pub(crate) fn sync(&self, model: &Model, shell_label: impl Fn(ShellId) -> String) {
        let inner = &self.0;
        let order = model.rows();
        {
            let mut positions = inner.order.borrow_mut();
            positions.clear();
            positions.extend(order.iter().enumerate().map(|(i, &row)| (row, i)));
        }
        let stale: Vec<Row> = {
            let positions = inner.order.borrow();
            let rows = inner.rows.borrow();
            rows.keys()
                .filter(|row| !positions.contains_key(row))
                .copied()
                .collect()
        };
        inner.quiet.set(true);
        for row in stale {
            let removed = inner.rows.borrow_mut().remove(&row);
            if let Some(widgets) = removed {
                inner.list.remove(&widgets.row);
            }
        }
        for &row in &order {
            if inner.rows.borrow().contains_key(&row) {
                continue;
            }
            let widgets = self.make_row(row);
            if let Row::Shell(id) = row {
                widgets.label.set_label(&shell_label(id));
            }
            inner.list.append(&widgets.row);
            inner.rows.borrow_mut().insert(row, widgets);
        }
        inner.quiet.set(false);
        for project in model.projects() {
            self.set_label(Row::Project(project.id), &project.name);
        }
        inner.list.invalidate_sort();
    }

    /// Sets the text of a row (a project name, a shell title).
    pub(crate) fn set_label(&self, row: Row, text: &str) {
        if let Some(widgets) = self.0.rows.borrow().get(&row)
            && widgets.label.label() != text
        {
            widgets.label.set_label(text);
        }
    }

    /// Sets the activity state that the row of `shell` shows (`None`: no
    /// state, a transparent dot). Does nothing for an unknown shell.
    pub(crate) fn set_activity(&self, shell: ShellId, state: Option<Activity>) {
        let rows = self.0.rows.borrow();
        let Some(widgets) = rows.get(&Row::Shell(shell)) else {
            return;
        };
        if widgets.activity.replace(state) == state {
            return;
        }
        for old in ACTIVITY_STATES {
            widgets.row.remove_css_class(&activity_class(old));
        }
        if let Some(state) = state {
            widgets.row.add_css_class(&activity_class(state));
        }
        let text = state.map(|state| activity_info(state).1);
        widgets.row.set_tooltip_text(text);
        widgets
            .row
            .update_property(&[gtk::accessible::Property::Description(
                text.unwrap_or_default(),
            )]);
    }

    /// The state that the row of `shell` shows (`None`: no state, or an
    /// unknown shell).
    pub(crate) fn activity(&self, shell: ShellId) -> Option<Activity> {
        self.0
            .rows
            .borrow()
            .get(&Row::Shell(shell))
            .and_then(|w| w.activity.get())
    }

    /// Selects the row of `shell` (the visible shell), or no row. Calls no
    /// action.
    pub(crate) fn select_shell(&self, shell: Option<ShellId>) {
        let inner = &self.0;
        inner.selected.set(shell);
        let row = shell.and_then(|id| {
            inner
                .rows
                .borrow()
                .get(&Row::Shell(id))
                .map(|w| w.row.clone())
        });
        inner.quiet.set(true);
        match row {
            Some(row) => inner.list.select_row(Some(&row)),
            None => inner.list.unselect_all(),
        }
        inner.quiet.set(false);
    }

    /// The rows in the order that the list shows them, read from the
    /// widgets (not from the model). For the automation interface.
    pub(crate) fn shown_rows(&self) -> Vec<RowInfo> {
        let rows = self.0.rows.borrow();
        let mut out = Vec::new();
        let mut index = 0;
        while let Some(row) = self.0.list.row_at_index(index) {
            let name = row.widget_name().to_string();
            let label = parse_row_name(&name)
                .and_then(|r| rows.get(&r))
                .map(|w| w.label.label().to_string())
                .unwrap_or_default();
            out.push(RowInfo {
                name,
                label,
                selected: row.is_selected(),
            });
            index += 1;
        }
        out
    }

    /// The vertical scroll state: `(value, upper, page size, scrollbar
    /// visible)`. For the automation interface.
    pub(crate) fn scroll_state(&self) -> (f64, f64, f64, bool) {
        let scrolled = &self.0.scrolled;
        let adjustment = scrolled.vadjustment();
        let bar = scrolled.vscrollbar();
        (
            adjustment.value(),
            adjustment.upper(),
            adjustment.page_size(),
            bar.is_visible() && bar.is_mapped(),
        )
    }

    /// Creates the widgets of one row.
    fn make_row(&self, row: Row) -> RowWidgets {
        let label = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Horizontal, ROW_SPACING);
        if matches!(row, Row::Shell(_)) {
            // The dot is the indent (see DOT_SIZE).
            let dot = gtk::Box::builder()
                .css_classes(["activity-dot"])
                .width_request(DOT_SIZE)
                .height_request(DOT_SIZE)
                .valign(gtk::Align::Center)
                .build();
            content.append(&dot);
        }
        content.append(&label);
        let widget = gtk::ListBoxRow::builder()
            .name(row_name(row))
            .child(&content)
            .build();
        self.add_drag_source(&widget, row);
        match row {
            Row::Project(id) => {
                widget.set_selectable(false);
                widget.set_activatable(false);
                label.add_css_class("heading");
                content.append(&self.edit_button(id));
                content.append(&self.new_shell_button(id));
            }
            Row::Shell(id) => content.append(&self.close_button(id)),
        }
        RowWidgets {
            row: widget,
            label,
            activity: Cell::new(None),
        }
    }

    /// The close button of a shell row. It is always in the layout and
    /// shown (opacity, so that the row does not change its size) on the
    /// hovered and the selected row; see [`CSS`].
    fn close_button(&self, shell: ShellId) -> gtk::Button {
        let button = gtk::Button::builder()
            .name(close_button_name(shell))
            .icon_name("window-close-symbolic")
            .tooltip_text("Close Shell")
            .css_classes(["flat", "close-shell"])
            .focus_on_click(false)
            .focusable(false)
            .valign(gtk::Align::Center)
            .build();
        let weak = Rc::downgrade(&self.0);
        button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                (inner.actions.close_shell)(shell);
            }
        });
        button
    }

    /// The edit button of a project row.
    fn edit_button(&self, project: ProjectId) -> gtk::Button {
        let button = gtk::Button::builder()
            .name(edit_button_name(project))
            .icon_name("document-edit-symbolic")
            .tooltip_text("Edit Project")
            .css_classes(["flat"])
            .focus_on_click(false)
            .valign(gtk::Align::Center)
            .build();
        let weak = Rc::downgrade(&self.0);
        button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                (inner.actions.edit_project)(project);
            }
        });
        button
    }

    /// The "+" button of a project row.
    fn new_shell_button(&self, project: ProjectId) -> gtk::Button {
        let button = gtk::Button::builder()
            .name(new_shell_button_name(project))
            .icon_name("list-add-symbolic")
            .tooltip_text("New Shell")
            .css_classes(["flat"])
            .focus_on_click(false)
            .valign(gtk::Align::Center)
            .build();
        let weak = Rc::downgrade(&self.0);
        button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                (inner.actions.new_shell)(project);
            }
        });
        button
    }
}

/// Keeps the position of the paned handle within [`MIN_WIDTH`] and
/// [`MAX_WIDTH`]: the user's drag, and `SetSidebarWidth`. (`GtkPaned` has
/// no settable limits; the minimum also holds through the sidebar's width
/// request.)
pub(crate) fn limit_width(paned: &gtk::Paned) {
    paned.connect_position_notify(|paned| {
        let position = paned.position();
        let limited = position.clamp(MIN_WIDTH, MAX_WIDTH);
        if limited != position {
            paned.set_position(limited);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_names_round_trip() {
        for row in [
            Row::Project(1),
            Row::Shell(1),
            Row::Project(u64::MAX),
            Row::Shell(0),
        ] {
            assert_eq!(parse_row_name(&row_name(row)), Some(row));
        }
    }

    #[test]
    fn other_names_are_no_rows() {
        for name in [
            "",
            "project-",
            "shell-",
            "project-+1",
            "shell--1",
            "shell-1x",
            "shell- 1",
            "shell-18446744073709551616",
            "new-project",
            "new-shell-1",
            "Shell-1",
            "shell-١",
        ] {
            assert_eq!(parse_row_name(name), None, "{name:?}");
        }
    }
}
