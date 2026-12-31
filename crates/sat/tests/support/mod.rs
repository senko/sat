//! The GUI test harness (ADR 0005, ADR 0008).
//!
//! Each test gets a private Xvfb display, a private `dbus-daemon` session
//! bus and a sat process with a cleared environment. The caller's
//! `DISPLAY`, `WAYLAND_DISPLAY` and `DBUS_SESSION_BUS_ADDRESS` are never
//! passed on, so `cargo test` opens no window on the user's session, from
//! any terminal. The tests call sat through its D-Bus automation interface.
//!
//! Every wait has a deadline and the harness does not sleep to wait: it
//! waits on pipes, process IDs (pidfd), D-Bus signals and frames of sat's
//! window (`WaitFrames`). The tests of real timers (`activity.rs`) sleep on
//! purpose, with [`sleep_until`] or `std::thread::sleep`. A guard stops
//! the processes (SIGTERM, then SIGKILL) when it is dropped, also when the
//! test panics.
//!
//! sat gets a fixed font set: `FONTCONFIG_FILE` points to `fonts/fonts.conf`
//! (see [`FONT_FILES`]), with the font cache in the test's directory.
//! Golden screenshots are compared in [`golden`]. Real pointer and key
//! input goes through [`xtest`] (ADR 0015).
//!
//! Every test binary includes this module and uses a part of it.

#![allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]

pub(crate) mod corpus;
pub(crate) mod golden;
pub(crate) mod kitty;
pub(crate) mod xtest;

use std::{
    io::{BufRead, BufReader, Read},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use gtk::{
    gio::{self, prelude::*},
    glib,
};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    process::{Pid, PidfdFlags, Signal, kill_process, pidfd_open},
};

/// The bus name, interface and object path of the automation interface.
const BUS_NAME: &str = "net.senko.Sat.Automation";
const INTERFACE: &str = "net.senko.Sat.Automation";
const OBJECT_PATH: &str = "/net/senko/Sat/Automation";

/// The line that sat prints when the automation interface is ready.
const READY_LINE: &str = "sat-automation-ready";

/// Pixels that the window default size has more than the window size that
/// `WindowSize` reports (the window frame, one value for both axes).
const WINDOW_SHADOW: i32 = 10;

/// The size and depth of the virtual screen ([`Sat::start_on_screen`]
/// changes it).
pub(crate) const SCREEN: &str = "1920x1080x24";

/// How long Xvfb, dbus-daemon and sat may take to start.
const START_DEADLINE: Duration = Duration::from_secs(60);

/// The deadline for one D-Bus call that does not wait for the screen.
const CALL_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a stopped process may take to exit after SIGTERM.
const TERM_DEADLINE: Duration = Duration::from_secs(3);

/// The font files that `fonts/fonts.conf` loads, and their Debian packages.
const FONT_FILES: [(&str, &str); 7] = [
    (
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "fonts-dejavu-mono",
    ),
    (
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "fonts-dejavu-mono",
    ),
    (
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Oblique.ttf",
        "fonts-dejavu-mono",
    ),
    (
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-BoldOblique.ttf",
        "fonts-dejavu-mono",
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
        "fonts-noto-color-emoji",
    ),
    (
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "fonts-droid-fallback",
    ),
    // Included by fonts.conf: scales the bitmap emoji font to the size.
    (
        "/usr/share/fontconfig/conf.avail/10-scale-bitmap-fonts.conf",
        "fontconfig-config",
    ),
];

/// The fontconfig file of the GUI tests. Panics, naming the Debian
/// package, when a font file that it loads is missing.
fn fontconfig_file() -> PathBuf {
    for (file, package) in FONT_FILES {
        assert!(
            Path::new(file).is_file(),
            "the GUI tests need {file}: install the Debian package {package}"
        );
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts/fonts.conf")
}

/// Creates a fresh directory for one test run under `CARGO_TARGET_TMPDIR`.
/// The longest path that a Unix socket address can hold (`sun_path`,
/// 108 bytes with the terminating NUL), minus room for the socket names
/// that the bus and GTK create in the runtime directory.
const MAX_RUNTIME_DIR_LEN: usize = 80;

/// The runtime directory of the test in `dir`: `dir/r`, or, when that path
/// is too long for socket addresses (a checkout deep in the file system,
/// for example an agent's work tree), `sat-test-<test dir name>` in the
/// user's `$XDG_RUNTIME_DIR`. [`ShortRuntimeDir`] removes the latter.
fn runtime_dir(dir: &Path) -> PathBuf {
    let inside = dir.join("r");
    if inside.as_os_str().len() <= MAX_RUNTIME_DIR_LEN {
        return inside;
    }
    match (std::env::var_os("XDG_RUNTIME_DIR"), dir.file_name()) {
        (Some(base), Some(name)) => {
            let mut short = std::ffi::OsString::from("sat-test-");
            short.push(name);
            Path::new(&base).join(short)
        }
        _ => inside,
    }
}

/// A runtime directory outside the test directory; removed on drop.
struct ShortRuntimeDir(PathBuf);

impl Drop for ShortRuntimeDir {
    fn drop(&mut self) {
        // A helper that the private bus started can still write here while
        // it exits; one retry removes what it wrote.
        for _ in 0..2 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                break;
            }
        }
    }
}

/// A fresh directory for one test. The name stays short, because the
/// runtime directory inside it holds Unix sockets (see
/// [`MAX_RUNTIME_DIR_LEN`]); `name` only helps to find the directory.
fn fresh_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    // Plain characters only: the path goes into a desktop file and a
    // config value without quoting (`install_openers`).
    let short: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(8)
        .collect();
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("g{}-{n}-{short}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the test directory");
    dir.canonicalize().expect("canonicalize the test directory")
}

fn pid_of(child: &Child) -> Option<Pid> {
    Pid::from_raw(i32::try_from(child.id()).ok()?)
}

/// Waits until `child` exits, at most `timeout`. Returns `None` on timeout.
/// Waits on a pidfd, so it neither sleeps nor spins.
pub(crate) fn wait_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    if let Ok(Some(status)) = child.try_wait() {
        return Some(status);
    }
    let pidfd = pidfd_open(pid_of(child)?, PidfdFlags::empty()).ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let spec = Timespec {
            tv_sec: i64::try_from(left.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(left.subsec_nanos()),
        };
        let mut fds = [PollFd::new(&pidfd, PollFlags::IN)];
        match poll(&mut fds, Some(&spec)) {
            Ok(0) => return None,
            Ok(_) => return child.wait().ok(),
            Err(Errno::INTR) => {}
            Err(_) => return child.try_wait().ok().flatten(),
        }
    }
}

/// One process as `/proc/PID/stat` describes it.
#[derive(Debug, Clone, Copy)]
struct ProcStat {
    pid: u32,
    /// The state letter (`Z` for a zombie).
    state: char,
    ppid: u32,
}

/// All processes, from a scan of `/proc`
/// (<https://man7.org/linux/man-pages/man5/proc_pid_stat.5.html>).
fn processes() -> Vec<ProcStat> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // `pid (comm) state ppid ...`; comm may contain spaces and ')'.
        let Some((_, rest)) = stat.rsplit_once(") ") else {
            continue;
        };
        let mut fields = rest.split(' ');
        let state = fields.next().and_then(|f| f.chars().next());
        let ppid = fields.next().and_then(|f| f.parse::<u32>().ok());
        if let (Some(state), Some(ppid)) = (state, ppid) {
            all.push(ProcStat { pid, state, ppid });
        }
    }
    all
}

/// A child process that the guard stops when dropped.
struct Proc {
    name: &'static str,
    child: Child,
}

impl Proc {
    fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Ok(Some(_)) = self.child.try_wait() {
            return;
        }
        if let Some(pid) = pid_of(&self.child) {
            let _ = kill_process(pid, Signal::TERM);
        }
        if wait_exit(&mut self.child, TERM_DEADLINE).is_none() {
            eprintln!(
                "{} (pid {}) ignored SIGTERM; killing it",
                self.name,
                self.pid()
            );
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Sends each line of `stream` to a channel, from a thread that ends with
/// the stream. Lets the caller wait for a line with a deadline.
fn lines_of(stream: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

/// Waits for a line that satisfies `accept`; panics on end of stream or
/// at the deadline.
fn wait_line(rx: &mpsc::Receiver<String>, what: &str, accept: impl Fn(&str) -> bool) -> String {
    let deadline = Instant::now() + START_DEADLINE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) if accept(&line) => return line,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("timeout waiting for {what}"),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("the process ended before {what}")
            }
        }
    }
}

fn start_xvfb(screen: &str) -> (Proc, String) {
    let mut child = Command::new("Xvfb")
        .args([
            "-displayfd",
            "1",
            "-screen",
            "0",
            screen,
            "-nolisten",
            "tcp",
        ])
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start Xvfb (is it installed?)");
    let stdout = child.stdout.take().expect("Xvfb stdout is piped");
    let proc = Proc {
        name: "Xvfb",
        child,
    };
    let number = wait_line(&lines_of(stdout), "the Xvfb display number", |l| {
        l.trim().parse::<u32>().is_ok()
    });
    (proc, format!(":{}", number.trim()))
}

/// The configuration of the private bus: the policy of the standard
/// session bus, but no service directories. So the bus starts no service
/// on demand (document portal, gvfs and others): nothing outside sat runs
/// on it, and nothing writes into the runtime directory after the test.
/// The socket is in the test's runtime directory.
/// <https://dbus.freedesktop.org/doc/dbus-daemon.1.html>
fn bus_config(runtime: &Path) -> String {
    format!(
        r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
        runtime.display()
    )
}

