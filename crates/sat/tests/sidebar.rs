//! Sidebar and shell lifecycle tests (M2 works items 1, 2, 3, 4, 7, 11,
//! 12, 14 and 15; docs/adr/0014-sidebar-and-shells.md). The sidebar is
//! checked through `SidebarRows` (the rows as the list shows them, read
//! from the widgets), the model through `Projects`, the buttons and rows
//! through `ActivateWidget`, which clicks a button or activates a row as
//! the user does. Real pointer input (`XTest`) comes with drag and drop.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use std::time::Duration;

use gtk::{gio, glib::prelude::*};
use support::{RowInfo, SHELL, STATE_FILE, Sat, WAIT, expected_grid};

/// The remote error name of a D-Bus error.
fn remote(err: &gtk::glib::Error) -> String {
    gio::DBusError::remote_error(err).map_or_else(String::new, |s| s.to_string())
}

/// Runs `command` in shell `id` and waits until it is done.
fn run(sat: &Sat, id: u64, command: &str, tag: &str) {
    sat.send_text(id, &format!("{command}; echo {tag}-$((40+2))\n"));
    sat.expect_text(id, &format!("{tag}-42"), WAIT);
}

/// Waits until shell `id` is gone.
fn wait_gone(sat: &Sat, id: u64) {
    sat.wait_for(&format!("shell {id} to end"), Sat::shells, |shells| {
        !shells.contains(&id)
    });
}

/// Ends shell `id` with `exit` and waits until it is gone.
fn exit_shell(sat: &Sat, id: u64) {
    sat.send_text(id, "exit\n");
    wait_gone(sat, id);
}

