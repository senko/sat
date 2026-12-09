//! `sat-record`: records the PTY output of a program into a fixture file.
//!
//! ```text
//! sat-record --cols N --rows N --out FILE [--term NAME] [--cwd DIR]
//!            [--timeout SECS] [--script FILE] -- CMD [ARGS...]
//! ```
//!
//! The program runs on a PTY with the child environment of ADR 0007. Every
//! output byte goes to FILE, unchanged, until the PTY closes. `FILE.meta`
//! holds `key = value` lines: cols, rows, term, command, exit, date. A
//! command that fails still gives both files, and sat-record then exits
//! with an error. On timeout FILE is removed. util-linux `script` does not
//! fit: it writes a header line into its log.
//!
//! Interactive recording: `--script FILE` drives the program. The terminal
//! answers queries as sat does (`Session` writes the replies to the PTY
//! after every read). The script has one step per line (`expect`,
//! `expect-bytes`, `send`, `wait`, `focus`); a step may start with
//! `timeout=SECS` (default 30) and `optional`. The full grammar is in
//! docs/testing.md, "Fixture recorder".
//!
//! The default `--timeout` is 600 s with a script and 60 s without one. On
//! every way out (success, failed step, overall timeout, I/O error)
//! sat-record stops the program: SIGHUP to its process group, up to 2 s for
//! it to exit, then SIGKILL, and reaps it. A failed step gives an error;
//! the files stay for diagnosis. After the last step the program must exit
//! within 15 s. A scripted run also writes `FILE.timing` (one line per
//! read: `ms bytes`, ms since the start) and `FILE.steps` (one line per
//! step: `start_ms end_ms step`, with `(skipped)` after a skipped optional
//! step).
//!
//! Scrubbing: `sat-record --scrub IN OUT` copies a recording of a real
//! session so that it can become a fixture. It keeps the control
//! characters and escape sequences and replaces the content text with
//! filler of the same byte length (the full rules are in the `scrub`
//! module). `IN.timing` is copied; `IN.steps` and `IN.meta` are copied with
//! absolute paths replaced by `<path>`. The text that a script sent stays.

use std::{
    ffi::OsString,
    fmt::Write as _,
    fs::File,
    io::{BufWriter, Write as _},
    path::{Path, PathBuf},
    process::{ExitCode, ExitStatus},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sat_term::{Session, SessionOptions};

#[path = "sat-record/scrub.rs"]
mod scrub;

const USAGE: &str = "usage: sat-record --cols N --rows N --out FILE [--term NAME] [--cwd DIR] \
                     [--timeout SECS] [--script FILE] -- CMD [ARGS...]\n       \
                     sat-record --scrub IN OUT";

struct Args {
    cols: u16,
    rows: u16,
    out: PathBuf,
    term: Option<String>,
    cwd: Option<PathBuf>,
    timeout: Duration,
    script: Option<PathBuf>,
    command: Vec<OsString>,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let (mut cols, mut rows, mut out, mut term, mut cwd) = (None, None, None, None, None);
    let mut timeout = None;
    let mut script = None;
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
                timeout = Some(Duration::from_secs(parse_num::<u64>(
                    &value(&name)?,
                    &name,
                )?));
            }
            "--script" => script = Some(PathBuf::from(value(&name)?)),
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
        timeout: timeout.unwrap_or(Duration::from_secs(if script.is_some() { 600 } else { 60 })),
        script,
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
/// (proleptic Gregorian calendar). The date part is the civil-from-days
/// algorithm (the inverse is days-from-civil) by Howard Hinnant, public
/// domain: <https://howardhinnant.github.io/date_algorithms.html>.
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

/// `base` with `suffix` appended to the file name (`NAME.bin` and `.meta`
/// give `NAME.bin.meta`).
fn with_suffix(base: &Path, suffix: &str) -> PathBuf {
    let mut name = base.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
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

/// The default time limit of a script step.
const STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the program may take to exit after the last step.
const EXIT_GRACE: Duration = Duration::from_secs(15);
/// How long `stop_child` waits after SIGHUP, and after SIGKILL.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// The longest sleep in the loop while a script runs, so that steps that
/// wait for the screen are checked often.
const SCRIPT_TICK: Duration = Duration::from_millis(50);

/// What a script step does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StepAction {
    /// Wait until the visible screen text contains the text.
    Expect(String),
    /// Wait until the output so far contains the bytes.
    ExpectBytes(Vec<u8>),
    /// Send input.
    Send(Vec<u8>),
    /// Wait for a time.
    Wait(Duration),
    /// Report the focus (`true`: in).
    Focus(bool),
}

/// One line of a script.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    action: StepAction,
    /// The time limit of an expect step.
    timeout: Duration,
    /// An expect step that times out is skipped instead of failing.
    optional: bool,
    /// The line as written, without the `timeout=` prefix.
    text: String,
}