fn start_bus(runtime: &Path) -> (Proc, String) {
    let config = runtime.join("bus.conf");
    std::fs::write(&config, bus_config(runtime)).expect("write the bus configuration");
    let mut config_arg = std::ffi::OsString::from("--config-file=");
    config_arg.push(&config);
    let mut child = Command::new("dbus-daemon")
        .arg(config_arg)
        .args(["--nofork", "--print-address=1"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_RUNTIME_DIR", runtime)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start dbus-daemon (is it installed?)");
    let stdout = child.stdout.take().expect("dbus-daemon stdout is piped");
    let proc = Proc {
        name: "dbus-daemon",
        child,
    };
    let address = wait_line(&lines_of(stdout), "the dbus-daemon address", |l| {
        l.starts_with("unix:")
    });
    (proc, address.trim().to_owned())
}

/// A running sat with its private display and bus.
pub(crate) struct Sat {
    // Field order is drop order: the client first, then sat, bus, display.
    client: gio::DBusConnection,
    process: Proc,
    _bus: Proc,
    _xvfb: Proc,
    dir: PathBuf,
    display: String,
    address: String,
    extra_env: Vec<(String, String)>,
    /// Dropped last, after the processes have stopped.
    _short_runtime: Option<ShortRuntimeDir>,
}

/// The sat command with the cleared test environment of `dir`, plus
/// `extra_env`.
fn sat_command(
    dir: &Path,
    display: &str,
    address: &str,
    automation: bool,
    extra_env: &[(&str, &str)],
) -> Command {
    let home = dir.join("home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_sat"));
    if automation {
        command.arg("--automation");
    }
    command
        .env_clear()
        .env("DISPLAY", display)
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .env("GDK_BACKEND", "x11")
        .env("GSK_RENDERER", "cairo")
        .env("GSETTINGS_BACKEND", "memory")
        .env("GTK_A11Y", "none")
        .env("NO_AT_BRIDGE", "1")
        // No gvfs and no portals: they would start helper daemons on the
        // private bus, which write into the runtime directory.
        .env("GIO_USE_VFS", "local")
        .env("GDK_DEBUG", "no-portals")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".data"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_STATE_HOME", home.join(".state"))
        .env("XDG_DATA_DIRS", data_dirs(dir))
        .env("XDG_RUNTIME_DIR", runtime_dir(dir))
        .env("SHELL", "/bin/bash")
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("PS1", "$ ")
        .env("FONTCONFIG_FILE", fontconfig_file())
        .envs(extra_env.iter().copied())
        .stdin(Stdio::null());
    command
}

/// The config file that the tests write by default: an explicit font, so
/// that the goldens do not depend on GNOME's default font (docs/config.md).
pub(crate) const TEST_CONFIG: &str = "font-family = DejaVu Sans Mono\nfont-size = 11\n";

/// The system data directories (the default `XDG_DATA_DIRS`) that
/// [`mirror_data_dirs`] copies for sat.
const SYSTEM_DATA_DIRS: [&str; 2] = ["/usr/local/share", "/usr/share"];

/// The mirror of [`SYSTEM_DATA_DIRS`] number `i` in the test's directory.
fn data_dir(dir: &Path, i: usize) -> PathBuf {
    dir.join("xdg").join(i.to_string())
}

/// `XDG_DATA_DIRS` for sat: the mirrors of [`mirror_data_dirs`].
fn data_dirs(dir: &Path) -> std::ffi::OsString {
    let dirs = (0..SYSTEM_DATA_DIRS.len()).map(|i| data_dir(dir, i));
    std::env::join_paths(dirs).expect("the test directory has no ':'")
}

/// Mirrors each of [`SYSTEM_DATA_DIRS`] in the test's directory with a
/// symbolic link per entry, except `applications`. So GIO's application
/// database in sat holds only the fake handlers of [`install_openers`] in
/// the private `XDG_DATA_HOME`, and a GUI test can never start an
/// application of the system, while GTK still finds the schemas, icons,
/// themes and MIME data. A missing system directory gives an empty mirror.
fn mirror_data_dirs(dir: &Path) {
    for (i, system) in SYSTEM_DATA_DIRS.iter().enumerate() {
        let mirror = data_dir(dir, i);
        std::fs::create_dir_all(&mirror).expect("create a data directory mirror");
        let Ok(entries) = std::fs::read_dir(system) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name == "applications" {
                continue;
            }
            std::os::unix::fs::symlink(entry.path(), mirror.join(&name))
                .expect("link a system data directory entry");
        }
    }
}

/// In a config text for the `start_with_config` family, this token
/// becomes the absolute path of the recording `link-command` program (see
/// [`Opened`]), for example `link-command = @recorder@ --new %s`.
pub(crate) const RECORDER: &str = "@recorder@";

/// The label of the records of the fake default handler.
pub(crate) const BY_HANDLER: &str = "handler";

/// The label of the records of the [`RECORDER`] command.
pub(crate) const BY_COMMAND: &str = "command";

/// The URI schemes that the fake default handler takes. Other schemes have
/// no handler in the GUI tests (`http` among them).
pub(crate) const HANDLED_SCHEMES: [&str; 2] = ["https", "mailto"];

/// One start of a recording opener, as [`Sat::opened`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Opened {
    /// [`BY_HANDLER`] or [`BY_COMMAND`].
    pub(crate) by: String,
    /// `XDG_ACTIVATION_TOKEN` in its environment (empty when not set).
    pub(crate) token: String,
    /// `TERM` in its environment (empty when not set).
    pub(crate) term: String,
    /// Its arguments, without the program.
    pub(crate) args: Vec<String>,
}

/// The directory in which the recording openers write their records.
fn opened_dir(dir: &Path) -> PathBuf {
    dir.join("opened")
}

/// The recording opener with `label`: a shell script that writes the
/// label, `XDG_ACTIVATION_TOKEN`, `TERM` and each argument, each followed
/// by a NUL byte, into a new file in [`opened_dir`] (a temporary file,
/// then a rename, so that a reader never sees half a record). The names
/// sort in the order of the starts.
fn recorder_script(dir: &Path, label: &str) -> String {
    let out = opened_dir(dir);
    let out = out.display();
    format!(
        "#!/bin/sh\n\
         # A recording opener of sat's GUI tests (tests/support/mod.rs).\n\
         tmp='{out}/.'$$\n\
         {{\n\
         printf '%s\\0' '{label}' \"${{XDG_ACTIVATION_TOKEN-}}\" \"${{TERM-}}\"\n\
         for a in \"$@\"; do printf '%s\\0' \"$a\"; done\n\
         }} > \"$tmp\"\n\
         mv \"$tmp\" '{out}/'\"$(date +%s%N)-$$\"\n"
    )
}

/// The path of the [`RECORDER`] command.
fn recorder_path(dir: &Path) -> PathBuf {
    dir.join("bin").join(BY_COMMAND)
}

/// Installs the recording openers before sat starts: the [`RECORDER`]
/// command, and a fake default handler for [`HANDLED_SCHEMES`] (a desktop
/// file in the private `XDG_DATA_HOME/applications` and the defaults in
/// `XDG_CONFIG_HOME/mimeapps.list`) that runs the same script with the
/// label [`BY_HANDLER`].
/// <https://specifications.freedesktop.org/desktop-entry-spec/latest/>,
/// <https://specifications.freedesktop.org/mime-apps-spec/latest/>.
fn install_openers(dir: &Path, home: &Path) {
    // The paths go into a desktop file's `Exec` key and a config value
    // without quoting.
    let plain = |p: &Path| {
        p.to_str().is_some_and(|s| {
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        })
    };
    assert!(
        plain(dir),
        "the test directory needs a plain path: {}",
        dir.display()
    );
    std::fs::create_dir_all(opened_dir(dir)).expect("create the record directory");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("create the script directory");
    for label in [BY_COMMAND, BY_HANDLER] {
        let script = bin.join(label);
        std::fs::write(&script, recorder_script(dir, label)).expect("write a recording opener");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("make a recording opener executable");
    }
    let types: String = HANDLED_SCHEMES
        .iter()
        .map(|s| ["x-scheme-handler/", s, ";"].concat())
        .collect();
    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName=sat test handler\n\
         Exec={} %u\nMimeType={types}\nNoDisplay=true\nStartupNotify=true\n",
        bin.join(BY_HANDLER).display()
    );
    let applications = home.join(".data/applications");
    std::fs::create_dir_all(&applications).expect("create the applications directory");
    std::fs::write(applications.join("sat-test-handler.desktop"), desktop)
        .expect("write the fake handler");
    let defaults: String = HANDLED_SCHEMES
        .iter()
        .map(|s| ["x-scheme-handler/", s, "=sat-test-handler.desktop\n"].concat())
        .collect();
    let config = home.join(".config");
    std::fs::create_dir_all(&config).expect("create XDG_CONFIG_HOME");
    std::fs::write(
        config.join("mimeapps.list"),
        format!("[Default Applications]\n{defaults}"),
    )
    .expect("write mimeapps.list");
}

/// Parses one record of a recording opener (see [`recorder_script`]).
fn parse_record(bytes: &[u8]) -> Opened {
    let text = String::from_utf8(bytes.to_vec()).expect("a record is UTF-8");
    let mut fields: Vec<String> = text
        .strip_suffix('\0')
        .unwrap_or_else(|| panic!("a record ends with NUL: {text:?}"))
        .split('\0')
        .map(str::to_owned)
        .collect();
    assert!(fields.len() >= 3, "a short record: {text:?}");
    let args = fields.split_off(3);
    let [by, token, term] = <[String; 3]>::try_from(fields).expect("three fields");
    Opened {
        by,
        token,
        term,
        args,
    }
}

/// A file that the harness writes before sat starts: a path relative to
/// the test's `HOME`, and the bytes.
pub(crate) type HomeFile<'a> = (&'a str, &'a [u8]);

/// The state file, relative to the test's `HOME` (the harness sets
/// `XDG_STATE_HOME` to `HOME/.state`).
pub(crate) const STATE_FILE: &str = ".state/sat/state.json";

/// One project as `Projects()` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProjectInfo {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) dir: String,
    pub(crate) shells: Vec<u64>,
}

/// The project palette as `PaletteState()` reports it.
#[derive(Debug, Clone)]
pub(crate) struct Palette {
    pub(crate) open: bool,
    /// Name and start directory of each row.
    pub(crate) rows: Vec<(String, String)>,
    pub(crate) selected: Option<usize>,
    pub(crate) query: String,
}

impl Palette {
    /// The row names.
    pub(crate) fn names(&self) -> Vec<&str> {
        self.rows.iter().map(|(n, _)| n.as_str()).collect()
    }
}

/// The open dialog as `Alert()` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Alert {
    pub(crate) heading: String,
    pub(crate) body: String,
    /// The response IDs, Cancel first.
    pub(crate) responses: Vec<String>,
}

/// A widget as `WidgetState()` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WidgetState {
    pub(crate) visible: bool,
    pub(crate) sensitive: bool,
    /// The text of an editable, else empty.
    pub(crate) text: String,
}

/// The bounds of a widget as `WidgetBounds()` reports them: logical
/// pixels in the window's X surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Bounds {
    /// The point at the fractions `fx` of the width and `fy` of the height
    /// (0.5, 0.5: the middle).
    pub(crate) fn at(&self, fx: f64, fy: f64) -> (f64, f64) {
        (self.x + self.width * fx, self.y + self.height * fy)
    }

    /// A point in the upper half (a quarter of the height from the top),
    /// a third of the width from the left (away from the row's buttons).
    pub(crate) fn upper(&self) -> (f64, f64) {
        self.at(0.33, 0.25)
    }

    /// A point in the lower half, as [`Bounds::upper`].
    pub(crate) fn lower(&self) -> (f64, f64) {
        self.at(0.33, 0.75)
    }
}

