//! The project palette (Ctrl+Shift+O, M8 feature 1): an `AdwDialog` over the
//! window with a search field and a list of the projects. Enter or a click
//! on a row opens a new shell in that project.
//!
//! libadwaita 1.7 has no palette widget, so this is built from parts, as
//! the command palettes of other GTK terminals are: an `AdwDialog` with an
//! `AdwToolbarView`, a `GtkSearchEntry` in the header bar and a `GtkListBox`
//! in a `GtkScrolledWindow`. A `GtkListBox` (not a `GtkListView` with a
//! filter model) because the list is short, is rebuilt on each change of the
//! search text, and a list box gives selection, row activation and row
//! widgets without a model and a factory.
//!
//! - The list shows the projects whose name starts with the search text
//!   ([`matching`]: case-insensitive prefix), in the order given.
//! - Up and Down move the selection; Enter and a click on a row choose;
//!   Escape and Ctrl+Shift+O close. The list cannot take the keyboard focus,
//!   so it stays in the search field (also after Tab) and typing always
//!   filters. The dialog's own key controller handles these keys: the
//!   window's key controller gets no key while a dialog is open.
//! - Names and directories are plain text and ellipsized.
//! - The widget names (`palette-dialog`, `palette-search`, `palette-text`
//!   (the focus), `palette-list`, `palette-scroll`, `palette-row-<project
//!   ID>`) are what the automation interface finds.
//! - The module does not know the application: the caller passes the
//!   callbacks of [`Palette::open`].

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use adw::prelude::*;
use gtk::{gdk, glib};
use sat_core::model::ProjectId;

use crate::input::{self, AppShortcut, Shortcut};

/// The width of the dialog in pixels.
const WIDTH: i32 = 480;
/// The height of the dialog in pixels.
const HEIGHT: i32 = 400;

/// One project of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) id: ProjectId,
    pub(crate) name: String,
    /// The start directory.
    pub(crate) dir: String,
}

/// What the automation interface reads of an open palette.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PaletteInfo {
    /// The shown rows in order: name and directory.
    pub(crate) rows: Vec<(String, String)>,
    /// The index of the selected row, if any.
    pub(crate) selected: Option<usize>,
    /// The text of the search field.
    pub(crate) query: String,
}

/// The indexes of the names that start with `query`, ignoring case, in the
/// order given. An empty query matches every name.
pub(crate) fn matching<'a>(names: impl IntoIterator<Item = &'a str>, query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    names
        .into_iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().starts_with(&query))
        .map(|(i, _)| i)
        .collect()
}

/// The index that the selection moves to: one step from `current` in
/// direction `step` (-1 up, 1 down) in a list of `len` rows, kept inside the
/// list. With no selection, the first row; `None` for an empty list.
pub(crate) fn step_selection(current: Option<usize>, step: isize, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match current {
        None => 0,
        Some(i) => i.saturating_add_signed(step).min(last),
    })
}

/// The widgets and the state of an open palette. Clones of [`Palette`]
/// share it.
struct Inner {
    dialog: adw::Dialog,
    entry: gtk::SearchEntry,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    /// The content of the dialog: a click outside it closes the dialog.
    content: adw::ToolbarView,
    entries: Vec<Entry>,
    /// The shown rows: the index into `entries` and the row widget.
    shown: RefCell<Vec<(usize, gtk::ListBoxRow)>>,
    /// The index into `shown` of the selected row.
    selected: Cell<Option<usize>>,
    on_choose: Box<dyn Fn(ProjectId)>,
}

/// An open palette.
#[derive(Clone)]
pub(crate) struct Palette(Rc<Inner>);

impl Palette {
    /// Opens the palette over `parent`, listing `entries`. `on_choose` runs
    /// when the user chooses a project (the palette stays open: the caller
    /// closes it); `on_closed` runs when the dialog is closed, however it
    /// was closed.
    pub(crate) fn open(
        parent: &impl IsA<gtk::Widget>,
        entries: Vec<Entry>,
        on_choose: impl Fn(ProjectId) + 'static,
        on_closed: impl Fn() + 'static,
    ) -> Self {
        let inner = Rc::new(build(entries, Box::new(on_choose)));
        connect(&inner, on_closed);
        refill(&inner);
        // The dialog picks its first focusable widget when it is shown,
        // whatever `focus-widget` says (as the edit dialog).
        let weak = Rc::downgrade(&inner);
        inner.dialog.connect_map(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.entry.grab_focus();
            }
        });
        inner.dialog.present(Some(parent));
        Self(inner)
    }

    /// The dialog widget.
    pub(crate) fn dialog(&self) -> &adw::Dialog {
        &self.0.dialog
    }

    /// Closes the dialog at once.
    pub(crate) fn close(&self) {
        self.0.dialog.force_close();
    }

    /// The rows, the selection and the search text.
    pub(crate) fn info(&self) -> PaletteInfo {
        let inner = &self.0;
        let rows = inner
            .shown
            .borrow()
            .iter()
            .filter_map(|(i, _)| inner.entries.get(*i))
            .map(|e| (e.name.clone(), e.dir.clone()))
            .collect();
        PaletteInfo {
            rows,
            selected: inner.selected.get(),
            query: inner.entry.text().to_string(),
        }
    }
}

