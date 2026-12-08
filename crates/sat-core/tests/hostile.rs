//! Hostile config files (`fixtures/hostile/config/`): each must parse
//! without a panic, within a time bound, and give a sane result.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sat_core::config::{self, Config, DiagnosticKind};

/// The time that one file may take. Parsing takes milliseconds; the bound
/// only catches quadratic behavior.
const LIMIT: Duration = Duration::from_secs(5);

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
    let dir = std::env::temp_dir().join(format!("sat-core-hostile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create the test directory");
    let file = dir.join("config");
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
    let _ = std::fs::remove_dir_all(&dir);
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