/// The link under the pointer as `LinkHover()` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinkHover {
    /// Empty when the view shows no link.
    pub(crate) target: String,
    /// Row, first column, last column (both inclusive).
    pub(crate) spans: Vec<(u16, u16, u16)>,
    pub(crate) tooltip: String,
}

/// One image of the last frame as `Images()` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DrawnImage {
    pub(crate) id: u32,
    /// `below-background`, `below-text` or `above-text`.
    pub(crate) layer: String,
    pub(crate) z: i32,
    /// The destination after the cut at the grid, in device pixels from
    /// the top left of the grid: x, y, width, height.
    pub(crate) rect: (i32, i32, u32, u32),
    /// A texture was drawn.
    pub(crate) textured: bool,
}

/// The images of a view as `Images()` reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Images {
    /// The images of the last drawn frame, in drawing order.
    pub(crate) drawn: Vec<DrawnImage>,
    /// The textures that the view keeps.
    pub(crate) textures: u32,
    /// The animation timer runs.
    pub(crate) animating: bool,
}

impl Images {
    /// The drawn images with a texture, as (id, rect).
    pub(crate) fn textured(&self) -> Vec<(u32, (i32, i32, u32, u32))> {
        self.drawn
            .iter()
            .filter(|d| d.textured)
            .map(|d| (d.id, d.rect))
            .collect()
    }
}

/// The link menu as `LinkMenu()` reports it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LinkMenu {
    pub(crate) open: bool,
    /// The target that the items act on (empty while closed).
    pub(crate) target: String,
    pub(crate) items: Vec<LinkMenuItem>,
}

/// One item of [`LinkMenu`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LinkMenuItem {
    pub(crate) label: String,
    pub(crate) enabled: bool,
    /// The bounds of its label in the window surface.
    pub(crate) bounds: Bounds,
}

impl LinkMenu {
    /// The labels and whether each item is enabled.
    pub(crate) fn summary(&self) -> Vec<(&str, bool)> {
        self.items
            .iter()
            .map(|i| (i.label.as_str(), i.enabled))
            .collect()
    }

    /// The middle of the item with `label`.
    pub(crate) fn item(&self, label: &str) -> (f64, f64) {
        self.items
            .iter()
            .find(|i| i.label == label)
            .unwrap_or_else(|| panic!("no menu item {label:?} in {self:?}"))
            .bounds
            .at(0.5, 0.5)
    }
}

/// The cells of a terminal view in window surface coordinates
/// ([`Sat::cells`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Cells {
    /// The bounds of the view; the grid starts at its top left.
    pub(crate) view: Bounds,
    /// Cell width and height in logical pixels.
    pub(crate) cell: (f64, f64),
}

impl Cells {
    /// The point at the fractions `fx`, `fy` of cell `col`, `row`
    /// (0-based; may be outside the grid or negative).
    pub(crate) fn point(&self, col: f64, row: f64, fx: f64, fy: f64) -> (f64, f64) {
        (
            self.view.x + (col + fx) * self.cell.0,
            self.view.y + (row + fy) * self.cell.1,
        )
    }

    /// The middle of cell `col`, `row`.
    pub(crate) fn center(&self, col: u32, row: u32) -> (f64, f64) {
        self.point(f64::from(col), f64::from(row), 0.5, 0.5)
    }
}

/// The drag state of the sidebar as `DragState()` reports it: row names,
/// empty when there is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DragState {
    /// The row that is dragged.
    pub(crate) dragged: String,
    /// The row under the pointer.
    pub(crate) hover: String,
    /// The row with the drop line.
    pub(crate) line: String,
    /// The edge of that row: `above` or `below`.
    pub(crate) half: String,
}

/// One sidebar row as `SidebarRows()` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowInfo {
    /// The widget name: `project-ID` or `shell-ID`.
    pub(crate) name: String,
    pub(crate) label: String,
    pub(crate) selected: bool,
}

impl Sat {
    /// Starts sat with `--automation`, waits until it is ready, opens one
    /// shell in the first project (the "New Project" of the first run)
    /// and waits for its prompt. That shell is [`SHELL`]: sat itself opens
    /// no shell at start (ground rules, ADR 0014).
    pub(crate) fn start(name: &str) -> Self {
        Self::start_with_env(name, &[])
    }

    /// Starts sat with `--automation` and waits until it is ready, without
    /// opening a shell.
    pub(crate) fn start_empty(name: &str) -> Self {
        Self::start_with_files(name, &[])
    }

    /// Like [`Sat::start_empty`], with files written into the test's `HOME`
    /// before sat starts (for example [`STATE_FILE`]).
    pub(crate) fn start_with_files(name: &str, files: &[HomeFile<'_>]) -> Self {
        Self::start_ready(name, &[], TEST_CONFIG, SCREEN, files)
    }

    /// Like [`Sat::start`], with more environment variables for sat (for
    /// example `GDK_SCALE`).
    pub(crate) fn start_with_env(name: &str, extra_env: &[(&str, &str)]) -> Self {
        Self::start_with_config(name, extra_env, TEST_CONFIG)
    }

    /// Like [`Sat::start_with_env`], with the text of the config file
    /// instead of [`TEST_CONFIG`] (the text is written as it is; it does
    /// not get the font lines).
    pub(crate) fn start_with_config(name: &str, extra_env: &[(&str, &str)], config: &str) -> Self {
        Self::start_on_screen(name, extra_env, config, SCREEN)
    }

    /// Like [`Sat::start_with_config`], on a virtual screen of the size
    /// `screen` (`WIDTHxHEIGHTxDEPTH`, as [`SCREEN`]), for views that do not
    /// fit on the default one.
    pub(crate) fn start_on_screen(
        name: &str,
        extra_env: &[(&str, &str)],
        config: &str,
        screen: &str,
    ) -> Self {
        let sat = Self::start_ready(name, extra_env, config, screen, &[]);
        sat.open_first_shell();
        sat
    }

    /// Starts sat with `--automation` and waits until the interface is
    /// ready.
    fn start_ready(
        name: &str,
        extra_env: &[(&str, &str)],
        config: &str,
        screen: &str,
        files: &[HomeFile<'_>],
    ) -> Self {
        let (sat, ready) = Self::start_inner(name, true, extra_env, config, screen, files);
        let rx = ready.expect("automation mode reads stdout");
        wait_line(&rx, READY_LINE, |l| l == READY_LINE);
        sat
    }

    /// Opens a shell in the first project and waits for its prompt; it must
    /// be the first shell of the run ([`SHELL`]).
    fn open_first_shell(&self) {
        let Some(first) = self.projects().first().map(|p| p.id) else {
            panic!("no project to open a shell in\nlog:\n{}", self.log());
        };
        assert_eq!(
            self.new_shell(first),
            SHELL,
            "the first shell has ID {SHELL}"
        );
        // The prompt is `user@host:dir$ ` from /etc/bash.bashrc or `$ `.
        self.expect_text(SHELL, "$", WAIT);
        // The prompt can come before the first size allocation of the new
        // view (the window is new, more so under load); screenshots and
        // geometry need the size.
        self.wait_for(
            "the first shell's view to have a size",
            |sat| {
                sat.call("ViewGeometry", Some(&(SHELL,).to_variant()), CALL_TIMEOUT)
                    .ok()
                    .and_then(|reply| reply.get::<(u32, u32, u32, u32)>())
            },
            |geometry| geometry.is_some_and(|(_, _, w, h)| w > 0 && h > 0),
        );
    }

    /// Starts sat without `--automation`. The caller must stop it by
    /// dropping the value.
    pub(crate) fn start_plain(name: &str) -> Self {
        Self::start_inner(name, false, &[], TEST_CONFIG, SCREEN, &[]).0
    }

    fn start_inner(
        name: &str,
        automation: bool,
        extra_env: &[(&str, &str)],
        config: &str,
        screen: &str,
        files: &[HomeFile<'_>],
    ) -> (Self, Option<mpsc::Receiver<String>>) {
        let dir = fresh_dir(name);
        let runtime = runtime_dir(&dir);
        assert!(
            runtime.as_os_str().len() <= MAX_RUNTIME_DIR_LEN,
            "the runtime directory path is too long for Unix sockets: {}",
            runtime.display()
        );
        let short_runtime = (runtime != dir.join("r")).then(|| ShortRuntimeDir(runtime.clone()));
        std::fs::create_dir_all(&runtime).expect("create the runtime directory");
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700))
            .expect("set the mode of the runtime directory");
        let (xvfb, display) = start_xvfb(screen);
        let (bus, address) = start_bus(&runtime);
        let client = gio::DBusConnection::for_address_sync(
            &address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )
        .expect("connect to the private bus");

        let home = dir.join("home");
        let dirs = ["config", "data", "cache", "state"].map(|d| home.join(".").join(d));
        std::fs::create_dir_all(&home).expect("create HOME");
        for d in &dirs {
            std::fs::create_dir_all(d).expect("create an XDG directory");
        }
        mirror_data_dirs(&dir);
        install_openers(&dir, &home);
        let config_dir = home.join(".config/sat");
        std::fs::create_dir_all(&config_dir).expect("create the config directory");
        let recorder = recorder_path(&dir);
        let config = config.replace(RECORDER, recorder.to_str().expect("a UTF-8 path"));
        std::fs::write(config_dir.join("config"), config).expect("write the config file");
        for (relative, bytes) in files {
            let path = home.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create the directory of a file");
            }
            std::fs::write(&path, bytes).expect("write a file before the start");
        }
        let log = std::fs::File::create(dir.join("sat.log")).expect("create the log file");
        let mut child = sat_command(&dir, &display, &address, automation, extra_env)
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .expect("start sat");
        let stdout = child.stdout.take().expect("sat stdout is piped");
        let sat = Proc { name: "sat", child };
        // Always drain stdout, so that sat never blocks on a full pipe.
        let rx = lines_of(stdout);
        (
            Self {
                client,
                process: sat,
                _bus: bus,
                _xvfb: xvfb,
                dir,
                display,
                address,
                extra_env: extra_env
                    .iter()
                    .map(|&(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
                _short_runtime: short_runtime,
            },
            Some(rx),
        )
    }

    /// Starts a second sat with `--automation` on the same display and bus,
    /// and waits until it exits. Returns its exit status, or `None` if it
    /// still ran at the deadline (it is stopped then).
    pub(crate) fn run_second_instance(&self, timeout: Duration) -> Option<ExitStatus> {
        let log = std::fs::File::create(self.dir.join("sat-2.log")).expect("create the log file");
        let extra: Vec<(&str, &str)> = self
            .extra_env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let child = sat_command(&self.dir, &self.display, &self.address, true, &extra)
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("start the second sat");
        let mut second = Proc {
            name: "second sat",
            child,
        };
        wait_exit(&mut second.child, timeout)
    }

    /// The contents of sat's log (stderr), for failure messages.
    pub(crate) fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("sat.log")).unwrap_or_default()
    }

