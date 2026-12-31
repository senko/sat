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
//!
//! M10 works item 11 (a project's command), one more case with the limits
//! of the first: the corpus from the first program of a command list, when
//! sat checks before each read whether the last program has started.
//!
//! M9 works item 10 (inline images), three more cases: the corpus with
//! pi's image on the screen at the start (the limits of the first case);
//! `cat` of 100 streams in pi's format of different 1920x1080 PNGs
//! ([`image_streams_file`]) with no gap between draws over [`MAX_GAP`];
//! and the main-thread time to receive and decode one 2560x1440 PNG: a
//! hidden shell `cat`s the stream while the visible shell prints a line
//! every 10 ms, and the longest gap between draws of the visible view must
//! stay within [`MAX_DECODE`]. The main thread does nothing else then (the
//! hidden view does not draw), so the gap bounds the time of the reads and
//! the decode, plus up to one frame interval.

mod support;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use support::{
    DIALOG_COMMAND, DIALOG_SAVE, SHELL, Sat, corpus, kitty,
    xtest::{Xtest, keysym},
};

/// The grid of the test.
const GRID: (u32, u32) = (200, 60);

/// The longest time that `cat` of the corpus may take.
const MAX_TOTAL: Duration = Duration::from_millis(3000);

/// The longest gap between two draws while the corpus scrolls.
const MAX_GAP: Duration = Duration::from_millis(150);

/// The longest main-thread time to receive and decode one 2560x1440 PNG
/// (M9 works item 10), measured as a gap between draws.
const MAX_DECODE: Duration = Duration::from_millis(100);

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

/// The directory of the corpus files, in the checkout's `tmp/` (never
/// `/tmp`).
fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp/corpus")
}

/// The corpus file.
fn corpus_file() -> PathBuf {
    corpus::ensure(&corpus_dir(), corpus::SIZE)
        .canonicalize()
        .expect("canonicalize the corpus path")
}

/// Starts sat with a view of exactly [`GRID`] cells.
fn start(name: &str) -> Sat {
    start_with_env(name, &[])
}

/// Like [`start`], with more environment variables.
fn start_with_env(name: &str, extra_env: &[(&str, &str)]) -> Sat {
    // The harness's cairo renderer by default (stable numbers, ADR 0008
    // addendum); SAT_TEST_GSK_RENDERER=ngl measures GTK's GL renderer.
    let renderer = std::env::var("SAT_TEST_GSK_RENDERER").unwrap_or_else(|_| "cairo".into());
    let mut env = vec![("GSK_RENDERER", renderer.as_str())];
    env.extend_from_slice(extra_env);
    let sat = Sat::start_on_screen(name, &env, support::TEST_CONFIG, SCREEN);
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
    cat_and_check(&sat, &file, "throughput");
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
    std::fs::create_dir_all(dir).expect("create the corpus directory");
    let path = dir.join(format!("osc8-v{OSC8_VERSION}-{size}.txt"));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= size) {
        return path;
    }
    corpus::write_atomic_with(&path, |partial| write_osc8(partial, size));
    path
}

/// Writes the stream of [`osc8_file`] to `partial`.
fn write_osc8(partial: &Path, size: u64) {
    use std::fmt::Write as _;
    use std::io::Write as _;
    let mut out = std::io::BufWriter::new(std::fs::File::create(partial).expect("create"));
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
    check_limits(sat, SHELL, what);
}

