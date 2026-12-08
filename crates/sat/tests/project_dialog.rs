//! The project edit dialog (M2 works items 5 and 6;
//! docs/adr/0016-project-edit-dialog.md). The dialog is driven through
//! `ActivateWidget`, `SetWidgetText` and `WidgetState` (ADR 0009); the
//! keys and the focus through `XTest` (real input). The folder chooser
//! (`choose-folder`, a `GtkFileDialog`) is checked by the owner on the
//! desktop: it needs a file chooser that the test display does not have.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use gtk::gio;
use support::{
    STATE_FILE, Sat, WAIT,
    xtest::{Xtest, keysym},
};

const SAVE: &str = "dialog-save";
const CANCEL: &str = "dialog-cancel";
const NAME: &str = "project-name";
const DIR: &str = "project-dir";
const DELETE: &str = "delete-project";

/// The remote error name of a D-Bus error.
fn remote(err: &gtk::glib::Error) -> String {
    gio::DBusError::remote_error(err).map_or_else(String::new, |s| s.to_string())
}

/// A directory below the test's HOME.
fn make_dir(sat: &Sat, relative: &str) -> String {
    let dir = sat.home().join(relative);
    std::fs::create_dir_all(&dir).expect("create a directory");
    dir.to_str().expect("UTF-8 path").to_owned()
}

/// Opens the edit dialog of `project` with its button.
fn open(sat: &Sat, project: u64) {
    sat.activate_widget(&format!("edit-project-{project}"));
    sat.wait_widget(SAVE);
}

/// Waits until the dialog is gone.
fn wait_closed(sat: &Sat) {
    sat.wait_no_widget(SAVE);
}

fn label_of(sat: &Sat, row: &str) -> String {
    sat.sidebar_rows()
        .into_iter()
        .find(|r| r.name == row)
        .unwrap_or_else(|| panic!("no row {row}"))
        .label
}

fn save_sensitive(sat: &Sat) -> bool {
    sat.widget_state(SAVE).sensitive
}

/// Checks in shell `id` that its working directory is `dir`.
fn expect_cwd(sat: &Sat, id: u64, dir: &str) {
    sat.send_text(
        id,
        &format!("[ \"$PWD\" = '{dir}' ] && echo cwd-ok-$((6*7)) || echo cwd-bad-$((6*7))\n"),
    );
    sat.wait_for(
        "the cwd check",
        |sat| sat.screen_text(id),
        |t| t.contains("cwd-ok-42") || t.contains("cwd-bad-42"),
    );
    let text = sat.screen_text(id);
    assert!(text.contains("cwd-ok-42"), "not in {dir}:\n{text}");
}

#[test]
fn the_dialog_shows_the_project_and_save_applies_it() {
    let sat = Sat::start_empty("dialog-save");
    let work = make_dir(&sat, "work");
    let home = sat.home().to_str().expect("UTF-8 path").to_owned();
    open(&sat, 1);
    // The entries hold the current values; nothing changed: Save works.
    assert_eq!(sat.widget_state(NAME).text, "New Project");
    assert_eq!(sat.widget_state(DIR).text, home);
    assert!(save_sensitive(&sat));
    // The widgets of the dialog are named and shown.
    for name in [NAME, DIR, "choose-folder", CANCEL, SAVE, DELETE] {
        assert!(sat.widget_state(name).visible, "{name}");
    }
    // `~/` is the home directory; the name is cleaned.
    sat.set_widget_text(NAME, "  Work\u{202e}  ");
    sat.set_widget_text(DIR, "~/work");
    assert!(save_sensitive(&sat));
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    let projects = sat.projects();
    assert_eq!(
        (projects[0].name.as_str(), projects[0].dir.as_str()),
        ("Work", work.as_str())
    );
    assert_eq!(label_of(&sat, "project-1"), "Work");
    let state = sat.state_text();
    assert!(state.contains("\"name\": \"Work\""), "{state}");
    assert!(state.contains(&work), "{state}");
    // New shells start in the new directory.
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "$", WAIT);
    expect_cwd(&sat, shell, &work);
    // The dialog shows the new values the next time.
    open(&sat, 1);
    assert_eq!(sat.widget_state(NAME).text, "Work");
    assert_eq!(sat.widget_state(DIR).text, work);
    sat.activate_widget(CANCEL);
    wait_closed(&sat);
}

