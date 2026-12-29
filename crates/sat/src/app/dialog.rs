//! The project edit dialog (docs/adr/0016-project-edit-dialog.md).
//!
//! An `AdwDialog` with an `AdwEntryRow` for the name (`project-name`), an
//! `AdwEntryRow` for the start directory (`project-dir`) with a folder
//! button (`choose-folder`, a `GtkFileDialog`), an `AdwEntryRow` for the
//! command (`project-command`, empty for the user's shell), Cancel
//! (`dialog-cancel`) and Save (`dialog-save`) in the header bar, and a destructive Delete button
//! (`delete-project`). The widget names are what the automation interface
//! finds (`ActivateWidget`, `SetWidgetText`, `WidgetState`).
//!
//! - Save is sensitive only when [`validate`] accepts the entries: the
//!   cleaned name is not empty, the directory is an existing directory and
//!   the command has no control characters.
//!   Cancel, Escape and the end of the dialog discard the entries.
//! - Delete is sensitive only while the project has no shells; the
//!   application calls [`EditDialog::set_has_shells`] when shells open or
//!   end. It asks first (`App::confirm_delete_project`).
//! - Lifetimes: the application owns the [`EditDialog`] until the dialog
//!   closes. The widgets' closures hold a weak reference to it and to the
//!   application, never a strong one (ADR 0014 addendum "Lifetimes").

use std::{
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::gio;
use sat_core::{
    model::{Project, ProjectId},
    text,
};

use super::App;

/// The widgets of an open dialog. Owned through [`EditDialog`].
struct Form {
    dialog: adw::Dialog,
    project: ProjectId,
    /// The dialog of a new project: its first shell opens when the dialog
    /// closes (`App::new_project_with_dialog`).
    first_shell: bool,
    /// The directory as stored when the dialog opened. Left unchanged, it
    /// does not block Save, also when it no longer exists (a moved or
    /// deleted directory must not stop a rename; new shells then start in
    /// `$HOME`, ADR 0007).
    stored_dir: String,
    /// Where `~/` leads.
    home: PathBuf,
    name_row: adw::EntryRow,
    dir_row: adw::EntryRow,
    command_row: adw::EntryRow,
    /// A refusal of the folder chooser (hidden when empty).
    message: gtk::Label,
    cancel: gtk::Button,
    save: gtk::Button,
    delete: gtk::Button,
    choose: gtk::Button,
}

/// An open project edit dialog. Clones share it.
#[derive(Clone)]
pub(super) struct EditDialog(Rc<Form>);

impl EditDialog {
    /// The dialog widget.
    pub(super) fn dialog(&self) -> &adw::Dialog {
        &self.0.dialog
    }

    /// The project that the dialog edits.
    pub(super) fn project(&self) -> ProjectId {
        self.0.project
    }

    /// Makes Delete usable only when the project has no shells.
    pub(super) fn set_has_shells(&self, has_shells: bool) {
        let delete = &self.0.delete;
        delete.set_sensitive(!has_shells);
        delete.set_tooltip_text(has_shells.then_some("Close the project's shells first"));
    }
}

/// The directory that the entry text names: `~` and `~/rest` mean the home
/// directory (a leading `~` of another form, as in `~user`, is an ordinary
/// name); the result must be an absolute path of an existing directory
/// (`start_dir` in the parent module starts shells only there). Returns the
/// text to save, with `~` expanded. `None` for anything else.
fn resolve_dir(raw: &str, home: &Path) -> Option<String> {
    let expanded = match raw.strip_prefix('~') {
        Some("") => home.to_str()?.to_owned(),
        Some(rest) if rest.starts_with('/') => format!("{}{rest}", home.to_str()?),
        _ => raw.to_owned(),
    };
    let dir = text::clean_dir(&expanded)?;
    let path = Path::new(&dir);
    (path.is_absolute() && path.is_dir()).then_some(dir)
}

/// What Save writes: the checked entries.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Edits {
    /// The cleaned name.
    pub(super) name: String,
    /// The new directory; `None`: unchanged, keep the stored one.
    pub(super) dir: Option<String>,
    /// The cleaned command, empty for none.
    pub(super) command: String,
}

