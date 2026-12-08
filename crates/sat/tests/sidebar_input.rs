//! Real pointer and key input in the sidebar and the window (M2 works
//! items 1, 2 and 9; ADR 0014, ADR 0015): `XTest` on the test's own Xvfb
//! (`support::xtest`). These cases go through GTK's own event handling,
//! which the automation methods (`ActivateWidget`, `SendKeys`) skip: the
//! wheel on the sidebar, the list's keyboard navigation, the focus chain
//! into a row's button, and the window's key controller.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use support::{
    STATE_FILE, Sat, WAIT,
    xtest::{self, Xtest, keysym},
};

/// sat with project 1 (shells 1, 2, 3) and project 2 (shell 4); shell 1
/// is shown.
fn start_with_shells(name: &str) -> Sat {
    let sat = Sat::start(name);
    assert_eq!(sat.new_shell(1), 2);
    assert_eq!(sat.new_shell(1), 3);
    assert_eq!(sat.new_project(), (2, 4));
    for id in 2..=4 {
        sat.expect_text(id, "$", WAIT);
    }
    sat.show_shell(1);
    sat
}

#[test]
fn a_click_on_a_shell_row_shows_and_focuses_it() {
    let sat = start_with_shells("click-row");
    let x = Xtest::connect(&sat);
    x.click(sat.widget_bounds("shell-3").at(0.33, 0.5));
    sat.wait_for("shell 3 shown", Sat::visible_shell, |v| *v == (3, true));
    // Typing goes to it: Return gives a new prompt.
    let prompts = |sat: &Sat| sat.screen_text(3).matches('$').count();
    let before = prompts(&sat);
    x.key(&[], keysym::RETURN);
    sat.wait_for("a new prompt in shell 3", prompts, |&n| n > before);
}

#[test]
fn arrow_keys_and_return_in_the_list_show_a_shell() {
    let sat = start_with_shells("keys-list");
    let x = Xtest::connect(&sat);
    // A click on a project row puts the keyboard focus on it (it cannot be
    // selected or activated: the shown shell stays).
    x.click(sat.widget_bounds("project-1").at(0.33, 0.5));
    sat.wait_for("the focus on project 1", Sat::focused_widget, |f| {
        f == "project-1"
    });
    assert_eq!(sat.visible_shell(), (1, false));
    // Down selects the next row: its shell is shown, the focus stays in
    // the list.
    x.key(&[], keysym::DOWN);
    x.key(&[], keysym::DOWN);
    sat.wait_for("shell 2 shown", Sat::visible_shell, |v| *v == (2, false));
    assert_eq!(sat.focused_widget(), "shell-2");
    x.key(&[], keysym::UP);
    sat.wait_for("shell 1 shown", Sat::visible_shell, |v| *v == (1, false));
    x.key(&[], keysym::DOWN);
    x.key(&[], keysym::DOWN);
    sat.wait_for("shell 3 shown", Sat::visible_shell, |v| *v == (3, false));
    // Return activates the row: the terminal gets the focus.
    x.key(&[], keysym::RETURN);
    sat.wait_for("shell 3 focused", Sat::visible_shell, |v| *v == (3, true));
}

#[test]
fn tab_reaches_the_new_shell_button_and_space_presses_it() {
    let sat = start_with_shells("tab-plus");
    let x = Xtest::connect(&sat);
    x.click(sat.widget_bounds("project-2").at(0.33, 0.5));
    sat.wait_for("the focus on project 2", Sat::focused_widget, |f| {
        f == "project-2"
    });
    // The edit button comes first (ADR 0016), then the "+" button.
    x.key(&[], keysym::TAB);
    sat.wait_for("the focus on the edit button", Sat::focused_widget, |f| {
        f == "edit-project-2"
    });
    x.key(&[], keysym::TAB);
    sat.wait_for("the focus on the + button", Sat::focused_widget, |f| {
        f == "new-shell-2"
    });
    x.key(&[], keysym::SPACE);
    sat.wait_for("a new shell in project 2", Sat::shells, |s| s.len() == 5);
    let projects = sat.projects();
    assert_eq!(projects[1].shells, [4, 5]);
    assert_eq!(sat.visible_shell(), (5, true));
}

#[test]
fn a_window_key_works_with_the_focus_in_the_sidebar() {
    let sat = start_with_shells("window-key");
    let x = Xtest::connect(&sat);
    // The focus on a project row: no terminal view gets the key, only the
    // window's key controller.
    x.click(sat.widget_bounds("project-1").at(0.33, 0.5));
    sat.wait_for("the focus on project 1", Sat::focused_widget, |f| {
        f == "project-1"
    });
    x.key(&[keysym::CONTROL_L], keysym::PAGE_DOWN);
    sat.wait_for("the next shell", Sat::visible_shell, |v| v.0 == 2);
    x.key(&[keysym::CONTROL_L], keysym::PAGE_DOWN);
    x.key(&[keysym::CONTROL_L], keysym::PAGE_DOWN);
    sat.wait_for("the shell of project 2", Sat::visible_shell, |v| v.0 == 4);
    // And from a terminal view: the key does not reach the program.
    sat.show_shell(4);
    x.move_to(sat.widget_bounds("project-1").at(0.33, 0.5));
    x.key(&[keysym::CONTROL_L], keysym::PAGE_DOWN);
    sat.wait_for("wrapped to shell 1", Sat::visible_shell, |v| {
        *v == (1, true)
    });
    sat.send_text(4, "echo end-$((40+2))\n");
    sat.expect_text(4, "end-42", WAIT);
    // A key that reached bash would stand before the command (for
    // example `~` from CSI 6;5~).
    let text = sat.screen_text(4);
    assert!(
        text.contains("$ echo end-$((40+2))"),
        "the key reached the shell:\n{text}"
    );
}

#[test]
fn the_wheel_scrolls_the_sidebar() {
    let entries: Vec<String> = (1..=40)
        .map(|i| format!(r#"{{"id":{i},"name":"P{i}","dir":"/"}}"#))
        .collect();
    let state = format!(r#"{{"version":1,"projects":[{}]}}"#, entries.join(","));
    let sat = Sat::start_with_files("wheel", &[(STATE_FILE, state.as_bytes())]);
    let (start, upper, page, scrollbar) = sat.wait_for(
        "the sidebar layout",
        Sat::sidebar_scroll,
        |&(_, upper, page, _)| page > 0.0 && upper > page,
    );
    assert_eq!(start, 0.0);
    assert!(!scrollbar);
    let x = Xtest::connect(&sat);
    x.move_to(sat.widget_bounds("sidebar-list").at(0.33, 0.5));
    x.wheel(xtest::WHEEL_DOWN, 5);
    let (down, ..) = sat.wait_for("scrolled down", Sat::sidebar_scroll, |&(v, ..)| v > 0.0);
    assert!(down <= upper - page);
    x.wheel(xtest::WHEEL_UP, 20);
    sat.wait_for("back at the top", Sat::sidebar_scroll, |&(v, ..)| v == 0.0);
    // The wheel does not change the selection or the projects.
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(sat.projects().len(), 40);
}
