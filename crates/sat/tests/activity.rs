//! Activity states on the sidebar rows (M3 works items 1, 2, 3, 5 and 6;
//! docs/adr/0017-activity-states.md). A hidden shell's row shows the state;
//! `ShellActivity` returns what the row shows. The state machine itself is
//! tested in `crates/sat-term`; these tests check the wiring with real
//! shells: signals from programs, visibility, the focus reports and the
//! timers. Real time passes only where a rule needs it (the 5 s output
//! window, the 1 s debounce, the 15 s progress timeout, a 6 s wait that
//! shows that a record or a progress report outlives the output window).

mod support;

use std::time::{Duration, Instant};

use gtk::glib::prelude::*;
use support::{CLEAR, SHELL, Sat, WAIT, fixtures, sleep_until, xtest::Xtest};

/// Opens shell 2: it is shown, shell 1 is hidden. Returns its ID.
fn hide_first(sat: &Sat) -> u64 {
    let second = sat.new_shell(1);
    assert_eq!(sat.visible_shell().0, second);
    second
}

#[test]
fn a_bell_and_a_notification_need_you_until_the_shell_is_shown() {
    let sat = Sat::start_at_prompt("act-needs");
    let second = hide_first(&sat);
    sat.send_text(SHELL, "printf '\\a'; echo bell-$((40+2))\n");
    sat.wait_activity(SHELL, "needs-you");
    sat.show_shell(SHELL);
    assert_eq!(sat.shell_activity(SHELL), "", "a shown shell shows nothing");
    // The mark does not come back when the shell is hidden again.
    sat.show_shell(second);
    assert_ne!(sat.shell_activity(SHELL), "needs-you");
    // OSC 777 notification.
    sat.send_text(SHELL, "printf '\\033]777;notify;Title;Body\\033\\\\'\n");
    sat.wait_activity(SHELL, "needs-you");
    sat.show_shell(SHELL);
    assert_eq!(sat.shell_activity(SHELL), "");
    // OSC 9 notification while the shell is visible: no mark after a hide.
    sat.send_text(SHELL, "printf '\\033]9;hello\\007'; echo osc9-$((40+2))\n");
    sat.expect_text(SHELL, "osc9-42", WAIT);
    sat.show_shell(second);
    assert_ne!(sat.shell_activity(SHELL), "needs-you");
}

#[test]
fn program_status_records_show_while_the_program_runs() {
    let sat = Sat::start_at_prompt("act-7501");
    sat.start_emitter(SHELL);
    sat.emit(SHELL, "\\e]7501;state=working\\a");
    // The visible row shows nothing.
    assert_eq!(sat.shell_activity(SHELL), "");
    // Let the output window pass: only the record can show working now.
    std::thread::sleep(Duration::from_secs(6));
    let second = hide_first(&sat);
    assert_eq!(
        sat.shell_activity(SHELL),
        "working",
        "a working shell shows working at once"
    );
    sat.emit(SHELL, "\\e]7501;state=blocked\\a");
    sat.wait_activity(SHELL, "needs-you");
    sat.emit(SHELL, "\\e]7501;state=working\\a");
    sat.wait_activity(SHELL, "working");
    sat.emit(SHELL, "\\e]7501;state=error\\a");
    sat.wait_activity(SHELL, "error");
    sat.emit(SHELL, "\\e]7501;state=done\\a");
    sat.wait_activity(SHELL, "done");
    // A done record is seen when the shell is shown.
    sat.show_shell(SHELL);
    assert_eq!(sat.shell_activity(SHELL), "");
    sat.show_shell(second);
    assert_ne!(sat.shell_activity(SHELL), "done");
    // A blocked record ends with the program.
    sat.emit(SHELL, "\\e]7501;state=blocked\\a");
    sat.wait_activity(SHELL, "needs-you");
    sat.send_text(SHELL, "\x04");
    // The program ended while the shell was hidden: done, after 1 s.
    sat.wait_activity(SHELL, "done");
}

