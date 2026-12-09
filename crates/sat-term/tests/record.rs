//! Tests of the fixture recorder `sat-record`.

use std::{
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

#[allow(
    dead_code,
    reason = "the helpers are shared by several test binaries; each uses a part"
)]
mod common;

const RECORD: &str = env!("CARGO_BIN_EXE_sat-record");

fn out_dir(name: &str) -> PathBuf {
    common::scratch("record", name)
}

#[test]
fn records_output_and_meta() {
    let dir = out_dir("ok");
    let out = dir.join("hello.bin");
    let status = Command::new(RECORD)
        .args([
            "--cols",
            "70",
            "--rows",
            "20",
            "--term",
            "xterm-test",
            "--out",
        ])
        .arg(&out)
        .arg("--cwd")
        .arg(&dir)
        .args(["--", "sh", "-c", "pwd; printf 'a\\033[1mb\\033[0m\\n'"])
        .status()
        .expect("run sat-record");
    assert!(status.success());
    let bytes = std::fs::read(&out).expect("recording");
    let canonical = dir.canonicalize().expect("canonicalize");
    let expected = format!("{}\r\na\x1b[1mb\x1b[0m\r\n", canonical.display());
    assert_eq!(String::from_utf8_lossy(&bytes), expected);
    let meta = std::fs::read_to_string(dir.join("hello.bin.meta")).expect("meta");
    let lines: Vec<&str> = meta.lines().collect();
    assert_eq!(lines.first(), Some(&"cols = 70"));
    assert_eq!(lines.get(1), Some(&"rows = 20"));
    assert_eq!(lines.get(2), Some(&"term = xterm-test"));
    assert!(
        lines
            .get(3)
            .is_some_and(|l| l.starts_with("command = sh -c "))
    );
    assert_eq!(lines.get(4), Some(&"exit = 0"));
    assert!(lines.get(5).is_some_and(|l| l.starts_with("date = 20")));
}

#[test]
fn failing_command_is_recorded_with_its_exit_status() {
    let dir = out_dir("fail");
    let out = dir.join("fail.bin");
    let status = Command::new(RECORD)
        .args(["--cols", "40", "--rows", "10", "--out"])
        .arg(&out)
        .args(["--", "sh", "-c", "echo oops; exit 7"])
        .status()
        .expect("run sat-record");
    assert_eq!(status.code(), Some(1));
    assert_eq!(std::fs::read(&out).expect("recording"), b"oops\r\n");
    let meta = std::fs::read_to_string(dir.join("fail.bin.meta")).expect("meta");
    assert!(meta.lines().any(|l| l == "exit = 7"), "{meta}");
}

