//! A project's command (M10; docs/adr/0014-sidebar-and-shells.md, addendum
//! "The end of a command"; ADR 0007, addendum "project command"): new tabs
//! run it instead of the shell, the edit dialog changes it, closing asks,
//! and a command that ends soon after its start shows a notice. All
//! commands are local (no network).

mod support;

use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use support::{
    Alert, DIALOG_CANCEL, DIALOG_COMMAND, DIALOG_NAME, DIALOG_SAVE, HomeFile, STATE_FILE, Sat,
    WAIT, click_new_project, expect_cwd, wait_gone,
    xtest::{Xtest, keysym},
};

/// The state file text for project 1, "Work", in `/usr` with `command` (which
/// must need no JSON escapes other than those of `{:?}`).
fn state(command: &str) -> String {
    format!(
        r#"{{"version":1,"projects":[{{"id":1,"name":"Work","dir":"/usr","command":{command:?}}}]}}"#
    )
}

/// Starts sat with project 1 that has `command`, without a tab.
fn start(name: &str, command: &str) -> Sat {
    let state = state(command);
    let files: [HomeFile<'_>; 2] = [
        (STATE_FILE, state.as_bytes()),
        (
            ".bashrc",
            b"alias greet='echo hello-from-alias'\nPS1='prompt$ '\n",
        ),
    ];
    Sat::start_with_files(name, &files)
}

fn label_of(sat: &Sat, shell: u64) -> String {
    sat.row_label(&format!("shell-{shell}"))
}

/// Waits for the notice about `command` and checks its form; `how` is the
/// end of its text.
fn wait_notice(sat: &Sat, command: &str, how: &str) -> Alert {
    let alert = sat.wait_for("the notice", Sat::alert, |a| {
        a.as_ref().is_some_and(|a| a.heading == "Command ended")
    });
    let alert = alert.expect("a notice");
    assert_eq!(alert.responses, ["close"]);
    let start = format!("The process\n\"{command}\"\nended in ");
    let rest = alert
        .body
        .strip_prefix(&start)
        .unwrap_or_else(|| panic!("{alert:?}"));
    let (seconds, end) = rest.split_once(" s ").expect("a time in seconds");
    let seconds: f64 = seconds.parse().expect("a number of seconds");
    assert!((0.0..=5.0).contains(&seconds), "{alert:?}");
    assert_eq!(end, how, "{alert:?}");
    alert
}

fn expect_all_free(sat: &Sat) {
    sat.wait_for("no dialog object", Sat::live_dialogs, |&n| n == 0);
    sat.wait_for("no terminal", Sat::live_objects, |&o| o == (0, 0, 0));
    sat.wait_for("no child process", Sat::child_processes, Vec::is_empty);
}

#[test]
fn every_new_tab_runs_the_command() {
    let command = "greet && pwd && cat -vT";
    let sat = start("command-tabs", command);
    let x = Xtest::connect(&sat);
    x.focus_window();
    // The "+" button, the new-shell key and the palette.
    sat.activate_widget("new-shell-1");
    sat.wait_for("the first tab", Sat::shells, |s| s.len() == 1);
    sat.send_keys(0, &["<Ctrl><Shift>t"]);
    sat.wait_for("the second tab", Sat::shells, |s| s.len() == 2);
    x.key(&[keysym::CONTROL_L, keysym::SHIFT_L], keysym::O);
    sat.wait_palette(true);
    // The search field takes the focus when the palette is mapped.
    sat.wait_focus("palette-text");
    x.key(&[], keysym::RETURN);
    let shells = sat.wait_for("the third tab", Sat::shells, |s| s.len() == 3);
    for &shell in &shells {
        // The alias of ~/.bashrc works, and the project's directory is the
        // working directory.
        sat.expect_text(shell, "hello-from-alias", WAIT);
        sat.expect_text(shell, "/usr", WAIT);
        assert!(!sat.screen_text(shell).contains("prompt$"));
        // The row shows the command until the program sets a title.
        assert_eq!(label_of(&sat, shell), command);
    }
    // The program gets the input, and its title replaces the label.
    let first = shells[0];
    sat.send_text(first, "typed\t\n");
    sat.expect_text(first, "typed^I", WAIT);
    sat.feed_output(first, b"\x1b]2;a title\x07");
    sat.wait_for("the title", |sat| label_of(sat, first), |l| l == "a title");
}