/// Checks the texts of the entries. `stored_dir` is the directory that the
/// project has now. `None` when Save must stay insensitive.
fn validate(name: &str, dir: &str, command: &str, home: &Path, stored_dir: &str) -> Option<Edits> {
    Some(Edits {
        name: text::clean_name(name)?,
        dir: if dir == stored_dir {
            None
        } else {
            Some(resolve_dir(dir, home)?)
        },
        command: text::clean_command(command)?,
    })
}

/// The entry text for a folder that the chooser returned. The saved state
/// is JSON and the model holds strings, so a path that is not UTF-8 is
/// refused (ADR 0013).
fn folder_text(path: &Path) -> Result<String, &'static str> {
    path.to_str()
        .map(str::to_owned)
        .ok_or("The folder name is not valid UTF-8. sat cannot use it.")
}

/// Opens the edit dialog of `project` over the main window.
pub(super) fn open(app: &Rc<App>, project: &Project, first_shell: bool) -> EditDialog {
    let form = Rc::new(build(app, project, first_shell));
    update(&form);
    let edit = EditDialog(form);
    edit.set_has_shells(!project.shells.is_empty());
    connect(&edit.0, app);
    // The dialog picks its first focusable widget (Cancel) when it is
    // shown, whatever `focus-widget` says: the name entry takes the focus
    // when the dialog is mapped.
    let weak = Rc::downgrade(&edit.0);
    edit.0.dialog.connect_map(move |_| {
        if let Some(form) = weak.upgrade() {
            form.name_row.grab_focus();
        }
    });
    edit.0.dialog.present(Some(&app.window));
    edit
}

/// Creates the widgets.
fn build(app: &App, project: &Project, first_shell: bool) -> Form {
    let name_row = adw::EntryRow::builder()
        .title("Name")
        .text(&project.name)
        .activates_default(true)
        .build();
    name_row.set_widget_name("project-name");
    let dir_row = adw::EntryRow::builder()
        .title("Start directory")
        .text(&project.dir)
        .activates_default(true)
        .build();
    dir_row.set_widget_name("project-dir");
    let choose = gtk::Button::builder()
        .name("choose-folder")
        .icon_name("folder-open-symbolic")
        .valign(gtk::Align::Center)
        .tooltip_text("Choose a Folder")
        .css_classes(["flat"])
        .build();
    dir_row.add_suffix(&choose);
    // The title is the placeholder of an empty entry, so it says what an
    // empty one means.
    let command_row = adw::EntryRow::builder()
        .title("Command (default: shell)")
        .text(&project.command)
        .activates_default(true)
        .build();
    command_row.set_widget_name("project-command");
    let group = adw::PreferencesGroup::new();
    group.add(&name_row);
    group.add(&dir_row);
    group.add(&command_row);
    let message = gtk::Label::builder()
        .name("dialog-message")
        .css_classes(["error"])
        .wrap(true)
        .xalign(0.0)
        .visible(false)
        .build();
    let delete = gtk::Button::builder()
        .name("delete-project")
        .label("Delete Project")
        .css_classes(["destructive-action"])
        .halign(gtk::Align::Center)
        .build();

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&group);
    content.append(&message);
    content.append(&delete);

    let cancel = gtk::Button::builder()
        .name("dialog-cancel")
        .label("Cancel")
        .build();
    let save = gtk::Button::builder()
        .name("dialog-save")
        .label("Save")
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .build();
    header.pack_start(&cancel);
    header.pack_end(&save);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));

    let dialog = adw::Dialog::builder()
        .name("project-dialog")
        .title("Edit Project")
        .content_width(420)
        .child(&toolbar)
        .focus_widget(&name_row)
        .default_widget(&save)
        .build();
    Form {
        dialog,
        project: project.id,
        first_shell,
        stored_dir: project.dir.clone(),
        home: app.home.clone(),
        name_row,
        dir_row,
        command_row,
        message,
        cancel,
        save,
        delete,
        choose,
    }
}

