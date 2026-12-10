//! The throughput test (M1 works item 12; limits in docs/ground-rules.md).
//!
//! It is `#[ignore]`: it needs a quiet machine and a release build, and
//! must run alone. Run it with
//!
//! ```text
//! cargo test --release -p sat --test throughput -- --ignored --nocapture --test-threads=1
//! ```
//!
//! sat shows a 200x60 grid on a virtual display. The shell `cat`s the 100 MB
//! corpus ([`support::corpus`]): the shell's own time must stay within
//! [`MAX_TOTAL`], and no gap between two draws of the view may be longer
//! than [`MAX_GAP`] (`FrameStats`, ADR 0009). In a second case Ctrl+C stops
//! a running `cat`, and the shell's next output must reach the terminal
//! within [`MAX_INTERRUPT`]. (Works item 12 makes the Ctrl+C limit an owner
//! check on the desktop; this is an extra check under Xvfb.)
//!
//! M2 works item 14: a hidden shell `cat`s the corpus while the visible
//! shell prints a line every 10 ms; the visible view must have no gap
//! between draws over [`MAX_GAP`], and the hidden view must not draw.
//!
//! M5 works item 7 (links must not slow the output down), two more cases
//! with the limits of the first: the corpus with Ctrl held and the pointer
//! resting on the grid, so that the hover hit test runs for the changing
//! screen, and a stream in which every word is a different OSC 8 link
//! ([`osc8_file`]).

mod support;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use support::{
    SHELL, Sat, corpus,
    xtest::{Xtest, keysym},
};

/// The grid of the test.
const GRID: (u32, u32) = (200, 60);

/// The longest time that `cat` of the corpus may take.
const MAX_TOTAL: Duration = Duration::from_millis(3000);

/// The longest gap between two draws while the corpus scrolls.
const MAX_GAP: Duration = Duration::from_millis(150);

/// The longest time from Ctrl+C to the next output.
const MAX_INTERRUPT: Duration = Duration::from_millis(500);

/// The deadline for a step that should take seconds at most; the corpus
/// run gets far more, so that a slow machine fails on the limit, not on
/// the deadline.
const WAIT: Duration = Duration::from_secs(60);
const CORPUS_WAIT: Duration = Duration::from_secs(300);

/// A virtual screen on which the 200x60 grid fits with the default test
/// font (`DejaVu Sans Mono` 11, as GNOME's default monospace size).
const SCREEN: &str = "2560x1440x24";

/// The corpus file, in the checkout's `tmp/` (never `/tmp`).
fn corpus_file() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp/corpus");
    corpus::ensure(&dir, corpus::SIZE)
        .canonicalize()
        .expect("canonicalize the corpus path")
}

/// Starts sat with a view of exactly [`GRID`] cells.
fn start(name: &str) -> Sat {
    // The harness's cairo renderer by default (stable numbers, ADR 0008
    // addendum); SAT_TEST_GSK_RENDERER=ngl measures GTK's GL renderer.
    let renderer = std::env::var("SAT_TEST_GSK_RENDERER").unwrap_or_else(|_| "cairo".into());
    let sat = Sat::start_on_screen(
        name,
        &[("GSK_RENDERER", renderer.as_str())],
        support::TEST_CONFIG,
        SCREEN,
    );
    sat.expect_text(SHELL, "$", WAIT);
    let (cw, ch, _, _) = sat.view_geometry(SHELL);
    sat.fit_view(SHELL, (GRID.0 * cw, GRID.1 * ch), 1, 0);
    assert_eq!(
        sat.grid_size(SHELL),
        (GRID.0 as u16, GRID.1 as u16),
        "the view does not show the wanted grid"
    );
    sat
}

/// The seconds in the last `elapsed=<seconds>` line of `text` (the shell's
/// `TIMEFORMAT`), if there is one.
fn parse_elapsed(text: &str) -> Option<f64> {
    text.lines().rev().find_map(|line| {
        let value = line.trim().strip_prefix("elapsed=")?;
        value.parse().ok()
    })
}

