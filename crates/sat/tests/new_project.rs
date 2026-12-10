//! M6 feature 3: the "New Project" button adds the project and opens its
//! edit dialog at once; the first shell opens when the dialog closes
//! (docs/adr/0016-project-edit-dialog.md, addendum "The new-project flow").
//! The automation method `NewProject` keeps its old behaviour (a project
//! with one shell, no dialog); the tests here use the real button.

mod support;

use std::time::Duration;

use support::{
    Sat, WAIT, expect_cwd,
    xtest::{Xtest, keysym},
};

const BUTTON: &str = "new-project";
const SAVE: &str = "dialog-save";
const CANCEL: &str = "dialog-cancel";
const NAME: &str = "project-name";
const DIR: &str = "project-dir";
const DELETE: &str = "delete-project";

/// Clicks the button. The new project has ID 2 (the first run's is 1) and
/// the dialog is open when this returns.
fn click_new_project(sat: &Sat) {
    sat.activate_widget(BUTTON);
    sat.wait_widget(SAVE);
    assert_eq!(sat.projects().len(), 2);
    assert!(sat.shells().is_empty(), "no shell while the dialog is open");
}

/// Waits for the one shell that the closed dialog opens, shown and with the
/// keyboard focus. Returns its ID.
fn wait_first_shell(sat: &Sat) -> u64 {
    sat.wait_no_widget(SAVE);
    let shells = sat.wait_for("the first shell", Sat::shells, |s| !s.is_empty());
    assert_eq!(shells.len(), 1, "{shells:?}");
    let shell = *shells.first().expect("one shell");
    sat.wait_for("the shell shown with the focus", Sat::visible_shell, |&v| {
        v == (shell, true)
    });
    sat.expect_text(shell, "$", WAIT);
    shell
}

fn no_dialog_is_left(sat: &Sat) {
    sat.wait_for("no dialog object", Sat::live_dialogs, |&n| n == 0);
}

/// Waits some frames and checks that no shell appeared.
fn assert_no_shell_follows(sat: &Sat) {
    sat.wait_frames(5);
    assert!(sat.shells().is_empty(), "{:?}", sat.shells());
}

#[test]
fn the_first_start_opens_no_dialog_and_no_shell() {
    let sat = Sat::start_empty("newproj-first");
    sat.wait_frames(3);
    assert!(sat.try_widget_state(SAVE).is_err());
    assert_eq!(sat.shells().len(), 0);
    assert_eq!(sat.projects().len(), 1);
    assert_eq!(sat.live_dialogs(), 0);
}

#[test]
fn the_button_opens_the_dialog_with_the_name_selected() {
    let sat = Sat::start_empty("newproj-open");
    let work = sat.home().join("work");
    std::fs::create_dir_all(&work).expect("create a directory");
    let work = work.to_str().expect("UTF-8 path").to_owned();
    click_new_project(&sat);
    let projects = sat.projects();
    assert_eq!(projects[1].name, "New Project");
    assert_eq!(sat.widget_state(NAME).text, "New Project");
    let x = Xtest::connect(&sat);
    x.focus_window();
    // The focus is in the entry row's inner `GtkText` (the first entry).
    sat.wait_focus("GtkText");
    // The whole text is selected: typing replaces it. Enter saves.
    for key in [keysym::X, keysym::Y] {
        x.key(&[], key);
    }
    sat.wait_for(
        "the typed name",
        |sat| sat.widget_state(NAME).text,
        |t| t == "xy",
    );
    sat.set_widget_text(DIR, &work);
    x.key(&[], keysym::RETURN);
    let shell = wait_first_shell(&sat);
    let projects = sat.projects();
    assert_eq!(
        (projects[1].name.as_str(), projects[1].dir.as_str()),
        ("xy", work.as_str())
    );
    assert_eq!(projects[1].shells, [shell]);
    expect_cwd(&sat, shell, &work, "enter");
    no_dialog_is_left(&sat);
}

#[test]
fn save_with_the_button_applies_name_and_directory() {
    let sat = Sat::start_empty("newproj-save");
    let work = sat.home().join("work");
    std::fs::create_dir_all(&work).expect("create a directory");
    let work = work.to_str().expect("UTF-8 path").to_owned();
    click_new_project(&sat);
    sat.set_widget_text(NAME, "Work");
    sat.set_widget_text(DIR, "~/work");
    sat.activate_widget(SAVE);
    let shell = wait_first_shell(&sat);
    let projects = sat.projects();
    assert_eq!(projects[1].name, "Work");
    expect_cwd(&sat, shell, &work, "save");
    let state = sat.state_text();
    assert!(state.contains("\"name\": \"Work\""), "{state}");
    no_dialog_is_left(&sat);
}