#[test]
fn the_dialog_sets_changes_and_clears_the_command() {
    let sat = start("command-dialog", "");
    let open = |sat: &Sat| {
        sat.activate_widget("edit-project-1");
        sat.wait_widget(DIALOG_SAVE);
    };
    let save = |sat: &Sat| {
        sat.activate_widget(DIALOG_SAVE);
        sat.wait_no_widget(DIALOG_SAVE);
    };
    // Without a command: the shell, as before.
    let plain = sat.new_shell(1);
    sat.expect_text(plain, "prompt$", WAIT);
    open(&sat);
    assert_eq!(sat.widget_state(DIALOG_COMMAND).text, "");
    for bad in ["a\nb", "a\tb", "\u{202e}x", &"x".repeat(4097)] {
        sat.set_widget_text(DIALOG_COMMAND, bad);
        assert!(!sat.widget_state(DIALOG_SAVE).sensitive, "{bad:?}");
    }
    sat.set_widget_text(DIALOG_COMMAND, "  echo \"it's\" $((6*7)); cat  ");
    assert!(sat.widget_state(DIALOG_SAVE).sensitive);
    save(&sat);
    let text = sat.state_text();
    assert!(
        text.contains(r#""command": "echo \"it's\" $((6*7)); cat""#),
        "{text}"
    );
    // The open tab keeps its shell; a new one runs the command.
    sat.run_marked(plain, "", "still-a-shell");
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "it's 42", WAIT);
    // Cancel discards; the dialog shows the stored command.
    open(&sat);
    assert_eq!(
        sat.widget_state(DIALOG_COMMAND).text,
        "echo \"it's\" $((6*7)); cat"
    );
    sat.set_widget_text(DIALOG_COMMAND, "false");
    sat.activate_widget(DIALOG_CANCEL);
    sat.wait_no_widget(DIALOG_SAVE);
    assert_eq!(sat.state_text(), text);
    // Spaces only: no command, the shell again, no field in the file.
    open(&sat);
    sat.set_widget_text(DIALOG_COMMAND, "   ");
    save(&sat);
    assert!(
        !sat.state_text().contains("command"),
        "{}",
        sat.state_text()
    );
    let plain = sat.new_shell(1);
    sat.expect_text(plain, "prompt$", WAIT);
    // The tab that still runs the old command stays a command tab.
    // (bash has replaced itself with cat by the time that cat reads.)
    sat.send_text(shell, "x\n");
    sat.expect_text(shell, "x\nx", WAIT);
    sat.close_shell(shell);
    assert_eq!(sat.wait_alert().heading, "cat is running");
    sat.alert_respond("cancel");
    assert!(sat.shells().contains(&shell));
}

#[test]
fn the_first_tab_of_a_new_project_runs_the_command_of_the_dialog() {
    let sat = Sat::start_empty("command-new");
    click_new_project(&sat);
    sat.set_widget_text(DIALOG_NAME, "Files");
    sat.set_widget_text(DIALOG_COMMAND, "echo started; cat");
    sat.activate_widget(DIALOG_SAVE);
    sat.wait_no_widget(DIALOG_SAVE);
    let shells = sat.wait_for("the first tab", Sat::shells, |s| !s.is_empty());
    sat.expect_text(shells[0], "started", WAIT);
    sat.wait_for("the tab shown with the focus", Sat::visible_shell, |&v| {
        v == (shells[0], true)
    });
    // The other project has no command: a shell.
    let plain = sat.new_shell(1);
    sat.expect_text(plain, "$", WAIT);
    expect_cwd(&sat, plain, sat.home(), "plain");
}

#[test]
fn a_command_that_ends_soon_shows_a_notice_over_its_output() {
    let command = "echo connection refused; exit 255";
    let sat = start("command-notice", command);
    let shell = sat.new_shell(1);
    wait_notice(&sat, command, "with exit code 255.");
    // The tab and its output stay until the notice is closed.
    assert_eq!(sat.shells(), [shell]);
    assert!(sat.screen_text(shell).contains("connection refused"));
    assert_eq!(sat.visible_shell().0, shell);
    sat.wait_frames(3);
    sat.alert_respond("close");
    wait_gone(&sat, shell);
    assert!(sat.alert().is_none());
    assert_eq!(sat.visible_shell(), (0, false));
    expect_all_free(&sat);
}

/// Shell script text that waits until the test calls [`go`].
const UNTIL_GO: &str = "until [ -e ~/go ]; do sleep 0.05; done";

