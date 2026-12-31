//! Session tests: a real `bash --norc --noprofile` on a PTY with a fixed
//! environment. No waiting by sleeping: every wait is a poll with a timeout,
//! and each test has an overall deadline.

#[allow(
    dead_code,
    reason = "the helpers are shared by several test binaries; each uses a part"
)]
mod common;

use std::{
    ffi::OsString,
    path::PathBuf,
    process::ExitStatus,
    time::{Duration, Instant},
};

use rustix::process::{WaitOptions, test_kill_process, waitpid};
use sat_term::{Event, Progress, Session, SessionOptions};

const DEADLINE: Duration = Duration::from_secs(30);

fn scratch(name: &str) -> PathBuf {
    common::scratch("session", name)
        .canonicalize()
        .expect("canonicalize the scratch directory")
}

struct Shell {
    session: Session,
    deadline: Instant,
    events: Vec<Event>,
    home: PathBuf,
}

impl Shell {
    fn start(name: &str) -> Self {
        Self::start_with(name, |_| {})
    }

    fn start_with(name: &str, adjust: impl FnOnce(&mut SessionOptions)) -> Self {
        let mut shell = Self::spawn_with(name, adjust);
        shell.wait_until("the first prompt", |s| s.text().contains('$'));
        shell
    }

    /// Like [`Shell::start_with`], without waiting for a prompt.
    fn spawn_with(name: &str, adjust: impl FnOnce(&mut SessionOptions)) -> Self {
        let home = scratch(name);
        let env = |k: &str, v: &str| (OsString::from(k), OsString::from(v));
        let mut options = SessionOptions {
            program: Some("/bin/bash".into()),
            args: vec!["--norc".into(), "--noprofile".into()],
            cols: 200,
            rows: 40,
            base_env: Some(vec![
                env("HOME", home.to_str().expect("UTF-8 path")),
                env("PS1", "$ "),
                env("PATH", "/usr/bin:/bin"),
                env("LC_ALL", "C.UTF-8"),
                // The caller's terminal says VTE; the child must not see it.
                env("VTE_VERSION", "7600"),
                env("TMUX", "/tmp/tmux-0/default,1,0"),
            ]),
            ..SessionOptions::default()
        };
        adjust(&mut options);
        let session = Session::spawn(options).expect("start bash");
        Self {
            session,
            deadline: Instant::now() + DEADLINE,
            events: Vec::new(),
            home,
        }
    }

    /// Runs `command` with `SessionOptions::run_in_shell` in bash, with a
    /// `~/.bashrc` that defines the alias `hello` and the function `greet`,
    /// and puts `~/bin` with the program `in-bin` in `PATH`.
    fn run(name: &str, command: &str) -> Self {
        Self::spawn_with(name, |o| {
            let env = o.base_env.as_mut().expect("the test environment");
            let home = env.iter().find(|(k, _)| k == "HOME").expect("HOME");
            let home = PathBuf::from(&home.1);
            std::fs::write(
                home.join(".bashrc"),
                "alias hello='echo hello-from-alias'\n\
                 greet() { echo \"$1-from-function\"; }\n\
                 PATH=~/bin:$PATH\n",
            )
            .expect("write ~/.bashrc");
            std::fs::create_dir_all(home.join("bin")).expect("create ~/bin");
            // A link to a system program: writing a program and running it
            // at once can fail with ETXTBSY while another test forks.
            std::os::unix::fs::symlink("/usr/bin/basename", home.join("bin/in-bin"))
                .expect("create ~/bin/in-bin");
            env.push(("SHELL".into(), "/bin/bash".into()));
            o.run_in_shell(command);
        })
    }

    fn text(&self) -> String {
        self.session.screen().plain_text().expect("plain text")
    }

