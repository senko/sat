//! Hostile config files (`fixtures/hostile/config/`) and state files
//! (`fixtures/hostile/state/`): each must load without a panic, within a
//! time bound, and give a sane result.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sat_core::config::{self, Config, DiagnosticKind};

/// The time that one file may take. Parsing takes milliseconds; the bound
/// only catches quadratic behavior.
const LIMIT: Duration = Duration::from_secs(5);

/// A temporary directory that is removed when the guard drops.
struct Scratch(PathBuf);

impl Scratch {
    /// Creates an empty directory for the test `name` (the process ID keeps
    /// parallel test runs apart).
    fn new(name: &str) -> Self {
        let d =
            std::env::temp_dir().join(format!("sat-core-hostile-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("create the test directory");
        Self(d)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hostile/config")
}

/// Parses `bytes` within [`LIMIT`] and checks the invariants of any result.
fn check(name: &str, bytes: &[u8]) -> (Config, usize) {
    let start = Instant::now();
    let (c, d) = config::parse(bytes);
    assert!(start.elapsed() < LIMIT, "{name} took {:?}", start.elapsed());
    assert!(
        d.len() <= config::MAX_DIAGNOSTICS + 1,
        "{name}: {} diagnostics",
        d.len()
    );
    if let Some(s) = c.font_size {
        assert!(
            s.is_finite() && (config::FONT_SIZE_RANGE.0..=config::FONT_SIZE_RANGE.1).contains(&s),
            "{name}: size {s}"
        );
    }
    if let Some(n) = c.scrollback_lines {
        assert!(n <= config::MAX_SCROLLBACK_LINES, "{name}: lines {n}");
    }
    assert!(c.palette.len() <= 256);
    if let Some(link) = &c.link_command {
        assert!(!link.program().is_empty(), "{name}: no program");
        assert!(!link.program().contains("%s"), "{name}: %s in the program");
        let args = link.args("x");
        assert_eq!(args.first().map(String::as_str), Some(link.program()));
        // The program, at most one word per two bytes of the line (a word
        // and a space), and the appended target.
        assert!(
            args.len() <= 1 + config::MAX_LINE_BYTES / 2 + 1,
            "{name}: too many arguments"
        );
    }
    for diag in &d {
        // The message must be printable and short.
        let msg = diag.to_string();
        assert!(msg.len() < 400, "{name}: long message");
        assert!(
            !msg.chars().any(char::is_control),
            "{name}: control character in message"
        );
    }
    (c, d.len())
}

#[test]
fn every_hostile_file_parses() {
    let mut count = 0;
    for entry in std::fs::read_dir(dir()).expect("hostile config directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "conf") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read the fixture");
        check(&path.display().to_string(), &bytes);
        // The file loader gives the same result as the parser.
        let start = Instant::now();
        let loaded = config::load_from(&path);
        assert!(start.elapsed() < LIMIT);
        assert_eq!(loaded, config::parse(&bytes), "{}", path.display());
        count += 1;
    }
    assert!(count >= 10, "only {count} hostile files found");
}

#[test]
fn results_of_known_files() {
    let read = |n: &str| std::fs::read(dir().join(n)).expect("read the fixture");
    let (c, _) = check("nan", &read("nan-inf-font-size.conf"));
    assert_eq!(c.font_size, None);
    let (c, n) = check("palette", &read("palette-index-999.conf"));
    assert_eq!(c.palette.len(), 1);
    assert_eq!(n, 3);
    let (c, _) = check("huge", &read("huge-numbers.conf"));
    assert_eq!(c.font_size, None);
    assert_eq!(c.scrollback_lines, None);
    let (c, n) = check("empty", &read("empty-values.conf"));
    assert_eq!(c, Config::default());
    assert_eq!(n, 2);
    let (c, n) = check("nul", &read("nul-bytes.conf"));
    assert_eq!(c, Config::default());
    assert_eq!(n, 4);
    let (_, n) = check("equals", &read("equals-only.conf"));
    assert_eq!(n, 1);
}

#[test]
fn ten_megabyte_line() {
    let mut bytes = b"font-family = ".to_vec();
    bytes.resize(10 * 1024 * 1024, b'x');
    let (c, n) = check("10 MB line", &bytes);
    assert_eq!((c, n), (Config::default(), 1));
}

#[test]
fn ten_megabyte_file_of_short_lines() {
    let bytes = "a=b\n".repeat(10 * 1024 * 1024 / 4);
    let dir = Scratch::new("big-config");
    let file = dir.path().join("config");
    std::fs::write(&file, &bytes).expect("write the file");
    let start = Instant::now();
    let (c, d) = config::load_from(&file);
    assert!(start.elapsed() < LIMIT);
    assert_eq!(c, Config::default());
    assert_eq!(d.len(), 1);
    assert_eq!(
        d.first().map(|d| &d.kind),
        Some(&DiagnosticKind::FileTooLarge)
    );
}

#[test]
fn hundred_thousand_lines() {
    let (c, n) = check("unknown keys", "x=y\n".repeat(100_000).as_bytes());
    assert_eq!(c, Config::default());
    assert_eq!(n, config::MAX_DIAGNOSTICS + 1);
    // 100,000 valid palette lines: the palette stays at 256 entries.
    let mut text = String::new();
    for i in 0..100_000_u32 {
        writeln!(text, "palette={}=#000000", i % 300).expect("write to a String");
    }
    let (c, n) = check("palette lines", text.as_bytes());
    assert_eq!(c.palette.len(), 256);
    // Indexes 256 to 299 are errors: the list of diagnostics is capped.
    assert_eq!(n, config::MAX_DIAGNOSTICS + 1);
}

#[test]
fn a_megabyte_of_equals_signs() {
    let bytes = vec![b'='; 1024 * 1024];
    check("equals", &bytes);
    let mut lines = Vec::new();
    for _ in 0..100_000 {
        lines.extend_from_slice(b"=\n");
    }
    check("equals lines", &lines);
}

/// Hostile state files (`fixtures/hostile/state/`).
mod state {
    use std::{
        collections::HashSet,
        fmt::Write as _,
        fs,
        path::{Path, PathBuf},
        time::Instant,
    };

    use sat_core::{
        Model, Origin, SavedProject,
        state::{self, MAX_PROJECTS},
        text,
    };

    use super::{LIMIT, Scratch};

    /// What a fixture must give.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Expect {
        /// Unusable: renamed, one fresh project.
        Rejected,
        /// Usable: loaded with this many projects.
        Loaded(usize),
    }

    const TABLE: &[(&str, Expect)] = &[
        ("empty.json", Expect::Rejected),
        ("garbage.json", Expect::Rejected),
        ("truncated.json", Expect::Rejected),
        ("wrong-type-projects.json", Expect::Rejected),
        ("wrong-type-fields.json", Expect::Rejected),
        ("wrong-type-version.json", Expect::Rejected),
        ("negative-id.json", Expect::Rejected),
        ("id-over-u64.json", Expect::Rejected),
        ("id-1e400.json", Expect::Rejected),
        ("id-fraction.json", Expect::Rejected),
        ("version-huge.json", Expect::Rejected),
        ("version-2.json", Expect::Rejected),
        ("no-version.json", Expect::Rejected),
        ("deep-nesting.json", Expect::Rejected),
        ("invalid-utf8.json", Expect::Rejected),
        ("lone-surrogate.json", Expect::Rejected),
        ("missing-dir.json", Expect::Rejected),
        ("bom.json", Expect::Rejected),
        ("trailing-data.json", Expect::Rejected),
        ("control-bidi-names.json", Expect::Loaded(2)),
        ("duplicate-ids.json", Expect::Loaded(2)),
        ("max-id.json", Expect::Loaded(1)),
        ("unknown-fields.json", Expect::Loaded(1)),
        ("wrong-type-command.json", Expect::Rejected),
        ("bad-commands.json", Expect::Loaded(5)),
    ];

    fn fixture_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hostile/state")
    }