#[test]
fn cancel_discards_the_changes() {
    let sat = Sat::start_empty("dialog-cancel");
    let work = make_dir(&sat, "work");
    let before = sat.state_text();
    open(&sat, 1);
    sat.set_widget_text(NAME, "Changed");
    sat.set_widget_text(DIR, &work);
    sat.activate_widget(CANCEL);
    wait_closed(&sat);
    let projects = sat.projects();
    assert_eq!(projects[0].name, "New Project");
    assert_ne!(projects[0].dir, work);
    assert_eq!(label_of(&sat, "project-1"), "New Project");
    assert_eq!(sat.state_text(), before);
    // Closing the dialog twice (it is gone) is an error, not a crash.
    assert!(sat.try_activate_widget(CANCEL).is_err());
}

#[test]
fn save_is_sensitive_only_for_a_name_and_an_existing_directory() {
    let sat = Sat::start_empty("dialog-valid");
    let dir = make_dir(&sat, "work");
    let file = sat.home().join("a-file");
    std::fs::write(&file, b"x").expect("write a file");
    open(&sat, 1);
    for name in ["", " ", "   \t", "\u{200b}", "\u{202e}\u{feff}"] {
        sat.set_widget_text(NAME, name);
        assert!(!save_sensitive(&sat), "name {name:?}");
        let err = sat
            .try_activate_widget(SAVE)
            .expect_err("Save is insensitive");
        assert!(err.message().contains("not usable"), "{err}");
    }
    sat.set_widget_text(NAME, "Name");
    assert!(save_sensitive(&sat));
    for dir in [
        "",
        "/nonexistent/sat-test-dir",
        file.to_str().expect("UTF-8 path"),
        "relative/dir",
        "~nobody",
        "~/missing",
        "\u{202e}",
    ] {
        sat.set_widget_text(DIR, dir);
        assert!(!save_sensitive(&sat), "directory {dir:?}");
    }
    sat.set_widget_text(DIR, &dir);
    assert!(save_sensitive(&sat));
    sat.set_widget_text(DIR, "~");
    assert!(save_sensitive(&sat));
    // A very long name is cut to the limit when it is saved.
    sat.set_widget_text(NAME, &"n".repeat(60_000));
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    assert_eq!(sat.projects()[0].name.chars().count(), 200);
    assert_eq!(
        sat.projects()[0].dir,
        sat.home().to_str().expect("UTF-8 path")
    );
}

#[test]
fn a_project_whose_directory_is_gone_can_still_be_renamed() {
    let state = r#"{"version":1,"projects":[{"id":1,"name":"Old","dir":"/nonexistent/sat-gone"}]}"#;
    let sat = Sat::start_with_files("dialog-gone", &[(STATE_FILE, state.as_bytes())]);
    open(&sat, 1);
    // The stored directory is gone, but left as it is, it does not block
    // Save.
    assert_eq!(sat.widget_state(DIR).text, "/nonexistent/sat-gone");
    assert!(save_sensitive(&sat));
    // Another missing directory does block it; the stored one again does
    // not.
    sat.set_widget_text(DIR, "/nonexistent/other");
    assert!(!save_sensitive(&sat));
    sat.set_widget_text(DIR, "/nonexistent/sat-gone");
    assert!(save_sensitive(&sat));
    sat.set_widget_text(NAME, "Renamed");
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    let projects = sat.projects();
    assert_eq!(projects[0].name, "Renamed");
    assert_eq!(projects[0].dir, "/nonexistent/sat-gone");
    assert_eq!(label_of(&sat, "project-1"), "Renamed");
    assert!(sat.state_text().contains("Renamed"), "{}", sat.state_text());
}

