//! Keyboard input tests (works item 3): keys sent with `SendKeys` go through
//! the mapping and the key encoder, and the bytes arrive in a program in
//! bash. Most cases run `cat -v` on a raw-ish terminal, which prints each
//! byte that it gets in a readable form (`^[[A` for ESC [ A). Each case
//! clears the screen, types `|`, the keys and `|`, and looks for
//! `|<expected>|`. `SendKeys` does not use the input method (ADR 0009).

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use std::time::Duration;

use gtk::{gio, glib::prelude::*};
use support::{Sat, golden};

/// Time that the shell may take to show something.
const WAIT: Duration = Duration::from_secs(30);

const SHELL: u64 = 1;

/// Clears the screen; the cursor goes home and stays visible.
const CLEAR: &str = "\x1b[2J\x1b[H";

/// Starts sat with `cat -v` in non-canonical mode, without echo and
/// without CR to NL translation and without signals.
fn start_cat(name: &str) -> Sat {
    let sat = Sat::start(name);
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(
        SHELL,
        "stty -icanon -echo -icrnl -isig; echo ready-$((40+2)); exec cat -vT\n",
    );
    sat.expect_text(SHELL, "ready-42", WAIT);
    sat
}

/// Sends `keys` between two bars and checks that `expected` (as `cat -v`
/// prints it) arrives between them.
fn check(sat: &Sat, keys: &[&str], expected: &str) {
    sat.feed_output(SHELL, CLEAR.as_bytes());
    let mut all = vec!["bar"];
    all.extend_from_slice(keys);
    all.push("bar");
    sat.send_keys(SHELL, &all);
    let needle = format!("|{expected}|");
    sat.expect_text(SHELL, &needle, WAIT);
}

#[test]
fn printable_keys_and_modifiers() {
    let sat = start_cat("k-printable");
    check(&sat, &["a", "b", "1", "space", "z"], "ab1 z");
    check(&sat, &["<Shift>a"], "A");
    check(&sat, &["<Shift>1"], "!");
    check(&sat, &["<Control>a"], "^A");
    check(&sat, &["<Control>c"], "^C");
    check(&sat, &["<Alt>x"], "^[x");
    check(&sat, &["<Control><Alt>b"], "^[^B");
    check(&sat, &["Return"], "^M");
    check(&sat, &["Tab"], "^I");
    check(&sat, &["<Shift>Tab"], "^[[Z");
    check(&sat, &["BackSpace"], "^?");
    check(&sat, &["Escape"], "^[");
    check(&sat, &["F1", "F2"], "^[OP^[OQ");
}

#[test]
fn navigation_and_function_keys() {
    let sat = start_cat("k-nav");
    check(&sat, &["Up"], "^[[A");
    check(&sat, &["Down", "Right", "Left"], "^[[B^[[C^[[D");
    check(&sat, &["<Control>Left"], "^[[1;5D");
    check(&sat, &["Home"], "^[[H");
    check(&sat, &["End"], "^[[F");
    check(&sat, &["Page_Up"], "^[[5~");
    check(&sat, &["Page_Down"], "^[[6~");
    check(&sat, &["Insert"], "^[[2~");
    check(&sat, &["Delete"], "^[[3~");
    check(&sat, &["F5"], "^[[15~");
    check(&sat, &["F12"], "^[[24~");
}

#[test]
fn arrows_in_application_cursor_mode() {
    let sat = start_cat("k-app");
    sat.feed_output(SHELL, b"\x1b[?1h");
    check(&sat, &["Up", "Down"], "^[OA^[OB");
    check(&sat, &["Home"], "^[OH");
    sat.feed_output(SHELL, b"\x1b[?1l");
    check(&sat, &["Up"], "^[[A");
}

#[test]
fn kitty_protocol_changes_escape() {
    let sat = start_cat("k-kitty");
    sat.feed_output(SHELL, b"\x1b[>1u");
    check(&sat, &["Escape"], "^[[27u");
    check(&sat, &["<Control>c"], "^[[99;5u");
    check(&sat, &["a"], "a");
    sat.feed_output(SHELL, b"\x1b[<u");
    check(&sat, &["Escape"], "^[");
}

#[test]
fn kitty_release_events_are_sent_only_when_asked() {
    let sat = start_cat("k-kitty-rel");
    sat.feed_output(SHELL, b"\x1b[>3u");
    // No bar delimiters: with the flag, the bar key reports its release.
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.send_keys(SHELL, &["Escape"]);
    sat.expect_text(SHELL, "^[[27u^[[27;1:3u", WAIT);
    sat.feed_output(SHELL, b"\x1b[<u");
    check(&sat, &["Escape"], "^[");
}

#[test]
fn kitty_report_all_keys_includes_the_modifier_of_a_modifier_key() {
    let sat = start_cat("k-kitty-mod");
    // Flags 1 + 8: disambiguate, and report all keys as escape codes.
    sat.feed_output(SHELL, b"\x1b[>9u");
    sat.feed_output(SHELL, CLEAR.as_bytes());
    // A press of Shift reports Shift as on (kitty: the state after the
    // event); without flag 2 the release is not reported.
    sat.send_keys(SHELL, &["Shift_L"]);
    sat.expect_text(SHELL, "^[[57441;2u", WAIT);
    sat.feed_output(SHELL, b"\x1b[<u");
    check(&sat, &["Escape"], "^[");
}