#[test]
fn parse_elapsed_reads_the_shell_time() {
    assert_eq!(parse_elapsed("a\nelapsed=1.250\nsat$ "), Some(1.25));
    // The typed command is not a result.
    assert_eq!(parse_elapsed("$ TIMEFORMAT='elapsed=%R'; time cat x"), None);
    assert_eq!(parse_elapsed("elapsed=abc"), None);
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn cat_of_the_corpus_is_fast_and_smooth() {
    let file = corpus_file();
    let sat = start("cat");
    sat.frame_stats(SHELL, true);
    sat.send_text(
        SHELL,
        &format!(
            "TIMEFORMAT='elapsed=%R'; time cat {}; echo finished-$((1+1))\n",
            file.display()
        ),
    );
    sat.expect_text(SHELL, "finished-2", CORPUS_WAIT);
    // The gaps count from the reset to the last draw so far; the draw of the
    // last output may come after this read and is not measured.
    let (frames, gap) = sat.frame_stats(SHELL, false);
    let screen = sat.screen_text(SHELL);
    let total = parse_elapsed(&screen)
        .unwrap_or_else(|| panic!("no elapsed line on the screen:\n{screen}"));
    println!("throughput: total {total:.3} s, {frames} frames, longest gap {gap:?}");
    assert!(
        total <= MAX_TOTAL.as_secs_f64(),
        "cat took {total:.3} s (limit {MAX_TOTAL:?})"
    );
    assert!(
        gap <= MAX_GAP,
        "longest gap between draws {gap:?} (limit {MAX_GAP:?})"
    );
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn ctrl_c_stops_the_flood_quickly() {
    let file = corpus_file();
    let sat = start("intr");
    sat.frame_stats(SHELL, true);
    // The trap makes bash go on with the line after the interrupted `cat`
    // (without it, bash drops the rest of the line).
    sat.send_text(
        SHELL,
        &format!(
            "trap : INT; echo flowing-$((1+1)); cat {f} {f} {f} {f} {f} {f} {f} {f} {f} {f}; \
             echo stopped-$((1+1))\n",
            f = file.display()
        ),
    );
    sat.expect_text(SHELL, "flowing-2", WAIT);
    // The ten copies of the corpus keep the output flowing for seconds.
    // Output flows when the view has drawn a number of frames of it.
    let deadline = Instant::now() + WAIT;
    while sat.frame_stats(SHELL, false).0 < 30 {
        assert!(Instant::now() < deadline, "no output flows");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !sat.screen_text(SHELL).contains("stopped-2"),
        "the flood ended before Ctrl+C"
    );
    // The time until the shell's next output is in the terminal (what
    // `WaitForText` sees); the draw of it follows within a frame.
    let start = Instant::now();
    sat.send_keys(SHELL, &["<Control>c"]);
    sat.expect_text(SHELL, "stopped-2", WAIT);
    let latency = start.elapsed();
    println!("interrupt: {latency:?} from Ctrl+C to the next output");
    assert!(
        latency <= MAX_INTERRUPT,
        "Ctrl+C took {latency:?} (limit {MAX_INTERRUPT:?})"
    );
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn a_hidden_flood_keeps_the_visible_shell_smooth() {
    let file = corpus_file();
    let sat = start("hidden");
    let project = sat.projects()[0].id;
    let flood = sat.new_shell(project);
    sat.expect_text(flood, "$", WAIT);
    sat.show_shell(SHELL);
    sat.send_text(SHELL, "while :; do echo tick-$((1+1)); sleep 0.01; done\n");
    sat.expect_text(SHELL, "tick-2", WAIT);
    sat.frame_stats(SHELL, true);
    sat.frame_stats(flood, true);
    sat.send_text(
        flood,
        &format!(
            "TIMEFORMAT='elapsed=%R'; time cat {}; echo finished-$((1+1))\n",
            file.display()
        ),
    );
    sat.expect_text(flood, "finished-2", CORPUS_WAIT);
    let (frames, gap) = sat.frame_stats(SHELL, false);
    let (hidden_frames, _) = sat.frame_stats(flood, false);
    let screen = sat.screen_text(flood);
    let total = parse_elapsed(&screen)
        .unwrap_or_else(|| panic!("no elapsed line on the screen:\n{screen}"));
    println!(
        "hidden flood: cat {total:.3} s; visible view {frames} frames, longest gap {gap:?}; \
         hidden view {hidden_frames} frames"
    );
    assert!(frames > 0, "the visible view did not draw");
    assert!(
        gap <= MAX_GAP,
        "longest gap between draws of the visible view {gap:?} (limit {MAX_GAP:?})"
    );
    assert_eq!(hidden_frames, 0, "the hidden view drew");
}

/// The version of the OSC 8 stream; a change of the generator changes it.
const OSC8_VERSION: u32 = 1;

/// The size of the OSC 8 stream: the corpus size, so that the limits are
/// the same. With about 70 bytes of escape sequences around each word it
/// holds about 1.4 million different links.
const OSC8_SIZE: u64 = corpus::SIZE as u64;

/// The words in a line of the OSC 8 stream (about 100 columns).
const WORDS_PER_LINE: u64 = 12;

/// Writes the OSC 8 stream: lines of [`WORDS_PER_LINE`] words, each word a
/// link with its own target (`https://example.com/<n>/<m>`), until at
/// least `size` bytes are written. Returns the file in `dir`; a file that
/// is long enough is reused. libghostty-vt stores at most about 2,000
/// different links per page and drops the rest (ADR 0019), so the case
/// measures the parsing of the sequences and full link tables, not 1.4
/// million stored links.
fn osc8_file(dir: &Path, size: u64) -> PathBuf {
    use std::fmt::Write as _;
    use std::io::Write as _;
    std::fs::create_dir_all(dir).expect("create the corpus directory");
    let path = dir.join(format!("osc8-v{OSC8_VERSION}-{size}.txt"));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= size) {
        return path;
    }
    let partial = path.with_extension("partial");
    let mut out = std::io::BufWriter::new(std::fs::File::create(&partial).expect("create"));
    let (mut written, mut n) = (0_u64, 0_u64);
    let mut line = String::new();
    while written < size {
        line.clear();
        for _ in 0..WORDS_PER_LINE {
            n += 1;
            let m = n.wrapping_mul(7919) % 100_003;
            let _ = write!(
                line,
                "\x1b]8;;https://example.com/{n}/{m}\x1b\\word{m}\x1b]8;;\x1b\\ "
            );
        }
        line.push('\n');
        out.write_all(line.as_bytes()).expect("write the stream");
        written += line.len() as u64;
    }
    out.flush().expect("flush the stream");
    drop(out);
    std::fs::rename(&partial, &path).expect("move the stream into place");
    path
}

/// `cat`s `file` in the view of `sat` and checks the limits [`MAX_TOTAL`]
/// and [`MAX_GAP`]; `what` names the case in the output.
fn cat_and_check(sat: &Sat, file: &Path, what: &str) {
    sat.frame_stats(SHELL, true);
    sat.send_text(
        SHELL,
        &format!(
            "TIMEFORMAT='elapsed=%R'; time cat {}; echo finished-$((1+1))\n",
            file.display()
        ),
    );
    sat.expect_text(SHELL, "finished-2", CORPUS_WAIT);
    let (frames, gap) = sat.frame_stats(SHELL, false);
    let screen = sat.screen_text(SHELL);
    let total = parse_elapsed(&screen)
        .unwrap_or_else(|| panic!("no elapsed line on the screen:\n{screen}"));
    println!("{what}: total {total:.3} s, {frames} frames, longest gap {gap:?}");
    assert!(
        total <= MAX_TOTAL.as_secs_f64(),
        "cat took {total:.3} s (limit {MAX_TOTAL:?})"
    );
    assert!(
        gap <= MAX_GAP,
        "longest gap between draws {gap:?} (limit {MAX_GAP:?})"
    );
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn cat_of_the_corpus_with_ctrl_held_over_the_grid_is_fast_and_smooth() {
    let file = corpus_file();
    let sat = start("hover");
    // A link under the pointer and Ctrl held: the view shows it (so the
    // hover works). The flood scrolls it away, and the hit test runs on
    // the changing screen.
    let url = "https://example.com/hover";
    sat.show(&format!("\x1b[31;101H{url}\x1b[H"));
    let x = Xtest::connect(&sat);
    x.move_to(sat.cells(SHELL).center(105, 30));
    x.with_keys(&[keysym::CONTROL_L], || {
        sat.wait_link_hover(SHELL, url);
        cat_and_check(&sat, &file, "throughput with Ctrl held");
    });
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn cat_of_an_osc8_stream_is_fast_and_smooth() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp/corpus");
    let file = osc8_file(&dir, OSC8_SIZE)
        .canonicalize()
        .expect("canonicalize the stream path");
    let sat = start("osc8");
    cat_and_check(&sat, &file, "throughput of an OSC 8 stream");
}