#[test]
fn automation_methods_refuse_bad_widgets_and_text() {
    let sat = Sat::start_empty("dialog-hostile");
    // No dialog yet: no such widget.
    let err = sat.try_set_widget_text(NAME, "x").expect_err("no dialog");
    assert_eq!(remote(&err), "org.freedesktop.DBus.Error.InvalidArgs");
    open(&sat, 1);
    // Opening it again changes nothing (one dialog at a time).
    sat.activate_widget("edit-project-1");
    sat.wait_frames(2);
    for name in ["", "nothing", "project-", "GtkText"] {
        assert!(sat.try_set_widget_text(name, "x").is_err(), "{name:?}");
        assert!(sat.try_widget_state(name).is_err(), "{name:?}");
    }
    // A widget that GTK named (its class name) is refused.
    for name in ["GtkPaned", "AdwEntryRow", "SatTerminalView"] {
        let err = sat.try_set_widget_text(name, "x").expect_err(name);
        assert!(
            err.message().contains("no name that sat set") || remote(&err).ends_with("InvalidArgs"),
            "{name}: {err}"
        );
    }
    // Not an editable text.
    let err = sat.try_set_widget_text(SAVE, "x").expect_err("a button");
    assert!(err.message().contains("not an editable"), "{err}");
    let err = sat
        .try_set_widget_text("project-1", "x")
        .expect_err("a row");
    assert!(err.message().contains("not an editable"), "{err}");
    // Over the limit.
    let err = sat
        .try_set_widget_text(NAME, &"x".repeat(64 * 1024 + 1))
        .expect_err("too long");
    assert_eq!(remote(&err), "org.freedesktop.DBus.Error.LimitsExceeded");
    // Text with control characters, bidi marks and a lone newline in an
    // entry: accepted as typed, cleaned when saved.
    sat.set_widget_text(NAME, "a\nb\u{1b}[31mc\u{202e}");
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    let name = sat.projects()[0].name.clone();
    assert!(!name.contains(['\n', '\u{1b}', '\u{202e}']), "{name:?}");
    assert!(name.starts_with('a'), "{name:?}");
}

#[test]
fn delete_follows_the_shells_of_the_project() {
    let sat = Sat::start("dialog-delete-state");
    open(&sat, 1);
    // Shell 1 is open: Delete is insensitive and refuses.
    assert!(!sat.widget_state(DELETE).sensitive);
    let err = sat.try_activate_widget(DELETE).expect_err("has a shell");
    assert!(err.message().contains("not usable"), "{err}");
    assert!(sat.alert().is_none());
    // It follows a shell that ends while the dialog is open ...
    sat.send_text(1, "exit\n");
    sat.wait_for(
        "Delete usable",
        |sat| sat.widget_state(DELETE).sensitive,
        |s| *s,
    );
    // ... and one that opens.
    let shell = sat.new_shell(1);
    sat.wait_for(
        "Delete unusable",
        |sat| sat.widget_state(DELETE).sensitive,
        |s| !*s,
    );
    sat.close_shell(shell);
    sat.wait_for(
        "Delete usable again",
        |sat| sat.widget_state(DELETE).sensitive,
        |s| *s,
    );
    // The dialog survived all of it; it still saves.
    sat.set_widget_text(NAME, "Still here");
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    assert_eq!(sat.projects()[0].name, "Still here");
}

