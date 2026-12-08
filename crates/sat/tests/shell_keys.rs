//! Shell keys, closing shells and closing the window (M2 works items 4, 8,
//! 9 and 13; ADR 0010 and 0014 addenda). Keys go through `SendKeys`: the
//! shell ID names the view that gets the key press, ID 0 is the window
//! (only sat's own keys). The close button is clicked with
//! `ActivateWidget`; the dialogs are read and answered with `Alert` and
//! `AlertRespond`.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use gtk::{gio, glib::prelude::*};
use support::{
    CLEAR, SHELL, STATE_FILE, Sat, WAIT,
    xtest::{self, Xtest},
};

const NEW: &str = "<Control><Shift>t";
const CLOSE: &str = "<Control><Shift>w";
const QUIT: &str = "<Control><Shift>q";
const PREVIOUS: &str = "<Control>Page_Up";
const NEXT: &str = "<Control>Page_Down";
const MOVE_UP: &str = "<Control><Shift>Page_Up";
const MOVE_DOWN: &str = "<Control><Shift>Page_Down";

fn remote(err: &gtk::glib::Error) -> String {
    gio::DBusError::remote_error(err).map_or_else(String::new, |s| s.to_string())
}

fn wait_gone(sat: &Sat, id: u64) {
    sat.wait_for(&format!("shell {id} to end"), Sat::shells, |shells| {
        !shells.contains(&id)
    });
}

/// The shell IDs of each project, in order.
fn layout(sat: &Sat) -> Vec<Vec<u64>> {
    sat.projects().into_iter().map(|p| p.shells).collect()
}

/// Starts `sleep 30` in shell `id` and waits until the program runs: a
/// process `sleep` whose parent is a child of sat. (Before the `exec`, the
/// job is a forked `bash`.)
fn start_sleep(sat: &Sat, id: u64, tag: &str) {
    sat.send_text(id, &format!("echo {tag}-$((40+2)); sleep 30\n"));
    sat.expect_text(id, &format!("{tag}-42"), WAIT);
    sat.wait_for("a sleep process", sleep_parents, |parents| {
        let shells: Vec<u32> = sat.child_processes().iter().map(|c| c.0).collect();
        parents.iter().any(|p| shells.contains(p))
    });
}

/// The parent PIDs of all processes named `sleep`.
fn sleep_parents(_: &Sat) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut parents = Vec::new();
    for entry in entries.flatten() {
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // `pid (comm) state ppid ...`
        let Some((head, rest)) = stat.rsplit_once(") ") else {
            continue;
        };
        if !head.ends_with("(sleep") {
            continue;
        }
        if let Some(ppid) = rest.split(' ').nth(1).and_then(|p| p.parse().ok()) {
            parents.push(ppid);
        }
    }
    parents
}

/// Waits until no child process of sat is left, not even a zombie.
fn expect_no_children(sat: &Sat) {
    sat.wait_for("no child of sat", Sat::child_processes, Vec::is_empty);
}