#[test]
fn zero_size_is_rejected() {
    let output = Command::new(RECORD)
        .args([
            "--cols", "0", "--rows", "10", "--out", "x.bin", "--", "true",
        ])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn bad_arguments_fail_with_usage() {
    let output = Command::new(RECORD).arg("--cols").output().expect("run");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage:"));
}

#[test]
fn unknown_program_fails() {
    let dir = out_dir("missing");
    let status = Command::new(RECORD)
        .args(["--cols", "80", "--rows", "24", "--out"])
        .arg(dir.join("x.bin"))
        .args(["--", "/nonexistent/sat-test-program"])
        .status()
        .expect("run");
    assert_eq!(status.code(), Some(1));
}

const ASK: &str = "printf 'name? '; read n; printf 'hi %s\\n' \"$n\"; printf '\\033[?1004h'; \
                   IFS= read -r -n 3 f; printf 'focus:'; printf %s \"$f\" | od -c | head -1";

fn scripted(dir: &Path, script: &str) -> (ExitStatus, String) {
    let script_path = dir.join("s.txt");
    std::fs::write(&script_path, script).expect("write the script");
    let output = Command::new(RECORD)
        .args(["--cols", "60", "--rows", "10", "--timeout", "30", "--out"])
        .arg(dir.join("s.bin"))
        .arg("--script")
        .arg(&script_path)
        .args(["--", "bash", "-c", ASK])
        .output()
        .expect("run sat-record");
    (
        output.status,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn script_drives_the_program_and_writes_timing_and_steps() {
    let dir = out_dir("script");
    let (status, err) = scripted(
        &dir,
        "expect name?\nsend bob\\r\nexpect-bytes hi bob\nwait 0.2\nfocus out\n",
    );
    assert!(status.success(), "{err}");
    let bin = std::fs::read(dir.join("s.bin")).expect("recording");
    let text = String::from_utf8_lossy(&bin);
    assert!(text.contains("hi bob"), "{text:?}");
    assert!(text.contains("focus:"), "{text:?}");
    let timing = std::fs::read_to_string(dir.join("s.bin.timing")).expect("timing");
    let total: usize = timing
        .lines()
        .map(|l| {
            l.split(' ')
                .nth(1)
                .and_then(|n| n.parse::<usize>().ok())
                .expect("byte count")
        })
        .sum();
    assert_eq!(total, bin.len());
    let steps = std::fs::read_to_string(dir.join("s.bin.steps")).expect("steps");
    assert_eq!(steps.lines().count(), 5, "{steps}");
    assert!(
        steps
            .lines()
            .next()
            .is_some_and(|l| l.ends_with(" expect name?"))
    );
}

#[test]
fn failed_step_stops_the_program() {
    let dir = out_dir("script-fail");
    let (status, err) = scripted(&dir, "expect name?\ntimeout=1 expect never appears\n");
    assert_eq!(status.code(), Some(1));
    assert!(err.contains("step 2 timed out"), "{err}");
    assert!(dir.join("s.bin").exists());
}

#[test]
fn failed_step_kills_a_program_that_ignores_sighup() {
    let dir = out_dir("script-kill");
    let pid_file = dir.join("pid");
    let script_path = dir.join("s.txt");
    std::fs::write(
        &script_path,
        "expect ready\ntimeout=1 expect never appears\n",
    )
    .expect("write the script");
    let program = format!(
        "trap '' HUP; echo $$ > {}; printf ready; sleep 1000",
        pid_file.display()
    );
    let output = Command::new(RECORD)
        .args(["--cols", "60", "--rows", "10", "--timeout", "30", "--out"])
        .arg(dir.join("s.bin"))
        .arg("--script")
        .arg(&script_path)
        .args(["--", "sh", "-c", &program])
        .output()
        .expect("run sat-record");
    assert_eq!(output.status.code(), Some(1));
    let pid = std::fs::read_to_string(&pid_file).expect("pid file");
    let proc = PathBuf::from("/proc").join(pid.trim());
    assert!(!proc.exists(), "the program {pid} is still running");
}

#[test]
fn focus_without_mode_1004_warns() {
    let dir = out_dir("script-focus");
    let script_path = dir.join("s.txt");
    std::fs::write(&script_path, "expect ready\nfocus in\n").expect("write the script");
    let output = Command::new(RECORD)
        .args(["--cols", "60", "--rows", "10", "--timeout", "30", "--out"])
        .arg(dir.join("s.bin"))
        .arg("--script")
        .arg(&script_path)
        .args(["--", "sh", "-c", "printf ready; sleep 0.5"])
        .output()
        .expect("run sat-record");
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{err}");
    assert!(err.contains("mode 1004"), "{err}");
}

#[test]
fn bad_script_fails_before_starting() {
    let dir = out_dir("script-bad");
    let (status, err) = scripted(&dir, "frobnicate\n");
    assert_eq!(status.code(), Some(1));
    assert!(err.contains("script line 1"), "{err}");
}

#[test]
fn scrub_copies_a_recording_and_its_side_files() {
    let dir = out_dir("scrub");
    let (input, output) = (dir.join("in.bin"), dir.join("out.bin"));
    let raw = "\x1b[1mSecret name\x1b[0m\x1b]0;Title \u{e9}\x07\x1b]7501;state=done\x1b\\\r\n";
    std::fs::write(&input, raw).expect("write");
    std::fs::write(dir.join("in.bin.timing"), "5 10\n7 20\n").expect("timing");
    std::fs::write(dir.join("in.bin.steps"), "0 1 send cd /home/me/x\n").expect("steps");
    std::fs::write(
        dir.join("in.bin.meta"),
        "cols = 80\ncommand = /usr/bin/claude\n",
    )
    .expect("meta");
    let status = Command::new(RECORD)
        .arg("--scrub")
        .arg(&input)
        .arg(&output)
        .status()
        .expect("run sat-record");
    assert!(status.success());
    let scrubbed = std::fs::read_to_string(&output).expect("output");
    assert_eq!(
        scrubbed,
        "\x1b[1mxxxxxxxxxxx\x1b[0m\x1b]0;xxxxxx\u{e9}\x07\x1b]7501;state=done\x1b\\\r\n"
    );
    let side = |suffix: &str| std::fs::read_to_string(dir.join(format!("out.bin{suffix}")));
    assert_eq!(side(".timing").expect("timing"), "5 10\n7 20\n");
    assert_eq!(side(".steps").expect("steps"), "0 1 send cd <path>\n");
    assert_eq!(
        side(".meta").expect("meta"),
        "cols = 80\ncommand = <path>\n"
    );
    // A missing input is an error and gives no output file.
    let status = Command::new(RECORD)
        .arg("--scrub")
        .arg(dir.join("none.bin"))
        .arg(dir.join("none-out.bin"))
        .status()
        .expect("run sat-record");
    assert_eq!(status.code(), Some(2));
    assert!(!dir.join("none-out.bin").exists());
}