/// Decodes `\r`, `\n`, `\t`, `\e`, `\\` and `\xHH`.
fn unescape(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('t') => out.push(b'\t'),
            Some('e') => out.push(0x1b),
            Some('\\') => out.push(b'\\'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                let byte = u8::from_str_radix(&hex, 16)
                    .ok()
                    .filter(|_| hex.len() == 2)
                    .ok_or_else(|| format!("bad \\x escape in {text:?}"))?;
                out.push(byte);
            }
            _ => return Err(format!("bad escape in {text:?}")),
        }
    }
    Ok(out)
}

/// Parses a script: one step per line; empty lines and lines that start
/// with `#` are skipped. A line may start with `timeout=SECS`.
fn parse_script(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let mut line = raw.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |e: String| format!("script line {}: {e}", n + 1);
        let mut timeout = STEP_TIMEOUT;
        let mut optional = false;
        loop {
            if let Some(rest) = line.strip_prefix("timeout=") {
                let (secs, rest) = rest.split_once(' ').ok_or_else(|| at("no step".into()))?;
                timeout = Duration::from_secs(secs.parse().map_err(|_| at("bad timeout".into()))?);
                line = rest.trim_start();
            } else if let Some(rest) = line.strip_prefix("optional ") {
                optional = true;
                line = rest.trim_start();
            } else {
                break;
            }
        }
        let (verb, arg) = line.split_once(' ').unwrap_or((line, ""));
        let action = match verb {
            "expect" if !arg.is_empty() => StepAction::Expect(arg.to_owned()),
            "expect-bytes" if !arg.is_empty() => {
                StepAction::ExpectBytes(unescape(arg).map_err(at)?)
            }
            "send" => StepAction::Send(unescape(arg).map_err(at)?),
            "wait" => {
                let secs: f64 = arg.trim().parse().map_err(|_| at("bad seconds".into()))?;
                if !(0.0..=3600.0).contains(&secs) {
                    return Err(at("seconds out of range".into()));
                }
                StepAction::Wait(Duration::from_secs_f64(secs))
            }
            "focus" => match arg.trim() {
                "in" => StepAction::Focus(true),
                "out" => StepAction::Focus(false),
                _ => return Err(at("focus needs in or out".into())),
            },
            _ => return Err(at(format!("unknown step {line:?}"))),
        };
        steps.push(Step {
            action,
            timeout,
            optional,
            text: line.to_owned(),
        });
    }
    Ok(steps)
}

/// Runs the steps of a script one after the other.
struct Runner {
    steps: Vec<Step>,
    next: usize,
    started: Instant,
    /// Per finished step: start and end, in ms since the recording began.
    log: Vec<(u128, u128, bool)>,
}