/// Ends the wait of [`UNTIL_GO`].
fn go(sat: &Sat) {
    std::fs::write(sat.home().join("go"), b"").expect("create the file");
}

/// Opens a tab with a plain shell in a new project, and shows it.
fn show_plain_tab(sat: &Sat) -> u64 {
    let (_, shell) = sat.new_project();
    sat.expect_text(shell, "$", WAIT);
    assert_eq!(sat.visible_shell().0, shell);
    shell
}

#[test]
fn the_notice_shows_the_tab_that_it_is_about() {
    let command = format!("echo ready; {UNTIL_GO}; echo refused; exit 3");
    let sat = start("command-hidden", &command);
    let x = Xtest::connect(&sat);
    x.focus_window();
    let first = sat.new_shell(1);
    let second = sat.new_shell(1);
    for shell in [first, second] {
        sat.expect_text(shell, "ready", WAIT);
    }
    let plain = show_plain_tab(&sat);
    go(&sat);
    // Both commands end while another tab is in the pane. Each notice has
    // its own tab behind it.
    let mut about = Vec::new();
    for _ in 0..2 {
        wait_notice(&sat, &command, "with exit code 3.");
        let shown = sat.visible_shell().0;
        assert!(sat.screen_text(shown).contains("refused"), "tab {shown}");
        // A real key: after `AlertRespond` the focus is on a sidebar row.
        // Again until it works: the notice takes no keys at first, and the
        // focus can still be on the button of the notice before it.
        sat.wait_for(
            "Return to close the notice",
            |sat| {
                x.key(&[], keysym::RETURN);
                sat.wait_frames(3);
                sat.shells().contains(&shown)
            },
            |&open| !open,
        );
        about.push(shown);
    }
    about.sort_unstable();
    assert_eq!(about, [first, second]);
    // Then the user is back where they were.
    sat.wait_for(
        "the tab from before with the focus",
        Sat::visible_shell,
        |&v| v == (plain, true),
    );
    // It stays there after the close animation.
    sat.wait_for("no dialog object", Sat::live_dialogs, |&n| n == 0);
    assert_eq!(sat.visible_shell(), (plain, true));
    sat.run_marked(plain, "", "back");
}

#[test]
fn keys_that_the_user_types_in_another_tab_do_not_close_the_notice() {
    let command = format!("echo ready; {UNTIL_GO}; echo refused; exit 3");
    let sat = start("command-typing", &command);
    let x = Xtest::connect(&sat);
    x.focus_window();
    let hidden = sat.new_shell(1);
    sat.expect_text(hidden, "ready", WAIT);
    let plain = show_plain_tab(&sat);
    let start = Instant::now();
    go(&sat);
    wait_notice(&sat, &command, "with exit code 3.");
    for key in [keysym::RETURN, keysym::SPACE, keysym::ESCAPE] {
        x.key(&[], key);
    }
    sat.wait_frames(3);
    let shown = sat.alert().is_some();
    // On a very slow machine the notice took keys again by now.
    if start.elapsed() < Duration::from_millis(900) {
        assert!(shown, "a key closed the notice");
    }
    if shown {
        // A moment later the button has the focus and takes keys.
        sat.wait_focus("GtkButton");
        x.key(&[], keysym::RETURN);
    }
    wait_gone(&sat, hidden);
    assert_eq!(sat.visible_shell(), (plain, true));
}

#[test]
fn a_notice_that_follows_another_ignores_input_at_first() {
    let command = format!("echo ready; {UNTIL_GO}; echo refused; exit 3");
    let sat = start("command-follows", &command);
    let x = Xtest::connect(&sat);
    x.focus_window();
    let shells = [sat.new_shell(1), sat.new_shell(1)];
    for shell in shells {
        sat.expect_text(shell, "ready", WAIT);
    }
    // One command ends in the tab in the pane, one behind it, in any
    // order. The second notice opens when the first one closes, over the
    // tab that is in the pane then.
    go(&sat);
    wait_notice(&sat, &command, "with exit code 3.");
    sat.wait_for("the ends", Sat::child_processes, Vec::is_empty);
    let first = sat.visible_shell().0;
    let pressed = Cell::new(Instant::now());
    sat.wait_for(
        "Return to close the first notice",
        |sat| {
            pressed.set(Instant::now());
            x.key(&[], keysym::RETURN);
            sat.wait_frames(3);
            sat.shells()
        },
        |open| !open.contains(&first),
    );
    // As a double press of the key.
    x.key(&[], keysym::RETURN);
    sat.wait_frames(3);
    let open = sat.shells().len();
    if pressed.get().elapsed() < Duration::from_millis(900) {
        assert_eq!(open, 1, "the key closed the second notice");
    }
    // Then Escape closes it, as every dialog.
    sat.wait_for(
        "Escape to close the second notice",
        |sat| {
            x.key(&[], keysym::ESCAPE);
            sat.wait_frames(3);
            sat.shells()
        },
        Vec::is_empty,
    );
    expect_all_free(&sat);
}