    /// Loads `bytes` as a state file within [`LIMIT`] and checks what holds
    /// for every result. Returns the result and the origin.
    fn check(name: &str, bytes: &[u8]) -> (Vec<SavedProject>, Origin) {
        let dir = Scratch::new(name);
        let path = dir.path().join("state.json");
        fs::write(&path, bytes).expect("write the file");
        let start = Instant::now();
        let loaded = state::load(&path, "/home/u");
        assert!(start.elapsed() < LIMIT, "{name} took {:?}", start.elapsed());
        assert!(loaded.projects.len() <= MAX_PROJECTS.max(1), "{name}");
        let mut ids = HashSet::new();
        for p in &loaded.projects {
            assert!(ids.insert(p.id), "{name}: duplicate ID {}", p.id);
            assert!(p.name.chars().count() <= text::MAX_NAME_CHARS, "{name}");
            assert!(!p.name.trim().is_empty(), "{name}: empty name");
            assert!(!p.name.chars().any(text::is_hidden_or_control), "{name}");
            assert!(!p.dir.contains('\0'), "{name}: NUL in a directory");
            assert!(p.dir.chars().count() <= text::MAX_DIR_CHARS, "{name}");
            assert_eq!(
                text::clean_command(&p.command).as_ref(),
                Some(&p.command),
                "{name}: unusable command"
            );
        }
        for w in &loaded.warnings {
            assert!(
                !w.chars().any(char::is_control),
                "{name}: control character in a warning"
            );
            assert!(w.len() < 600, "{name}: long warning");
        }
        // The model takes any loaded result, and new IDs stay unique.
        let mut model = Model::from_saved(&loaded.projects);
        let a = model.add_project("x", "/");
        let b = model.add_project("y", "/");
        assert!(a != b && !ids.contains(&a) && !ids.contains(&b), "{name}");
        match &loaded.origin {
            Origin::Recovered { backup } => {
                let fresh = SavedProject {
                    id: 1,
                    name: "New Project".into(),
                    dir: "/home/u".into(),
                    command: String::new(),
                };
                assert_eq!(loaded.projects, [fresh], "{name}");
                let backup = backup
                    .as_ref()
                    .unwrap_or_else(|| panic!("{name}: no backup"));
                assert_eq!(fs::read(backup).expect("read the backup"), bytes, "{name}");
                assert!(!path.exists(), "{name}: the bad file is still there");
            }
            Origin::Loaded => assert!(path.exists(), "{name}"),
            Origin::FirstRun => panic!("{name}: first run"),
        }
        (loaded.projects, loaded.origin)
    }