    /// Runs one step of the event loop: flush, poll, read, collect events.
    /// Returns true at end of file.
    fn step(&mut self) -> bool {
        let left = self.deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "deadline passed; screen:\n{}\nevents: {:?}",
            self.text(),
            self.events
        );
        let ready = self
            .session
            .poll(Some(left.min(Duration::from_millis(500))))
            .expect("poll");
        if ready.writable {
            self.session.flush().expect("flush");
        }
        let eof = if ready.readable {
            self.session.read_available(64 * 1024).expect("read").eof
        } else {
            false
        };
        let events = self.session.screen_mut().take_events();
        self.events.extend(events);
        eof
    }

    fn wait_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        while !done(self) {
            assert!(
                !self.step(),
                "end of file while waiting for {what}:\n{}",
                self.text()
            );
        }
    }

    fn send(&mut self, input: &str) {
        self.session.write_input(input.as_bytes()).expect("write");
    }

    /// True when a screen line equals `line`.
    fn has_line(&self, line: &str) -> bool {
        self.text().lines().any(|l| l == line)
    }

    fn wait_event(&mut self, wanted: &Event) {
        self.wait_until("an event", |s| s.events.contains(wanted));
    }

    fn wait_eof(&mut self) {
        while !self.session.is_eof() {
            self.step();
        }
    }

    /// Waits for the exit of the child with a pidfd, then reaps it.
    fn wait_exit(&mut self) -> ExitStatus {
        let pid = common::pid_of(&self.session);
        let pidfd = common::open_pidfd(pid);
        loop {
            if let Some(status) = self.session.try_wait().expect("try_wait") {
                return status;
            }
            assert!(Instant::now() < self.deadline, "the child did not exit");
            common::wait_pidfd(&pidfd, self.deadline);
        }
    }

    /// Ends bash and checks that no process is left.
    fn finish(mut self) {
        self.send("exit\n");
        self.wait_eof();
        let pid = common::pid_of(&self.session);
        let status = self.wait_exit();
        assert!(
            status.success(),
            "bash exited with {status:?}; screen:\n{}",
            self.text()
        );
        assert!(test_kill_process(pid).is_err(), "the child is still there");
    }
}

#[test]
fn echo_and_read_back() {
    let mut shell = Shell::start("echo");
    assert_eq!(shell.session.program(), "/bin/bash");
    shell.send("echo hello-$((40+2))\n");
    shell.wait_until("the output", |s| s.has_line("hello-42"));
    shell.finish();
}

#[test]
fn input_scrolls_the_viewport_to_the_bottom() {
    use sat_term::{Action, Key, KeyEvent};
    let mut shell = Shell::start("scroll");
    shell.send("seq 1 500\n");
    shell.wait_until("the numbers", |s| s.has_line("500"));
    let at_bottom = |s: &Shell| {
        s.session
            .screen()
            .scroll_position()
            .expect("position")
            .at_bottom()
    };
    for step in 0..4 {
        shell.session.screen_mut().scroll_rows(-30);
        assert!(!at_bottom(&shell));
        match step {
            0 => shell.send("x"),
            1 => shell
                .session
                .send_key(&KeyEvent::press(Key::Enter))
                .expect("key"),
            // A modifier alone and a release leave the viewport.
            2 => {
                shell
                    .session
                    .send_key(&KeyEvent::press(Key::ShiftLeft))
                    .expect("key");
                let mut release = KeyEvent::press(Key::Enter);
                release.action = Action::Release;
                shell.session.send_key(&release).expect("key");
                shell.session.send_focus(true).expect("focus");
                assert!(!at_bottom(&shell));
                shell.send("y");
            }
            _ => shell
                .session
                .write_input(b"\x1b[200~paste\x1b[201~")
                .expect("paste"),
        }
        assert!(at_bottom(&shell), "step {step}");
    }
    // Ctrl+U must reach readline. While bash runs `x`, the terminal is in
    // canonical mode, and its line discipline would take Ctrl+U as the kill
    // character: input that came before the mode change would stay, and
    // bash would run `ypastetrue`. Input that arrives while bash still runs
    // `x` is also echoed by the line discipline, before the prompt
    // (`y^[[200~paste^[[201~$ ypaste`): only the end of the line is fixed.
    shell.wait_until("the typed text at the prompt", |s| {
        s.text().lines().any(|l| l.ends_with("$ ypaste"))
    });
    shell.send("\x15true\n");
    shell.finish();
}

