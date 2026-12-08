//! Tests of the fixture recorder `sat-record`.

use std::{path::Path, process::Command};

const RECORD: &str = env!("CARGO_BIN_EXE_sat-record");

fn out_dir(name: &str) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("record-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the directory");
    dir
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
