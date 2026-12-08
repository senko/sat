//! GUI tests: sat on a private Xvfb display and a private D-Bus session,
//! driven through the automation interface (ADR 0005, ADR 0009). See
//! `support/mod.rs` for the harness.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use std::{
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, Instant},
};

use gtk::{gio, glib::prelude::*};
use support::{SHELL, Sat, WAIT};

#[test]
fn shell_starts_and_shows_a_prompt() {
    let sat = Sat::start("prompt");
    // The prompt is `user@host:dir$ ` from /etc/bash.bashrc or `$ `.
    sat.expect_text(SHELL, "$", WAIT);
}

/// The shell is `$SHELL` (a wrapper that sets a marker and runs bash, not the
/// `/bin/bash` fallback), starts in `$HOME`, and is interactive and not a
/// login shell.
#[test]
fn the_shell_is_shell_in_home_interactive_and_not_a_login_shell() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("shellwrap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the wrapper directory");
    let wrapper = dir.join("wrapper-shell");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nSAT_WRAPPER=wrapped\nexport SAT_WRAPPER\nexec /bin/bash \"$@\"\n",
    )
    .expect("write the wrapper");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
        .expect("make the wrapper executable");
    let wrapper = wrapper.to_str().expect("UTF-8 path");
    let sat = Sat::start_with_env("shell-env", &[("SHELL", wrapper)]);
    sat.expect_text(SHELL, "$", WAIT);
    let home = sat.dir().join("home");
    let home = home.to_str().expect("UTF-8 path");
    // The results differ from the echoed command line, so a match is output.
    sat.send_text(
        SHELL,
        &format!(
            "[ \"$PWD\" = '{home}' ] && echo cwd-ok-$((6*7)); \
             case $- in *i*) echo interactive-$((6*7));; esac; \
             shopt -q login_shell || echo not-login-$((6*7)); \
             echo marker-$SAT_WRAPPER-$((6*7))\n"
        ),
    );
    sat.expect_text(SHELL, "marker-wrapped-42", WAIT);
    let screen = sat.screen_text(SHELL);
    for line in ["cwd-ok-42", "interactive-42", "not-login-42"] {
        assert!(screen.contains(line), "{line} is missing:\n{screen}");
    }
}

#[test]
fn typed_command_runs() {
    let sat = Sat::start("echo");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, "echo hi-$((40+2))\n");
    sat.expect_text(SHELL, "hi-42", WAIT);
    assert!(sat.screen_text(SHELL).contains("hi-42"));
}

#[test]
fn terminal_title_sets_the_window_title() {
    let sat = Sat::start("title");
    sat.expect_text(SHELL, "$", WAIT);
    assert_eq!(sat.window_title(), "sat");
    sat.send_text(SHELL, "printf '\\033]2;my title\\007'\n");
    // The title arrives with the output of printf; wait for the prompt
    // after it (the command line itself is on the screen already).
    sat.send_text(SHELL, "echo done-$((1+1))\n");
    sat.expect_text(SHELL, "done-2", WAIT);
    assert_eq!(sat.window_title(), "my title");
}

#[test]
fn control_characters_in_the_title_are_removed() {
    let sat = Sat::start("title-clean");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(
        SHELL,
        "printf '\\033]2;a\\001b\\002c\\033\\\\'; echo ok-$((2+2))\n",
    );
    sat.expect_text(SHELL, "ok-4", WAIT);
    assert_eq!(sat.window_title(), "abc");
}

/// M2 replaces M1 works item 11: when the shell exits, its row and view go,
/// the project and the window stay (works items 7 and 16).
#[test]
fn exit_removes_the_shell_and_the_window_stays() {
    let mut sat = Sat::start("exit");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, "exit\n");
    sat.wait_for("shells after exit", Sat::shells, Vec::is_empty);
    assert!(sat.wait_exit(Duration::ZERO).is_none(), "sat ended");
    assert_eq!(sat.visible_shell(), (0, false));
    assert_eq!(sat.window_title(), "sat");
    let projects = sat.projects();
    assert_eq!(projects.len(), 1, "{projects:?}");
    assert_eq!(projects[0].shells, [] as [u64; 0], "{projects:?}");
}

#[test]
fn shells_lists_one_shell() {
    let sat = Sat::start("shells");
    assert_eq!(sat.shells(), vec![SHELL]);
}