/// Creates the widgets.
fn build(entries: Vec<Entry>, on_choose: Box<dyn Fn(ProjectId)>) -> Inner {
    let entry = gtk::SearchEntry::builder()
        .name("palette-search")
        .placeholder_text("Search projects")
        .hexpand(true)
        .build();
    // The text widget inside holds the keyboard focus; the automation
    // interface (`FocusedWidget`) reports this name.
    if let Some(text) = entry.delegate() {
        text.set_widget_name("palette-text");
    }
    let list = gtk::ListBox::builder()
        .name("palette-list")
        .selection_mode(gtk::SelectionMode::Browse)
        .activate_on_single_click(true)
        .css_classes(["navigation-sidebar"])
        .build();
    let none = gtk::Label::builder()
        .label("No projects")
        .css_classes(["dim-label"])
        .margin_top(24)
        .margin_bottom(24)
        .build();
    list.set_placeholder(Some(&none));
    // Nothing in the list takes the keyboard focus (Tab included), so it
    // stays in the search field.
    let scroller = gtk::ScrolledWindow::builder()
        .name("palette-scroll")
        .can_focus(false)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .title_widget(&entry)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder()
        .name("palette-dialog")
        .title("Projects")
        .content_width(WIDTH)
        .content_height(HEIGHT)
        .child(&toolbar)
        .focus_widget(&entry)
        .build();
    Inner {
        dialog,
        entry,
        list,
        scroller,
        content: toolbar,
        entries,
        shown: RefCell::default(),
        selected: Cell::new(None),
        on_choose,
    }
}

/// One row: the name, and under it the directory, smaller and dimmed. Both
/// are plain text (no markup) and ellipsized.
fn make_row(entry: &Entry) -> gtk::ListBoxRow {
    let label = |text: &str, classes: &[&str]| {
        gtk::Label::builder()
            .label(text)
            .use_markup(false)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(classes.to_vec())
            .build()
    };
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    content.append(&label(&entry.name, &[]));
    content.append(&label(&entry.dir, &["caption", "dim-label"]));
    gtk::ListBoxRow::builder()
        .name(format!("palette-row-{}", entry.id))
        .child(&content)
        .build()
}

/// Rebuilds the rows for the current search text and selects the first.
fn refill(inner: &Inner) {
    let query = inner.entry.text();
    let hits = matching(inner.entries.iter().map(|e| e.name.as_str()), &query);
    inner.list.remove_all();
    let mut shown = Vec::with_capacity(hits.len());
    for i in hits {
        if let Some(entry) = inner.entries.get(i) {
            let row = make_row(entry);
            inner.list.append(&row);
            shown.push((i, row));
        }
    }
    *inner.shown.borrow_mut() = shown;
    inner.scroller.vadjustment().set_value(0.0);
    select(inner, step_selection(None, 0, inner.shown.borrow().len()));
}

/// Selects the row `index` of the shown rows and scrolls it into view.
fn select(inner: &Inner, index: Option<usize>) {
    inner.selected.set(index);
    let row = index.and_then(|i| inner.shown.borrow().get(i).map(|(_, r)| r.clone()));
    match &row {
        Some(row) => inner.list.select_row(Some(row)),
        None => inner.list.unselect_all(),
    }
    if let Some(row) = row {
        scroll_to(inner, &row);
    }
}

/// Scrolls the list so that `row` is inside the visible part. The row's
/// position is taken relative to the viewport, which does not scroll, so
/// the padding of the list does not matter.
fn scroll_to(inner: &Inner, row: &gtk::ListBoxRow) {
    let Some(viewport) = inner.scroller.child() else {
        return;
    };
    let Some(bounds) = row.compute_bounds(&viewport) else {
        return;
    };
    let adjustment = inner.scroller.vadjustment();
    let (top, bottom) = (
        f64::from(bounds.y()),
        f64::from(bounds.y() + bounds.height()),
    );
    if top < 0.0 {
        adjustment.set_value(adjustment.value() + top);
    } else if bottom > adjustment.page_size() {
        adjustment.set_value(adjustment.value() + bottom - adjustment.page_size());
    }
}