#[test]
fn a_notice_comes_after_the_tab_that_the_palette_opens() {
    // Without animations a dialog reports its end while it closes.
    let command = format!("echo ready; {UNTIL_GO}; echo refused; exit 3");
    let state = format!(
        r#"{{"version":1,"projects":[{{"id":1,"name":"Work","dir":"/usr","command":{command:?}}},{{"id":2,"name":"Plain","dir":"/usr"}}]}}"#
    );
    let files: [HomeFile<'_>; 2] = [
        (STATE_FILE, state.as_bytes()),
        (
            ".config/gtk-4.0/settings.ini",
            b"[Settings]\ngtk-enable-animations=false\n",
        ),
    ];
    let sat = Sat::start_with_files("command-palette", &files);
    let x = Xtest::connect(&sat);
    x.focus_window();
    let hidden = sat.new_shell(1);
    sat.expect_text(hidden, "ready", WAIT);
    let before = sat.new_shell(2);
    sat.expect_text(before, "$", WAIT);
    x.key(&[keysym::CONTROL_L, keysym::SHIFT_L], keysym::O);
    sat.wait_palette(true);
    sat.wait_focus("palette-text");
    go(&sat);
    sat.wait_for("the end", Sat::child_processes, |c| c.len() == 1);
    sat.wait_frames(3);
    assert!(sat.alert().is_none());
    x.key(&[], keysym::DOWN);
    sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(1));
    x.key(&[], keysym::RETURN);
    let shells = sat.wait_for("the new tab", Sat::shells, |s| s.len() == 3);
    let new = *shells
        .iter()
        .find(|&&s| s != hidden && s != before)
        .expect("the new tab");
    wait_notice(&sat, &command, "with exit code 3.");
    assert_eq!(sat.visible_shell().0, hidden);
    sat.wait_focus("GtkButton");
    x.key(&[], keysym::RETURN);
    wait_gone(&sat, hidden);
    assert_eq!(sat.visible_shell(), (new, true));
}

#[test]
fn a_command_does_not_start_when_the_directory_is_gone() {
    let state = r#"{"version":1,"projects":[{"id":1,"name":"Disk","dir":"/nonexistent/<disk>","command":"echo ran; cat"},{"id":2,"name":"Plain","dir":"/nonexistent/disk"}]}"#;
    let sat = Sat::start_with_files("command-no-dir", &[(STATE_FILE, state.as_bytes())]);
    let error = sat.try_new_shell(1).expect_err("no tab");
    assert!(error.message().contains("/nonexistent/<disk>"), "{error}");
    assert_eq!(sat.shells(), [] as [u64; 0]);
    // The user sees why.
    let want = "Command not started, no such directory: /nonexistent/<disk>";
    sat.wait_for(
        "the message in the window",
        Sat::notification,
        |(_, visible)| visible.iter().any(|t| t == want),
    );
    // A plain shell starts in the home directory, as before.
    let plain = sat.new_shell(2);
    sat.expect_text(plain, "$", WAIT);
    expect_cwd(&sat, plain, sat.home(), "plain");
}

#[test]
fn a_shell_at_the_end_of_a_list_does_not_get_the_mouse_of_an_earlier_program() {
    // As `ssh host; bash` when the connection drops.
    let command = format!(
        "sh -c 'printf \"\\033[?1000h\\033[?1006h\\033]7501;state=blocked\\a\"; \
         echo first; {UNTIL_GO}'; bash --norc"
    );
    let sat = start("command-stale", &command);
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "first", WAIT);
    sat.wait_pointer_shape(shell, "default");
    show_plain_tab(&sat);
    sat.wait_activity(shell, "needs-you");
    go(&sat);
    sat.expect_text(shell, "$", WAIT);
    sat.wait_for(
        "the end of needs-you",
        |sat| sat.shell_activity(shell),
        |now| now != "needs-you",
    );
    sat.show_shell(shell);
    sat.wait_pointer_shape(shell, "text");
}