#[test]
fn wait_for_text_times_out_with_false() {
    let sat = Sat::start("timeout");
    sat.expect_text(SHELL, "$", WAIT);
    let reply = sat
        .call(
            "WaitForText",
            Some(&(SHELL, "never-on-the-screen-\u{1F600}", 300u32).to_variant()),
            WAIT,
        )
        .expect("WaitForText");
    assert_eq!(reply.get::<(bool,)>(), Some((false,)));
}

#[test]
fn unknown_shell_is_a_dbus_error() {
    let sat = Sat::start("unknown");
    let err = sat
        .try_screen_text(99)
        .expect_err("shell 99 does not exist");
    assert_eq!(
        gio::DBusError::remote_error(&err).as_deref(),
        Some("net.senko.Sat.Error.UnknownShell"),
        "{err}"
    );
    for (method, params) in [
        ("SendText", (99u64, "x").to_variant()),
        ("WaitForText", (99u64, "x", 10u32).to_variant()),
    ] {
        let err = sat
            .call(method, Some(&params), WAIT)
            .expect_err("shell 99 does not exist");
        assert_eq!(
            gio::DBusError::remote_error(&err).as_deref(),
            Some("net.senko.Sat.Error.UnknownShell"),
            "{method}: {err}"
        );
    }
}

#[test]
fn wrong_arguments_are_a_dbus_error() {
    let sat = Sat::start("badargs");
    let err = sat
        .call("ScreenText", Some(&("one",).to_variant()), WAIT)
        .expect_err("a string is not an ID");
    assert!(gio::DBusError::is_remote_error(&err), "{err}");
}

#[test]
fn frame_stats_count_draws_and_reset() {
    let sat = Sat::start("frames");
    sat.expect_text(SHELL, "$", WAIT);
    // The prompt is in the terminal before the view draws it: wait for the
    // first draw.
    let deadline = Instant::now() + WAIT;
    while sat.frame_stats(SHELL, false).0 == 0 {
        assert!(
            Instant::now() < deadline,
            "the view did not draw the prompt"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let (frames, _) = sat.frame_stats(SHELL, true);
    assert!(frames > 0, "the view drew the prompt");
    sat.send_text(SHELL, "echo frame-$((1+1))\n");
    sat.expect_text(SHELL, "frame-2", WAIT);
    let deadline = Instant::now() + WAIT;
    while sat.frame_stats(SHELL, false).0 == 0 {
        assert!(Instant::now() < deadline, "no draw after output");
        std::thread::sleep(Duration::from_millis(20));
    }
    // Hostile arguments: an error, no panic.
    for (params, remote) in [
        (
            (99u64, true).to_variant(),
            "net.senko.Sat.Error.UnknownShell",
        ),
        (("one", true).to_variant(), ""),
        ((SHELL, 1u32).to_variant(), ""),
        (
            (u64::MAX, false).to_variant(),
            "net.senko.Sat.Error.UnknownShell",
        ),
    ] {
        let err = sat
            .call("FrameStats", Some(&params), WAIT)
            .expect_err("bad arguments");
        assert!(gio::DBusError::is_remote_error(&err), "{err}");
        if !remote.is_empty() {
            assert_eq!(gio::DBusError::remote_error(&err).as_deref(), Some(remote));
        }
    }
    assert_eq!(sat.shells().len(), 1);
}

#[test]
fn quit_ends_sat() {
    let mut sat = Sat::start("quit");
    sat.call("Quit", None, WAIT).expect("Quit");
    let status = sat.wait_exit(WAIT).expect("sat did not exit in time");
    assert!(status.success(), "{status:?}");
}

#[test]
fn interface_is_absent_without_the_flag() {
    let sat = Sat::start_plain("plain");
    // A normal sat owns its application name once it runs.
    assert!(
        sat.wait_name_owner("net.senko.Sat", WAIT),
        "sat did not appear on the bus\n{}",
        sat.log()
    );
    assert!(!sat.name_has_owner("net.senko.Sat.Automation"));
    // The call fails, or the answer has no automation interface.
    if let Ok(xml) = sat.introspect_automation_path("net.senko.Sat") {
        assert!(
            !xml.contains("net.senko.Sat.Automation"),
            "the automation object exists without --automation:\n{xml}"
        );
    }
}

#[test]
fn second_automation_instance_on_the_same_bus_quits_with_an_error() {
    let sat = Sat::start("second");
    let status = sat.run_second_instance(WAIT);
    assert_eq!(
        status.and_then(|s| s.code()),
        Some(1),
        "the second instance did not quit with status 1: {status:?}"
    );
    // The first instance still answers.
    assert_eq!(sat.shells().len(), 1);
}