    /// Waits until sat's log has a line that contains all of `parts`, and
    /// returns the line.
    pub(crate) fn wait_log(&self, parts: &[&str]) -> String {
        let line = |log: &String| {
            log.lines()
                .find(|l| parts.iter().all(|p| l.contains(p)))
                .map(str::to_owned)
        };
        let log = self.wait_for(&format!("a log line with {parts:?}"), Sat::log, |log| {
            line(log).is_some()
        });
        line(&log).expect("the line")
    }

    /// The starts of the recording openers so far, in order: the
    /// [`RECORDER`] command and the fake default handler.
    pub(crate) fn opened(&self) -> Vec<Opened> {
        let Ok(entries) = std::fs::read_dir(opened_dir(&self.dir)) else {
            return Vec::new();
        };
        let mut names: Vec<_> = entries
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| !n.to_string_lossy().starts_with('.'))
            .collect();
        names.sort();
        names
            .iter()
            .map(|n| {
                let bytes = std::fs::read(opened_dir(&self.dir).join(n)).expect("read a record");
                parse_record(&bytes)
            })
            .collect()
    }

    /// Waits until the recording openers have started `count` times, and
    /// returns the records.
    pub(crate) fn wait_opened(&self, count: usize) -> Vec<Opened> {
        self.wait_for(
            &format!("{count} starts of an opener"),
            Sat::opened,
            |opened| opened.len() >= count,
        )
    }

    /// Waits until a recording opener has started with `target` as its
    /// last argument, and returns all records. To show that an action
    /// opened nothing: act, then open a link with another target that must
    /// open, wait for it here, and check that its record is the only one.
    /// sat handles the input in order, so no fixed pause is needed.
    pub(crate) fn wait_opened_with(&self, target: &str) -> Vec<Opened> {
        self.wait_for(
            &format!("a start of an opener for {target}"),
            Sat::opened,
            |opened| {
                opened
                    .iter()
                    .any(|o| o.args.last().is_some_and(|a| a == target))
            },
        )
    }

    /// Waits until the sat process exits.
    pub(crate) fn wait_exit(&mut self, timeout: Duration) -> Option<ExitStatus> {
        wait_exit(&mut self.process.child, timeout)
    }

    /// Calls a method of the automation interface.
    pub(crate) fn call(
        &self,
        method: &str,
        params: Option<&glib::Variant>,
        timeout: Duration,
    ) -> Result<glib::Variant, glib::Error> {
        self.client.call_sync(
            Some(BUS_NAME),
            OBJECT_PATH,
            INTERFACE,
            method,
            params,
            None,
            gio::DBusCallFlags::NONE,
            i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX),
            gio::Cancellable::NONE,
        )
    }

    /// `Shells()`.
    pub(crate) fn shells(&self) -> Vec<u64> {
        let reply = self.call("Shells", None, CALL_TIMEOUT).expect("Shells");
        reply.get::<(Vec<u64>,)>().expect("Shells replies (at)").0
    }

    /// `LiveObjects()`: the terminals, terminal views and PTY sessions
    /// that exist in sat now.
    pub(crate) fn live_objects(&self) -> (u64, u64, u64) {
        let reply = self
            .call("LiveObjects", None, CALL_TIMEOUT)
            .expect("LiveObjects");
        reply
            .get::<(u64, u64, u64)>()
            .expect("LiveObjects replies (ttt)")
    }

    /// The file descriptors that the sat process has open now (the
    /// entries of `/proc/PID/fd`).
    pub(crate) fn open_fds(&self) -> usize {
        std::fs::read_dir(format!("/proc/{}/fd", self.process.pid()))
            .expect("read the fd directory of sat")
            .count()
    }

    /// The child processes of sat (PID and the state letter of
    /// `/proc/PID/stat`, `Z` for a zombie), from a scan of `/proc`.
    pub(crate) fn child_processes(&self) -> Vec<(u32, char)> {
        let parent = self.process.pid();
        processes()
            .into_iter()
            .filter(|p| p.ppid == parent)
            .map(|p| (p.pid, p.state))
            .collect()
    }

    /// The openers that sat started and that still run: the processes
    /// other than sat with sat's own environment (this test's `HOME`, no
    /// `TERM`). GIO starts the default handler with a double fork, so it is
    /// not a child of sat; a process that sat forked and that has not yet
    /// called `exec` counts too. The shells and their programs have `TERM`,
    /// and the harness starts Xvfb and the bus without `HOME`.
    pub(crate) fn opener_processes(&self) -> Vec<u32> {
        let sat = self.process.pid();
        let home = format!("HOME={}", self.home().display());
        processes()
            .into_iter()
            .filter(|p| p.pid != sat && p.state != 'Z')
            .filter(|p| {
                let Ok(environ) = std::fs::read(format!("/proc/{}/environ", p.pid)) else {
                    return false;
                };
                let mut vars = environ.split(|b| *b == 0);
                let (mut ours, mut term) = (false, false);
                for var in &mut vars {
                    ours |= var == home.as_bytes();
                    term |= var.starts_with(b"TERM=");
                }
                ours && !term
            })
            .map(|p| p.pid)
            .collect()
    }

    /// Waits until no opener process of sat is alive
    /// ([`Sat::opener_processes`]): an opener that sat started has written
    /// its record ([`Sat::opened`]) by then.
    pub(crate) fn wait_no_openers(&self) {
        self.wait_for(
            "no opener process of sat",
            Sat::opener_processes,
            Vec::is_empty,
        );
    }

    /// The test's `HOME`.
    pub(crate) fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    /// The text of the state file, empty when it does not exist.
    pub(crate) fn state_text(&self) -> String {
        std::fs::read_to_string(self.home().join(STATE_FILE)).unwrap_or_default()
    }

    /// `Projects()`.
    pub(crate) fn projects(&self) -> Vec<ProjectInfo> {
        let reply = self
            .call("Projects", None, CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("Projects: {e}\nlog:\n{}", self.log()));
        let (projects,) = reply
            .get::<(Vec<(u64, String, String, Vec<u64>)>,)>()
            .expect("Projects replies (a(tssat))");
        projects
            .into_iter()
            .map(|(id, name, dir, shells)| ProjectInfo {
                id,
                name,
                dir,
                shells,
            })
            .collect()
    }

    /// `NewProject()`: the new project and its shell.
    pub(crate) fn new_project(&self) -> (u64, u64) {
        let reply = self
            .call("NewProject", None, CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("NewProject: {e}\nlog:\n{}", self.log()));
        reply.get::<(u64, u64)>().expect("NewProject replies (tt)")
    }

    /// `NewShell(project)`: the new shell.
    pub(crate) fn new_shell(&self, project: u64) -> u64 {
        self.try_new_shell(project)
            .unwrap_or_else(|e| panic!("NewShell: {e}\nlog:\n{}", self.log()))
    }

    /// `NewShell(project)`, with the error.
    pub(crate) fn try_new_shell(&self, project: u64) -> Result<u64, glib::Error> {
        let reply = self.call("NewShell", Some(&(project,).to_variant()), CALL_TIMEOUT)?;
        Ok(reply.get::<(u64,)>().expect("NewShell replies (t)").0)
    }

    /// `ShowShell(id)`.
    pub(crate) fn show_shell(&self, id: u64) {
        self.call("ShowShell", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("ShowShell: {e}\nlog:\n{}", self.log()));
    }

    /// `VisibleShell()`: the visible shell (0: none) and whether its view
    /// has the keyboard focus.
    pub(crate) fn visible_shell(&self) -> (u64, bool) {
        let reply = self
            .call("VisibleShell", None, CALL_TIMEOUT)
            .expect("VisibleShell");
        reply
            .get::<(u64, bool)>()
            .expect("VisibleShell replies (tb)")
    }

    /// `SidebarRows()`: the rows in the order that the sidebar shows them.
    pub(crate) fn sidebar_rows(&self) -> Vec<RowInfo> {
        let reply = self
            .call("SidebarRows", None, CALL_TIMEOUT)
            .expect("SidebarRows");
        let (rows,) = reply
            .get::<(Vec<(String, String, bool)>,)>()
            .expect("SidebarRows replies (a(ssb))");
        rows.into_iter()
            .map(|(name, label, selected)| RowInfo {
                name,
                label,
                selected,
            })
            .collect()
    }

    /// The label of the sidebar row with the widget name `name`.
    pub(crate) fn row_label(&self, name: &str) -> String {
        self.sidebar_rows()
            .into_iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no row {name}"))
            .label
    }

    /// The widget names of [`Sat::sidebar_rows`].
    pub(crate) fn row_names(&self) -> Vec<String> {
        self.sidebar_rows().into_iter().map(|r| r.name).collect()
    }

    /// `SidebarWidth()`: the width of the sidebar in logical pixels.
    pub(crate) fn sidebar_width(&self) -> i32 {
        let reply = self
            .call("SidebarWidth", None, CALL_TIMEOUT)
            .expect("SidebarWidth");
        reply.get::<(i32,)>().expect("SidebarWidth replies (i)").0
    }

    /// `SidebarScroll()`: the vertical adjustment (value, upper, page size)
    /// and whether a scrollbar is visible.
    pub(crate) fn sidebar_scroll(&self) -> (f64, f64, f64, bool) {
        let reply = self
            .call("SidebarScroll", None, CALL_TIMEOUT)
            .expect("SidebarScroll");
        reply
            .get::<(f64, f64, f64, bool)>()
            .expect("SidebarScroll replies (dddb)")
    }

    /// `ActivateWidget(name)`.
    pub(crate) fn activate_widget(&self, name: &str) {
        self.try_activate_widget(name)
            .unwrap_or_else(|e| panic!("ActivateWidget({name}): {e}\nlog:\n{}", self.log()));
    }

    /// `ActivateWidget(name)`, with the error.
    pub(crate) fn try_activate_widget(&self, name: &str) -> Result<(), glib::Error> {
        self.call("ActivateWidget", Some(&(name,).to_variant()), CALL_TIMEOUT)
            .map(|_| ())
    }

    /// `SetWidgetText(name, text)`.
    pub(crate) fn set_widget_text(&self, name: &str, text: &str) {
        self.try_set_widget_text(name, text)
            .unwrap_or_else(|e| panic!("SetWidgetText({name}): {e}\nlog:\n{}", self.log()));
    }

    /// `SetWidgetText(name, text)`, with the error.
    pub(crate) fn try_set_widget_text(&self, name: &str, text: &str) -> Result<(), glib::Error> {
        self.call(
            "SetWidgetText",
            Some(&(name, text).to_variant()),
            CALL_TIMEOUT,
        )
        .map(|_| ())
    }

    /// `WidgetState(name)`, with the error.
    pub(crate) fn try_widget_state(&self, name: &str) -> Result<WidgetState, glib::Error> {
        let reply = self.call("WidgetState", Some(&(name,).to_variant()), CALL_TIMEOUT)?;
        let (visible, sensitive, text) = reply
            .get::<(bool, bool, String)>()
            .expect("WidgetState replies (bbs)");
        Ok(WidgetState {
            visible,
            sensitive,
            text,
        })
    }

    /// `WidgetState(name)`.
    pub(crate) fn widget_state(&self, name: &str) -> WidgetState {
        self.try_widget_state(name)
            .unwrap_or_else(|e| panic!("WidgetState({name}): {e}\nlog:\n{}", self.log()))
    }

    /// Waits until the widget `name` exists, and returns its state.
    pub(crate) fn wait_widget(&self, name: &str) -> WidgetState {
        self.wait_for(
            &format!("the widget {name}"),
            |sat| sat.try_widget_state(name).ok(),
            Option::is_some,
        )
        .expect("a widget")
    }

    /// Waits until the widget `name` is gone.
    pub(crate) fn wait_no_widget(&self, name: &str) {
        self.wait_for(
            &format!("the widget {name} to go"),
            |sat| sat.try_widget_state(name).is_err(),
            |gone| *gone,
        );
    }

    /// `PaletteState()`.
    pub(crate) fn palette(&self) -> Palette {
        let reply = self
            .call("PaletteState", None, CALL_TIMEOUT)
            .expect("PaletteState");
        let (open, rows, selected, query) = reply
            .get::<(bool, Vec<(String, String)>, i32, String)>()
            .expect("PaletteState replies (ba(ss)is)");
        Palette {
            open,
            rows,
            selected: usize::try_from(selected).ok(),
            query,
        }
    }

    /// Waits until the palette is open (or closed).
    pub(crate) fn wait_palette(&self, open: bool) -> Palette {
        self.wait_for(
            if open {
                "the palette to open"
            } else {
                "the palette to close"
            },
            Sat::palette,
            |p| p.open == open,
        )
    }

    /// `LiveDialogs()`: the dialogs that sat opened and that still exist.
    pub(crate) fn live_dialogs(&self) -> u64 {
        let reply = self
            .call("LiveDialogs", None, CALL_TIMEOUT)
            .expect("LiveDialogs");
        reply.get::<(u64,)>().expect("LiveDialogs replies (t)").0
    }

    /// `WidgetBounds(name)`, after two frames: a change of the rows (a new
    /// shell, a drop) is laid out in the next frame, after the tick that
    /// ends the first `WaitFrames` frame; before that the bounds are stale
    /// (a new row has none).
    pub(crate) fn widget_bounds(&self, name: &str) -> Bounds {
        self.wait_frames(2);
        let reply = self
            .call("WidgetBounds", Some(&(name,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("WidgetBounds({name}): {e}\nlog:\n{}", self.log()));
        let (x, y, width, height) = reply
            .get::<(f64, f64, f64, f64)>()
            .expect("WidgetBounds replies (dddd)");
        Bounds {
            x,
            y,
            width,
            height,
        }
    }

    /// `FocusedWidget()`: the name of the widget with the keyboard focus.
    pub(crate) fn focused_widget(&self) -> String {
        let reply = self
            .call("FocusedWidget", None, CALL_TIMEOUT)
            .expect("FocusedWidget");
        reply
            .get::<(String,)>()
            .expect("FocusedWidget replies (s)")
            .0
    }

    /// Waits until the widget named `widget` has the keyboard focus.
    pub(crate) fn wait_focus(&self, widget: &str) {
        self.wait_for(
            &format!("the focus on {widget}"),
            Self::focused_widget,
            |f| f == widget,
        );
    }

    /// `PointerShape(id)`: the name of the pointer shape over the view of
    /// shell `id` (`default` for the arrow, `text` for the I-beam).
    pub(crate) fn pointer_shape(&self, id: u64) -> String {
        let reply = self
            .call("PointerShape", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("PointerShape({id}): {e}\nlog:\n{}", self.log()));
        reply
            .get::<(String,)>()
            .expect("PointerShape replies (s)")
            .0
    }

    /// `PointerPosition(id)`: the position that the view of shell `id`
    /// stored from its last pointer event, in view coordinates; `None`
    /// when it has none.
    pub(crate) fn pointer_position(&self, id: u64) -> Option<(f64, f64)> {
        let reply = self
            .call("PointerPosition", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("PointerPosition({id}): {e}\nlog:\n{}", self.log()));
        let (known, x, y) = reply
            .get::<(bool, f64, f64)>()
            .expect("PointerPosition replies (bdd)");
        known.then_some((x, y))
    }

    /// Waits until the view of shell `id` has stored a pointer position
    /// within 1.5 pixels of `at`, a point in view coordinates (1.5: XTEST
    /// positions are whole pixels).
    pub(crate) fn wait_pointer_at(&self, id: u64, at: (f64, f64)) {
        const TOLERANCE: f64 = 1.5;
        self.wait_for(
            &format!("the view's pointer at {at:?}"),
            |sat| sat.pointer_position(id),
            |p| {
                p.is_some_and(|(x, y)| {
                    (x - at.0).abs() <= TOLERANCE && (y - at.1).abs() <= TOLERANCE
                })
            },
        );
    }

    /// `SelectionAutoscroll(id)`: whether the timer of the selection
    /// autoscroll of the view of shell `id` runs.
    pub(crate) fn selection_autoscroll(&self, id: u64) -> bool {
        let reply = self
            .call(
                "SelectionAutoscroll",
                Some(&(id,).to_variant()),
                CALL_TIMEOUT,
            )
            .unwrap_or_else(|e| panic!("SelectionAutoscroll({id}): {e}\nlog:\n{}", self.log()));
        reply
            .get::<(bool,)>()
            .expect("SelectionAutoscroll replies (b)")
            .0
    }

    /// Waits until the timer of the selection autoscroll of shell `id`
    /// runs (`want`) or does not run.
    pub(crate) fn wait_autoscroll(&self, id: u64, want: bool) {
        self.wait_for(
            &format!("the selection autoscroll running: {want}"),
            |sat| sat.selection_autoscroll(id),
            |running| *running == want,
        );
    }

    /// Waits until the pointer shape over the view of shell `id` is `want`.
    /// One frame after an XTEST event, GDK may not have delivered it yet
    /// (it holds motion events until a frame's flush phase): read state
    /// that input changes with a wait.
    pub(crate) fn wait_pointer_shape(&self, id: u64, want: &str) {
        self.wait_for(
            &format!("the pointer shape {want}"),
            |sat| sat.pointer_shape(id),
            |shape| shape == want,
        );
    }

    /// `Images(id)`: the images of the last frame of the view of shell
    /// `id`, its texture count and whether its animation timer runs.
    pub(crate) fn images(&self, id: u64) -> Images {
        self.try_images(id)
            .unwrap_or_else(|e| panic!("Images({id}): {e}\nlog:\n{}", self.log()))
    }

    /// `Images(id)`, with the error.
    pub(crate) fn try_images(&self, id: u64) -> Result<Images, glib::Error> {
        type Row = (u32, String, i32, i32, i32, u32, u32, bool);
        let reply = self.call("Images", Some(&(id,).to_variant()), CALL_TIMEOUT)?;
        let (drawn, textures, animating) = reply
            .get::<(Vec<Row>, u32, bool)>()
            .expect("Images replies (a(usiiiuub)ub)");
        let drawn = drawn
            .into_iter()
            .map(|(id, layer, z, x, y, w, h, textured)| DrawnImage {
                id,
                layer,
                z,
                rect: (x, y, w, h),
                textured,
            })
            .collect();
        Ok(Images {
            drawn,
            textures,
            animating,
        })
    }

    /// Waits until `done` holds for the images of the view of shell `id`
    /// (they change only when the view draws), and returns them.
    pub(crate) fn wait_images(
        &self,
        id: u64,
        what: &str,
        done: impl Fn(&Images) -> bool,
    ) -> Images {
        self.wait_for(what, |sat| sat.images(id), done)
    }

    /// `LinkHover(id)`: the link that the view of shell `id` shows under
    /// the pointer (an empty target when none).
    pub(crate) fn link_hover(&self, id: u64) -> LinkHover {
        let reply = self
            .call("LinkHover", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("LinkHover({id}): {e}\nlog:\n{}", self.log()));
        let (target, spans, tooltip) = reply
            .get::<(String, Vec<(u16, u16, u16)>, String)>()
            .expect("LinkHover replies (sa(qqq)s)");
        LinkHover {
            target,
            spans,
            tooltip,
        }
    }

    /// Waits until the view of shell `id` shows a link with `target` under
    /// the pointer (an empty `target`: no link), and returns it.
    pub(crate) fn wait_link_hover(&self, id: u64, target: &str) -> LinkHover {
        self.wait_for(
            &format!("the hovered link {target:?}"),
            |sat| sat.link_hover(id),
            |hover| hover.target == target,
        )
    }

    /// `LinkMenu(id)`: the link menu of the view of shell `id`.
    pub(crate) fn link_menu(&self, id: u64) -> LinkMenu {
        let reply = self
            .call("LinkMenu", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("LinkMenu({id}): {e}\nlog:\n{}", self.log()));
        let (open, target, items) = reply
            .get::<(bool, String, Vec<(String, bool, f64, f64, f64, f64)>)>()
            .expect("LinkMenu replies (bsa(sbdddd))");
        LinkMenu {
            open,
            target,
            items: items
                .into_iter()
                .map(|(label, enabled, x, y, width, height)| LinkMenuItem {
                    label,
                    enabled,
                    bounds: Bounds {
                        x,
                        y,
                        width,
                        height,
                    },
                })
                .collect(),
        }
    }

    /// Waits until the link menu of shell `id` is open (`open`) or closed,
    /// with its items laid out when open, and returns it.
    pub(crate) fn wait_link_menu(&self, id: u64, open: bool) -> LinkMenu {
        self.wait_for(
            &format!("the link menu open: {open}"),
            |sat| sat.link_menu(id),
            |menu| menu.open == open && menu.items.iter().all(|i| i.bounds.width > 0.0),
        )
    }

    /// `WaitFrames(count)`: returns after `count` frames of the window.
    pub(crate) fn wait_frames(&self, count: u32) {
        self.call("WaitFrames", Some(&(count,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("WaitFrames({count}): {e}\nlog:\n{}", self.log()));
    }

    /// `ShellActivity(id)`: what the row of the shell shows (`needs-you`,
    /// `error`, `done`, `working`, or an empty string).
    pub(crate) fn shell_activity(&self, id: u64) -> String {
        let reply = self
            .call("ShellActivity", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("ShellActivity: {e}\nlog:\n{}", self.log()));
        reply
            .get::<(String,)>()
            .expect("ShellActivity replies (s)")
            .0
    }

    /// Waits until the row of shell `id` shows `want` (at most [`WAIT`]).
    pub(crate) fn wait_activity(&self, id: u64, want: &str) {
        self.wait_for(
            &format!("the activity of shell {id}"),
            |sat| sat.shell_activity(id),
            |now| now == want,
        );
    }

    /// Starts a loop in the shell that prints each line that it reads,
    /// with escapes interpreted (`printf %b`), and waits until it runs. It
    /// is a program in the foreground (`bash -c`, in its own process
    /// group), so OSC 7501 working and blocked records live while it runs.
    /// [`Sat::emit`] sends a line; Ctrl+D (`"\x04"`) ends it.
    pub(crate) fn start_emitter(&self, id: u64) {
        self.send_text(
            id,
            "stty -echo; echo ready-$((40+2)); \
             bash -c 'while IFS= read -r l; do printf \"%b\" \"$l\"; done'\n",
        );
        self.expect_text(id, "ready-42", WAIT);
    }

    /// Makes the program of [`Sat::start_emitter`] print `escapes` (text
    /// such as `\e]7501;state=done\a`).
    pub(crate) fn emit(&self, id: u64, escapes: &str) {
        self.send_text(id, &format!("{escapes}\n"));
    }

    /// `DropRow(dragged, target, half)`: whether the order changed.
    pub(crate) fn drop_row(&self, dragged: &str, target: &str, half: &str) -> bool {
        self.try_drop_row(dragged, target, half)
            .unwrap_or_else(|e| {
                panic!(
                    "DropRow({dragged}, {target}, {half}): {e}\nlog:\n{}",
                    self.log()
                )
            })
    }

    /// `DropRow(dragged, target, half)`, with the error.
    pub(crate) fn try_drop_row(
        &self,
        dragged: &str,
        target: &str,
        half: &str,
    ) -> Result<bool, glib::Error> {
        let reply = self.call(
            "DropRow",
            Some(&(dragged, target, half).to_variant()),
            CALL_TIMEOUT,
        )?;
        Ok(reply.get::<(bool,)>().expect("DropRow replies (b)").0)
    }

    /// `DragState()`.
    pub(crate) fn drag_state(&self) -> DragState {
        let reply = self
            .call("DragState", None, CALL_TIMEOUT)
            .expect("DragState");
        let (dragged, hover, line, half) = reply
            .get::<(String, String, String, String)>()
            .expect("DragState replies (ssss)");
        DragState {
            dragged,
            hover,
            line,
            half,
        }
    }

    /// `CloseShell(id)`.
    pub(crate) fn close_shell(&self, id: u64) {
        self.try_close_shell(id)
            .unwrap_or_else(|e| panic!("CloseShell({id}): {e}\nlog:\n{}", self.log()));
    }

    /// `CloseShell(id)`, with the error.
    pub(crate) fn try_close_shell(&self, id: u64) -> Result<(), glib::Error> {
        self.call("CloseShell", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .map(|_| ())
    }

    /// `Alert()`: the open dialog's heading, body and response IDs, or
    /// `None` when no dialog is open.
    pub(crate) fn alert(&self) -> Option<Alert> {
        let reply = self.call("Alert", None, CALL_TIMEOUT).expect("Alert");
        let (heading, body, responses) = reply
            .get::<(String, String, Vec<String>)>()
            .expect("Alert replies (ssas)");
        (!responses.is_empty()).then_some(Alert {
            heading,
            body,
            responses,
        })
    }

    /// Waits until a dialog is open and returns it.
    pub(crate) fn wait_alert(&self) -> Alert {
        self.wait_for("a dialog", Sat::alert, Option::is_some)
            .expect("a dialog")
    }

    /// `AlertRespond(response)`, with the error.
    pub(crate) fn try_alert_respond(&self, response: &str) -> Result<(), glib::Error> {
        self.call(
            "AlertRespond",
            Some(&(response,).to_variant()),
            CALL_TIMEOUT,
        )
        .map(|_| ())
    }

    /// `AlertRespond(response)`.
    pub(crate) fn alert_respond(&self, response: &str) {
        self.try_alert_respond(response)
            .unwrap_or_else(|e| panic!("AlertRespond({response}): {e}\nlog:\n{}", self.log()));
    }

    /// Reads `read` every 20 ms until `done` holds for its value, at most
    /// [`WAIT`]; returns the value. For state without a D-Bus signal
    /// (layout, the end of a shell).
    pub(crate) fn wait_for<T: std::fmt::Debug>(
        &self,
        what: &str,
        read: impl Fn(&Self) -> T,
        done: impl Fn(&T) -> bool,
    ) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            let value = read(self);
            if done(&value) {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: still {value:?} after {WAIT:?}\nlog:\n{}",
                self.log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// `ScreenText(id)`.
    pub(crate) fn screen_text(&self, id: u64) -> String {
        self.try_screen_text(id).expect("ScreenText")
    }

    /// `ScreenText(id)`, with the error.
    pub(crate) fn try_screen_text(&self, id: u64) -> Result<String, glib::Error> {
        let reply = self.call("ScreenText", Some(&(id,).to_variant()), CALL_TIMEOUT)?;
        Ok(reply.get::<(String,)>().expect("ScreenText replies (s)").0)
    }

    /// `SendText(id, text)`.
    pub(crate) fn send_text(&self, id: u64, text: &str) {
        self.call("SendText", Some(&(id, text).to_variant()), CALL_TIMEOUT)
            .expect("SendText");
    }

    /// `SendKeys(id, accelerators)`.
    pub(crate) fn send_keys(&self, id: u64, keys: &[&str]) {
        self.try_send_keys(id, keys).expect("SendKeys");
    }

    /// `SendKeys(id, accelerators)`, with the error.
    pub(crate) fn try_send_keys(&self, id: u64, keys: &[&str]) -> Result<(), glib::Error> {
        self.call(
            "SendKeys",
            Some(&(id, keys.to_vec()).to_variant()),
            CALL_TIMEOUT,
        )
        .map(|_| ())
    }

    /// `SetFocus(id, focused)`.
    pub(crate) fn set_focus(&self, id: u64, focused: bool) {
        self.call("SetFocus", Some(&(id, focused).to_variant()), CALL_TIMEOUT)
            .expect("SetFocus");
    }

    /// `WaitForText(id, needle, timeout)`. Panics, with the screen text and
    /// the log of sat, when the text does not show up.
    pub(crate) fn expect_text(&self, id: u64, needle: &str, timeout: Duration) {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        let reply = self
            .call(
                "WaitForText",
                Some(&(id, needle, ms).to_variant()),
                timeout + CALL_TIMEOUT,
            )
            .expect("WaitForText");
        let found = reply.get::<(bool,)>().expect("WaitForText replies (b)").0;
        assert!(
            found,
            "text {needle:?} did not show up within {timeout:?}.\nscreen:\n{}\nlog:\n{}",
            self.try_screen_text(id).unwrap_or_default(),
            self.log()
        );
    }

    /// The directory of this test run (for screenshots).
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// `FeedOutput(id, data)`.
    pub(crate) fn feed_output(&self, id: u64, data: &[u8]) {
        self.call(
            "FeedOutput",
            Some(&(id, data.to_vec()).to_variant()),
            CALL_TIMEOUT,
        )
        .expect("FeedOutput");
    }

    /// `Screenshot(id, path)` into the test directory; returns the path.
    pub(crate) fn screenshot(&self, id: u64, name: &str) -> PathBuf {
        let path = self.dir.join(format!("{name}.png"));
        let path_str = path.to_str().expect("the test directory is UTF-8");
        self.call(
            "Screenshot",
            Some(&(id, path_str).to_variant()),
            CALL_TIMEOUT,
        )
        .unwrap_or_else(|e| panic!("Screenshot: {e}\nlog:\n{}", self.log()));
        path
    }

    /// `GridSize(id)`: columns and rows of the terminal.
    pub(crate) fn grid_size(&self, id: u64) -> (u16, u16) {
        let reply = self
            .call("GridSize", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .expect("GridSize");
        reply.get::<(u16, u16)>().expect("GridSize replies (qq)")
    }

    /// `ViewGeometry(id)`: cell width, cell height, view width and view
    /// height, all in device pixels.
    pub(crate) fn view_geometry(&self, id: u64) -> (u32, u32, u32, u32) {
        let reply = self
            .call("ViewGeometry", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .expect("ViewGeometry");
        reply
            .get::<(u32, u32, u32, u32)>()
            .expect("ViewGeometry replies (uuuu)")
    }

    /// Where the cells of shell `id`'s view (widget `view-ID`) are in the
    /// window surface, for [`xtest::Xtest`]. Read it again after a resize.
    pub(crate) fn cells(&self, id: u64) -> Cells {
        let bounds = self.widget_bounds(&format!("view-{id}"));
        let (cell_w, cell_h, view_w, _) = self.view_geometry(id);
        // Device pixels per logical pixel (an integer scale in the tests).
        let scale = (f64::from(view_w) / bounds.width).round().max(1.0);
        Cells {
            view: bounds,
            cell: (f64::from(cell_w) / scale, f64::from(cell_h) / scale),
        }
    }

    /// `FrameStats(id, reset)`: the draws of the view and the longest gap
    /// between two of them, since the last reset. With `reset`, the counting
    /// starts again after the call.
    pub(crate) fn frame_stats(&self, id: u64, reset: bool) -> (u64, Duration) {
        let reply = self
            .call("FrameStats", Some(&(id, reset).to_variant()), CALL_TIMEOUT)
            .expect("FrameStats");
        let (frames, micros) = reply.get::<(u64, u64)>().expect("FrameStats replies (tt)");
        (frames, Duration::from_micros(micros))
    }

    /// `FontSize(id)`: the font size in points.
    pub(crate) fn font_size(&self, id: u64) -> f64 {
        let reply = self
            .call("FontSize", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .expect("FontSize");
        reply.get::<(f64,)>().expect("FontSize replies (d)").0
    }

    /// `Scroll(id, dy)`: a scroll of `dy` wheel steps (positive: down).
    pub(crate) fn scroll(&self, id: u64, dy: f64) {
        self.try_scroll(id, dy).expect("Scroll");
    }

    /// `Scroll(id, dy)`, with the error.
    pub(crate) fn try_scroll(&self, id: u64, dy: f64) -> Result<(), glib::Error> {
        self.call("Scroll", Some(&(id, dy).to_variant()), CALL_TIMEOUT)
            .map(|_| ())
    }

    /// `ScrollPosition(id)`: offset, total rows and visible rows.
    pub(crate) fn scroll_position(&self, id: u64) -> (u64, u64, u64) {
        let reply = self
            .call("ScrollPosition", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .expect("ScrollPosition");
        reply
            .get::<(u64, u64, u64)>()
            .expect("ScrollPosition replies (ttt)")
    }

    /// `MouseClick(id, col, row, button, count)`.
    pub(crate) fn mouse_click(&self, id: u64, col: u32, row: u32, button: u32, count: u32) {
        self.try_mouse_click(id, col, row, button, count)
            .expect("MouseClick");
    }

    /// `MouseClick(id, col, row, button, count)`, with the error.
    pub(crate) fn try_mouse_click(
        &self,
        id: u64,
        col: u32,
        row: u32,
        button: u32,
        count: u32,
    ) -> Result<(), glib::Error> {
        self.call(
            "MouseClick",
            Some(&(id, col, row, button, count).to_variant()),
            CALL_TIMEOUT,
        )
        .map(|_| ())
    }

    /// `MouseDrag(id, col0, row0, col1, row1)`.
    pub(crate) fn mouse_drag(&self, id: u64, from: (u32, u32), to: (u32, u32)) {
        self.try_mouse_drag(id, from, to).expect("MouseDrag");
    }

    /// `MouseDrag(id, col0, row0, col1, row1)`, with the error.
    pub(crate) fn try_mouse_drag(
        &self,
        id: u64,
        from: (u32, u32),
        to: (u32, u32),
    ) -> Result<(), glib::Error> {
        self.call(
            "MouseDrag",
            Some(&(id, from.0, from.1, to.0, to.1).to_variant()),
            CALL_TIMEOUT,
        )
        .map(|_| ())
    }

    /// `SelectionText(id)`.
    pub(crate) fn selection_text(&self, id: u64) -> String {
        let reply = self
            .call("SelectionText", Some(&(id,).to_variant()), CALL_TIMEOUT)
            .expect("SelectionText");
        reply
            .get::<(String,)>()
            .expect("SelectionText replies (s)")
            .0
    }

    /// `ClipboardText(which)`, with the error.
    pub(crate) fn try_clipboard_text(&self, which: &str) -> Result<String, glib::Error> {
        let reply = self.call("ClipboardText", Some(&(which,).to_variant()), CALL_TIMEOUT)?;
        Ok(reply
            .get::<(String,)>()
            .expect("ClipboardText replies (s)")
            .0)
    }

    /// `ClipboardText(which)`.
    pub(crate) fn clipboard_text(&self, which: &str) -> String {
        self.try_clipboard_text(which).expect("ClipboardText")
    }

    /// `Notification()`: the text of the short message that shows now, for
    /// example the copy notification
    /// (sat's bookkeeping; empty for none) and the texts of the labels that
    /// the toast overlay shows around the terminal pane.
    pub(crate) fn notification(&self) -> (String, Vec<String>) {
        let reply = self
            .call("Notification", None, CALL_TIMEOUT)
            .unwrap_or_else(|e| panic!("Notification: {e}\nlog:\n{}", self.log()));
        reply
            .get::<(String, Vec<String>)>()
            .expect("Notification replies (sas)")
    }

    /// Waits until the notification that shows is `want` ("" for none).
    pub(crate) fn wait_notification(&self, want: &str) {
        self.wait_for(
            "the notification",
            |sat| sat.notification().0,
            |text| text == want,
        );
    }

    /// `SetClipboardText(which, text)`.
    pub(crate) fn set_clipboard_text(&self, which: &str, text: &str) {
        self.try_set_clipboard_text(which, text)
            .expect("SetClipboardText");
    }

    /// `SetClipboardText(which, text)`, with the error.
    pub(crate) fn try_set_clipboard_text(
        &self,
        which: &str,
        text: &str,
    ) -> Result<(), glib::Error> {
        self.call(
            "SetClipboardText",
            Some(&(which, text).to_variant()),
            Duration::from_secs(60),
        )
        .map(|_| ())
    }

    /// `SetSidebarWidth(width)`.
    pub(crate) fn set_sidebar_width(&self, width: i32) {
        self.call(
            "SetSidebarWidth",
            Some(&(width,).to_variant()),
            CALL_TIMEOUT,
        )
        .expect("SetSidebarWidth");
    }

    /// `SetWindowSize(width, height)`.
    pub(crate) fn set_window_size(&self, width: i32, height: i32) {
        self.call(
            "SetWindowSize",
            Some(&(width, height).to_variant()),
            CALL_TIMEOUT,
        )
        .expect("SetWindowSize");
    }

    /// `WindowSize()`: the size of the window in logical pixels.
    pub(crate) fn window_size(&self) -> (i32, i32) {
        let reply = self
            .call("WindowSize", None, CALL_TIMEOUT)
            .expect("WindowSize");
        reply.get::<(i32, i32)>().expect("WindowSize replies (ii)")
    }

    /// Sets the window size and waits until the window has it. The window
    /// reports its size without the shadow margin of the window frame,
    /// [`WINDOW_SHADOW`] on each side of the default size.
    pub(crate) fn resize_window(&self, width: i32, height: i32) {
        self.set_window_size(width, height);
        let reported = (width - WINDOW_SHADOW, height - WINDOW_SHADOW);
        let deadline = Instant::now() + START_DEADLINE;
        while self.window_size() != reported {
            assert!(
                Instant::now() < deadline,
                "the window did not get the size {width}x{height}; it has {:?}\nlog:\n{}",
                self.window_size(),
                self.log()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Makes the terminal view `size` logical pixels (at `scale`), so that
    /// screenshots have a fixed size. The sidebar gets `sidebar` pixels.
    /// Without a window manager nothing else sets the window size. GTK
    /// limits the default size of a window to its monitor: choose a size
    /// that fits. Panics when the view does not get the size.
    pub(crate) fn fit_view(&self, id: u64, size: (u32, u32), scale: u32, sidebar: i32) {
        self.set_sidebar_width(sidebar);
        // Measure the space around the view with a probe size.
        let probe = (700, 400);
        self.resize_window(probe.0, probe.1);
        let g = self.view_geometry(id);
        let around = |probe: i32, view: u32| probe - (view / scale) as i32;
        let (around_w, around_h) = (around(probe.0, g.2), around(probe.1, g.3));
        let window = (size.0 as i32 + around_w, size.1 as i32 + around_h);
        self.resize_window(window.0, window.1);
        let g = self.view_geometry(id);
        assert_eq!(
            (g.2, g.3),
            (size.0 * scale, size.1 * scale),
            "the view does not have the wanted size; the window is {window:?}"
        );
        // Bash redraws its prompt after SIGWINCH. When it has run a command
        // that was typed after the resizes, it has handled the signals. Wait
        // for the prompt that follows the command's output too (a fixed
        // prompt text, set in the same line): after it, bash prints nothing
        // until it gets input, so content that the test feeds next is not
        // followed by a late prompt (seen under load).
        self.send_text(id, "PS1='sat-ready$ '; echo fit-$((1+1))\n");
        self.expect_text(id, "fit-2\nsat-ready$", START_DEADLINE);
    }

    /// `WindowTitle()`.
    pub(crate) fn window_title(&self) -> String {
        let reply = self
            .call("WindowTitle", None, CALL_TIMEOUT)
            .expect("WindowTitle");
        reply.get::<(String,)>().expect("WindowTitle replies (s)").0
    }

    /// `org.freedesktop.DBus.NameHasOwner(name)` on the private bus.
    pub(crate) fn name_has_owner(&self, name: &str) -> bool {
        name_has_owner(&self.client, name)
    }

    /// Waits until `name` has an owner on the private bus. Uses the
    /// `NameOwnerChanged` signal and a private main context.
    pub(crate) fn wait_name_owner(&self, name: &str, timeout: Duration) -> bool {
        let ctx = glib::MainContext::new();
        let result = ctx.with_thread_default(|| {
            let seen = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&seen);
            let subscription = self.client.subscribe_to_signal(
                Some("org.freedesktop.DBus"),
                Some("org.freedesktop.DBus"),
                Some("NameOwnerChanged"),
                Some("/org/freedesktop/DBus"),
                Some(name),
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if signal
                        .parameters
                        .get::<(String, String, String)>()
                        .is_some_and(|(_, _, new)| !new.is_empty())
                    {
                        flag.store(true, Ordering::SeqCst);
                    }
                },
            );
            let timed_out = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&timed_out);
            let timer =
                glib::timeout_source_new(timeout, None, glib::Priority::DEFAULT, move || {
                    flag.store(true, Ordering::SeqCst);
                    glib::ControlFlow::Break
                });
            timer.attach(Some(&ctx));
            // Check after subscribing, so that no change is missed.
            while !seen.load(Ordering::SeqCst)
                && !name_has_owner(&self.client, name)
                && !timed_out.load(Ordering::SeqCst)
            {
                ctx.iteration(true);
            }
            drop(subscription);
            timer.destroy();
            seen.load(Ordering::SeqCst) || name_has_owner(&self.client, name)
        });
        result.expect("acquire the private main context")
    }

    /// Calls `Introspect` on the automation object path of `bus_name` and
    /// returns the XML.
    pub(crate) fn introspect_automation_path(&self, bus_name: &str) -> Result<String, glib::Error> {
        self.client
            .call_sync(
                Some(bus_name),
                OBJECT_PATH,
                "org.freedesktop.DBus.Introspectable",
                "Introspect",
                None,
                None,
                gio::DBusCallFlags::NONE,
                i32::try_from(CALL_TIMEOUT.as_millis()).unwrap_or(i32::MAX),
                gio::Cancellable::NONE,
            )
            .map(|reply| reply.get::<(String,)>().map(|r| r.0).unwrap_or_default())
    }
}

fn name_has_owner(client: &gio::DBusConnection, name: &str) -> bool {
    client
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(name,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            i32::try_from(CALL_TIMEOUT.as_millis()).unwrap_or(i32::MAX),
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|v| v.get::<(bool,)>())
        .is_some_and(|(owned,)| owned)
}

// Helpers that several test binaries repeated.

/// Widget names of the "New Project" button and of the project edit dialog
/// (ADR 0016).
pub(crate) const NEW_PROJECT_BUTTON: &str = "new-project";
pub(crate) const DIALOG_SAVE: &str = "dialog-save";
pub(crate) const DIALOG_CANCEL: &str = "dialog-cancel";
pub(crate) const DIALOG_NAME: &str = "project-name";
pub(crate) const DIALOG_DIR: &str = "project-dir";
pub(crate) const DIALOG_COMMAND: &str = "project-command";
pub(crate) const DIALOG_DELETE: &str = "delete-project";

/// Clicks the "New Project" button of a sat that started empty. The new
/// project has ID 2 (the first run's is 1) and the dialog is open when this
/// returns, with no shell.
pub(crate) fn click_new_project(sat: &Sat) {
    sat.activate_widget(NEW_PROJECT_BUTTON);
    sat.wait_widget(DIALOG_SAVE);
    assert_eq!(sat.projects().len(), 2);
    assert!(sat.shells().is_empty(), "no shell while the dialog is open");
}

/// Waits for the one shell that the closed dialog opens, shown and with the
/// keyboard focus, and its prompt. Returns its ID.
pub(crate) fn wait_first_shell(sat: &Sat) -> u64 {
    sat.wait_no_widget(DIALOG_SAVE);
    let shells = sat.wait_for("the first shell", Sat::shells, |s| !s.is_empty());
    assert_eq!(shells.len(), 1, "{shells:?}");
    let shell = *shells.first().expect("one shell");
    sat.wait_for("the shell shown with the focus", Sat::visible_shell, |&v| {
        v == (shell, true)
    });
    sat.expect_text(shell, "$", WAIT);
    shell
}

/// Time that the shell or a resize may take. A failing test waits this
/// long; a passing one does not.
pub(crate) const WAIT: Duration = Duration::from_secs(30);

/// The ID of the shell that [`Sat::start`] opens.
pub(crate) const SHELL: u64 = 1;

/// Hides the cursor, clears the screen and homes the cursor.
pub(crate) const CLEAR: &str = "\x1b[?25l\x1b[2J\x1b[H";

/// Clears the screen and homes the cursor; the cursor stays visible.
pub(crate) const CLEAR_KEEP_CURSOR: &str = "\x1b[2J\x1b[H";

/// Cell width, cell height, view width and view height in device pixels
/// (`ViewGeometry`).
pub(crate) type Geometry = (u32, u32, u32, u32);

/// The grid that fits into the view: `floor(size / cell)`, at least 1,
/// at most 1000 x 500.
pub(crate) fn expected_grid(g: Geometry) -> (u16, u16) {
    let (cw, ch, w, h) = g;
    let fit = |px: u32, cell: u32, max: u32| (px / cell.max(1)).clamp(1, max) as u16;
    (fit(w, cw, 1000), fit(h, ch, 500))
}

/// Waits until `want` holds and the grid is the one that the view geometry
/// demands, in two reads in a row (so that no resize is still on its way).
/// Returns the grid and the geometry.
pub(crate) fn settle(sat: &Sat, want: impl Fn(&Sat, Geometry) -> bool) -> ((u16, u16), Geometry) {
    let deadline = Instant::now() + WAIT;
    let mut last = None;
    loop {
        let g = sat.view_geometry(SHELL);
        let grid = sat.grid_size(SHELL);
        let now = (grid, g);
        if want(sat, g) && grid == expected_grid(g) && last == Some(now) {
            return now;
        }
        assert!(
            Instant::now() < deadline,
            "no settled size within {WAIT:?}: grid {grid:?}, geometry {g:?}, expected grid {:?}\nlog:\n{}",
            expected_grid(g),
            sat.log()
        );
        last = Some(now);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Asks bash for the size that it sees and waits for the answer. The
/// needle is built so that the typed command line does not contain it.
pub(crate) fn expect_tput(sat: &Sat, grid: (u16, u16), tag: &str) {
    expect_tput_in(sat, SHELL, grid, tag);
}

/// [`expect_tput`] in shell `id`.
pub(crate) fn expect_tput_in(sat: &Sat, id: u64, grid: (u16, u16), tag: &str) {
    sat.send_text(id, &format!("echo {tag}=$(tput cols)x$(tput lines)\n"));
    sat.expect_text(id, &format!("{tag}={}x{}", grid.0, grid.1), WAIT);
}

impl Sat {
    /// Starts sat and waits for the prompt (so that the shell writes
    /// nothing more).
    pub(crate) fn start_at_prompt(name: &str) -> Self {
        Self::start_at_prompt_with_env(name, &[])
    }

    /// Like [`Sat::start_at_prompt`], with more environment variables.
    pub(crate) fn start_at_prompt_with_env(name: &str, extra_env: &[(&str, &str)]) -> Self {
        // `start_with_env` waits for the prompt.
        Self::start_with_env(name, extra_env)
    }

    /// Starts sat with `cat -vT` in shell 1 after the program turned on the
    /// DEC private modes `modes` (for example `1000;1006`).
    pub(crate) fn start_cat_modes(name: &str, modes: &str) -> Self {
        let sat = Self::start_at_prompt(name);
        sat.exec_cat(&format!("printf '\\033[?{modes}h'; "));
        sat
    }

    /// Clears the screen and shows `content` on it (`FeedOutput`).
    pub(crate) fn show(&self, content: &str) {
        self.feed_output(SHELL, format!("{CLEAR}{content}").as_bytes());
    }

    /// Replaces the shell with `cat -vT` in non-canonical mode, without
    /// echo, CR to NL translation and signals; `cat -v` prints each byte
    /// that it gets in a readable form. `prefix` is a command line before
    /// that (shell builtins only, such as `printf`). Waits until `cat`
    /// runs.
    ///
    /// `exec sh -c` runs `stty` in the shell's own process group, so that
    /// sat never sees a foreground program end: that would switch off the
    /// mouse modes of `prefix` (ADR 0018, addendum "GUI (M4 feature 2b)").
    pub(crate) fn exec_cat(&self, prefix: &str) {
        self.send_text(
            SHELL,
            &format!(
                "{prefix}exec sh -c 'stty -icanon -echo -icrnl -isig; \
                 printf \"ready-%s\" $((40+2)); exec cat -vT'\n"
            ),
        );
        // The marker is the last output of the shell, with no newline after
        // it: an `echo` newline can come in a later read, after the caller
        // has cleared the screen, and push the next output one line down.
        self.expect_text(SHELL, "ready-42", WAIT);
    }

    /// Starts sat at the prompt and runs [`Sat::exec_cat`].
    pub(crate) fn start_cat(name: &str) -> Self {
        let sat = Self::start_at_prompt(name);
        sat.exec_cat("");
        sat
    }
}

/// The size of the terminal view in the golden screenshots, in logical
/// pixels (at scale 2: 749 x 480).
pub(crate) const VIEW: (u32, u32) = (749, 644);

/// The remote error name of a D-Bus error (empty when the error did not
/// come from a remote peer).
pub(crate) fn remote(err: &glib::Error) -> String {
    gio::DBusError::remote_error(err).map_or_else(String::new, |s| s.to_string())
}

/// The shell IDs of each project, in order.
pub(crate) fn layout(sat: &Sat) -> Vec<Vec<u64>> {
    sat.projects().into_iter().map(|p| p.shells).collect()
}

/// Waits until shell `id` is gone.
pub(crate) fn wait_gone(sat: &Sat, id: u64) {
    sat.wait_for(&format!("shell {id} to end"), Sat::shells, |shells| {
        !shells.contains(&id)
    });
}

/// Checks in shell `id` that its working directory is `dir`. `tag` makes
/// the output of this check differ from earlier ones on the screen.
pub(crate) fn expect_cwd(sat: &Sat, id: u64, dir: impl AsRef<Path>, tag: &str) {
    let dir = dir.as_ref().to_str().expect("UTF-8 path");
    sat.expect_text(id, "$", WAIT);
    sat.send_text(
        id,
        &format!("[ \"$PWD\" = '{dir}' ] && echo {tag}-ok-$((6*7)) || echo {tag}-bad-$((6*7))\n"),
    );
    sat.wait_for(
        &format!("the cwd check {tag}"),
        |sat| sat.screen_text(id),
        |text| text.contains(&format!("{tag}-ok-42")) || text.contains(&format!("{tag}-bad-42")),
    );
    let text = sat.screen_text(id);
    assert!(
        text.contains(&format!("{tag}-ok-42")),
        "shell {id} is not in {dir}:\n{text}"
    );
}

impl Sat {
    /// Runs `command` in shell `id` (an empty one runs nothing) and waits
    /// until `echo <tag>-42` after it shows. The result of the arithmetic
    /// differs from the echoed command line, so a match is output.
    pub(crate) fn run_marked(&self, id: u64, command: &str, tag: &str) {
        let line = if command.is_empty() {
            format!("echo {tag}-$((40+2))\n")
        } else {
            format!("{command}; echo {tag}-$((40+2))\n")
        };
        self.send_text(id, &line);
        self.expect_text(id, &format!("{tag}-42"), WAIT);
    }

    /// Like [`Sat::run_marked`], with the marker `printf 'TAG-%s ' 42`: no
    /// line break after it, so that the prompt follows on the same line.
    pub(crate) fn run_marked_inline(&self, id: u64, command: &str, tag: &str) {
        let mark = format!("printf '{tag}-%s ' $((40+2))");
        let line = if command.is_empty() {
            format!("{mark}\n")
        } else {
            format!("{command}; {mark}\n")
        };
        self.send_text(id, &line);
        self.expect_text(id, &format!("{tag}-42"), WAIT);
    }

    /// True when the view of shell `SHELL` shows the bottom of the scrollback.
    pub(crate) fn at_bottom(&self) -> bool {
        let (offset, total, visible) = self.scroll_position(SHELL);
        offset + visible >= total
    }

    /// Starts sat with project 1 (shells 1 to `in_first`) and project 2
    /// (shell `in_first + 1`), waits for all prompts and shows shell
    /// `shown`.
    pub(crate) fn start_with_shells(name: &str, in_first: u64, shown: u64) -> Self {
        let sat = Self::start(name);
        for expected in 2..=in_first {
            assert_eq!(sat.new_shell(1), expected);
        }
        assert_eq!(sat.new_project(), (2, in_first + 1));
        for id in 2..=in_first + 1 {
            sat.expect_text(id, "$", WAIT);
        }
        sat.show_shell(shown);
        sat
    }

    /// Starts sat at the prompt and shows `content` on a clear screen.
    pub(crate) fn start_showing(name: &str, content: &str) -> Self {
        let sat = Self::start_at_prompt(name);
        sat.show(content);
        sat
    }

    /// Like [`Sat::start_cat`], then clears the screen.
    pub(crate) fn start_cat_cleared(name: &str) -> Self {
        let sat = Self::start_cat(name);
        sat.feed_output(SHELL, CLEAR.as_bytes());
        sat
    }
}

/// Sleeps until `at` has passed since `since` (for tests of real timers).
pub(crate) fn sleep_until(since: Instant, at: Duration) {
    if let Some(rest) = at.checked_sub(since.elapsed()) {
        std::thread::sleep(rest);
    }
}

/// The `fixtures` directory of the repository.
pub(crate) fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}