/// Waits for the end of the `cat` that [`cat_and_check`] describes, in
/// `shell`, and checks the limits.
fn check_limits(sat: &Sat, shell: u64, what: &str) {
    sat.expect_text(shell, "finished-2", CORPUS_WAIT);
    let (frames, gap) = sat.frame_stats(shell, false);
    let screen = sat.screen_text(shell);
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
fn cat_of_the_corpus_in_a_command_list_is_fast_and_smooth() {
    let file = corpus_file();
    let sat = start("command");
    sat.activate_widget("edit-project-1");
    sat.wait_widget(DIALOG_SAVE);
    // It waits for a line, so that the statistics start before the output.
    let command = format!(
        "read; TIMEFORMAT='elapsed=%R'; time cat {}; echo finished-$((1+1)); cat",
        file.display()
    );
    sat.set_widget_text(DIALOG_COMMAND, &command);
    sat.activate_widget(DIALOG_SAVE);
    sat.wait_no_widget(DIALOG_SAVE);
    let shell = sat.new_shell(1);
    assert_eq!(sat.grid_size(shell), (GRID.0 as u16, GRID.1 as u16));
    sat.frame_stats(shell, true);
    sat.send_text(shell, "\n");
    check_limits(&sat, shell, "throughput in a command list");
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn cat_of_an_osc8_stream_is_fast_and_smooth() {
    let file = osc8_file(&corpus_dir(), OSC8_SIZE)
        .canonicalize()
        .expect("canonicalize the stream path");
    let sat = start("osc8");
    cat_and_check(&sat, &file, "throughput of an OSC 8 stream");
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn cat_of_the_corpus_with_an_image_on_the_screen_is_fast_and_smooth() {
    let file = corpus_file();
    let sat = start("image");
    let pi = std::fs::read(support::fixtures().join("pty/pi-image.bin")).expect("fixture");
    sat.feed_output(SHELL, &pi);
    sat.wait_images(SHELL, "pi's image drawn", |i| i.textured().len() == 1);
    cat_and_check(&sat, &file, "throughput with an image on the screen");
}

/// The version of the image streams; a change of the generator changes it.
const IMAGES_VERSION: u32 = 1;

/// The cells of an image in the image streams: pi's default width of 60
/// columns, and the rows that a 16:9 image needs with 9x18 pixel cells.
const PI_CELLS: (u32, u32) = (60, 17);

/// One step of a 64-bit LCG (Knuth's MMIX constants).
fn lcg(state: u64) -> u64 {
    state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407)
}

/// A `w` x `h` image that looks like a screenshot of text: a dark
/// background, lines of 18 px with "glyphs" (blocks of 7x12 pixels in 9x18
/// cells, on or off by a hash of the cell and `seed`), a colored bar at the
/// top. Compresses about as well as a real screenshot of a terminal.
fn screenshot_png(w: u32, h: u32, seed: u64) -> Vec<u8> {
    let palette = [
        [220, 223, 228, 255],
        [97, 175, 239, 255],
        [152, 195, 121, 255],
        [229, 192, 123, 255],
        [224, 108, 117, 255],
    ];
    kitty::png(w, h, |x, y| {
        if y < 24 {
            return [60, 64, 72 + (seed % 64) as u8, 255];
        }
        let (col, row) = (u64::from(x / 9), u64::from(y / 18));
        let line_len = lcg(row ^ seed.rotate_left(17)) % 200;
        let on = col < line_len
            && !lcg(col.wrapping_mul(31) ^ row.wrapping_mul(7919) ^ seed).is_multiple_of(5);
        let (cx, cy) = (x % 9, y % 18);
        if on && (1..8).contains(&cx) && (3..15).contains(&cy) {
            let color = (lcg(row ^ seed) % palette.len() as u64) as usize;
            palette.get(color).copied().unwrap_or([255; 4])
        } else {
            [40, 44, 52, 255]
        }
    })
}

/// A `w` x `h` image of random pixels (the worst case for PNG).
fn noise_png(w: u32, h: u32) -> Vec<u8> {
    let state = std::cell::Cell::new(0x5a7_1a6e_u64);
    kitty::png(w, h, |_, _| {
        let next = lcg(state.get());
        state.set(next);
        let b = next.to_be_bytes();
        [b[0], b[1], b[2], 255]
    })
}

/// Writes `name` in the corpus directory with `make` unless it exists;
/// returns the absolute path.
fn generated(name: &str, make: impl FnOnce() -> Vec<u8>) -> PathBuf {
    let dir = corpus_dir();
    std::fs::create_dir_all(&dir).expect("create the corpus directory");
    let path = dir.join(name);
    if !path.exists() {
        corpus::write_atomic(&path, &make());
    }
    path.canonicalize().expect("canonicalize the stream path")
}

/// 100 streams in pi's format (`kitty::pi_stream`), each a different
/// 1920x1080 screenshot-like PNG with its own image ID, as pi writes them
/// when a session shows many images. Generated once into `tmp/corpus/`.
fn image_streams_file() -> PathBuf {
    generated(
        &format!("pi-images-v{IMAGES_VERSION}-1920x1080x100.bin"),
        || {
            let mut out = Vec::new();
            for i in 1..=100_u32 {
                out.extend_from_slice(format!("image {i}\r\n").as_bytes());
                let png = screenshot_png(1920, 1080, u64::from(i));
                out.extend(kitty::pi_stream(i, &png, PI_CELLS.0, PI_CELLS.1));
            }
            out
        },
    )
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn cat_of_100_pi_images_has_no_long_gap() {
    let file = image_streams_file();
    let sat = start("images");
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
    // The last images are on the screen: they were decoded and drawn.
    sat.wait_images(SHELL, "the last images drawn", |i| {
        i.textured().iter().any(|(id, _)| *id == 100)
    });
    let size = std::fs::metadata(&file).map_or(0, |m| m.len());
    println!(
        "100 pi images (1920x1080, {:.1} MB of streams): cat {total:.3} s, {frames} frames, \
         longest gap {gap:?}",
        size as f64 / 1e6
    );
    assert!(
        gap <= MAX_GAP,
        "longest gap between draws {gap:?} (limit {MAX_GAP:?})"
    );
}

/// The longest main-thread time of one PTY read in the lines of sat's log
/// from byte `from` on (`slow read of N bytes: X ms`, logged at debug
/// level from 10 ms; zero when no read took that long).
fn longest_slow_read(log: &str, from: usize) -> Duration {
    let ms = log
        .get(from..)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("slow read of ")?;
            let (_, ms) = rest.split_once(": ")?;
            ms.strip_suffix(" ms")?.parse::<f64>().ok()
        })
        .fold(0.0, f64::max);
    Duration::from_secs_f64(ms / 1e3)
}

/// While a hidden shell `cat`s `file` and the visible shell prints a line
/// every 10 ms: the longest gap between draws of the visible view, and
/// the longest PTY read (from sat's log).
fn hidden_cat(sat: &Sat, hidden: u64, file: &Path, tag: &str) -> (Duration, Duration) {
    let from = sat.log().len();
    sat.frame_stats(SHELL, true);
    sat.frame_stats(hidden, true);
    sat.send_text(
        hidden,
        &format!("cat {}; echo {tag}-$((1+1))\n", file.display()),
    );
    sat.expect_text(hidden, &format!("{tag}-2"), CORPUS_WAIT);
    // The text can show up before the visible view draws again after the
    // read (a small stream on a fast machine: no draw at all in the
    // window). The gap of the read ends at that draw: wait for it.
    let (seen, _) = sat.frame_stats(SHELL, false);
    let (_, gap) = sat.wait_for(
        "the next draw of the visible view",
        |sat| sat.frame_stats(SHELL, false),
        |(frames, _)| *frames > seen,
    );
    let (hidden_frames, _) = sat.frame_stats(hidden, false);
    assert_eq!(hidden_frames, 0, "the hidden view drew");
    (gap, longest_slow_read(&sat.log(), from))
}

#[test]
fn slow_reads_are_read_from_the_log() {
    let log = "x\n[.. DEBUG sat::terminal] shell 2: slow read of 65536 bytes: 12.5 ms\n\
               [.. DEBUG sat::terminal] shell 2: slow read of 100 bytes: 40.0 ms\nother: 9 ms\n";
    assert_eq!(longest_slow_read(log, 0), Duration::from_millis(40));
    assert_eq!(longest_slow_read(log, log.len()), Duration::ZERO);
    assert_eq!(longest_slow_read(log, log.len() + 5), Duration::ZERO);
}

#[test]
#[ignore = "needs a quiet machine and a release build; run alone (see the file comment)"]
fn receiving_and_decoding_a_screenshot_takes_little_main_thread_time() {
    let screenshot = generated(
        &format!("pi-screenshot-v{IMAGES_VERSION}-2560x1440.bin"),
        || kitty::pi_stream(1, &screenshot_png(2560, 1440, 7), PI_CELLS.0, PI_CELLS.1),
    );
    let noise = generated(&format!("pi-noise-v{IMAGES_VERSION}-2560x1440.bin"), || {
        kitty::pi_stream(2, &noise_png(2560, 1440), PI_CELLS.0, PI_CELLS.1)
    });
    // The debug lines of slow reads (`terminal.rs`).
    let sat = start_with_env("decode", &[("RUST_LOG", "info,sat::terminal=debug")]);
    let project = sat.projects()[0].id;
    let hidden = sat.new_shell(project);
    sat.expect_text(hidden, "$", WAIT);
    sat.show_shell(SHELL);
    sat.send_text(SHELL, "while :; do echo tick-$((1+1)); sleep 0.01; done\n");
    sat.expect_text(SHELL, "tick-2", WAIT);
    // The baseline: the same loop without a stream.
    sat.frame_stats(SHELL, true);
    std::thread::sleep(Duration::from_millis(500));
    let (_, idle) = sat.frame_stats(SHELL, false);
    let (gap, read) = hidden_cat(&sat, hidden, &screenshot, "shot");
    let (noise_gap, noise_read) = hidden_cat(&sat, hidden, &noise, "noise");
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len()) as f64 / 1e6;
    println!(
        "2560x1440 PNG in a hidden shell: screenshot-like ({:.2} MB stream): longest read \
         {read:?} (0: under 10 ms), longest gap of the visible view {gap:?}; noise \
         ({:.1} MB): longest read {noise_read:?}, gap {noise_gap:?}; without a stream: \
         gap {idle:?}",
        size(&screenshot),
        size(&noise)
    );
    assert!(
        read <= MAX_DECODE && gap <= MAX_DECODE,
        "receiving and decoding took a read of {read:?} and a gap of {gap:?} \
         (limit {MAX_DECODE:?})"
    );
    // Both images were decoded and stored: shown, the hidden shell draws
    // them.
    sat.show_shell(hidden);
    sat.wait_images(hidden, "both screenshots drawn", |i| {
        i.textured().len() == 2
    });
    sat.show_shell(SHELL);
    // The same screenshot in the visible shell: decode, texture and draw.
    sat.send_text(SHELL, "\x03");
    sat.expect_text(SHELL, "$", WAIT);
    sat.frame_stats(SHELL, true);
    sat.send_text(
        SHELL,
        &format!("clear; cat {}; echo seen-$((1+1))\n", screenshot.display()),
    );
    sat.expect_text(SHELL, "seen-2", WAIT);
    sat.wait_images(SHELL, "the screenshot drawn", |i| i.textured().len() == 1);
    let (_, visible_gap) = sat.frame_stats(SHELL, false);
    println!("the same in the visible shell: longest gap {visible_gap:?}");
}