    fn expect(name: &str, bytes: &[u8], want: Expect) -> Vec<SavedProject> {
        let (projects, origin) = check(name, bytes);
        match (want, origin) {
            (Expect::Rejected, Origin::Recovered { .. }) => {}
            (Expect::Loaded(n), Origin::Loaded) => assert_eq!(projects.len(), n, "{name}"),
            (want, origin) => panic!("{name}: wanted {want:?}, got {origin:?}"),
        }
        projects
    }

    #[test]
    fn every_hostile_file_is_handled() {
        let mut seen = HashSet::new();
        for entry in fs::read_dir(fixture_dir()).expect("hostile state directory") {
            let path = entry.expect("directory entry").path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let name = path
                .file_name()
                .expect("file name")
                .to_string_lossy()
                .into_owned();
            let want = TABLE
                .iter()
                .find(|(n, _)| *n == name)
                .unwrap_or_else(|| panic!("{name}: no entry in TABLE"))
                .1;
            expect(&name, &fs::read(&path).expect("read the fixture"), want);
            seen.insert(name);
        }
        assert_eq!(seen.len(), TABLE.len(), "a fixture of TABLE is missing");
    }

    fn fixture(name: &str) -> Vec<u8> {
        fs::read(fixture_dir().join(name)).expect("read the fixture")
    }