#[test]
fn scrollback_lines_option_reaches_the_screen() {
    let mut shell = Shell::start_with("scrollopt", |o| o.screen.scrollback_lines = 2000);
    shell.send("seq 1 5000\n");
    shell.wait_until("the numbers", |s| s.has_line("5000"));
    let total = shell
        .session
        .screen()
        .scroll_position()
        .expect("position")
        .total;
    assert!((2040..6000).contains(&total), "{total}");
    shell.finish();
}

#[test]
fn resize_reaches_the_child() {
    let mut shell = Shell::start("resize");
    shell.session.resize(100, 30, (9, 18)).expect("resize");
    assert_eq!(shell.session.size(), (100, 30));
    assert_eq!(shell.session.screen().cols(), 100);
    shell.send("tput cols; tput lines\n");
    shell.wait_until("tput output", |s| s.has_line("100") && s.has_line("30"));
    shell.finish();
}

#[test]
fn exit_status_and_eof() {
    let mut shell = Shell::start("exit");
    shell.send("exit 3\n");
    shell.wait_eof();
    let status = shell.wait_exit();
    assert_eq!(status.code(), Some(3));
    // The status stays available.
    assert_eq!(
        shell
            .session
            .try_wait()
            .expect("try_wait")
            .and_then(|s| s.code()),
        Some(3)
    );
}

#[test]
fn a_command_runs_as_at_the_prompt_and_the_session_ends_with_it() {
    let mut shell = Shell::run(
        "command",
        "hello; greet hi; in-bin /x/from-path; X='a  b'; echo \"$X\" | tr a-z A-Z && exit 7",
    );
    shell.wait_eof();
    for line in ["hello-from-alias", "hi-from-function", "from-path", "A  B"] {
        assert!(shell.has_line(line), "{line}: {}", shell.text());
    }
    // No prompt, only the output.
    assert!(!shell.text().contains('$'), "{}", shell.text());
    assert_eq!(shell.wait_exit().code(), Some(7));
}

#[test]
fn a_command_that_does_not_exist_ends_with_a_message() {
    let mut shell = Shell::run("command-missing", "sat-no-such-program --flag");
    shell.wait_eof();
    assert!(shell.text().contains("not found"), "{}", shell.text());
    assert_eq!(shell.wait_exit().code(), Some(127));
}

#[test]
fn a_command_is_no_foreground_job_but_has_a_name() {
    let mut shell = Shell::run("command-name", "echo ready; cat");
    // bash replaces itself with the last program, which then leads the
    // session. (At the exec, the name changes a moment before the command
    // line, which `child_replaced` reads.)
    shell.wait_until("cat", |s| {
        s.has_line("ready") && s.session.child_name() == "cat" && s.session.child_replaced()
    });
    assert_eq!(shell.session.foreground_job(), None);
    assert_eq!(shell.session.program(), "/bin/bash");
    shell.send("typed\n\x04");
    shell.wait_eof();
    assert_eq!(shell.text().matches("typed").count(), 2);
    assert_eq!(shell.wait_exit().code(), Some(0));
    assert_eq!(shell.session.child_name(), "", "the process is reaped");
    assert!(!shell.session.child_replaced());
}

#[test]
fn a_shell_that_waits_for_a_program_is_not_replaced() {
    // `exit` after it: bash cannot replace itself with cat.
    let mut shell = Shell::run("command-waits", "echo ready; cat; exit 5");
    shell.wait_until("cat", |s| {
        s.has_line("ready") && s.session.program_running()
    });
    assert!(!shell.session.child_replaced());
    shell.send("\x04");
    shell.wait_eof();
    assert_eq!(shell.wait_exit().code(), Some(5));
}

