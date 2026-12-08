//! Real pointer and key input in the sidebar and the window (M2 works
//! items 1, 2, 4 and 9; ADR 0014, ADR 0015): `XTest` on the test's own Xvfb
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
    SHELL, STATE_FILE, Sat, WAIT,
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

/// Checks in shell `id` that its working directory is `dir`.
fn expect_cwd(sat: &Sat, id: u64, dir: &std::path::Path, tag: &str) {
    let dir = dir.to_str().expect("UTF-8 path");
    sat.expect_text(id, "$", WAIT);
    sat.send_text(
        id,
        &format!("[ \"$PWD\" = '{dir}' ] && echo {tag}-ok-$((6*7)) || echo {tag}-bad-$((6*7))\n"),
    );
    sat.wait_for(
        &format!("the cwd check {tag}"),
        |sat| sat.screen_text(id),
        |text| text.contains(&format!("{tag}-ok-42")) || text.contains(&format!("{tag}-bad-42")),
    );
    let text = sat.screen_text(id);
    assert!(
        text.contains(&format!("{tag}-ok-42")),
        "shell {id} is not in {dir}:\n{text}"
    );
}

#[test]
fn new_shells_start_in_the_project_directory_from_the_button_and_the_key() {
    // Project 1 has a directory that is not $HOME.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("button-dir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the project directory");
    let dir = dir.canonicalize().expect("canonicalize");
    let state = format!(
        r#"{{"version":1,"projects":[{{"id":1,"name":"work","dir":{:?}}}]}}"#,
        dir.to_str().expect("UTF-8 path")
    );
    let sat = Sat::start_with_files("button-dir", &[(STATE_FILE, state.as_bytes())]);
    assert_ne!(dir, sat.home());
    // The "+" button.
    sat.activate_widget("new-shell-1");
    assert_eq!(sat.visible_shell(), (1, true));
    expect_cwd(&sat, 1, &dir, "btn");
    // Ctrl+Shift+T (real keys) with that project's shell visible.
    let x = Xtest::connect(&sat);
    x.move_to(sat.widget_bounds("shell-1").at(0.33, 0.5));
    x.key(&[keysym::CONTROL_L, keysym::SHIFT_L], keysym::T);
    sat.wait_for("a second shell", Sat::shells, |s| s.len() == 2);
    assert_eq!(shells_of(&sat, 0), [1, 2]);
    assert_eq!(sat.visible_shell().0, 2);
    expect_cwd(&sat, 2, &dir, "key");
}

#[test]
fn dragging_the_paned_handle_keeps_the_width_within_its_limits() {
    let sat = Sat::start("drag-width");
    sat.resize_window(1600, 900);
    let grid = |sat: &Sat| sat.grid_size(SHELL).0;
    let wide = sat.wait_for("the grid at the default width", grid, |&c| c > 0);
    let x = Xtest::connect(&sat);
    let y = sat.widget_bounds("sidebar-list").at(0.5, 0.5).1;
    let drag_to = |target: f64| {
        // The handle is at the right edge of the sidebar.
        let from = f64::from(sat.sidebar_width());
        x.drag((from, y), (target, y));
        x.release(xtest::LEFT);
    };
    // Below 150: the width stops at 150, the terminal grows.
    drag_to(20.0);
    sat.wait_for("width 150", Sat::sidebar_width, |&w| w == 150);
    let grown = sat.wait_for("a wider grid", grid, |&c| c > wide);
    // Beyond 600: it stops at 600, the grid shrinks.
    drag_to(1200.0);
    sat.wait_for("width 600", Sat::sidebar_width, |&w| w == 600);
    sat.wait_for("a narrower grid", grid, |&c| c < grown);
    // A drag inside the limits is followed (within a few pixels).
    drag_to(300.0);
    sat.wait_for("a width near 300", Sat::sidebar_width, |&w| {
        (290..=310).contains(&w)
    });
}

/// The order of the shells of project 1.
fn first_project(sat: &Sat) -> Vec<u64> {
    shells_of(sat, 0)
}

