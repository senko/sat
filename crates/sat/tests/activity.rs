//! Activity states on the sidebar rows (M3 works items 1, 2, 3, 5 and 6;
//! docs/adr/0017-activity-states.md). A hidden shell's row shows the state;
//! `ShellActivity` returns what the row shows. The state machine itself is
//! tested in `crates/sat-term`; these tests check the wiring with real
//! shells: signals from programs, visibility, the focus reports and the
//! timers. Real time passes only where a rule needs it (the 5 s output
//! window, the 1 s debounce, a 6 s wait that shows that a record or a
//! progress report outlives the output window).

mod support;

use std::time::{Duration, Instant};

use gtk::glib::prelude::*;
use support::{CLEAR, SHELL, Sat, WAIT, xtest::Xtest};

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
    sat.send_text(SHELL, "echo go-$((40+2)); sleep 3\n");
    sat.expect_text(SHELL, "go-42", WAIT);
    let second = hide_first(&sat);
    let since = Instant::now();
    // With the command running, the shell shows working (recent output),
    // not done.
    assert_ne!(sat.shell_activity(SHELL), "done");
    sat.wait_activity(SHELL, "done");
    assert!(
        since.elapsed() > Duration::from_millis(2000),
        "done came {:?} after the switch, before the sleep ended",
        since.elapsed()
    );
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