/// Runs the action of `step` (number `index`, 0-based) and says whether
/// the step is finished. `waited` is the time since the step began.
fn step_ready(
    step: &Step,
    index: usize,
    session: &mut Session,
    output: &[u8],
    waited: Duration,
) -> Result<bool, String> {
    let ready = match &step.action {
        StepAction::Expect(text) => session
            .screen()
            .plain_text()
            .map_err(|e| e.to_string())?
            .contains(text.as_str()),
        StepAction::ExpectBytes(bytes) => output
            .windows(bytes.len().max(1))
            .any(|w| w == bytes.as_slice()),
        StepAction::Send(bytes) => {
            session.write_input(bytes).map_err(|e| e.to_string())?;
            true
        }
        StepAction::Focus(gained) => {
            if session.screen().encode_focus(*gained).is_none() {
                eprintln!(
                    "sat-record: warning: step {}: the program has not enabled focus \
                     reporting (mode 1004); nothing is sent: {}",
                    index + 1,
                    step.text
                );
            }
            session.send_focus(*gained).map_err(|e| e.to_string())?;
            true
        }
        StepAction::Wait(d) => waited >= *d,
    };
    Ok(ready)
}

impl Runner {
    fn new(steps: Vec<Step>, now: Instant) -> Self {
        Self {
            steps,
            next: 0,
            started: now,
            log: Vec::new(),
        }
    }

    fn done(&self) -> bool {
        self.next >= self.steps.len()
    }

    /// Runs steps until one has to wait. `output` is all output so far.
    fn advance(
        &mut self,
        session: &mut Session,
        output: &[u8],
        begin: Instant,
        now: Instant,
    ) -> Result<(), String> {
        while let Some(step) = self.steps.get(self.next) {
            let waited = now.saturating_duration_since(self.started);
            let ready = step_ready(step, self.next, session, output, waited)?;
            // The step timeout and `optional` do not apply to `wait`.
            let expired =
                !ready && waited >= step.timeout && !matches!(step.action, StepAction::Wait(_));
            if !(ready || expired && step.optional) {
                if expired {
                    return Err(format!(
                        "step {} timed out after {} s: {}",
                        self.next + 1,
                        step.timeout.as_secs(),
                        step.text
                    ));
                }
                break;
            }
            self.log.push((
                self.started.saturating_duration_since(begin).as_millis(),
                now.saturating_duration_since(begin).as_millis(),
                !ready,
            ));
            self.next += 1;
            self.started = now;
        }
        Ok(())
    }

    /// The `.steps` file: `start_ms end_ms step` per finished step.
    fn steps_file(&self) -> String {
        let mut text = String::new();
        for ((start, end, skipped), step) in self.log.iter().zip(&self.steps) {
            let note = if *skipped { " (skipped)" } else { "" };
            let _ = writeln!(text, "{start} {end} {}{note}", step.text);
        }
        text
    }
}

/// Records the program. On every way out (success, failed step, timeout,
/// I/O error) the child is stopped and reaped before this returns.
fn record(args: &Args) -> Result<(), String> {
    let steps = match &args.script {
        Some(path) => parse_script(
            &std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )?,
        None => Vec::new(),
    };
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
    let result = record_session(args, steps, &mut session);
    stop_child(&mut session);
    result
}