#[test]
fn progress_reports_work_and_fail() {
    let sat = Sat::start_at_prompt("act-progress");
    let _second = hide_first(&sat);
    sat.send_text(SHELL, "printf '\\033]9;4;3\\007'\n");
    sat.wait_activity(SHELL, "working");
    // Still working after the output window: the report is active.
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(sat.shell_activity(SHELL), "working");
    // State 2: error. It replaces working until a new active report.
    sat.send_text(SHELL, "printf '\\033]9;4;2;0\\007'\n");
    sat.wait_activity(SHELL, "error");
    sat.send_text(SHELL, "printf '\\033]9;4;1;40\\007'\n");
    sat.wait_activity(SHELL, "working");
}

#[test]
fn output_in_a_hidden_shell_is_working_for_five_seconds() {
    let sat = Sat::start_at_prompt("act-output");
    let _second = hide_first(&sat);
    sat.wait_activity(SHELL, "");
    sat.send_text(SHELL, "echo out-$((40+2))\n");
    sat.wait_activity(SHELL, "working");
    let since = Instant::now();
    sat.wait_activity(SHELL, "");
    let took = since.elapsed();
    assert!(
        took > Duration::from_millis(3000) && took < Duration::from_millis(9000),
        "working lasted {took:?} after it was first seen"
    );
}

#[test]
fn a_command_that_ends_while_hidden_is_done_after_the_debounce() {
    let sat = Sat::start_at_prompt("act-done");
    // The marker has no line break: the terminal driver can hand over the
    // text and the "\r\n" of `echo` separately, and a line break read
    // after the switch would count as output of the hidden shell. `head`
    // waits for a line that the test sends, so the command ends while the
    // shell is hidden however long the switch takes.
    sat.send_text(SHELL, "printf 'go-%s ' 42; head -n1 >/dev/null\n");
    sat.expect_text(SHELL, "go-42", WAIT);
    let second = hide_first(&sat);
    // The command runs and prints nothing: no state. Its output and the
    // echo of the command came before the switch and do not count.
    assert_eq!(sat.shell_activity(SHELL), "");
    // Not done while it runs, also after the debounce has passed.
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(sat.shell_activity(SHELL), "");
    sat.send_text(SHELL, "go\n");
    sat.wait_activity(SHELL, "done");
    sat.show_shell(SHELL);
    assert_eq!(sat.shell_activity(SHELL), "");
    sat.show_shell(second);
    assert_ne!(sat.shell_activity(SHELL), "done");
}

#[test]
fn a_command_that_ended_while_visible_is_not_done() {
    let sat = Sat::start_at_prompt("act-visible-end");
    // The program prints while it runs, so the tracker sees it running;
    // it ends while the shell is visible. (The observation just before a
    // hide covers an end that no output followed; that race is tested in
    // sat-term's unit tests.)
    sat.run_marked(SHELL, "sh -c 'echo started; sleep 1'", "end");
    let _second = hide_first(&sat);
    // Let the debounce pass.
    std::thread::sleep(Duration::from_millis(1500));
    assert_ne!(sat.shell_activity(SHELL), "done");
    sat.wait_activity(SHELL, "");
}

/// The `~/.bashrc` line that docs/config.md gives for exit codes.
const EXIT_CODE_HOOK: &str =
    r#"PROMPT_COMMAND=('printf "\e]133;D;%s\a" "$?"' "${PROMPT_COMMAND[@]}")"#;