#[test]
fn a_shell_behind_a_wrapper_script_is_not_replaced() {
    let mut shell = Shell::spawn_with("command-wrapper", |o| {
        let env = o.base_env.as_mut().expect("the test environment");
        let home = env.iter().find(|(k, _)| k == "HOME").expect("HOME");
        let wrapper = PathBuf::from(&home.1).join("my-shell");
        // Another process writes it: a child of another test thread must
        // not inherit an open file, or its start fails ("text file busy").
        let written = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                r#"printf '#!/bin/sh\nexec /bin/bash "$@"\n' >"$0"; chmod +x "$0""#,
            ])
            .arg(&wrapper)
            .status()
            .expect("run sh");
        assert!(written.success());
        env.push(("SHELL".into(), wrapper.into()));
        o.run_in_shell("echo ready; cat; echo last; exec cat");
    });
    shell.wait_until("the first program", |s| {
        s.has_line("ready") && s.session.program_running()
    });
    assert_eq!(shell.session.child_name(), "bash");
    assert!(!shell.session.child_replaced());
    shell.send("\x04");
    shell.wait_until("the last program", |s| {
        s.has_line("last") && s.session.child_name() == "cat" && s.session.child_replaced()
    });
    shell.send("\x04");
    shell.wait_eof();
}

#[test]
fn child_environment() {
    let mut shell = Shell::start("env");
    shell.send("echo tp=$TERM_PROGRAM/${VTE_VERSION-unset}/${TMUX-unset}/$COLORTERM/${TERM_PROGRAM_VERSION:+versioned}\n");
    shell.wait_until("the output", |s| {
        s.has_line("tp=sat/unset/unset/truecolor/versioned")
    });
    shell.send("echo term=$TERM\n");
    shell.wait_until("TERM", |s| {
        s.has_line("term=xterm-256color") || s.has_line("term=xterm-ghostty")
    });
    shell.finish();
}

#[test]
fn the_term_entry_exists_and_has_256_colors() {
    let mut shell = Shell::start("terminfo");
    // The exit status of infocmp, not its output: the entry of the TERM that
    // sat chose must be found through the child's environment.
    shell.send("infocmp \"$TERM\" >/dev/null 2>&1; echo infocmp=$? colors=$(tput colors)\n");
    shell.wait_until("infocmp and tput", |s| s.has_line("infocmp=0 colors=256"));
    shell.finish();
}

#[test]
fn working_directory() {
    let dir = scratch("cwd-target");
    let mut shell = Shell::start_with("cwd", |o| o.cwd = Some(dir.clone()));
    shell.send("pwd\n");
    let expected = dir.to_str().expect("UTF-8 path").to_owned();
    shell.wait_until("pwd", |s| s.has_line(&expected));
    shell.finish();
}

#[test]
fn missing_working_directory_falls_back_to_home() {
    let mut shell = Shell::start_with("cwd-missing", |o| {
        o.cwd = Some("/nonexistent/sat-test-directory".into());
    });
    shell.send("pwd\n");
    let expected = shell.home.to_str().expect("UTF-8 path").to_owned();
    shell.wait_until("pwd", |s| s.has_line(&expected));
    shell.finish();
}

#[test]
fn title_bell_notification_progress_events() {
    let mut shell = Shell::start("events");
    shell.send(r"printf '\e]2;my title\a'; printf '\a'; printf '\e]9;build done\a'; printf '\e]9;4;1;50\a'; printf '\e]7;file://host/tmp/x\a'");
    shell.send("\n");
    shell.wait_event(&Event::TitleChanged("my title".into()));
    shell.wait_event(&Event::Bell);
    shell.wait_event(&Event::Notification {
        title: String::new(),
        body: "build done".into(),
    });
    shell.wait_event(&Event::ProgressReport {
        state: Progress::Set,
        percent: Some(50),
    });
    shell.wait_event(&Event::WorkingDirectory("file://host/tmp/x".into()));
    shell.finish();
}