#[test]
fn the_last_program_of_a_list_keeps_the_mouse() {
    // bash runs the first program as a job and replaces itself with the
    // last one: that is not the end of a program at a prompt.
    let command = format!(
        "sh -c 'echo first; {UNTIL_GO}' && \
         sh -c 'printf \"\\033[?1000h\\033[?1006h\"; echo second; exec cat'"
    );
    let sat = start("command-mouse", &command);
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "first", WAIT);
    go(&sat);
    sat.expect_text(shell, "second", WAIT);
    sat.mouse_click(shell, 2, 3, 1, 1);
    sat.expect_text(shell, "^[[<0;", WAIT);
}

#[test]
fn a_hidden_command_is_done_only_when_a_nested_shell_is_at_its_prompt() {
    // A list: its second program still runs, so it is not done.
    let command = format!("sh -c 'echo first; {UNTIL_GO}'; sh -c 'echo second; exec cat'");
    let sat = start("command-done", &command);
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "first", WAIT);
    show_plain_tab(&sat);
    go(&sat);
    sat.expect_text(shell, "second", WAIT);
    sat.wait_activity(shell, "working");
    let after = sat.wait_for(
        "the end of working",
        |sat| sat.shell_activity(shell),
        |now| now != "working",
    );
    assert_eq!(after, "");

    // A command that is a shell itself: as in a plain shell.
    let sat = start("command-nested", "true && bash --norc");
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "$", WAIT);
    sat.send_text(shell, &format!("sh -c 'echo ru\"\"n; {UNTIL_GO}'\n"));
    sat.expect_text(shell, "\nrun", WAIT);
    show_plain_tab(&sat);
    go(&sat);
    sat.wait_activity(shell, "done");
    // Its prompt is idle, but it is the project's command: a close asks.
    sat.close_shell(shell);
    assert_eq!(sat.wait_alert().heading, "bash is running");
}

#[test]
fn a_command_can_be_a_full_screen_program() {
    let command = "vim -u NONE -i NONE";
    let sat = start("command-vim", command);
    let shell = sat.new_shell(1);
    // vim marks the lines after the end of the file.
    sat.expect_text(shell, "\n~\n~\n", WAIT);
    sat.send_text(shell, "ihello from vim\x1b");
    sat.expect_text(shell, "hello from vim", WAIT);
    sat.send_text(shell, ":q!\r");
    // It ends the tab: with a notice only when it was fast.
    sat.wait_for(
        "the end of vim",
        |sat| (sat.child_processes(), sat.alert()),
        |(children, _)| children.is_empty(),
    );
    sat.wait_frames(3);
    if sat.alert().is_some() {
        wait_notice(&sat, command, "with exit code 0.");
        sat.alert_respond("close");
    }
    wait_gone(&sat, shell);
}

#[test]
fn the_notice_names_exit_code_0_and_signals_too() {
    let sat = start("command-codes", "true");
    let shell = sat.new_shell(1);
    wait_notice(&sat, "true", "with exit code 0.");
    sat.alert_respond("close");
    wait_gone(&sat, shell);

    let killed = start("command-killed", "kill -KILL $$");
    let x = Xtest::connect(&killed);
    x.focus_window();
    let shell = killed.new_shell(1);
    wait_notice(&killed, "kill -KILL $$", "by signal 9.");
    // Return closes the notice (its only button is the default).
    // The focus is on nothing until the notice is mapped, then on its
    // button.
    killed.wait_focus("GtkButton");
    x.key(&[], keysym::RETURN);
    wait_gone(&killed, shell);
    expect_all_free(&killed);

    // A program that closes its terminal and goes on: the end of the tab
    // does not wait for its exit.
    let command = "exec sleep 30 </dev/null >/dev/null 2>&1";
    let detached = start("command-detached", command);
    let shell = detached.new_shell(1);
    wait_notice(&detached, command, "with an unknown exit code.");
    detached.alert_respond("close");
    wait_gone(&detached, shell);
    expect_all_free(&detached);
}