#[test]
fn a_failed_command_in_a_hidden_shell_is_an_error() {
    let sat = Sat::start_at_prompt("act-exit-code");
    // A hook that another tool added before: it must still see `$?`.
    sat.send_text(SHELL, "PROMPT_COMMAND=('echo status-$?')\n");
    sat.send_text(SHELL, &format!("{EXIT_CODE_HOOK}; echo hook-$((40+2))\n"));
    sat.expect_text(SHELL, "hook-42", WAIT);
    // As a user does: start the command, then switch away. `head` waits
    // for a line that the test sends after the switch, so the command
    // ends while the shell is hidden however long the switch takes (a
    // fixed sleep was too short under load). The marker has no line
    // break (see a_command_that_ends_while_hidden_is_done_after_the_debounce).
    sat.send_text(SHELL, "printf 'fail-%s ' 42; head -n1 >/dev/null; false\n");
    sat.expect_text(SHELL, "fail-42", WAIT);
    let second = hide_first(&sat);
    assert_eq!(sat.shell_activity(SHELL), "");
    sat.send_text(SHELL, "go\n");
    sat.wait_activity(SHELL, "error");
    sat.expect_text(SHELL, "status-1", WAIT);
    // Seen once, the error is gone.
    sat.show_shell(SHELL);
    assert_eq!(sat.shell_activity(SHELL), "");
    // A command that succeeds is done, not an error (an error would rank
    // above done and stay).
    sat.send_text(SHELL, "printf 'pass-%s ' 42; head -n1 >/dev/null; true\n");
    sat.expect_text(SHELL, "pass-42", WAIT);
    sat.show_shell(second);
    sat.send_text(SHELL, "go\n");
    sat.wait_activity(SHELL, "done");
}

#[test]
fn needs_you_wins_over_working() {
    let sat = Sat::start_at_prompt("act-priority");
    sat.start_emitter(SHELL);
    let second = hide_first(&sat);
    sat.emit(SHELL, "\\e]7501;state=working\\a");
    sat.wait_activity(SHELL, "working");
    sat.emit(SHELL, "\\a");
    sat.wait_activity(SHELL, "needs-you");
    sat.show_shell(SHELL);
    assert_eq!(sat.shell_activity(SHELL), "");
    // The mark is cleared, the working record is not.
    sat.show_shell(second);
    sat.wait_activity(SHELL, "working");
}

#[test]
fn an_unknown_shell_is_an_error() {
    let sat = Sat::start_at_prompt("act-unknown");
    let err = sat
        .call(
            "ShellActivity",
            Some(&(99u64,).to_variant()),
            Duration::from_secs(5),
        )
        .expect_err("no shell 99");
    assert_eq!(support::remote(&err), "net.senko.Sat.Error.UnknownShell");
}