#[test]
fn device_status_report_is_answered() {
    let mut shell = Shell::start("dsr");
    // The terminal answers ESC [ row ; col R on the PTY; `read` takes it
    // from the input of bash.
    shell.send(r#"printf '\033[6n'; IFS= read -r -s -d R r; echo "reply=${r:2}""#);
    shell.send("\n");
    // The echoed reply (`^[[2;1R`) may come before `reply=` on the same line.
    shell.wait_until("the reply", |s| {
        s.text().lines().any(|l| {
            l.split("reply=").skip(1).any(|rest| {
                rest.split_once(';')
                    .is_some_and(|(a, b)| a.parse::<u16>().is_ok() && b.parse::<u16>().is_ok())
            })
        })
    });
    shell.finish();
}

#[test]
fn large_input_is_written_without_blocking() {
    let mut shell = Shell::start("paste");
    // More than the PTY buffer takes at once: the rest waits in the session.
    let line = format!("{}\n", "x".repeat(200));
    let mut input = String::from("cat > /dev/null\n");
    for _ in 0..2000 {
        input.push_str(&line);
    }
    shell.send(&input);
    // Ctrl-D ends `cat`.
    shell.send("\x04");
    shell.wait_until("the input to drain", |s| !s.session.wants_write());
    shell.send("echo done-$((1+1))\n");
    shell.wait_until("the prompt after cat", |s| s.has_line("done-2"));
    shell.finish();
}

#[test]
fn paste_larger_than_the_input_buffer_arrives_completely() {
    let mut shell = Shell::start("paste-large");
    shell.send("stty -echo; echo ready-$((40+2)); cat > $HOME/big.txt\n");
    shell.wait_until("cat to start", |s| s.has_line("ready-42"));
    // 20 MiB in lines of 100 bytes (a terminal in line mode takes at most
    // 4096 bytes per line); more than the 16 MiB input buffer.
    let line = format!("{}\n", "y".repeat(99));
    let lines = 20 * 1024 * 1024 / line.len();
    let text = line.repeat(lines);
    shell.session.paste(&text).expect("paste");
    // Typing during the paste lands after it.
    shell.send("\x04");
    shell.wait_until("the paste to drain", |s| !s.session.wants_write());
    shell.send("wc -c < $HOME/big.txt\n");
    let expected = text.len().to_string();
    shell.wait_until("the byte count", |s| s.has_line(&expected));
    shell.finish();
}

#[test]
fn paste_is_bracketed_and_sanitized_when_the_program_asks() {
    let mut shell = Shell::start("paste-bracketed");
    shell.send("stty -icanon -echo -icrnl; printf '\\033[?2004h'; echo ready-$((40+2)); cat -vT\n");
    shell.wait_until("cat", |s| s.has_line("ready-42"));
    shell
        .session
        .paste("one\ntwo\x1b[201~three\x03")
        .expect("paste");
    // The text of the paste, with ESC and ^C replaced by spaces.
    shell.wait_until("the pasted text", |s| {
        s.text().contains("two [201~three ^[[201~")
    });
    assert!(
        shell.text().contains("^[[200~one\ntwo"),
        "{:?}",
        shell.text()
    );
    // Ctrl+C ends `cat`.
    shell.send("\x03");
    shell.wait_until("the prompt", |s| s.text().trim_end().ends_with('$'));
    // `exit` returns the status of the last command, which was killed.
    shell.send("true\n");
    shell.finish();
}

#[test]
fn program_that_does_not_exist_is_an_error() {
    let result = Session::spawn(SessionOptions {
        program: Some("/nonexistent/sat-test-program".into()),
        ..SessionOptions::default()
    });
    assert!(result.is_err());
}

#[test]
fn drop_hangs_up_the_child() {
    let shell = Shell::start("drop");
    let pid = common::pid_of(&shell.session);
    let pidfd = common::open_pidfd(pid);
    let deadline = shell.deadline;
    drop(shell);
    // bash gets SIGHUP from the closed PTY and exits.
    assert!(
        common::wait_pidfd(&pidfd, deadline),
        "bash did not exit after the PTY was closed"
    );
}

/// With `leave_reaping_to_caller`, a drop after the child exited leaves the
/// child for the caller's own reap (the GUI's child watch).
#[test]
fn drop_leaves_the_reap_to_the_caller_when_asked() {
    let mut shell = Shell::start("no-reap");
    shell.session.leave_reaping_to_caller();
    let pid = common::pid_of(&shell.session);
    let pidfd = common::open_pidfd(pid);
    shell.send("exit\n");
    shell.wait_eof();
    assert!(
        common::wait_pidfd(&pidfd, shell.deadline),
        "bash did not exit"
    );
    drop(shell);
    let reaped = waitpid(Some(pid), WaitOptions::NOHANG).expect("waitpid");
    assert!(reaped.is_some(), "the drop reaped the child");
}

/// A session with a program that only sleeps (the tests feed its screen
/// directly) and a selection on the first row.
fn session_with_selection() -> Session {
    let mut session = Session::spawn(SessionOptions {
        program: Some("/bin/sleep".into()),
        args: vec!["30".into()],
        cols: 20,
        rows: 5,
        cell_px: (10, 20),
        ..SessionOptions::default()
    })
    .expect("start sleep");
    session.feed(b"hello world\r\nsecond");
    let at = |x: f64| sat_term::Pointer { x, y: 10.0 };
    let screen = session.screen_mut();
    screen
        .selection_press(at(5.0), Duration::from_secs(1))
        .expect("press");
    screen.selection_drag(at(78.0)).expect("drag");
    screen.selection_release(at(78.0)).expect("release");
    assert_eq!(
        screen.selected_text().expect("text").as_deref(),
        Some("hello wo")
    );
    session
}

fn selected(session: &Session) -> bool {
    session.screen().has_selection()
}

#[test]
fn typing_clears_the_selection() {
    use sat_term::{Key, KeyEvent};
    let mut session = session_with_selection();
    let mut key = KeyEvent::press(Key::A);
    key.text = Some("a".into());
    session.send_key(&key).expect("send");
    assert!(!selected(&session));
}

#[test]
fn input_that_the_program_does_not_get_keeps_the_selection() {
    use sat_term::{Action, Key, KeyEvent};
    let mut session = session_with_selection();
    // A modifier key alone (legacy encoding: no bytes), a release, a key of
    // a composition, a focus report and a reply to a terminal query.
    session
        .send_key(&KeyEvent::press(Key::ShiftLeft))
        .expect("modifier");
    let mut release = KeyEvent::press(Key::A);
    release.action = Action::Release;
    session.send_key(&release).expect("release");
    let mut composing = KeyEvent::press(Key::A);
    composing.composing = true;
    session.send_key(&composing).expect("composing");
    session.send_focus(true).expect("focus");
    session.feed(b"\x1b[5n");
    session.write_input(b"").expect("empty input");
    assert!(selected(&session));
}

#[test]
fn committed_text_and_paste_clear_the_selection() {
    let mut session = session_with_selection();
    session.write_input("é".as_bytes()).expect("text");
    assert!(!selected(&session));
    let mut session = session_with_selection();
    session.paste("pasted").expect("paste");
    assert!(!selected(&session));
    // A paste of nothing does not count as typing.
    let mut session = session_with_selection();
    session.paste("").expect("empty paste");
    assert!(selected(&session));
}

impl Shell {
    /// Steps the event loop until a foreground job other than a forked
    /// copy of the shell (named "bash", before the `exec`) shows up.
    fn wait_job(&mut self) -> (u32, String) {
        loop {
            if let Some(job) = self.session.foreground_job()
                && job.1 != "bash"
            {
                return job;
            }
            assert!(Instant::now() < self.deadline, "no foreground job");
            self.step();
        }
    }
}

#[test]
fn foreground_job_tells_a_program_from_the_prompt() {
    let mut shell = Shell::start("fg-job");
    assert_eq!(shell.session.foreground_job(), None, "at the prompt");
    assert!(!shell.session.program_running(), "at the prompt");
    shell.send("sleep 30\n");
    let (pgid, name) = shell.wait_job();
    assert!(shell.session.program_running());
    assert_eq!(name, "sleep");
    assert_ne!(pgid, shell.session.pid());
    shell.send("\x03");
    shell.wait_until("the prompt after Ctrl+C", |s| {
        s.session.foreground_job().is_none()
    });
    // A pipeline is one job.
    shell.send("sleep 30 | cat\n");
    let (_, name) = shell.wait_job();
    assert_ne!(name, "");
    shell.send("\x03");
    shell.wait_until("the prompt after Ctrl+C", |s| {
        s.session.foreground_job().is_none()
    });
    // A background job does not count.
    shell.send("sleep 30 &\n");
    shell.send("echo bg-$((1+1))\n");
    shell.wait_until("the echo", |s| s.has_line("bg-2"));
    assert_eq!(shell.session.foreground_job(), None, "background job");
    shell.send("kill %1\n");
}

#[test]
fn program_status_support_query_is_answered_through_the_pty() {
    let mut shell = Shell::start("osc7501-query");
    // The program sends the probe and then DA1, as Claude Code does, and
    // reads each reply (the replies end with ESC \ and with `c`).
    shell.send(concat!(
        r#"stty -echo; printf '\e]7501;?\e\\\e[c'; "#,
        r#"IFS= read -r -s -t 10 -d '\' a; IFS= read -r -s -t 10 -d c b; stty echo; "#,
        r#"printf 'FIRST<%s>\n' "${a//$'\e'/ESC}"; printf 'SECOND<%s>\n' "${b//$'\e'/ESC}""#,
        "\n"
    ));
    shell.wait_until("the replies", |s| {
        s.text().lines().any(|l| l.starts_with("SECOND<"))
    });
    let text = shell.text();
    let line = |prefix: &str| {
        text.lines()
            .find(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("no {prefix} line in:\n{text}"))
            .to_owned()
    };
    let first = line("FIRST<");
    assert!(
        first.starts_with("FIRST<ESC]7501;?:states=idle,working,done,blocked,error"),
        "{first}"
    );
    let second = line("SECOND<");
    assert!(second.starts_with("SECOND<ESC[?"), "{second}");
    shell.finish();
}

fn left_press(x: f32, y: f32) -> sat_term::MouseEvent {
    sat_term::MouseEvent {
        action: sat_term::MouseAction::Press,
        button: Some(sat_term::MouseButton::Left),
        mods: sat_term::Mods::empty(),
        x,
        y,
        any_button_pressed: true,
    }
}

#[test]
fn a_mouse_report_arrives_whole_and_in_order_with_keys() {
    let mut shell = Shell::start_with("mouse-order", |o| o.cell_px = (10, 20));
    shell.send(
        "stty -icanon -echo -icrnl; printf '\\033[?1000h\\033[?1006h'; echo ready-$((40+2)); cat -vT\n",
    );
    shell.wait_until("cat", |s| s.has_line("ready-42"));
    shell.session.write_input(b"a").expect("key");
    // Cell column 6, row 4 (1-based).
    shell
        .session
        .send_mouse(&left_press(55.0, 70.0))
        .expect("mouse");
    shell.session.write_input(b"b").expect("key");
    shell.wait_until("the three inputs", |s| s.text().contains("a^[[<0;6;4Mb"));
    shell.send("\x03");
    shell.wait_until("the prompt", |s| s.text().trim_end().ends_with('$'));
    shell.send("true\n");
    shell.finish();
}

#[test]
fn a_mouse_report_does_not_scroll_or_clear_the_selection() {
    let mut session = session_with_selection();
    for n in 1..=50 {
        session.feed(format!("line {n}\r\n").as_bytes());
    }
    session.feed(b"\x1b[?1000h\x1b[?1006h");
    let at = |x: f64| sat_term::Pointer { x, y: 10.0 };
    let screen = session.screen_mut();
    screen.scroll_rows(-10);
    screen
        .selection_press(at(5.0), Duration::from_secs(5))
        .expect("press");
    screen.selection_drag(at(78.0)).expect("drag");
    screen.selection_release(at(78.0)).expect("release");
    assert!(screen.has_selection());
    session.send_mouse(&left_press(55.0, 70.0)).expect("mouse");
    let screen = session.screen();
    assert!(screen.has_selection());
    assert!(!screen.scroll_position().expect("position").at_bottom());
}

#[test]
fn an_empty_mouse_report_writes_nothing() {
    // No mode on: nothing is queued, so nothing waits for the PTY.
    let mut session = session_with_selection();
    session
        .send_mouse(&left_press(5.0, 5.0))
        .expect("mouse report");
    assert!(!session.wants_write());
    assert!(selected(&session));
}