/// Sets Save's sensitivity and marks the entries with a problem.
fn update(form: &Form) {
    let name = form.name_row.text();
    let dir = form.dir_row.text();
    let name_ok = text::clean_name(&name).is_some();
    let command_ok = text::clean_command(&form.command_row.text()).is_some();
    let dir_valid = resolve_dir(&dir, &form.home).is_some();
    // An unchanged directory that is gone does not block Save; it is
    // marked as a warning, not an error.
    let dir_kept = dir.as_str() == form.stored_dir;
    form.save
        .set_sensitive(name_ok && command_ok && (dir_valid || dir_kept));
    let mark = |row: &adw::EntryRow, class: Option<&str>| {
        for c in ["error", "warning"] {
            row.remove_css_class(c);
        }
        if let Some(class) = class {
            row.add_css_class(class);
        }
    };
    mark(&form.name_row, (!name_ok).then_some("error"));
    mark(&form.command_row, (!command_ok).then_some("error"));
    let dir_mark = match (dir_valid, dir_kept) {
        (true, _) => None,
        (false, true) => Some("warning"),
        (false, false) => Some("error"),
    };
    mark(&form.dir_row, dir_mark);
}

/// Shows (or with `None` hides) the message under the entries.
fn show_message(form: &Form, message: Option<&str>) {
    form.message.set_label(message.unwrap_or_default());
    form.message.set_visible(message.is_some());
}

/// Connects the signals. Every closure holds `form` and `app` weakly.
fn connect(form: &Rc<Form>, app: &Rc<App>) {
    let weak = Rc::downgrade(form);
    for row in [&form.name_row, &form.dir_row, &form.command_row] {
        let weak = weak.clone();
        row.connect_changed(move |_| {
            if let Some(form) = weak.upgrade() {
                update(&form);
            }
        });
    }
    let w = weak.clone();
    form.dir_row.connect_changed(move |_| {
        if let Some(form) = w.upgrade() {
            show_message(&form, None);
        }
    });
    let w = weak.clone();
    form.dialog.connect_closed({
        let app = Rc::downgrade(app);
        move |_| {
            // The dialog is closed: the application lets go of the form
            // (unless it did already, as `App::close_edit` does after a
            // Delete: then no shell opens).
            let Some(app) = app.upgrade() else { return };
            let current = app.edit.borrow().as_ref().map(|e| Rc::downgrade(&e.0));
            if current.is_some_and(|c| Weak::ptr_eq(&c, &w)) {
                let released = app.edit.borrow_mut().take();
                if let Some(edit) = released
                    && edit.0.first_shell
                {
                    let project = edit.0.project;
                    drop(edit);
                    app.first_shell_after_dialog(project);
                }
            }
            app.show_next_end_notice();
        }
    });
    connect_buttons(form, app);
    connect_chooser(form);
}

/// Cancel, Save and Delete.
fn connect_buttons(form: &Rc<Form>, app: &Rc<App>) {
    let weak = Rc::downgrade(form);
    let w = weak.clone();
    form.cancel.connect_clicked(move |_| {
        if let Some(form) = w.upgrade() {
            form.dialog.close();
        }
    });
    let (w, a) = (weak.clone(), Rc::downgrade(app));
    form.save.connect_clicked(move |_| {
        let (Some(form), Some(app)) = (w.upgrade(), a.upgrade()) else {
            return;
        };
        let checked = validate(
            form.name_row.text().as_str(),
            form.dir_row.text().as_str(),
            form.command_row.text().as_str(),
            &form.home,
            &form.stored_dir,
        );
        if let Some(edits) = checked {
            // False when the project is gone: nothing to save, no error.
            app.update_project(form.project, &edits);
            form.dialog.close();
        }
    });
    let (w, a) = (weak, Rc::downgrade(app));
    form.delete.connect_clicked(move |_| {
        if let (Some(form), Some(app)) = (w.upgrade(), a.upgrade()) {
            app.confirm_delete_project(form.project);
        }
    });
}