/// Chooses the selected row, if any.
fn choose_selected(inner: &Inner) {
    let id = inner.selected.get().and_then(|i| {
        let shown = inner.shown.borrow();
        let (entry, _) = shown.get(i)?;
        inner.entries.get(*entry).map(|e| e.id)
    });
    if let Some(id) = id {
        (inner.on_choose)(id);
    }
}

/// Connects the signals. Every closure holds `inner` weakly.
fn connect(inner: &Rc<Inner>, on_closed: impl Fn() + 'static) {
    let weak = Rc::downgrade(inner);
    inner.entry.connect_changed({
        let weak = weak.clone();
        move |_| {
            if let Some(inner) = weak.upgrade() {
                refill(&inner);
            }
        }
    });
    inner.entry.connect_activate({
        let weak = weak.clone();
        move |_| {
            if let Some(inner) = weak.upgrade() {
                choose_selected(&inner);
            }
        }
    });
    inner.list.connect_row_activated({
        let weak = weak.clone();
        move |_, row| {
            let Some(inner) = weak.upgrade() else { return };
            let index = inner.shown.borrow().iter().position(|(_, r)| r == row);
            if index.is_some() {
                inner.selected.set(index);
                choose_selected(&inner);
            }
        }
    });
    inner.dialog.connect_closed(move |_| on_closed());
    // Up, Down, Escape and the toggle key, before the search field sees
    // them. On the dialog, not the search field, so that they work wherever
    // the focus is inside the dialog.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, keyval, _, state| {
        let Some(inner) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // The window's own key controller gets no key while the dialog is
        // open, so the key that opens the palette also closes it here.
        if input::intercept(keyval, state) == Some(Shortcut::App(AppShortcut::Palette)) {
            inner.dialog.close();
            return glib::Propagation::Stop;
        }
        if state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        ) {
            return glib::Propagation::Proceed;
        }
        let step = match keyval {
            gdk::Key::Up | gdk::Key::KP_Up => -1,
            gdk::Key::Down | gdk::Key::KP_Down => 1,
            gdk::Key::Escape => {
                inner.dialog.close();
                return glib::Propagation::Stop;
            }
            _ => return glib::Propagation::Proceed,
        };
        let len = inner.shown.borrow().len();
        select(&inner, step_selection(inner.selected.get(), step, len));
        glib::Propagation::Stop
    });
    inner.dialog.add_controller(keys);
    // libadwaita 1.7 does not close a floating dialog on a click on the
    // area around it: do it here. The dialog widget covers the window; the
    // content is the part that counts as inside.
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(inner);
    click.connect_pressed(move |_, _, x, y| {
        let Some(inner) = weak.upgrade() else { return };
        let inside = inner
            .content
            .compute_bounds(&inner.dialog)
            .is_none_or(|b| b.contains_point(&gtk::graphene::Point::new(x as f32, y as f32)));
        if !inside {
            inner.dialog.close();
        }
    });
    inner.dialog.add_controller(click);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_is_a_case_insensitive_prefix_in_the_given_order() {
        let names = ["Work", "web", "Home", "wo", "My work", "Wörk", "ÉCOLE"];
        assert_eq!(matching(names, ""), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(matching(names, "w"), [0, 1, 3, 5]);
        assert_eq!(matching(names, "WO"), [0, 3]);
        assert_eq!(matching(names, "wörk"), [5]);
        assert_eq!(matching(names, "éc"), [6]);
        assert_eq!(matching(names, "work2"), Vec::<usize>::new());
        assert_eq!(matching(names, "ork"), Vec::<usize>::new());
        assert_eq!(matching([], "x"), Vec::<usize>::new());
    }

    #[test]
    fn markup_and_control_characters_are_ordinary_text() {
        let names = ["<b>&amp;", "a\u{0}b"];
        assert_eq!(matching(names, "<b"), [0]);
        assert_eq!(matching(names, "a\u{0}"), [1]);
    }

    #[test]
    fn the_selection_stays_inside_the_list() {
        assert_eq!(step_selection(None, 0, 0), None);
        assert_eq!(step_selection(Some(0), 1, 0), None);
        assert_eq!(step_selection(None, 0, 3), Some(0));
        assert_eq!(step_selection(Some(0), -1, 3), Some(0));
        assert_eq!(step_selection(Some(0), 1, 3), Some(1));
        assert_eq!(step_selection(Some(2), 1, 3), Some(2));
        assert_eq!(step_selection(Some(9), 1, 3), Some(2));
    }
}