#[test]
fn cancel_and_escape_keep_new_project_in_home_with_a_shell() {
    let sat = Sat::start_empty("newproj-cancel");
    let home = sat.home().to_str().expect("UTF-8 path").to_owned();
    click_new_project(&sat);
    sat.set_widget_text(NAME, "discarded");
    sat.activate_widget(CANCEL);
    let shell = wait_first_shell(&sat);
    assert_eq!(sat.projects()[1].name, "New Project");
    expect_cwd(&sat, shell, &home, "cancel");
    no_dialog_is_left(&sat);

    // Escape: a second new project (ID 3).
    sat.activate_widget(BUTTON);
    sat.wait_widget(SAVE);
    sat.set_widget_text(NAME, "discarded");
    let x = Xtest::connect(&sat);
    x.focus_window();
    x.click(sat.widget_bounds(NAME).at(0.5, 0.5));
    x.key(&[], keysym::ESCAPE);
    sat.wait_no_widget(SAVE);
    sat.wait_for("the second shell", Sat::shells, |s| s.len() == 2);
    let projects = sat.projects();
    assert_eq!(projects[2].name, "New Project");
    assert_eq!(projects[2].shells.len(), 1);
    let second = projects[2].shells[0];
    sat.wait_for("the shell shown with the focus", Sat::visible_shell, |&v| {
        v == (second, true)
    });
    expect_cwd(&sat, second, &home, "escape");
    no_dialog_is_left(&sat);
}

#[test]
fn delete_removes_the_project_and_opens_no_shell() {
    let sat = Sat::start_empty("newproj-delete");
    click_new_project(&sat);
    sat.activate_widget(DELETE);
    let alert = sat.wait_alert();
    assert_eq!(alert.heading, "Delete project?");
    // Declined: back in the dialog, the project stays.
    sat.alert_respond("cancel");
    assert!(sat.try_widget_state(SAVE).is_ok());
    assert_eq!(sat.projects().len(), 2);
    assert_no_shell_follows(&sat);
    sat.activate_widget(DELETE);
    sat.wait_alert();
    sat.alert_respond("delete");
    sat.wait_no_widget(SAVE);
    assert_eq!(sat.projects().len(), 1);
    assert_no_shell_follows(&sat);
    assert_eq!(sat.visible_shell().0, 0);
    no_dialog_is_left(&sat);
}

#[test]
fn a_declined_delete_still_opens_the_shell_on_cancel() {
    let sat = Sat::start_empty("newproj-decline");
    click_new_project(&sat);
    sat.activate_widget(DELETE);
    sat.wait_alert();
    sat.alert_respond("cancel");
    sat.activate_widget(CANCEL);
    let shell = wait_first_shell(&sat);
    assert_eq!(sat.projects()[1].shells, [shell]);
    no_dialog_is_left(&sat);
}

#[test]
fn the_button_is_ignored_while_a_dialog_is_open() {
    let sat = Sat::start_empty("newproj-twice");
    click_new_project(&sat);
    let _ = sat.try_activate_widget(BUTTON);
    sat.wait_frames(3);
    assert_eq!(sat.projects().len(), 2);
    sat.activate_widget(CANCEL);
    let _ = wait_first_shell(&sat);
    assert_eq!(sat.projects().len(), 2);
    no_dialog_is_left(&sat);
}

#[test]
fn the_edit_button_of_an_existing_project_opens_no_shell() {
    let sat = Sat::start_empty("newproj-edit");
    sat.activate_widget("edit-project-1");
    sat.wait_widget(SAVE);
    sat.activate_widget(CANCEL);
    sat.wait_no_widget(SAVE);
    assert_no_shell_follows(&sat);
    no_dialog_is_left(&sat);
}

#[test]
fn the_automation_method_still_opens_a_project_with_a_shell() {
    let sat = Sat::start_empty("newproj-auto");
    let (project, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    assert!(sat.try_widget_state(SAVE).is_err());
    assert_eq!(sat.projects().len(), 2);
    assert_eq!(project, 2);
}

#[test]
fn quitting_with_the_dialog_open_starts_no_shell() {
    let mut sat = Sat::start_empty("newproj-quit");
    click_new_project(&sat);
    sat.call("Quit", None, WAIT).expect("Quit");
    let status = sat.wait_exit(Duration::from_secs(20));
    assert!(status.is_some(), "sat did not exit\n{}", sat.log());
    let log = sat.log();
    assert!(!log.contains("cannot start the shell"), "{log}");
}