#[test]
fn a_command_that_ran_for_five_seconds_closes_its_tab_without_a_notice() {
    let sat = start("command-long", "sleep 5.2; exit 1");
    let start = Instant::now();
    let shell = sat.new_shell(1);
    while sat.shells() == [shell] {
        assert!(sat.alert().is_none(), "{:?}", sat.alert());
        assert!(start.elapsed() < WAIT, "the tab did not close");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(start.elapsed() >= Duration::from_secs(5));
    sat.wait_frames(3);
    assert!(sat.alert().is_none(), "{:?}", sat.alert());
    expect_all_free(&sat);
}

#[test]
fn closing_a_tab_with_a_command_asks_first() {
    let sat = start("command-close", "echo ready; cat");
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "ready", WAIT);
    // bash has replaced itself with cat by the time that cat reads.
    sat.send_text(shell, "x\n");
    sat.expect_text(shell, "x\nx", WAIT);
    sat.activate_widget(&format!("close-shell-{shell}"));
    let alert = sat.wait_alert();
    assert_eq!(alert.heading, "cat is running");
    assert_eq!(alert.responses, ["cancel", "close"]);
    sat.alert_respond("cancel");
    assert_eq!(sat.shells(), [shell]);
    sat.send_keys(0, &["<Ctrl><Shift>w"]);
    sat.wait_alert();
    sat.alert_respond("close");
    wait_gone(&sat, shell);
    // The user closed it: no notice, although it ran for a short time.
    expect_all_free(&sat);
    sat.wait_frames(3);
    assert!(sat.alert().is_none(), "{:?}", sat.alert());
}

#[test]
fn the_notice_replaces_the_close_question_of_its_tab() {
    let command = format!("echo ready; {UNTIL_GO}; exit 4");
    let command = command.as_str();
    let sat = start("command-question", command);
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "ready", WAIT);
    sat.close_shell(shell);
    let alert = sat.wait_alert();
    assert!(alert.heading.ends_with(" is running"), "{alert:?}");
    go(&sat);
    wait_notice(&sat, command, "with exit code 4.");
    // The question closed with its Cancel response; the notice stays.
    sat.wait_frames(3);
    assert_eq!(sat.shells(), [shell]);
    wait_notice(&sat, command, "with exit code 4.");
    sat.alert_respond("close");
    wait_gone(&sat, shell);
    expect_all_free(&sat);
}

#[test]
fn notices_wait_for_an_open_dialog_and_for_each_other() {
    let sat = start("command-queue", "exit 9");
    let ended = |sat: &Sat| {
        sat.wait_for("the ends", Sat::child_processes, Vec::is_empty);
        sat.wait_frames(3);
    };
    // Behind the edit dialog.
    sat.activate_widget("edit-project-1");
    sat.wait_widget(DIALOG_SAVE);
    let a = sat.new_shell(1);
    let b = sat.new_shell(1);
    let closed = sat.new_shell(1);
    ended(&sat);
    assert!(sat.alert().is_none(), "{:?}", sat.alert());
    assert_eq!(sat.shells(), [a, b, closed]);
    // A tab that is closed in the meantime needs no question (its command
    // has ended) and gets no notice.
    sat.close_shell(closed);
    wait_gone(&sat, closed);
    sat.activate_widget(DIALOG_CANCEL);
    sat.wait_no_widget(DIALOG_SAVE);
    wait_notice(&sat, "exit 9", "with exit code 9.");
    sat.alert_respond("close");
    wait_gone(&sat, a);
    wait_notice(&sat, "exit 9", "with exit code 9.");
    assert_eq!(sat.shells(), [b]);
    sat.alert_respond("close");
    wait_gone(&sat, b);
    assert!(sat.alert().is_none());
    // Behind the palette.
    sat.send_keys(0, &["<Ctrl><Shift>o"]);
    sat.wait_palette(true);
    let c = sat.new_shell(1);
    ended(&sat);
    assert!(sat.alert().is_none(), "{:?}", sat.alert());
    sat.send_keys(0, &["<Ctrl><Shift>o"]);
    sat.wait_palette(false);
    wait_notice(&sat, "exit 9", "with exit code 9.");
    sat.alert_respond("close");
    wait_gone(&sat, c);
    expect_all_free(&sat);
}

#[test]
fn a_plain_shell_that_ends_soon_shows_no_notice() {
    let sat = start("command-none", "");
    let shell = sat.new_shell(1);
    sat.expect_text(shell, "prompt$", WAIT);
    sat.send_text(shell, "exit 3\n");
    wait_gone(&sat, shell);
    sat.wait_frames(3);
    assert!(sat.alert().is_none(), "{:?}", sat.alert());
}