    #[test]
    fn results_of_known_files() {
        let p = expect(
            "bidi",
            &fixture("control-bidi-names.json"),
            Expect::Loaded(2),
        );
        assert_eq!(p.first().map(|p| p.name.as_str()), Some("ok[31mevilx"));
        assert_eq!(
            p.get(1).map(|p| (p.name.as_str(), p.dir.as_str())),
            Some(("New Project", ""))
        );
        let p = expect("dup", &fixture("duplicate-ids.json"), Expect::Loaded(2));
        assert_eq!(p.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(p.first().map(|p| p.name.as_str()), Some("first"));
        let p = expect("commands", &fixture("bad-commands.json"), Expect::Loaded(5));
        assert_eq!(
            p.iter().map(|p| p.command.as_str()).collect::<Vec<_>>(),
            ["", "", "", "", "htop"]
        );
    }

    #[test]
    fn two_megabytes_of_spaces() {
        expect("spaces", &vec![b' '; 2 * 1024 * 1024], Expect::Rejected);
    }

    #[test]
    fn a_hundred_thousand_nested_arrays() {
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        expect("deep", deep.as_bytes(), Expect::Rejected);
        let deep = format!(r#"{{"version":1,"projects":{}}}"#, "[".repeat(100_000));
        expect("deep-open", deep.as_bytes(), Expect::Rejected);
    }

    #[test]
    fn fifteen_hundred_projects() {
        let mut json = String::from(r#"{"version":1,"projects":["#);
        for i in 0..1500 {
            write!(json, r#"{{"id":{i},"name":"p{i}","dir":"/"}},"#).expect("write to a String");
        }
        json.pop();
        json.push_str("]}");
        let p = expect("many", json.as_bytes(), Expect::Loaded(MAX_PROJECTS));
        assert_eq!(p.last().map(|p| p.id), Some(999));
    }

    #[test]
    fn a_huge_command() {
        let json = format!(
            r#"{{"version":1,"projects":[{{"id":1,"name":"x","dir":"/","command":"{}"}}]}}"#,
            "c".repeat(900 * 1024)
        );
        let p = expect("huge-command", json.as_bytes(), Expect::Loaded(1));
        assert_eq!(p.first().map(|p| p.command.as_str()), Some(""));
    }

    #[test]
    fn huge_names_and_directories() {
        let json = format!(
            r#"{{"version":1,"projects":[{{"id":1,"name":"{}","dir":"{}"}}]}}"#,
            "n".repeat(900 * 1024),
            "d".repeat(100 * 1024)
        );
        let p = expect("huge-name", json.as_bytes(), Expect::Loaded(1));
        assert_eq!(
            p.first().map(|p| p.name.chars().count()),
            Some(text::MAX_NAME_CHARS)
        );
        assert_eq!(p.first().map(|p| p.dir.as_str()), Some(""));
        // A name of control characters only (JSON escapes).
        let json = format!(
            r#"{{"version":1,"projects":[{{"id":1,"name":"{}","dir":"/"}}]}}"#,
            "\\u0007".repeat(100_000)
        );
        let p = expect("control-name", json.as_bytes(), Expect::Loaded(1));
        assert_eq!(p.first().map(|p| p.name.as_str()), Some("New Project"));
    }

    #[test]
    fn a_stored_state_survives_a_save_and_load() {
        let dir = Scratch::new("roundtrip");
        let path = dir.path().join("a/b/state.json");
        let projects: Vec<SavedProject> = (0..50)
            .map(|i| SavedProject {
                id: i,
                name: format!("name {i} \"q\" \\ ✓ \u{1f600}"),
                dir: format!("/tmp/d {i}\n\t"),
                command: format!("echo \"{i}\" '\\' ✓"),
            })
            .collect();
        state::save(&path, &projects).expect("save");
        assert_eq!(state::load(&path, "/").projects, projects);
    }
}
