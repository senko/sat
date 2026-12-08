//! `sat-record`: records the PTY output of a program into a fixture file.
//!
//! ```text
//! sat-record --cols N --rows N --out FILE [--term NAME] [--cwd DIR]
//!            [--timeout SECS] -- CMD [ARGS...]
//! ```
//!
//! The program runs on a PTY with the child environment of ADR 0007. Every
//! output byte goes to FILE, unchanged, until the PTY closes. `FILE.meta`
//! holds `key = value` lines: cols, rows, term, command, exit, date. A
//! command that fails still gives both files, and sat-record then exits
//! with an error. On timeout FILE is removed. Only
//! non-interactive programs are supported (interactive recording is
//! milestone 3). util-linux `script` does not fit: it writes a header line
//! into its log.

use std::{
    ffi::OsString,
    fs::File,
    io::{BufWriter, Write as _},
    path::PathBuf,
    process::{ExitCode, ExitStatus},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sat_term::{Session, SessionOptions};

const USAGE: &str = "usage: sat-record --cols N --rows N --out FILE [--term NAME] [--cwd DIR] \
                     [--timeout SECS] -- CMD [ARGS...]";

struct Args {
    cols: u16,
    rows: u16,
    out: PathBuf,
    term: Option<String>,
    cwd: Option<PathBuf>,
    timeout: Duration,
    command: Vec<OsString>,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let (mut cols, mut rows, mut out, mut term, mut cwd) = (None, None, None, None, None);
    let mut timeout = Duration::from_secs(60);
    let mut command = Vec::new();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy().into_owned();
        if name == "--" {
            command.extend(args.by_ref());
            break;
        }
        let mut value = |what: &str| args.next().ok_or_else(|| format!("{what} needs a value"));
        match name.as_str() {
            "--cols" => cols = Some(parse_num(&value(&name)?, &name)?),
            "--rows" => rows = Some(parse_num(&value(&name)?, &name)?),
            "--out" => out = Some(PathBuf::from(value(&name)?)),
            "--term" => term = Some(value(&name)?.to_string_lossy().into_owned()),
            "--cwd" => cwd = Some(PathBuf::from(value(&name)?)),
            "--timeout" => {
                timeout = Duration::from_secs(parse_num::<u64>(&value(&name)?, &name)?);
            }
            _ => return Err(format!("unknown argument {name}")),
        }
    }
    if command.is_empty() {
        return Err("no command after --".into());
    }
    let cols: u16 = cols.ok_or("--cols is required")?;
    let rows: u16 = rows.ok_or("--rows is required")?;
    if cols == 0 || rows == 0 {
        return Err("--cols and --rows must be at least 1".into());
    }
    Ok(Args {
        cols,
        rows,
        out: out.ok_or("--out is required")?,
        term,
        cwd,
        timeout,
        command,
    })
}

fn parse_num<T: std::str::FromStr>(value: &OsString, name: &str) -> Result<T, String> {
    value
        .to_str()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("{name} needs a number"))
}

/// Formats seconds since the Unix epoch as `YYYY-MM-DDTHH:MM:SSZ`
/// (civil-from-days algorithm, proleptic Gregorian calendar).
fn format_utc(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn shell_word(arg: &OsString) -> String {
    let s = arg.to_string_lossy();
    let plain = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%".contains(c));
    if plain {
        s.into_owned()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn record(args: &Args) -> Result<(), String> {
    let mut session = Session::spawn(SessionOptions {
        program: args.command.first().cloned(),
        args: args.command.iter().skip(1).cloned().collect(),
        cwd: args.cwd.clone(),
        cols: args.cols,
        rows: args.rows,
        term: args.term.clone(),
        ..SessionOptions::default()
    })
    .map_err(|e| e.to_string())?;
    let file = File::create(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let mut out = BufWriter::new(file);
    let deadline = Instant::now() + args.timeout;
    let mut write_error = None;
    let mut term_used = args.term.clone().unwrap_or_default();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            drop(out);
            let _ = std::fs::remove_file(&args.out);
            return Err(format!(
                "timeout after {} s; removed {}",
                args.timeout.as_secs(),
                args.out.display()
            ));
        }
        session.poll(Some(left)).map_err(|e| e.to_string())?;
        let outcome = session
            .read_available_with(1 << 20, |chunk| {
                if let Err(e) = out.write_all(chunk) {
                    write_error = Some(e);
                }
            })
            .map_err(|e| e.to_string())?;
        if let Some(e) = write_error {
            return Err(format!("{}: {e}", args.out.display()));
        }
        if outcome.eof {
            break;
        }
    }
    out.flush().map_err(|e| e.to_string())?;
    let status = wait_for_exit(&mut session, deadline)?;
    if term_used.is_empty() {
        term_used = sat_term::env::choose_term(&std::env::vars_os().collect::<Vec<_>>()).into();
    }
    let date = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let command: Vec<String> = args.command.iter().map(shell_word).collect();
    let exit = status
        .code()
        .map_or_else(|| "signal".to_owned(), |c| c.to_string());
    let meta = format!(
        "cols = {}\nrows = {}\nterm = {}\ncommand = {}\nexit = {exit}\ndate = {}\n",
        args.cols,
        args.rows,
        term_used,
        command.join(" "),
        format_utc(date)
    );
    let mut meta_path = args.out.clone().into_os_string();
    meta_path.push(".meta");
    std::fs::write(&meta_path, meta)
        .map_err(|e| format!("{}: {e}", meta_path.to_string_lossy()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "the command failed (exit = {exit}); the recording was written"
        ))
    }
}

/// Waits until the child has exited, at most until `deadline`. After end
/// of file the child is exiting, so the wait is short.
fn wait_for_exit(session: &mut Session, deadline: Instant) -> Result<ExitStatus, String> {
    loop {
        if let Some(status) = session.try_wait().map_err(|e| e.to_string())? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err("the command closed its terminal but did not exit".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("sat-record: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match record(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sat-record: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(OsString::from))
    }

    #[test]
    fn parses_a_full_command_line() {
        let a = parse(&[
            "--cols", "80", "--rows", "24", "--out", "x.bin", "--term", "xterm", "--", "ls", "-l",
        ])
        .unwrap();
        assert_eq!((a.cols, a.rows), (80, 24));
        assert_eq!(a.term.as_deref(), Some("xterm"));
        assert_eq!(a.command, vec![OsString::from("ls"), "-l".into()]);
    }

    #[test]
    fn rejects_bad_command_lines() {
        assert!(parse(&["--cols", "80", "--rows", "24", "--out", "x"]).is_err());
        assert!(parse(&["--cols", "x", "--rows", "24", "--out", "x", "--", "ls"]).is_err());
        assert!(parse(&["--rows", "24", "--out", "x", "--", "ls"]).is_err());
        assert!(parse(&["--bogus", "--", "ls"]).is_err());
        assert!(parse(&["--cols"]).is_err());
    }

    #[test]
    fn formats_dates() {
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc(1_796_688_000 + 3661), "2026-12-08T01:01:01Z");
        assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn quotes_words() {
        assert_eq!(shell_word(&"ls".into()), "ls");
        assert_eq!(shell_word(&"a b".into()), "'a b'");
        assert_eq!(shell_word(&"it's".into()), "'it'\\''s'");
    }
}