#[test]
fn hidden_shells_get_focus_out_and_focus_in_reports() {
    let sat = Sat::start_cat("act-focus");
    sat.feed_output(SHELL, b"\x1b[?1004h");
    let second = hide_first(&sat);
    // Switching away: the shell had the focus and loses it.
    sat.expect_text(SHELL, "^[[O", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
    // Shown and focused again.
    sat.show_shell(SHELL);
    sat.expect_text(SHELL, "^[[I", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
    // Away again.
    sat.show_shell(second);
    sat.expect_text(SHELL, "^[[O", WAIT);
}

#[test]
fn the_visible_shell_gets_reports_when_the_window_loses_the_focus() {
    let sat = Sat::start_cat("act-window-focus");
    sat.feed_output(SHELL, b"\x1b[?1004h");
    let x = Xtest::connect(&sat);
    // No window manager: the test sets the X input focus, as a window
    // manager does when the user activates a window.
    x.focus_window();
    sat.feed_output(SHELL, CLEAR.as_bytes());
    x.focus_other_window();
    sat.expect_text(SHELL, "^[[O", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
    x.focus_window();
    sat.expect_text(SHELL, "^[[I", WAIT);
}

#[test]
fn a_progress_report_without_updates_expires_after_fifteen_seconds() {
    let sat = Sat::start_at_prompt("act-progress-expiry");
    let _second = hide_first(&sat);
    let since = Instant::now();
    // One report, then silence; the program keeps running.
    sat.send_text(SHELL, "printf '\\033]9;4;3\\007'; sleep 60\n");
    sat.wait_activity(SHELL, "working");
    sleep_until(since, Duration::from_secs(6));
    assert_eq!(
        sat.shell_activity(SHELL),
        "working",
        "after the output window"
    );
    sleep_until(since, Duration::from_secs(12));
    assert_eq!(sat.shell_activity(SHELL), "working", "before the timeout");
    // No new input: only the timer for the progress deadline can end it.
    sat.wait_activity(SHELL, "");
    let took = since.elapsed();
    assert!(
        took > Duration::from_secs(14) && took < Duration::from_secs(19),
        "the report expired after {took:?}"
    );
}

#[test]
fn a_removed_progress_report_ends_with_the_output_window() {
    let sat = Sat::start_at_prompt("act-progress-removed");
    let _second = hide_first(&sat);
    let since = Instant::now();
    sat.send_text(
        SHELL,
        "printf '\\033]9;4;3\\007'; sleep 2; printf '\\033]9;4;0\\007'; sleep 60\n",
    );
    sat.wait_activity(SHELL, "working");
    sat.wait_activity(SHELL, "");
    let took = since.elapsed();
    assert!(
        took > Duration::from_secs(5) && took < Duration::from_secs(11),
        "working ended after {took:?}, not with the output window or the removal"
    );
}

#[test]
fn a_working_record_ends_with_its_program() {
    let sat = Sat::start_at_prompt("act-record-exit");
    sat.start_emitter(SHELL);
    sat.emit(SHELL, "\\e]7501;state=working\\a");
    // Let the output window pass: only the record can show working now.
    std::thread::sleep(Duration::from_secs(6));
    let second = hide_first(&sat);
    assert_eq!(sat.shell_activity(SHELL), "working");
    sat.send_text(SHELL, "\x04");
    sat.wait_activity(SHELL, "done");
    // Done ranks above working and could hide a record that stayed. Seen
    // once, done is gone; a stale working record would show again.
    sat.show_shell(SHELL);
    sat.show_shell(second);
    sat.wait_activity(SHELL, "");
}

/// The offset of the first `needle` in `data` at or after `from`.
fn find_from(data: &[u8], from: usize, needle: &[u8]) -> usize {
    let rest = data.get(from..).unwrap_or_default();
    match rest.windows(needle.len()).position(|w| w == needle) {
        Some(p) => p + from,
        None => panic!("{} not in the fixture", String::from_utf8_lossy(needle)),
    }
}

#[test]
fn a_claude_code_session_shows_needs_you_then_done() {
    let sat = Sat::start_at_prompt("act-claude");
    let fixture = fixtures().join("pty/claude-code-trust.bin");
    let data = std::fs::read(&fixture).expect("the Claude Code fixture");
    let blocked = find_from(&data, 0, b"\x1b]7501;state=blocked");
    let blocked_end = find_from(&data, blocked, b"\x07") + 1;
    let done = find_from(&data, blocked_end, b"\x1b]7501;state=done");
    let notify = find_from(&data, done, b"\x1b]777;");
    let dir = sat.dir().to_path_buf();
    for (name, range) in [
        ("p1", 0..blocked_end),
        ("p2", blocked_end..done),
        ("p3", done..notify),
    ] {
        std::fs::write(dir.join(name), data.get(range).expect("a valid range"))
            .expect("write a part");
    }
    let _second = hide_first(&sat);
    // One foreground job (no job control in `sh -c`): the program runs
    // throughout. Sat answers the fixture's queries into the PTY; the job
    // never reads them. Working is not asserted: output alone gives it.
    let d = dir.display();
    sat.send_text(
        SHELL,
        &format!(
            "sh -c 'cat \"{d}/p1\"; sleep 3; cat \"{d}/p2\"; sleep 3; cat \"{d}/p3\"; sleep 60'\n"
        ),
    );
    sat.wait_activity(SHELL, "needs-you");
    // Part 2 clears the record: no needs-you any more.
    sat.wait_for(
        "the activity after part 2",
        |sat| sat.shell_activity(SHELL),
        |now| now != "needs-you",
    );
    // Part 3 reports done while the program still runs.
    sat.wait_activity(SHELL, "done");
}

#[test]
fn a_hidden_shell_that_exits_with_a_timer_pending_leaves_the_others_alone() {
    let sat = Sat::start_at_prompt("act-exit-timer");
    let second = hide_first(&sat);
    sat.start_emitter(second);
    sat.emit(second, "\\e]7501;state=working\\a");
    let third = sat.new_shell(1);
    sat.expect_text(third, "$", WAIT);
    let fourth = sat.new_shell(1);
    sat.expect_text(fourth, "$", WAIT);
    // Shells 1, 2 and 3 are hidden, shell 4 is shown. Shell 1 exits with
    // its output window pending. Shell 3 runs a program that prints (seen
    // running), then prints at its prompt (seen ended: the done check is
    // armed) and exits 0.5 s later, before the 1 s debounce.
    sat.send_text(SHELL, "echo bye-$((40+2)); exit\n");
    sat.send_text(
        third,
        "sh -c 'echo started; sleep 1'; echo ended; read -t 0.5; exit\n",
    );
    support::wait_gone(&sat, SHELL);
    support::wait_gone(&sat, third);
    // Let the timers that were pending fire.
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(sat.shell_activity(second), "working");
    sat.run_marked(fourth, "", "alive");
    let log = sat.log();
    for bad in ["panic", "CRITICAL"] {
        assert!(!log.contains(bad), "the log has {bad:?}:\n{log}");
    }
}

#[test]
fn hostile_streams_in_a_hidden_shell_do_not_disturb_the_others() {
    let sat = Sat::start_at_prompt("act-hostile");
    let second = hide_first(&sat);
    sat.start_emitter(second);
    sat.emit(second, "\\e]7501;state=blocked\\a");
    let third = sat.new_shell(1);
    sat.expect_text(third, "$", WAIT);
    sat.wait_activity(second, "needs-you");
    // Shells 1 and 2 are hidden; shell 3 is shown. Per-shell state is
    // separate, so this proves no panic, a valid state for the hostile
    // shell, and that sat and the other shells keep working.
    let valid = ["needs-you", "error", "done", "working", ""];
    let files = [
        "osc7501-garbage.bin",
        "osc7501-ids.bin",
        "osc9-4-garbage.bin",
        "bell-flood.bin",
    ];
    for (n, file) in files.into_iter().enumerate() {
        let path = fixtures().join("hostile/pty").join(file);
        sat.run_marked(
            SHELL,
            // A stream can end inside a string; ESC \ ends it, so that it
            // does not swallow the marker.
            &format!("cat {}; printf '\\033\\\\'", path.display()),
            &format!("hostile{n}"),
        );
        let state = sat.shell_activity(SHELL);
        assert!(valid.contains(&state.as_str()), "{file}: state {state:?}");
        assert_eq!(sat.shell_activity(second), "needs-you", "{file}");
        sat.run_marked(third, "", &format!("shown{n}"));
    }
    sat.show_shell(SHELL);
    sat.run_marked(SHELL, "", "after");
}

#[test]
fn window_focus_changes_send_no_reports_to_hidden_shells() {
    let sat = Sat::start_cat("act-window-focus-hidden");
    sat.feed_output(SHELL, b"\x1b[?1004h");
    let second = sat.new_shell(1);
    sat.send_text(
        second,
        "stty -icanon -echo -icrnl -isig; printf 'ready-%s' $((40+2)); exec cat -vT\n",
    );
    sat.expect_text(second, "ready-42", WAIT);
    sat.feed_output(second, b"\x1b[?1004h");
    assert_eq!(sat.visible_shell().0, second);
    // Shell 1 got its focus-out report when it was hidden.
    sat.expect_text(SHELL, "^[[O", WAIT);
    let x = Xtest::connect(&sat);
    x.focus_window();
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.feed_output(second, CLEAR.as_bytes());
    x.focus_other_window();
    sat.expect_text(second, "^[[O", WAIT);
    sat.feed_output(second, CLEAR.as_bytes());
    x.focus_window();
    sat.expect_text(second, "^[[I", WAIT);
    std::thread::sleep(Duration::from_secs(1));
    let hidden = sat.screen_text(SHELL);
    assert!(
        !hidden.contains("^[["),
        "the hidden shell got a report:\n{hidden}"
    );
    // Control: shown, the shell gets its focus-in report.
    sat.show_shell(SHELL);
    sat.expect_text(SHELL, "^[[I", WAIT);
}