/// The folder button opens a `GtkFileDialog`; its result goes into the
/// directory entry.
fn connect_chooser(form: &Rc<Form>) {
    let weak = Rc::downgrade(form);
    form.choose.connect_clicked(move |_| {
        let Some(form) = weak.upgrade() else { return };
        let mut chooser = gtk::FileDialog::builder()
            .title("Start Directory")
            .modal(true);
        if let Some(dir) = resolve_dir(form.dir_row.text().as_str(), &form.home) {
            chooser = chooser.initial_folder(&gio::File::for_path(dir));
        }
        let window = form.dialog.root().and_downcast::<gtk::Window>();
        let weak = weak.clone();
        chooser
            .build()
            .select_folder(window.as_ref(), gio::Cancellable::NONE, move |result| {
                let Some(form) = weak.upgrade() else { return };
                match result {
                    Ok(file) => choose_folder(&form, file.path()),
                    // Dismissed by the user: no message.
                    Err(e) => log::debug!("folder chooser: {e}"),
                }
            });
    });
}

/// Puts the chooser's folder into the directory entry, or shows why not.
fn choose_folder(form: &Form, path: Option<PathBuf>) {
    let result = match path {
        Some(path) => folder_text(&path),
        None => Err("This folder is not on this computer. sat cannot use it."),
    };
    match result {
        Ok(text) => form.dir_row.set_text(&text),
        Err(why) => {
            log::warn!("folder chooser: {why}");
            show_message(form, Some(why));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt as _;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sat-dialog-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        dir
    }

    #[test]
    fn a_tilde_means_home_only_at_the_start() {
        let home = scratch("tilde");
        std::fs::create_dir(home.join("src")).expect("make a directory");
        let h = home.to_str().expect("UTF-8 path");
        assert_eq!(resolve_dir("~", &home).as_deref(), Some(h));
        assert_eq!(resolve_dir("~/", &home), Some(format!("{h}/")));
        assert_eq!(resolve_dir("~/src", &home), Some(format!("{h}/src")));
        for bad in ["~src", "~root", "~/nope", "a/~", " ~/src", "src", ""] {
            assert_eq!(resolve_dir(bad, &home), None, "{bad:?}");
        }
    }

    #[test]
    fn only_an_existing_absolute_directory_is_valid() {
        let dir = scratch("dirs");
        let file = dir.join("file");
        std::fs::write(&file, b"x").expect("write a file");
        let home = Path::new("/nonexistent-home");
        let d = dir.to_str().expect("UTF-8 path");
        assert_eq!(resolve_dir(d, home).as_deref(), Some(d));
        for bad in [
            file.to_str().expect("UTF-8 path"),
            "/nonexistent/sat-test-dir",
            "relative",
            "./",
            "/\0",
            "\u{202e}",
        ] {
            assert_eq!(resolve_dir(bad, home), None, "{bad:?}");
        }
        // The home directory itself does not exist: `~` is refused.
        assert_eq!(resolve_dir("~", home), None);
        assert_eq!(resolve_dir(&"/".repeat(5000), home), None);
    }

    #[test]
    fn save_needs_a_name_and_a_directory() {
        let dir = scratch("validate");
        let d = dir.to_str().expect("UTF-8 path");
        let home = Path::new("/");
        let work = |dir: Option<&str>, command: &str| {
            Some(Edits {
                name: "Work".to_owned(),
                dir: dir.map(str::to_owned),
                command: command.to_owned(),
            })
        };
        assert_eq!(
            validate("  Work \u{202e}", d, "", home, "/old"),
            work(Some(d), "")
        );
        for name in ["", "   ", "\u{200b}\n\t", "\u{202e}"] {
            assert_eq!(validate(name, d, "", home, "/old"), None, "{name:?}");
        }
        assert_eq!(validate("Work", "/nonexistent/x", "", home, "/old"), None);
        assert_eq!(
            validate("Work", d, " ssh host ", home, d),
            work(None, "ssh host")
        );
        assert_eq!(validate("Work", d, "a\nb", home, d), None);
        // An unchanged directory, even one that is gone or empty, does not
        // block a rename; it is kept as it is.
        assert_eq!(
            validate("Work", "/nonexistent/x", "", home, "/nonexistent/x"),
            work(None, "")
        );
        assert_eq!(validate("Work", "", "", home, ""), work(None, ""));
    }

    #[test]
    fn a_folder_that_is_not_utf8_is_refused() {
        assert_eq!(folder_text(Path::new("/tmp")), Ok("/tmp".to_owned()));
        let bad = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff\xfe"));
        assert!(folder_text(bad).is_err());
    }
}