/// The window keys by real key presses: switching and moving. Shell 1 is
/// shown at the start; the pointer is over the window.
fn run_window_keys(sat: &Sat, x: &Xtest<'_>) {
    let ctrl = [keysym::CONTROL_L];
    let both = [keysym::CONTROL_L, keysym::SHIFT_L];
    // Ctrl+PgUp from shell 1 wraps to the last shell (project 2).
    x.key(&ctrl, keysym::PAGE_UP);
    sat.wait_for("shell 4", Sat::visible_shell, |v| v.0 == 4);
    x.key(&ctrl, keysym::PAGE_UP);
    sat.wait_for("shell 3", Sat::visible_shell, |v| v.0 == 3);
    // Ctrl+Shift+PgUp moves shell 3 up within its project, twice, and then
    // it stops at the top.
    x.key(&both, keysym::PAGE_UP);
    sat.wait_for("shell 3 moved", first_project, |p| *p == [1, 3, 2]);
    x.key(&both, keysym::PAGE_UP);
    sat.wait_for("shell 3 on top", first_project, |p| *p == [3, 1, 2]);
    x.key(&both, keysym::PAGE_UP);
    // Ctrl+Shift+PgDn moves it down to the end of the project; it does not
    // enter project 2.
    x.key(&both, keysym::PAGE_DOWN);
    sat.wait_for("shell 3 down", first_project, |p| *p == [1, 3, 2]);
    x.key(&both, keysym::PAGE_DOWN);
    sat.wait_for("shell 3 at the end", first_project, |p| *p == [1, 2, 3]);
    x.key(&both, keysym::PAGE_DOWN);
    // One more key after the stopped ones: it is handled in order, so its
    // result shows that the stopped keys changed nothing.
    x.key(&ctrl, keysym::PAGE_DOWN);
    sat.wait_for("shell 4", Sat::visible_shell, |v| v.0 == 4);
    assert_eq!(first_project(sat), [1, 2, 3]);
    assert_eq!(shells_of(sat, 1), [4]);
    sat.show_shell(1);
}

#[test]
fn ctrl_page_up_and_the_move_keys_work_with_real_key_presses() {
    let sat = start_with_shells("real-keys");
    let x = Xtest::connect(&sat);
    x.move_to(sat.widget_bounds("shell-1").at(0.33, 0.5));
    run_window_keys(&sat, &x);
}

#[test]
fn window_keys_act_on_sat_while_the_program_uses_the_kitty_protocol() {
    let sat = start_with_shells("kitty-keys");
    let x = Xtest::connect(&sat);
    x.move_to(sat.widget_bounds("shell-1").at(0.33, 0.5));
    // Shell 1: kitty keyboard protocol on (CSI > 1 u), then cat shows what
    // the program receives.
    sat.send_text(1, "printf '\\033[>1u'; echo kitty-on-$((40+2)); cat -v\n");
    sat.expect_text(1, "kitty-on-42", WAIT);
    // Escape is encoded as CSI 27 u only in that mode: this shows that the
    // mode is on. The program has the focus. Only the first window key below
    // can reach the program (after it, shell 1 is hidden); the later keys
    // are checked by their effect on sat (visible shell, order).
    sat.show_shell(1);
    x.key(&[], keysym::ESCAPE);
    sat.expect_text(1, "[27u", WAIT);
    run_window_keys(&sat, &x);
    // The program got none of the window keys: after a marker line, its
    // screen shows no `~` encodings.
    sat.send_text(1, "marker-end\n");
    sat.expect_text(1, "[27umarker-end\n^[[27umarker-end", WAIT);
    let text = sat.screen_text(1);
    for bad in [";5~", ";6~", "[5~", "[6~"] {
        assert!(!text.contains(bad), "{bad:?} reached the program:\n{text}");
    }
}

/// The shells of the project at `index`.
fn shells_of(sat: &Sat, index: usize) -> Vec<u64> {
    sat.projects()
        .into_iter()
        .nth(index)
        .map(|p| p.shells)
        .unwrap_or_default()
}