/// A state file with `n` projects named `P1`, `P2`, ... in the test home.
fn state_with_projects(n: u64) -> String {
    let entries: Vec<String> = (1..=n)
        .map(|i| format!(r#"{{"id":{i},"name":"P{i}","dir":"/"}}"#))
        .collect();
    format!(r#"{{"version":1,"projects":[{}]}}"#, entries.join(","))
}

fn start_projects(name: &str, n: u64) -> Sat {
    let state = state_with_projects(n);
    Sat::start_with_files(name, &[(STATE_FILE, state.as_bytes())])
}

#[test]
fn new_shell_key_opens_at_the_end_of_the_visible_shells_project() {
    let sat = Sat::start("key-new");
    let (p2, s2) = sat.new_project();
    assert_eq!(layout(&sat), [vec![1], vec![s2]]);
    sat.show_shell(SHELL);
    sat.send_keys(SHELL, &[NEW]);
    // Project 1, after its last shell; shown and focused.
    assert_eq!(layout(&sat), [vec![1, 3], vec![s2]]);
    assert_eq!(sat.visible_shell(), (3, true));
    sat.expect_text(3, "$", WAIT);
    // From the other project.
    sat.show_shell(s2);
    sat.send_keys(0, &[NEW]);
    assert_eq!(layout(&sat), [vec![1, 3], vec![s2, 4]]);
    assert_eq!(sat.visible_shell(), (4, true));
    assert_eq!(sat.projects().get(1).map(|p| p.id), Some(p2));
}

#[test]
fn new_shell_key_without_a_visible_shell() {
    // No shell: the first project gets it.
    let sat = start_projects("key-new-first", 2);
    assert_eq!(sat.visible_shell(), (0, false));
    sat.send_keys(0, &[NEW]);
    assert_eq!(layout(&sat), [vec![1], vec![]]);
    assert_eq!(sat.visible_shell(), (1, true));
    sat.expect_text(1, "$", WAIT);
    // No project at all: a new "New Project" with a shell.
    let sat = start_projects("key-new-none", 0);
    assert_eq!(layout(&sat), Vec::<Vec<u64>>::new());
    sat.send_keys(0, &[NEW]);
    let projects = sat.projects();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "New Project");
    assert_eq!(projects[0].shells, [1]);
    assert_eq!(sat.visible_shell(), (1, true));
    // Shells that all ended: the first project again.
    sat.send_text(1, "exit\n");
    wait_gone(&sat, 1);
    sat.send_keys(0, &[NEW]);
    assert_eq!(layout(&sat), [vec![2]]);
}

#[test]
fn close_key_at_the_prompt_closes_at_once_and_shows_the_next_shell() {
    let sat = Sat::start("key-close");
    let (_, s2) = sat.new_project();
    let s3 = sat.new_shell(1);
    for id in [s2, s3] {
        sat.expect_text(id, "$", WAIT);
    }
    // Layout: project 1 has 1 and 3, project 2 has 2.
    sat.show_shell(1);
    sat.send_keys(1, &[CLOSE]);
    wait_gone(&sat, 1);
    // The next shell of the project first ...
    assert_eq!(sat.visible_shell(), (s3, true));
    assert!(sat.alert().is_none());
    sat.send_keys(0, &[CLOSE]);
    wait_gone(&sat, s3);
    // ... else a shell of another project.
    assert_eq!(sat.visible_shell(), (s2, true));
    sat.send_keys(0, &[CLOSE]);
    wait_gone(&sat, s2);
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(sat.window_title(), "sat");
    expect_no_children(&sat);
    // No shell: the key does nothing.
    sat.send_keys(0, &[CLOSE]);
    assert!(sat.alert().is_none());
    assert_eq!(sat.projects().len(), 2);
}

#[test]
fn close_key_asks_when_a_program_runs() {
    let sat = Sat::start("key-close-ask");
    start_sleep(&sat, SHELL, "k");
    sat.send_keys(SHELL, &[CLOSE]);
    let alert = sat.wait_alert();
    assert_eq!(alert.heading, "sleep is running");
    assert_eq!(alert.body, "Close the shell?");
    assert_eq!(alert.responses, ["cancel", "close"]);
    // Cancel keeps the shell and the program.
    sat.alert_respond("cancel");
    assert!(sat.alert().is_none());
    assert_eq!(sat.shells(), [SHELL]);
    assert_eq!(sat.visible_shell(), (SHELL, true));
    sat.send_keys(SHELL, &[CLOSE]);
    sat.wait_alert();
    // While a dialog is open, a second request is refused.
    let err = sat.try_close_shell(SHELL).expect_err("a dialog is open");
    assert_eq!(remote(&err), "net.senko.Sat.Error.Failed");
    sat.send_keys(0, &[CLOSE, NEW, QUIT]);
    assert_eq!(sat.shells(), [SHELL]);
    assert_eq!(
        sat.alert().map(|a| a.heading).as_deref(),
        Some("sleep is running")
    );
    let shell_pid = sat.child_processes()[0].0;
    sat.alert_respond("close");
    wait_gone(&sat, SHELL);
    assert!(sat.alert().is_none());
    expect_no_children(&sat);
    // The hangup reached the program too.
    sat.wait_for("the sleep to end", sleep_parents, |parents| {
        !parents.contains(&shell_pid)
    });
}

#[test]
fn a_shell_that_ends_while_its_dialog_is_open_closes_the_dialog() {
    let sat = Sat::start("end-in-dialog");
    start_sleep(&sat, SHELL, "e");
    sat.send_keys(SHELL, &[CLOSE]);
    assert_eq!(sat.wait_alert().heading, "sleep is running");
    // The shell ends by itself (here: killed) before the user answers.
    let shell_pid = sat.child_processes()[0].0;
    let status = std::process::Command::new("kill")
        .args(["-KILL", &shell_pid.to_string()])
        .status()
        .expect("run kill");
    assert!(status.success());
    wait_gone(&sat, SHELL);
    // The question has no subject any more: the dialog is gone, and the
    // keys work again.
    sat.wait_for("the dialog to close", Sat::alert, Option::is_none);
    sat.send_keys(0, &[NEW]);
    sat.wait_for("a new shell", Sat::shells, |shells| shells.len() == 1);
    assert_eq!(sat.live_objects(), (1, 1, 1));
}

#[test]
fn close_button_closes_a_shell() {
    let sat = Sat::start("button-close");
    let s2 = sat.new_shell(1);
    sat.expect_text(s2, "$", WAIT);
    // The button of a shell that is not visible works too.
    sat.activate_widget("close-shell-1");
    wait_gone(&sat, 1);
    assert_eq!(sat.visible_shell(), (s2, true));
    assert!(sat.alert().is_none());
    // With a program running: asks first.
    start_sleep(&sat, s2, "b");
    sat.activate_widget(&format!("close-shell-{s2}"));
    let alert = sat.wait_alert();
    assert_eq!(alert.heading, "sleep is running");
    sat.alert_respond("cancel");
    assert_eq!(sat.shells(), [s2]);
    sat.screen_text(s2);
    sat.activate_widget(&format!("close-shell-{s2}"));
    sat.wait_alert();
    sat.alert_respond("close");
    wait_gone(&sat, s2);
    assert_eq!(sat.visible_shell(), (0, false));
    expect_no_children(&sat);
    // The project stays, without rows of shells.
    assert_eq!(layout(&sat), [Vec::<u64>::new()]);
    // The button of a shell that is gone does not exist.
    assert!(sat.try_activate_widget("close-shell-1").is_err());
}

/// A project that is edited (saved) and one that is deleted (after a
/// confirmation) leave no dialog and no object of their shells behind
/// (the edit dialog, ADR 0016). Starts and ends with no shell open.
fn edit_and_delete_projects(sat: &Sat) {
    let (second, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    sat.send_text(shell, "exit\n");
    wait_gone(sat, shell);
    sat.activate_widget("edit-project-1");
    sat.wait_widget("dialog-save");
    sat.set_widget_text("project-name", "Edited");
    sat.activate_widget("dialog-save");
    sat.wait_no_widget("dialog-save");
    sat.activate_widget(&format!("edit-project-{second}"));
    sat.wait_widget("dialog-save");
    sat.activate_widget("delete-project");
    sat.wait_alert();
    sat.alert_respond("delete");
    sat.wait_no_widget("dialog-save");
    assert_eq!(sat.projects().len(), 1);
    sat.wait_for("no dialog object", Sat::live_dialogs, |&n| n == 0);
}

/// Closed and ended shells free their terminal, view and PTY session,
/// and sat's file descriptors return to their number before (ADR 0014
/// addendum "Lifetimes"). Every way a shell goes: the close button, the
/// key, `CloseShell`, the dialog with a program running, `exit`, a shell
/// that was dragged in the sidebar (a real drag: the drag source, the drag
/// icon and the drop must not keep it), and the last shell (which has the
/// focus and no next shell to give it to) by `exit` and by the key.
#[test]
fn closed_and_ended_shells_free_their_terminals() {
    let sat = Sat::start("free-closed");
    assert_eq!(sat.live_objects(), (1, 1, 1));
    let one = sat.open_fds();
    let ids: Vec<u64> = (0..7).map(|_| sat.new_shell(1)).collect();
    for &id in &ids {
        sat.expect_text(id, "$", WAIT);
    }
    assert_eq!(sat.live_objects(), (8, 8, 8));
    let eight = sat.open_fds();
    assert!(
        eight > one && (eight - one).is_multiple_of(7),
        "{one} -> {eight} fds"
    );
    let per_shell = (eight - one) / 7;
    let &[button, key, method, program, exit_a, exit_b, dragged] = ids.as_slice() else {
        unreachable!("seven shells");
    };
    // The dragged shell (visible, the last one) goes to the first place
    // with a real drag, then closes.
    {
        let x = Xtest::connect(&sat);
        let from = sat.widget_bounds(&format!("shell-{dragged}")).at(0.33, 0.5);
        x.drag(from, sat.widget_bounds("shell-1").upper());
        sat.wait_for("the drop line", Sat::drag_state, |s| {
            s.line == "shell-1" && s.half == "above"
        });
        sat.wait_frames(1);
        x.release(xtest::LEFT);
        sat.wait_for(
            "the drop",
            |sat| sat.projects()[0].shells.clone(),
            |s| s.first() == Some(&dragged),
        );
        sat.wait_for("the end of the drag", Sat::drag_state, |s| {
            s.dragged.is_empty()
        });
    }
    assert_eq!(sat.visible_shell(), (dragged, true));
    sat.close_shell(dragged);
    wait_gone(&sat, dragged);
    sat.activate_widget(&format!("close-shell-{button}"));
    wait_gone(&sat, button);
    sat.show_shell(key);
    sat.send_keys(0, &[CLOSE]);
    wait_gone(&sat, key);
    sat.close_shell(method);
    wait_gone(&sat, method);
    start_sleep(&sat, program, "f");
    sat.close_shell(program);
    sat.wait_alert();
    sat.alert_respond("close");
    wait_gone(&sat, program);
    for id in [exit_a, exit_b] {
        sat.send_text(id, "exit\n");
    }
    for id in [exit_a, exit_b] {
        wait_gone(&sat, id);
    }
    assert_eq!(sat.shells(), [SHELL]);
    sat.wait_for(
        "only the first shell's process",
        Sat::child_processes,
        |c| c.len() == 1,
    );
    sat.wait_for(
        "the terminals, views and sessions of one shell",
        Sat::live_objects,
        |live| *live == (1, 1, 1),
    );
    sat.wait_for("the file descriptors of one shell", Sat::open_fds, |n| {
        *n == one
    });
    // The remaining shell still works.
    sat.send_text(SHELL, "echo alive-$((40+2))\n");
    sat.expect_text(SHELL, "alive-42", WAIT);

    // The last shell, focused, ends by `exit` ...
    sat.show_shell(SHELL);
    assert_eq!(sat.visible_shell(), (SHELL, true));
    sat.send_text(SHELL, "exit\n");
    wait_gone(&sat, SHELL);
    // ... and a new last shell is closed with the key.
    let last = sat.new_shell(1);
    sat.expect_text(last, "$", WAIT);
    assert_eq!(sat.visible_shell(), (last, true));
    sat.send_keys(last, &[CLOSE]);
    wait_gone(&sat, last);
    assert_eq!(sat.visible_shell(), (0, false));
    expect_no_children(&sat);
    edit_and_delete_projects(&sat);
    sat.wait_for("no terminal, view or session", Sat::live_objects, |live| {
        *live == (0, 0, 0)
    });
    sat.wait_for("the file descriptors of no shell", Sat::open_fds, |n| {
        *n == one - per_shell
    });
}

#[test]
fn a_program_in_the_background_does_not_ask() {
    let sat = Sat::start("close-bg");
    sat.send_text(SHELL, "sleep 30 &\n");
    sat.send_text(SHELL, "echo bg-$((40+2))\n");
    sat.expect_text(SHELL, "bg-42", WAIT);
    sat.send_keys(SHELL, &[CLOSE]);
    wait_gone(&sat, SHELL);
    assert!(sat.alert().is_none());
    expect_no_children(&sat);
}

#[test]
fn closing_the_window_asks_when_shells_are_open() {
    let mut sat = Sat::start("quit-ask");
    sat.send_keys(0, &[QUIT]);
    let alert = sat.wait_alert();
    assert_eq!(alert.heading, "Quit sat?");
    assert_eq!(alert.body, "1 shell is open.");
    assert_eq!(alert.responses, ["cancel", "quit"]);
    sat.alert_respond("cancel");
    assert!(sat.alert().is_none());
    assert_eq!(sat.shells(), [SHELL]);
    assert!(sat.wait_exit(std::time::Duration::ZERO).is_none());
    // From a terminal view; the count is of all shells.
    let s2 = sat.new_shell(1);
    sat.send_keys(s2, &[QUIT]);
    assert_eq!(sat.wait_alert().body, "2 shells are open.");
    sat.alert_respond("quit");
    let status = sat.wait_exit(WAIT).expect("sat did not exit");
    assert!(status.success(), "{status:?}");
}

#[test]
fn closing_the_window_with_no_shell_quits_at_once() {
    let mut sat = Sat::start_empty("quit-empty");
    sat.send_keys(0, &[QUIT]);
    let status = sat.wait_exit(WAIT).expect("sat did not exit");
    assert!(status.success(), "{status:?}");
}

#[test]
fn quit_method_quits_without_a_dialog() {
    let mut sat = Sat::start("quit-method");
    sat.call("Quit", None, WAIT).expect("Quit");
    assert!(sat.wait_exit(WAIT).is_some_and(|s| s.success()));
}

#[test]
fn window_keys_do_not_reach_the_program() {
    let sat = Sat::start_at_prompt("keys-not-sent");
    // Not `exec cat`: with the shell replaced, the program is in the
    // shell's process group and sat sees no foreground job.
    sat.send_text(
        SHELL,
        "stty -icanon -echo -icrnl -isig -ixon; printf 'ready-%s' $((40+2)); cat -vT\n",
    );
    sat.expect_text(SHELL, "ready-42", WAIT);
    // A second shell, so that switching has an effect.
    sat.send_keys(SHELL, &[NEW]);
    assert_eq!(sat.visible_shell().0, 2);
    sat.show_shell(SHELL);
    sat.send_keys(SHELL, &["a", PREVIOUS, NEXT, MOVE_UP, MOVE_DOWN, "b"]);
    // The keys of shell 1 went to its view, but the window keys switched
    // and moved the visible shell, not the program of shell 1.
    sat.show_shell(SHELL);
    sat.send_keys(SHELL, &[QUIT]);
    sat.wait_alert();
    sat.alert_respond("cancel");
    sat.send_keys(SHELL, &[CLOSE]);
    assert_eq!(sat.wait_alert().heading, "cat is running");
    sat.alert_respond("cancel");
    sat.send_keys(SHELL, &["c"]);
    sat.expect_text(SHELL, "abc", WAIT);
    let text = sat.screen_text(SHELL);
    assert!(!text.contains('^'), "a window key reached cat:\n{text}");
    // Plain keys with the same keys go to the program.
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.send_keys(
        SHELL,
        &["bar", "<Control>q", "Page_Up", "<Shift>Page_Down", "bar"],
    );
    // Shift+PageDown scrolls (it does not reach the program in the
    // primary screen).
    sat.expect_text(SHELL, "|^Q^[[5~|", WAIT);
}

#[test]
fn switching_wraps_around_across_projects() {
    let sat = Sat::start("switch");
    let s2 = sat.new_shell(1);
    let (_, s3) = sat.new_project();
    for id in [s2, s3] {
        sat.expect_text(id, "$", WAIT);
    }
    // Order: 1, 2 (project 1), 3 (project 2).
    assert_eq!(sat.visible_shell(), (3, true));
    sat.send_keys(3, &[NEXT]);
    assert_eq!(sat.visible_shell(), (1, true), "wraps to the first");
    sat.send_keys(0, &[PREVIOUS]);
    assert_eq!(sat.visible_shell(), (3, true), "wraps to the last");
    sat.send_keys(0, &[PREVIOUS]);
    assert_eq!(sat.visible_shell(), (2, true));
    sat.send_keys(0, &[NEXT]);
    assert_eq!(sat.visible_shell(), (3, true), "crosses the project");
    // The row of the shown shell is the selected row.
    let selected: Vec<String> = sat
        .sidebar_rows()
        .into_iter()
        .filter(|r| r.selected)
        .map(|r| r.name)
        .collect();
    assert_eq!(selected, ["shell-3"]);
    // One shell: stays.
    sat.send_text(1, "exit\n");
    wait_gone(&sat, 1);
    sat.send_text(2, "exit\n");
    wait_gone(&sat, 2);
    sat.send_keys(0, &[NEXT, PREVIOUS]);
    assert_eq!(sat.visible_shell(), (3, true));
}

#[test]
fn switching_with_no_shell_does_nothing() {
    let sat = start_projects("switch-none", 1);
    sat.send_keys(0, &[NEXT, PREVIOUS, MOVE_UP, MOVE_DOWN]);
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(sat.shells(), Vec::<u64>::new());
}

#[test]
fn move_keys_shift_the_visible_shell_within_its_project() {
    let sat = Sat::start("move");
    let s2 = sat.new_shell(1);
    let s3 = sat.new_shell(1);
    let (_, s4) = sat.new_project();
    for id in [s2, s3, s4] {
        sat.expect_text(id, "$", WAIT);
    }
    assert_eq!(layout(&sat), [vec![1, 2, 3], vec![4]]);
    sat.show_shell(3);
    sat.send_keys(3, &[MOVE_UP]);
    assert_eq!(layout(&sat), [vec![1, 3, 2], vec![4]]);
    sat.send_keys(0, &[MOVE_UP]);
    assert_eq!(layout(&sat), [vec![3, 1, 2], vec![4]]);
    // At the top: nothing.
    sat.send_keys(0, &[MOVE_UP]);
    assert_eq!(layout(&sat), [vec![3, 1, 2], vec![4]]);
    // The shell stays visible and focused; the rows follow the model.
    assert_eq!(sat.visible_shell(), (3, true));
    let names = sat.row_names();
    assert_eq!(
        names,
        [
            "project-1",
            "shell-3",
            "shell-1",
            "shell-2",
            "project-2",
            "shell-4"
        ]
    );
    sat.send_keys(0, &[MOVE_DOWN, MOVE_DOWN, MOVE_DOWN]);
    assert_eq!(layout(&sat), [vec![1, 2, 3], vec![4]]);
    // A shell never leaves its project, and the only shell stays.
    sat.show_shell(4);
    sat.send_keys(0, &[MOVE_UP, MOVE_DOWN]);
    assert_eq!(layout(&sat), [vec![1, 2, 3], vec![4]]);
    let rows = sat.sidebar_rows();
    assert_eq!(rows.iter().filter(|r| r.selected).count(), 1);
}

#[test]
fn hostile_arguments_are_refused() {
    let sat = Sat::start("hostile");
    // No dialog: Alert is empty, AlertRespond fails.
    assert!(sat.alert().is_none());
    for response in ["cancel", "", "close", "quit", "\u{202e}", "CANCEL"] {
        let err = sat.try_alert_respond(response).expect_err(response);
        assert_eq!(remote(&err), "org.freedesktop.DBus.Error.InvalidArgs");
    }
    // Unknown shells.
    for id in [0, 2, 99, u64::MAX] {
        let err = sat.try_close_shell(id).expect_err("unknown shell");
        assert_eq!(remote(&err), "net.senko.Sat.Error.UnknownShell", "{id}");
    }
    // Wrong argument types.
    let err = sat
        .call("CloseShell", Some(&("1",).to_variant()), WAIT)
        .expect_err("wrong type");
    assert_eq!(remote(&err), "org.freedesktop.DBus.Error.InvalidArgs");
    let err = sat
        .call("AlertRespond", Some(&(1u64,).to_variant()), WAIT)
        .expect_err("wrong type");
    assert_eq!(remote(&err), "org.freedesktop.DBus.Error.InvalidArgs");
    let err = sat
        .call("LiveObjects", Some(&(1u64,).to_variant()), WAIT)
        .expect_err("LiveObjects takes no argument");
    assert_eq!(remote(&err), "org.freedesktop.DBus.Error.InvalidArgs");
    assert_eq!(sat.live_objects(), (1, 1, 1));
    // Shell ID 0 takes only window keys, and nothing runs when one is not.
    for keys in [
        &["a"][..],
        &["<Control>c"],
        &["Return"],
        &["<Control><Shift>c"],
        &["no-such-key"],
        &[""],
        &[NEW, "a"],
    ] {
        let err = sat.try_send_keys(0, keys).expect_err("not a window key");
        assert_eq!(
            remote(&err),
            "org.freedesktop.DBus.Error.InvalidArgs",
            "{keys:?}"
        );
    }
    assert_eq!(sat.shells(), [SHELL]);
    // Plain keys with the same base keys still reach the program.
    sat.send_keys(SHELL, &["<Alt><Control><Shift>w", "<Super><Control>t"]);
    assert_eq!(sat.shells(), [SHELL]);
    assert!(sat.alert().is_none());
}