/// Checks in shell `id` that its working directory is `dir`.
fn expect_cwd(sat: &Sat, id: u64, dir: &std::path::Path, tag: &str) {
    let dir = dir.to_str().expect("UTF-8 path");
    sat.send_text(
        id,
        &format!("[ \"$PWD\" = '{dir}' ] && echo {tag}-ok-$((6*7)) || echo {tag}-bad-$((6*7))\n"),
    );
    sat.expect_text(id, &format!("{tag}-"), WAIT);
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

fn row(name: &str, label: &str, selected: bool) -> RowInfo {
    RowInfo {
        name: name.to_owned(),
        label: label.to_owned(),
        selected,
    }
}

/// A state file with these projects (id, name, dir).
fn state_file(projects: &[(u64, &str, &str)]) -> String {
    let entries: Vec<String> = projects
        .iter()
        .map(|(id, name, dir)| format!(r#"{{"id":{id},"name":"{name}","dir":"{dir}"}}"#))
        .collect();
    format!(r#"{{"version":1,"projects":[{}]}}"#, entries.join(","))
}

#[test]
fn first_run_has_one_empty_project_and_no_shell() {
    let sat = Sat::start_empty("first-run");
    let projects = sat.projects();
    assert_eq!(projects.len(), 1, "{projects:?}");
    assert_eq!(projects[0].name, "New Project");
    assert_eq!(projects[0].dir, sat.home().to_str().expect("UTF-8 path"));
    assert_eq!(projects[0].shells, [] as [u64; 0]);
    assert_eq!(sat.shells(), [] as [u64; 0]);
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(sat.window_title(), "sat");
    assert_eq!(
        sat.sidebar_rows(),
        [row(
            &format!("project-{}", projects[0].id),
            "New Project",
            false
        )]
    );
}

#[test]
fn rows_follow_new_projects_and_shells_in_order() {
    let sat = Sat::start("rows");
    assert_eq!(sat.new_shell(1), 2);
    assert_eq!(sat.new_project(), (2, 3));
    // A new shell goes to the end of its project, not the end of the list.
    assert_eq!(sat.new_shell(1), 4);
    sat.expect_text(4, "$", WAIT);
    assert_eq!(
        sat.sidebar_rows(),
        [
            row("project-1", "New Project", false),
            row("shell-1", "bash", false),
            row("shell-2", "bash", false),
            row("shell-4", "bash", true),
            row("project-2", "New Project", false),
            row("shell-3", "bash", false),
        ]
    );
    assert_eq!(sat.shells(), [1, 2, 4, 3]);
    let projects = sat.projects();
    assert_eq!(projects[0].shells, [1, 2, 4]);
    assert_eq!(projects[1].shells, [3]);
    assert_eq!(sat.visible_shell(), (4, true));
    // The new project is saved (shells are not).
    let state = sat.state_text();
    assert!(state.contains("\"id\": 2"), "{state}");
    assert!(!state.contains("shells"), "{state}");
}

#[test]
fn the_buttons_open_shells_in_the_project_directory() {
    let sat = Sat::start_empty("buttons");
    let home = sat.home();
    // "New Project": a project in $HOME with a shell, shown.
    sat.activate_widget("new-project");
    let projects = sat.projects();
    assert_eq!(projects.len(), 2, "{projects:?}");
    assert_eq!(projects[1].name, "New Project");
    assert_eq!(projects[1].dir, home.to_str().expect("UTF-8 path"));
    assert_eq!(projects[1].shells, [1]);
    assert_eq!(sat.visible_shell(), (1, true));
    sat.expect_text(1, "$", WAIT);
    expect_cwd(&sat, 1, &home, "np");
    // "+" of the first project: a shell at its end, shown.
    sat.activate_widget(&format!("new-shell-{}", projects[0].id));
    assert_eq!(sat.projects()[0].shells, [2]);
    assert_eq!(sat.visible_shell(), (2, true));
    sat.expect_text(2, "$", WAIT);
    expect_cwd(&sat, 2, &home, "plus");
}

#[test]
fn activating_a_shell_row_shows_and_focuses_it() {
    let sat = Sat::start("click");
    assert_eq!(sat.new_shell(1), 2);
    assert_eq!(sat.visible_shell(), (2, true));
    sat.activate_widget("shell-1");
    assert_eq!(sat.visible_shell(), (1, true));
    let selected: Vec<String> = sat
        .sidebar_rows()
        .into_iter()
        .filter(|r| r.selected)
        .map(|r| r.name)
        .collect();
    assert_eq!(selected, ["shell-1"]);
    // A project row cannot be activated (it is not a shell): an error, and
    // the shell and the selection stay.
    let err = sat
        .try_activate_widget("project-1")
        .expect_err("a project row cannot be activated");
    assert_eq!(remote(&err), "net.senko.Sat.Error.Failed", "{err}");
    assert_eq!(sat.visible_shell().0, 1);
    assert!(sat.sidebar_rows()[1].selected, "{:?}", sat.sidebar_rows());
    sat.activate_widget("shell-1");
    assert_eq!(sat.visible_shell(), (1, true));
    // Keys go to the shown shell.
    sat.send_keys(1, &["e", "c", "h", "o", "space", "k", "1", "Return"]);
    sat.expect_text(1, "\nk1", WAIT);
    // ShowShell does the same as a click.
    sat.show_shell(2);
    assert_eq!(sat.visible_shell(), (2, true));
    assert!(sat.sidebar_rows()[2].selected, "{:?}", sat.sidebar_rows());
}

#[test]
fn shell_exit_shows_the_next_shell_and_the_window_stays() {
    let sat = Sat::start("exit-next");
    assert_eq!(sat.new_shell(1), 2);
    assert_eq!(sat.new_shell(1), 3);
    assert_eq!(sat.new_project(), (2, 4));
    for id in 2..=4 {
        sat.expect_text(id, "$", WAIT);
    }
    // A hidden shell ends: the visible one stays.
    exit_shell(&sat, 3);
    assert_eq!(sat.visible_shell(), (4, true));
    assert_eq!(sat.new_shell(1), 5);
    sat.expect_text(5, "$", WAIT);
    // Project 1: 1, 2, 5. The next shell in the project comes first ...
    sat.show_shell(2);
    exit_shell(&sat, 2);
    assert_eq!(sat.visible_shell(), (5, true));
    // ... else the previous one ...
    exit_shell(&sat, 5);
    assert_eq!(sat.visible_shell(), (1, true));
    // ... else a shell of another project.
    exit_shell(&sat, 1);
    assert_eq!(sat.visible_shell(), (4, true));
    exit_shell(&sat, 4);
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(sat.window_title(), "sat");
    // The projects stay, without shells; no row is selected.
    assert_eq!(
        sat.sidebar_rows(),
        [
            row("project-1", "New Project", false),
            row("project-2", "New Project", false),
        ]
    );
    // No shell process is left, not even as a zombie.
    sat.wait_for(
        "no child process of sat",
        Sat::child_processes,
        Vec::is_empty,
    );
    // An ended shell is unknown to every method.
    let err = sat.try_screen_text(4).expect_err("shell 4 ended");
    assert_eq!(remote(&err), "net.senko.Sat.Error.UnknownShell");
    // A new shell after all ended: the IDs are not reused.
    assert_eq!(sat.new_shell(2), 6);
    assert_eq!(sat.visible_shell(), (6, true));
}

#[test]
fn two_shells_that_end_together_leave_the_right_shell_shown() {
    let sat = Sat::start("exit-two");
    assert_eq!(sat.new_shell(1), 2);
    assert_eq!(sat.new_shell(1), 3);
    for id in 2..=3 {
        sat.expect_text(id, "$", WAIT);
    }
    // Shell 3 prints its PID; shell 2 (visible) kills shell 3 and itself
    // with one `kill`, so both ends arrive at about the same time. The
    // first removal may pick a shell that has also ended; the second one
    // must still leave shell 1 shown.
    run(&sat, 3, "echo pid-$$-end", "p3");
    let text = sat.screen_text(3);
    let pid: u32 = text
        .split("pid-")
        .nth(2)
        .and_then(|rest| rest.split("-end").next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no PID in:\n{text}"));
    sat.show_shell(2);
    sat.send_text(2, &format!("kill -KILL {pid} $$\n"));
    wait_gone(&sat, 2);
    wait_gone(&sat, 3);
    assert_eq!(sat.visible_shell(), (1, true));
    assert_eq!(
        sat.sidebar_rows(),
        [
            row("project-1", "New Project", false),
            row("shell-1", "bash", true),
        ]
    );
    sat.wait_for(
        "only shell 1 as a child of sat",
        Sat::child_processes,
        |children| children.len() == 1,
    );
}

#[test]
fn window_title_and_rows_follow_the_terminal_titles() {
    let sat = Sat::start("titles");
    run(&sat, SHELL, "printf '\\033]2;one\\007'", "t1");
    assert_eq!(sat.window_title(), "one");
    assert_eq!(sat.new_shell(1), 2);
    sat.expect_text(2, "$", WAIT);
    // The new shell has no title yet: the row shows the shell's name.
    assert_eq!(sat.window_title(), "sat");
    let labels =
        |sat: &Sat| -> Vec<String> { sat.sidebar_rows().into_iter().map(|r| r.label).collect() };
    assert_eq!(labels(&sat), ["New Project", "one", "bash"]);
    run(&sat, 2, "printf '\\033]2;two\\007'", "t2");
    assert_eq!(sat.window_title(), "two");
    sat.show_shell(SHELL);
    assert_eq!(sat.window_title(), "one");
    // A hidden shell's title changes its row, not the window title.
    run(&sat, 2, "printf '\\033]2;deux\\007'", "t3");
    assert_eq!(sat.window_title(), "one");
    assert_eq!(labels(&sat), ["New Project", "one", "deux"]);
    // An empty title: the row shows the name again, the window "sat".
    run(&sat, SHELL, "printf '\\033]2;\\007'", "t4");
    assert_eq!(sat.window_title(), "sat");
    assert_eq!(labels(&sat), ["New Project", "bash", "deux"]);
}

#[test]
fn hidden_shells_keep_running_and_draw_when_shown() {
    let sat = Sat::start("hidden");
    assert_eq!(sat.new_shell(1), 2);
    sat.expect_text(2, "$", WAIT);
    sat.frame_stats(SHELL, true);
    // Output of the hidden shell reaches its terminal.
    run(&sat, SHELL, "echo hidden-out", "h1");
    assert!(sat.screen_text(SHELL).contains("hidden-out"));
    // The hidden view does not draw.
    assert_eq!(sat.frame_stats(SHELL, false).0, 0);
    sat.show_shell(SHELL);
    sat.wait_for(
        "a draw of the shown shell",
        |sat| sat.frame_stats(SHELL, false).0,
        |&frames| frames > 0,
    );
    assert!(sat.screen_text(SHELL).contains("hidden-out"));
}

#[test]
fn a_hidden_shell_gets_the_pane_size_when_shown() {
    let sat = Sat::start("hidden-size");
    let first = sat.wait_for(
        "the first layout",
        |sat| (sat.grid_size(SHELL), sat.view_geometry(SHELL)),
        |(grid, g)| g.2 > 0 && *grid == expected_grid(*g),
    );
    assert_eq!(sat.new_shell(1), 2);
    sat.expect_text(2, "$", WAIT);
    sat.set_window_size(1500, 900);
    let (grid2, _) = sat.wait_for(
        "the grid of the visible shell",
        |sat| (sat.grid_size(2), sat.view_geometry(2)),
        |(grid, g)| g.2 > first.1.2 && *grid == expected_grid(*g),
    );
    // The hidden shell keeps its grid until it is shown.
    assert_eq!(sat.grid_size(SHELL), first.0);
    sat.show_shell(SHELL);
    let (grid1, _) = sat.wait_for(
        "the grid of the shown shell",
        |sat| (sat.grid_size(SHELL), sat.view_geometry(SHELL)),
        |(grid, g)| *grid == expected_grid(*g) && *grid != first.0,
    );
    assert_eq!(grid1, grid2, "both shells fill the same pane");
    support::expect_tput(&sat, grid1, "shown");
}

#[test]
fn a_new_shell_starts_at_the_size_of_the_pane() {
    let sat = Sat::start("start-size");
    sat.resize_window(1500, 900);
    let (grid, _) = sat.wait_for(
        "the grid after the resize",
        |sat| (sat.grid_size(SHELL), sat.view_geometry(SHELL)),
        |(grid, g)| g.2 > 1100 && *grid == expected_grid(*g),
    );
    // Right after the start, before the view had a frame.
    let shell = sat.new_shell(1);
    assert_eq!(sat.grid_size(shell), grid);
    sat.expect_text(shell, "$", WAIT);
    support::expect_tput_in(&sat, shell, grid, "new");
}

#[test]
fn each_terminal_keeps_its_font_size_scroll_and_selection() {
    let sat = Sat::start("per-terminal");
    sat.send_keys(SHELL, &["<Control>equal"]);
    let big = sat.wait_for(
        "the larger font",
        |sat| sat.font_size(SHELL),
        |&pt| pt > 11.5,
    );
    run(&sat, SHELL, "seq 1 300", "s1");
    sat.scroll(SHELL, -5.0);
    let position = sat.scroll_position(SHELL);
    assert!(position.0 < position.1 - position.2, "{position:?}");
    sat.mouse_drag(SHELL, (0, 0), (2, 0));
    let selection = sat.selection_text(SHELL);
    assert_ne!(selection, "");

    assert_eq!(sat.new_shell(1), 2);
    sat.expect_text(2, "$", WAIT);
    assert!(
        (sat.font_size(2) - 11.0).abs() < 1e-6,
        "new terminals use the config size"
    );
    run(&sat, 2, "echo other", "s2");

    sat.show_shell(SHELL);
    assert!((sat.font_size(SHELL) - big).abs() < 1e-6);
    assert_eq!(sat.selection_text(SHELL), selection);
    assert_eq!(sat.scroll_position(SHELL).0, position.0);
}

#[test]
fn sidebar_width_stays_within_its_limits() {
    let sat = Sat::start("width");
    sat.resize_window(1600, 900);
    for (asked, expected) in [(50, 150), (1000, 600), (300, 300), (0, 150), (600, 600)] {
        sat.set_sidebar_width(asked);
        sat.wait_for(
            &format!("sidebar width for {asked}"),
            Sat::sidebar_width,
            |&w| w == expected,
        );
    }
}

#[test]
fn many_projects_scroll_without_a_scrollbar() {
    let projects: Vec<(u64, String, &str)> =
        (1..=60).map(|i| (i, format!("Project {i}"), "")).collect();
    let refs: Vec<(u64, &str, &str)> = projects
        .iter()
        .map(|(id, name, dir)| (*id, name.as_str(), *dir))
        .collect();
    let state = state_file(&refs);
    let sat = Sat::start_with_files("no-scrollbar", &[(STATE_FILE, state.as_bytes())]);
    let (_, upper, page, scrollbar) = sat.wait_for(
        "the sidebar layout",
        Sat::sidebar_scroll,
        |&(_, upper, page, _)| page > 0.0 && upper > page,
    );
    assert!(upper > page, "the rows do not overflow: {upper} {page}");
    assert!(!scrollbar, "a scrollbar is visible");
}

#[test]
fn restored_projects_come_back_in_order_without_shells() {
    let state = state_file(&[(7, "beta", "/nonexistent/sat-test-gone"), (3, "alpha", "")]);
    let sat = Sat::start_with_files("restore", &[(STATE_FILE, state.as_bytes())]);
    let projects = sat.projects();
    let order: Vec<(u64, &str)> = projects.iter().map(|p| (p.id, p.name.as_str())).collect();
    assert_eq!(order, [(7, "beta"), (3, "alpha")]);
    assert!(projects.iter().all(|p| p.shells.is_empty()));
    assert_eq!(sat.shells(), [] as [u64; 0]);
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(
        sat.sidebar_rows(),
        [
            row("project-7", "beta", false),
            row("project-3", "alpha", false)
        ]
    );
    // A directory that is gone, and an empty one: the shell starts in HOME.
    let home = sat.home();
    let shell = sat.new_shell(7);
    sat.expect_text(shell, "$", WAIT);
    expect_cwd(&sat, shell, &home, "gone");
    let shell = sat.new_shell(3);
    sat.expect_text(shell, "$", WAIT);
    expect_cwd(&sat, shell, &home, "empty");
    // A new project gets an ID above the loaded ones.
    let (project, shell) = sat.new_project();
    assert_eq!(project, 8);
    sat.expect_text(shell, "$", WAIT);
    let saved = sat.state_text();
    let at = |needle: &str| {
        saved
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} in {saved}"))
    };
    assert!(at("\"beta\"") < at("\"alpha\""), "{saved}");
    assert!(at("\"alpha\"") < at("\"id\": 8"), "{saved}");
}

#[test]
fn a_shell_starts_in_its_project_directory() {
    // The directory is the test's own scratch directory under the target
    // directory, which exists before sat starts.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("project-dir-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the project directory");
    let dir = dir.canonicalize().expect("canonicalize");
    let text = dir.to_str().expect("UTF-8 path");
    let state = state_file(&[(1, "work", text)]);
    let sat = Sat::start_with_files("project-dir", &[(STATE_FILE, state.as_bytes())]);
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "$", WAIT);
    expect_cwd(&sat, shell, &dir, "dir");
}

#[test]
fn a_damaged_state_file_is_kept_and_sat_starts_fresh() {
    let bad: &[u8] = b"{\"version\":1,\"projects\":[{\"id\":\"x\"";
    let sat = Sat::start_with_files("damaged", &[(STATE_FILE, bad)]);
    let projects = sat.projects();
    assert_eq!(projects.len(), 1, "{projects:?}");
    assert_eq!(projects[0].name, "New Project");
    assert_eq!(sat.shells(), [] as [u64; 0]);
    let backup = sat.home().join(".state/sat/state.json.bad");
    assert_eq!(std::fs::read(&backup).expect("the backup"), bad);
    // The fresh state is saved after the next change.
    sat.new_project();
    assert!(
        sat.state_text().contains("\"version\": 1"),
        "{}",
        sat.state_text()
    );
    assert_eq!(std::fs::read(&backup).expect("the backup"), bad);
}

#[test]
fn hostile_project_and_shell_arguments_are_errors() {
    let sat = Sat::start("hostile-args");
    let call = |method: &str, params: Option<gtk::glib::Variant>| {
        sat.call(method, params.as_ref(), WAIT)
            .expect_err(&format!("{method} {params:?} must fail"))
    };
    for project in [0u64, 99, u64::MAX] {
        let err = sat.try_new_shell(project).expect_err("unknown project");
        assert_eq!(remote(&err), "net.senko.Sat.Error.UnknownProject", "{err}");
    }
    for id in [0u64, 99, u64::MAX] {
        let err = call("ShowShell", Some((id,).to_variant()));
        assert_eq!(remote(&err), "net.senko.Sat.Error.UnknownShell", "{err}");
    }
    for (method, params) in [
        ("NewShell", Some(("one",).to_variant())),
        ("NewShell", None),
        ("ShowShell", Some((1u32,).to_variant())),
        ("ActivateWidget", Some((7u64,).to_variant())),
        ("ActivateWidget", None),
    ] {
        let err = call(method, params);
        assert_eq!(
            remote(&err),
            "org.freedesktop.DBus.Error.InvalidArgs",
            "{method}: {err}"
        );
    }
    let long = "x".repeat(100_000);
    // GTK's default names (the class name) do not count as names.
    for name in [
        "",
        "nope",
        "shell-99",
        "\u{202e}shell-1",
        long.as_str(),
        "GtkPaned",
        "GtkListBox",
    ] {
        let Err(err) = sat.try_activate_widget(name) else {
            panic!("ActivateWidget({name:?}) must fail");
        };
        assert!(gio::DBusError::is_remote_error(&err), "{err}");
    }
    // Nothing changed.
    assert_eq!(sat.shells(), [SHELL]);
    assert_eq!(sat.visible_shell(), (SHELL, true));
}

/// The "No shell open" page as `WidgetState` reports it (M2 works item 7).
fn status_page(sat: &Sat) -> support::WidgetState {
    sat.widget_state("status-page")
}

#[test]
fn the_empty_pane_shows_the_no_shell_page() {
    let sat = Sat::start_empty("status-page");
    // At start: no shell, the page is shown and names the ways to open one.
    assert_eq!(sat.visible_shell(), (0, false));
    let page = status_page(&sat);
    assert!(page.visible, "the page is not shown at start");
    assert!(page.text.starts_with("No shell open\n"), "{:?}", page.text);
    for needle in ["Ctrl+Shift+T", "+ button", "New Project button"] {
        assert!(page.text.contains(needle), "{needle:?} in {:?}", page.text);
    }
    // A shell opens: the page goes.
    sat.activate_widget("new-shell-1");
    assert_eq!(sat.visible_shell(), (1, true));
    sat.wait_for("the page hidden", status_page, |p| !p.visible);
    // The last shell ends: the page comes back.
    sat.expect_text(1, "$", WAIT);
    sat.send_text(1, "exit\n");
    wait_gone(&sat, 1);
    sat.wait_for("the page shown", status_page, |p| p.visible);
    // The last shell closes: the page comes back too.
    sat.activate_widget("new-shell-1");
    sat.wait_for("the page hidden", status_page, |p| !p.visible);
    sat.expect_text(2, "$", WAIT);
    sat.close_shell(2);
    wait_gone(&sat, 2);
    sat.wait_for("the page shown", status_page, |p| p.visible);
}

#[test]
fn a_hidden_shell_with_5_mb_of_output_shows_its_end() {
    let sat = Sat::start("hidden-flood");
    assert_eq!(sat.new_shell(1), 2);
    sat.expect_text(2, "$", WAIT);
    sat.show_shell(SHELL);
    // About 4.9 MB, printed by the hidden shell 2 (`seq` of 700000 lines).
    sat.send_text(2, "seq 1 700000; echo flood-done-$((40+2))\n");
    sat.expect_text(2, "flood-done-42", Duration::from_secs(120));
    assert_eq!(sat.visible_shell().0, SHELL);
    sat.show_shell(2);
    let text = sat.screen_text(2);
    assert!(
        text.contains("\n700000\n"),
        "the end is not on the screen:\n{text}"
    );
    let (offset, total, visible) = sat.scroll_position(2);
    assert_eq!(offset + visible, total, "not at the bottom");
    // The history is bounded (libghostty-vt limits by bytes) and holds at
    // least the default 10000 lines.
    let history = total - visible;
    assert!(
        (10_000..300_000).contains(&history),
        "history {history} rows (total {total}, visible {visible})"
    );
    // The shell works afterwards.
    run(&sat, 2, "echo after", "af");
}