#[test]
fn delete_asks_and_removes_the_project() {
    let sat = Sat::start_empty("dialog-delete");
    let (second, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    sat.send_text(shell, "exit\n");
    sat.wait_for("the shell to end", Sat::shells, Vec::is_empty);
    open(&sat, 2);
    sat.activate_widget(DELETE);
    let alert = sat.wait_alert();
    assert_eq!(alert.heading, "Delete project?");
    assert!(alert.body.contains("New Project"), "{alert:?}");
    assert_eq!(alert.responses, ["cancel", "delete"]);
    // Cancel keeps the project; the edit dialog stays.
    sat.alert_respond("cancel");
    assert_eq!(sat.projects().len(), 2);
    assert!(sat.try_widget_state(SAVE).is_ok());
    assert!(sat.alert().is_none());
    // Delete removes it: model, sidebar, state, the dialog.
    sat.activate_widget(DELETE);
    sat.wait_alert();
    sat.alert_respond("delete");
    wait_closed(&sat);
    let projects = sat.projects();
    assert_eq!(projects.iter().map(|p| p.id).collect::<Vec<_>>(), [1]);
    assert_eq!(sat.row_names(), ["project-1"]);
    let state = sat.state_text();
    assert!(!state.contains(&format!("\"id\": {second}")), "{state}");
    assert!(state.contains("\"id\": 1"), "{state}");
    assert!(
        sat.try_activate_widget(&format!("edit-project-{second}"))
            .is_err()
    );

    // The next start shows the remaining project.
    let next = Sat::start_with_files("dialog-delete-next", &[(STATE_FILE, state.as_bytes())]);
    assert_eq!(next.row_names(), ["project-1"]);

    // The last project: an empty sidebar, an empty state, and the next
    // start keeps it empty.
    open(&sat, 1);
    sat.activate_widget(DELETE);
    sat.wait_alert();
    sat.alert_respond("delete");
    wait_closed(&sat);
    assert_eq!(sat.projects(), []);
    assert_eq!(sat.row_names(), [] as [String; 0]);
    let state = sat.state_text();
    assert!(state.contains("\"projects\": []"), "{state}");
    let empty = Sat::start_with_files("dialog-delete-empty", &[(STATE_FILE, state.as_bytes())]);
    assert_eq!(empty.projects(), []);
    assert_eq!(empty.row_names(), [] as [String; 0]);
    // The window still works without a project: New Project adds one.
    let (project, shell) = sat.new_project();
    assert_eq!(project, 3);
    sat.expect_text(shell, "$", WAIT);
}

#[test]
fn typing_pasting_return_and_escape_work_in_the_dialog() {
    let sat = Sat::start_empty("dialog-typing");
    open(&sat, 1);
    // A click gives the window the keyboard (the test display has no
    // window manager that would activate it).
    let x = Xtest::connect(&sat);
    x.click(sat.widget_bounds(NAME).at(0.5, 0.5));
    let shift = keysym::SHIFT_L;
    let ctrl = keysym::CONTROL_L;
    x.key(&[ctrl], keysym::A);
    x.key(&[], keysym::X);
    x.key(&[], keysym::Y);
    sat.wait_for(
        "the typed name",
        |sat| sat.widget_state(NAME).text,
        |t| t == "xy",
    );
    // Paste: Ctrl+V works. Ctrl+Shift+V is no binding of GTK's entry (it
    // does nothing; the key must not crash or reach a terminal).
    sat.set_clipboard_text("clipboard", "pasted");
    x.key(&[ctrl], keysym::A);
    x.key(&[ctrl, shift], keysym::V);
    sat.wait_frames(3);
    x.key(&[ctrl], keysym::V);
    sat.wait_for(
        "the pasted name",
        |sat| sat.widget_state(NAME).text,
        |t| t == "pasted",
    );
    // Return saves (Save is the default widget).
    x.key(&[], keysym::RETURN);
    wait_closed(&sat);
    assert_eq!(sat.projects()[0].name, "pasted");
    // Escape discards.
    open(&sat, 1);
    sat.set_widget_text(NAME, "never");
    x.click(sat.widget_bounds(NAME).at(0.5, 0.5));
    x.key(&[], keysym::ESCAPE);
    wait_closed(&sat);
    assert_eq!(sat.projects()[0].name, "pasted");
    // Return with an invalid entry does not save.
    open(&sat, 1);
    sat.set_widget_text(NAME, " ");
    x.click(sat.widget_bounds(NAME).at(0.5, 0.5));
    x.key(&[], keysym::RETURN);
    sat.wait_frames(3);
    assert!(sat.try_widget_state(SAVE).is_ok());
    assert_eq!(sat.projects()[0].name, "pasted");
}

#[test]
fn window_keys_do_nothing_while_the_dialog_is_open() {
    let sat = Sat::start_empty("dialog-keys");
    // Project 1 has no shell; project 2 has one.
    let (_, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    let before = (sat.shells(), sat.visible_shell().0);
    open(&sat, 1);
    let x = Xtest::connect(&sat);
    x.click(sat.widget_bounds(NAME).at(0.5, 0.5));
    let shift = keysym::SHIFT_L;
    let ctrl = keysym::CONTROL_L;
    x.key(&[ctrl, shift], keysym::T);
    x.key(&[ctrl, shift], keysym::W);
    x.key(&[ctrl], keysym::PAGE_DOWN);
    x.key(&[ctrl, shift], keysym::Q);
    // The automation method runs the same handler.
    sat.send_keys(0, &["<Ctrl><Shift>t", "<Ctrl><Shift>w", "<Ctrl>Page_Down"]);
    sat.send_keys(0, &["<Ctrl><Shift>q"]);
    sat.wait_frames(3);
    assert_eq!((sat.shells(), sat.visible_shell().0), before);
    assert!(sat.alert().is_none(), "the quit key asked");
    assert!(sat.try_widget_state(SAVE).is_ok(), "the dialog closed");
    // The dialog closes; the keys work again. (A click first: after
    // Ctrl+PageDown the X test input leaves GTK with a wrong modifier
    // state until the next pointer event.)
    sat.activate_widget(CANCEL);
    wait_closed(&sat);
    x.click(sat.widget_bounds("project-1").at(0.33, 0.5));
    x.key(&[ctrl, shift], keysym::T);
    sat.wait_for("a new shell", Sat::shells, |s| {
        s.len() == before.0.len() + 1
    });
}

#[test]
fn a_dialog_that_is_open_survives_changes_to_its_project() {
    let sat = Sat::start("dialog-changes");
    open(&sat, 1);
    // The project's shells come and go while the dialog is open.
    let a = sat.new_shell(1);
    sat.expect_text(a, "$", WAIT);
    sat.send_text(a, "exit\n");
    sat.send_text(1, "exit\n");
    sat.wait_for("no shells", Sat::shells, Vec::is_empty);
    // A new project and a drop while the dialog is open.
    let (second, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    assert!(sat.drop_row("project-2", "project-1", "above"));
    sat.set_widget_text(NAME, "Edited");
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    let names: Vec<_> = sat.projects().into_iter().map(|p| (p.id, p.name)).collect();
    assert_eq!(
        names,
        [(second, "New Project".to_owned()), (1, "Edited".to_owned())]
    );
    assert_eq!(sat.row_names()[0], format!("project-{second}"));
}

#[test]
fn closed_dialogs_are_freed() {
    let sat = Sat::start("dialog-free");
    assert_eq!(sat.live_objects(), (1, 1, 1));
    assert_eq!(sat.live_dialogs(), 0);
    let fds = sat.open_fds();
    let dir = make_dir(&sat, "elsewhere");
    // Edited and saved.
    open(&sat, 1);
    sat.set_widget_text(NAME, "Edited");
    sat.set_widget_text(DIR, &dir);
    sat.activate_widget(SAVE);
    wait_closed(&sat);
    // A dialog that is opened and cancelled (with the Cancel button).
    open(&sat, 1);
    sat.activate_widget(CANCEL);
    wait_closed(&sat);
    // Deleted, through the confirmation (cancelled once).
    let (second, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    sat.close_shell(shell);
    sat.wait_for("the shell to go", Sat::shells, |s| s.len() == 1);
    open(&sat, second);
    sat.activate_widget(DELETE);
    sat.wait_alert();
    sat.alert_respond("cancel");
    sat.activate_widget(DELETE);
    sat.wait_alert();
    sat.alert_respond("delete");
    wait_closed(&sat);
    assert_eq!(sat.projects().len(), 1);
    // Nothing is left: no dialog, and the shell, its view and its session
    // are the only objects.
    sat.wait_for("no dialog object", Sat::live_dialogs, |&n| n == 0);
    assert_eq!(sat.live_objects(), (1, 1, 1));
    sat.wait_for("the file descriptors", Sat::open_fds, |&n| n == fds);
    // The project's shell works after all of it.
    sat.send_text(1, "echo alive-$((40+2))\n");
    sat.expect_text(1, "alive-42", WAIT);
}