/// Stops the child: SIGHUP to its process group, up to `STOP_GRACE` for it
/// to exit, then SIGKILL; reaps it. Does nothing when it has exited.
fn stop_child(session: &mut Session) {
    use rustix::process::{Pid, Signal, kill_process_group};
    let exited = |session: &mut Session| !matches!(session.try_wait(), Ok(None));
    if exited(session) {
        return;
    }
    // The child is a session leader, so its process group has its pid.
    let Some(pid) = Pid::from_raw(i32::try_from(session.pid()).unwrap_or(0)) else {
        return;
    };
    for (signal, wait) in [(Signal::HUP, STOP_GRACE), (Signal::KILL, STOP_GRACE)] {
        let _ = kill_process_group(pid, signal);
        let until = Instant::now() + wait;
        while Instant::now() < until {
            if exited(session) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    eprintln!(
        "sat-record: the program (pid {}) did not exit after SIGKILL",
        session.pid()
    );
}

/// The state of one recording run.
struct Recording {
    out: BufWriter<File>,
    /// All output so far.
    output: Vec<u8>,
    /// The `.timing` text so far.
    timing: String,
    runner: Runner,
    begin: Instant,
    deadline: Instant,
}

/// How the recording loop ended.
enum LoopEnd {
    /// The overall timeout passed.
    Timeout,
    /// The PTY closed or a step failed (`Some`: the message).
    Finished(Option<String>),
}

fn record_session(args: &Args, steps: Vec<Step>, session: &mut Session) -> Result<(), String> {
    let file = File::create(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    let begin = Instant::now();
    let mut rec = Recording {
        out: BufWriter::new(file),
        output: Vec::new(),
        timing: String::new(),
        runner: Runner::new(steps, begin),
        begin,
        deadline: begin + args.timeout,
    };
    let failure = match record_loop(args, session, &mut rec)? {
        LoopEnd::Timeout => {
            let Recording { out, .. } = rec;
            drop(out);
            let _ = std::fs::remove_file(&args.out);
            return Err(format!(
                "timeout after {} s; removed {}",
                args.timeout.as_secs(),
                args.out.display()
            ));
        }
        LoopEnd::Finished(failure) => failure,
    };
    rec.out.flush().map_err(|e| e.to_string())?;
    if let Some(message) = failure {
        // The caller stops the program; the files stay for diagnosis.
        write_side_files(args, &rec.timing, &rec.runner);
        let screen = session.screen().plain_text().unwrap_or_default();
        eprintln!("sat-record: the screen at the failure:\n{screen}");
        return Err(format!("{message} (the program was stopped)"));
    }
    let status = wait_for_exit(session, rec.deadline)?;
    write_side_files(args, &rec.timing, &rec.runner);
    write_meta(args, status)
}

/// Reads the output and runs the script until the PTY closes, a step
/// fails or the overall timeout passes.
fn record_loop(args: &Args, session: &mut Session, rec: &mut Recording) -> Result<LoopEnd, String> {
    let scripted = args.script.is_some();
    let mut exit_by = None;
    loop {
        let now = Instant::now();
        let left = rec.deadline.saturating_duration_since(now);
        if left.is_zero() {
            return Ok(LoopEnd::Timeout);
        }
        if let Err(e) = rec.runner.advance(session, &rec.output, rec.begin, now) {
            return Ok(LoopEnd::Finished(Some(e)));
        }
        if rec.runner.done() && scripted {
            let by = *exit_by.get_or_insert(now + EXIT_GRACE);
            if now >= by {
                return Ok(LoopEnd::Finished(Some(
                    "the program did not exit after the last step".into(),
                )));
            }
        }
        let wait = if scripted {
            left.min(SCRIPT_TICK)
        } else {
            left
        };
        session.poll(Some(wait)).map_err(|e| e.to_string())?;
        if read_output(args, session, rec)? {
            let failure = match rec
                .runner
                .advance(session, &rec.output, rec.begin, Instant::now())
            {
                Err(e) => Some(e),
                Ok(()) if !rec.runner.done() => Some(format!(
                    "the program exited before step {}",
                    rec.runner.next + 1
                )),
                Ok(()) => None,
            };
            return Ok(LoopEnd::Finished(failure));
        }
    }
}

/// Reads what the PTY has: writes it to the file and records it in
/// `output` and `timing`. Returns true at end of file.
fn read_output(args: &Args, session: &mut Session, rec: &mut Recording) -> Result<bool, String> {
    let mut write_error = None;
    let outcome = session
        .read_available_with(1 << 20, |chunk| {
            if let Err(e) = rec.out.write_all(chunk) {
                write_error = Some(e);
            }
            rec.output.extend_from_slice(chunk);
            let ms = rec.begin.elapsed().as_millis();
            let _ = writeln!(rec.timing, "{ms} {}", chunk.len());
        })
        .map_err(|e| e.to_string())?;
    if let Some(e) = write_error {
        return Err(format!("{}: {e}", args.out.display()));
    }
    Ok(outcome.eof)
}

/// Writes `FILE.timing` and `FILE.steps` when the recording was scripted.
fn write_side_files(args: &Args, timing: &str, runner: &Runner) {
    if args.script.is_none() {
        return;
    }
    for (suffix, text) in [(".timing", timing), (".steps", &runner.steps_file())] {
        let path = with_suffix(&args.out, suffix);
        if let Err(e) = std::fs::write(&path, text) {
            eprintln!("sat-record: {}: {e}", path.display());
        }
    }
}

fn write_meta(args: &Args, status: ExitStatus) -> Result<(), String> {
    let term_used = args.term.clone().unwrap_or_else(|| {
        sat_term::env::choose_term(&std::env::vars_os().collect::<Vec<_>>()).into()
    });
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
    let meta_path = with_suffix(&args.out, ".meta");
    std::fs::write(&meta_path, meta).map_err(|e| format!("{}: {e}", meta_path.display()))?;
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

/// `--scrub IN OUT`: copies the recording and its side files, scrubbed.
fn scrub_files(input: &Path, output: &Path) -> Result<(), String> {
    let err = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let bytes = std::fs::read(input).map_err(|e| err(input, e))?;
    std::fs::write(output, scrub::scrub(&bytes)).map_err(|e| err(output, e))?;
    for suffix in [".timing", ".steps", ".meta"] {
        let (from, to) = (with_suffix(input, suffix), with_suffix(output, suffix));
        let Ok(text) = std::fs::read_to_string(&from) else {
            continue;
        };
        let text = if suffix == ".timing" {
            text
        } else {
            scrub::scrub_paths(&text)
        };
        std::fs::write(&to, text).map_err(|e| err(&to, e))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let argv: Vec<OsString> = std::env::args_os().skip(1).collect();
    if argv.first().is_some_and(|a| a == "--scrub") {
        let result = match argv.as_slice() {
            [_, input, output] => scrub_files(Path::new(input), Path::new(output)),
            _ => Err("--scrub needs IN and OUT".into()),
        };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("sat-record: {message}\n{USAGE}");
                ExitCode::from(2)
            }
        };
    }
    let args = match parse_args(argv) {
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
    fn parses_scripts() {
        let steps = parse_script(
            "# comment\n\nexpect Do you trust\ntimeout=5 expect-bytes \\e]7501;state=done\n\
             send \\r\\x03a\\\\\ntimeout=2 optional expect maybe\nwait 0.5\nfocus out\nfocus in\n",
        )
        .unwrap();
        assert_eq!(steps.len(), 7);
        assert_eq!(steps[0].action, StepAction::Expect("Do you trust".into()));
        assert_eq!(steps[1].timeout, Duration::from_secs(5));
        assert_eq!(
            steps[1].action,
            StepAction::ExpectBytes(b"\x1b]7501;state=done".to_vec())
        );
        assert_eq!(steps[2].action, StepAction::Send(b"\r\x03a\\".to_vec()));
        assert!(steps[3].optional && steps[3].timeout == Duration::from_secs(2));
        assert_eq!(
            steps[4].action,
            StepAction::Wait(Duration::from_millis(500))
        );
        assert_eq!(steps[5].action, StepAction::Focus(false));
        assert_eq!(steps[6].action, StepAction::Focus(true));
    }

    #[test]
    fn rejects_bad_scripts() {
        for bad in [
            "bogus",
            "expect",
            "send \\q",
            "send \\x4",
            "wait x",
            "wait -1",
            "focus up",
            "timeout=x expect a",
            "timeout=5",
        ] {
            assert!(parse_script(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn quotes_words() {
        assert_eq!(shell_word(&"ls".into()), "ls");
        assert_eq!(shell_word(&"a b".into()), "'a b'");
        assert_eq!(shell_word(&"it's".into()), "'it'\\''s'");
    }
}