#[test]
fn croatian_letters_arrive_as_utf8() {
    let sat = Sat::start("k-croatian");
    sat.expect_text(SHELL, "$", WAIT);
    // `od` runs as a child of the shell (no `exec`), so that the shell
    // stays when `od` ends. The terminal's line discipline keeps the keys
    // until `od` reads them, also if they arrive before it starts.
    sat.send_text(
        SHELL,
        "stty -echo; echo ready-$((40+2)); od -An -tx1; echo done-$((40+2))\n",
    );
    sat.expect_text(SHELL, "ready-42", WAIT);
    sat.send_keys(SHELL, &["ccaron", "cacute", "scaron", "dstroke", "zcaron"]);
    // Two Ctrl+D: the first flushes the line, the second is end of file.
    sat.send_keys(SHELL, &["<Control>d", "<Control>d"]);
    sat.expect_text(SHELL, "done-42", WAIT);
    sat.expect_text(SHELL, "c4 8d c4 87 c5 a1 c4 91 c5 be", WAIT);
}

#[test]
fn croatian_letters_show_on_the_screen() {
    let sat = Sat::start("k-croatian-screen");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, "echo ");
    sat.send_keys(SHELL, &["ccaron", "cacute", "scaron", "dstroke", "zcaron"]);
    sat.send_keys(SHELL, &["Return"]);
    sat.expect_text(SHELL, "čćšđž\nčćšđž", WAIT);
}

#[test]
fn ctrl_c_interrupts_a_running_command() {
    let sat = Sat::start("k-ctrl-c");
    sat.expect_text(SHELL, "$", WAIT);
    // The job prints the marker only once it is the foreground process
    // group of the terminal (`+` in the `ps` state); before that, bash
    // still owns the terminal and would get the Ctrl+C.
    sat.send_text(
        SHELL,
        "sh -c 'until ps -o stat= -p $$ | grep -q +; do :; done; \
         echo started-$((40+2)); exec sleep 100'\n",
    );
    sat.expect_text(SHELL, "started-42", WAIT);
    sat.send_keys(SHELL, &["<Control>c"]);
    sat.send_text(SHELL, "echo back-$((40+2))\n");
    sat.expect_text(SHELL, "back-42", WAIT);
}

#[test]
fn typing_through_the_keys_runs_a_command() {
    let sat = Sat::start("k-typing");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_keys(
        SHELL,
        &[
            "e", "c", "h", "o", "space", "k", "e", "y", "s", "minus", "o", "k", "Return",
        ],
    );
    sat.expect_text(SHELL, "keys-ok", WAIT);
}

#[test]
fn focus_reports_follow_the_focus() {
    let sat = start_cat("k-focus");
    sat.feed_output(SHELL, b"\x1b[?1004h");
    sat.set_focus(SHELL, false);
    sat.expect_text(SHELL, "^[[O", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.set_focus(SHELL, true);
    sat.expect_text(SHELL, "^[[I", WAIT);
    // Mode off: no report.
    sat.feed_output(SHELL, format!("\x1b[?1004l{CLEAR}").as_bytes());
    sat.set_focus(SHELL, false);
    sat.set_focus(SHELL, true);
    check(&sat, &["a"], "a");
}

#[test]
fn unfocused_cursor_is_hollow() {
    let sat = Sat::start("k-hollow");
    sat.expect_text(SHELL, "$", WAIT);
    sat.fit_view(SHELL, (749, 644), 1, 240);
    sat.feed_output(SHELL, b"\x1b[2J\x1b[Hfocus test: type here\x1b[?25h");
    let focused = sat.screenshot(SHELL, "focused");
    sat.set_focus(SHELL, false);
    let unfocused = sat.screenshot(SHELL, "unfocused");
    let (_, _, a) = golden::load_rgba(&focused);
    let (_, _, b) = golden::load_rgba(&unfocused);
    assert!(
        golden::differing_pixels(&a, &b) > 50,
        "the cursor looks the same with and without focus"
    );
    golden::check("cursor-hollow", &unfocused);
    sat.set_focus(SHELL, true);
    let again = sat.screenshot(SHELL, "refocused");
    let (_, _, c) = golden::load_rgba(&again);
    assert_eq!(
        golden::differing_pixels(&a, &c),
        0,
        "the filled cursor is back"
    );
}

#[test]
fn bad_keys_are_dbus_errors() {
    let sat = Sat::start("k-errors");
    sat.expect_text(SHELL, "$", WAIT);
    for keys in [
        &["<Control>"][..],
        &["no such key at all"],
        &[""],
        &["a", "<Hyper>%%%"],
    ] {
        let err = sat.try_send_keys(SHELL, keys).expect_err("invalid keys");
        assert_eq!(
            gio::DBusError::remote_error(&err).as_deref(),
            Some("org.freedesktop.DBus.Error.InvalidArgs"),
            "{keys:?}: {err}"
        );
    }
    let err = sat.try_send_keys(99, &["a"]).expect_err("no shell 99");
    assert_eq!(
        gio::DBusError::remote_error(&err).as_deref(),
        Some("net.senko.Sat.Error.UnknownShell"),
        "{err}"
    );
    let err = sat
        .call("SetFocus", Some(&(99u64, true).to_variant()), WAIT)
        .expect_err("no shell 99");
    assert_eq!(
        gio::DBusError::remote_error(&err).as_deref(),
        Some("net.senko.Sat.Error.UnknownShell"),
        "{err}"
    );
    let err = sat
        .call("SendKeys", Some(&(SHELL, "a").to_variant()), WAIT)
        .expect_err("a string, not an array");
    assert!(gio::DBusError::is_remote_error(&err), "{err}");
    // Nothing of the failed calls reached the shell; it still works.
    sat.send_keys(SHELL, &["x"]);
    sat.expect_text(SHELL, "$ x", WAIT);
}
