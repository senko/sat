//! Terminal tests: recorded and hostile PTY streams fed into `Screen`. No
//! PTY, no child process.
//!
//! Environment variables for the random-stream test (the M1 exit test uses
//! 1000 streams of 1 MiB):
//! `SAT_RANDOM_STREAMS` (default 20), `SAT_RANDOM_STREAM_BYTES` (default
//! 262144).

#[allow(
    dead_code,
    reason = "the helpers are shared by several test binaries; each uses a part"
)]
mod common;

use std::time::Duration;

use common::{fixture, fixtures};
use sat_term::{
    Frame, MAX_IMAGE_PLACEMENTS, Mods, MouseAction, MouseButton, MouseEvent, Pointer, Screen,
};

fn replay(name: &str, cols: u16, rows: u16) -> Screen {
    let bytes = fixture(&format!("pty/{name}"));
    let mut screen = Screen::new(cols, rows).expect("screen");
    screen.feed(&bytes);
    screen
}

#[test]
fn replay_ls_color() {
    let screen = replay("ls-color.bin", 80, 24);
    let text = screen.plain_text().expect("plain text");
    let expected = [
        "total 16",
        "drwxrwxr-x 2 4096 2026-01-02 04:04 bin",
        "lrwxrwxrwx 1   12 2026-01-02 04:04 broken-link -> /nonexistent",
        "-rw-rw-r-- 1 2048 2026-01-02 04:04 data.bin",
        "lrwxrwxrwx 1    9 2026-01-02 04:04 link-to-readme -> README.md",
        "-rw-rw-r-- 1    6 2026-01-02 04:04 README.md",
        "drwxrwxr-x 2 4096 2026-01-02 04:04 src",
    ]
    .join("\n");
    assert_eq!(text, expected);
}

#[test]
fn replay_ls_color_keeps_the_text_at_another_size() {
    // Narrower than the longest line: the line wraps, no text is lost.
    let screen = replay("ls-color.bin", 40, 24);
    let text = screen.plain_text().expect("plain text");
    assert!(text.contains("README.md"));
    assert!(text.contains("/nonexistent"));
}

/// Encodes mouse events of every kind at positions inside, outside,
/// negative and not finite. Nothing may panic, and a report is short.
fn encode_mouse_everywhere(screen: &mut Screen, what: &str) {
    let coords = [
        -1.0e9,
        -50.0,
        -0.5,
        0.0,
        5.0,
        79.9,
        80.0,
        799.0,
        800.0,
        801.0,
        1.0e9,
        f32::NAN,
        f32::INFINITY,
    ];
    let buttons = [
        None,
        Some(MouseButton::Left),
        Some(MouseButton::Middle),
        Some(MouseButton::Right),
        Some(MouseButton::WheelUp),
        Some(MouseButton::WheelRight),
    ];
    for action in [
        MouseAction::Press,
        MouseAction::Release,
        MouseAction::Motion,
    ] {
        for button in buttons {
            for &x in &coords {
                for &y in &coords {
                    for any_button_pressed in [false, true] {
                        let event = MouseEvent {
                            action,
                            button,
                            mods: Mods::all(),
                            x,
                            y,
                            any_button_pressed,
                        };
                        let bytes = screen
                            .encode_mouse(&event)
                            .unwrap_or_else(|e| panic!("{what}: encode_mouse: {e}"));
                        assert!(bytes.len() < 64, "{what}: {} bytes", bytes.len());
                    }
                }
            }
        }
    }
}

/// Checks the image list of a frame and reads the pixels of every listed
/// image (as the renderer does): the list is within its cap and in drawing
/// order, every listed image has pixels whose size matches, and the source
/// rectangle lies inside the image.
fn check_images(screen: &Screen, frame: &Frame, what: &str) {
    let list = &frame.images;
    assert!(
        list.len() <= MAX_IMAGE_PLACEMENTS,
        "{what}: {} images",
        list.len()
    );
    assert!(
        list.windows(2)
            .all(|w| w.first().map(|p| (p.layer, p.z)) <= w.get(1).map(|p| (p.layer, p.z))),
        "{what}: not in drawing order"
    );
    let mut seen = std::collections::HashSet::new();
    for p in list {
        if !seen.insert((p.id, p.generation)) {
            continue;
        }
        let pixels = screen
            .image_pixels(p.id)
            .unwrap_or_else(|| panic!("{what}: image {} is listed but has no pixels", p.id));
        assert_eq!(
            pixels.data.len(),
            pixels.width as usize * pixels.height as usize * pixels.format.bytes_per_pixel(),
            "{what}"
        );
        assert_eq!(pixels.generation, p.generation, "{what}");
        assert!(
            u64::from(p.src_x) + u64::from(p.src_width) <= u64::from(pixels.width)
                && u64::from(p.src_y) + u64::from(p.src_height) <= u64::from(pixels.height),
            "{what}: source rectangle {p:?} outside {}x{}",
            pixels.width,
            pixels.height
        );
    }
}

/// Feeds `bytes` in one piece and in small chunks, then exercises the
/// screen: nothing panics, text and events can be read.
fn feed_and_check(bytes: &[u8], what: &str) {
    for chunk in [bytes.len().max(1), 4093, 7] {
        let mut screen = Screen::new(80, 24).expect("screen");
        // The cell size that images need (without it the engine draws none).
        screen.resize(80, 24, 10, 20).expect("resize");
        let mut frame = Frame::default();
        for piece in bytes.chunks(chunk) {
            screen.feed(piece);
            // Drain and draw as the GUI does, so that queues stay small and
            // the frame reader sees every state.
            let _ = screen.take_events();
            let _ = screen.take_replies();
            if screen.needs_redraw() {
                screen
                    .read_frame(&mut frame, |_, _| true)
                    .unwrap_or_else(|e| panic!("{what}: read_frame: {e}"));
                check_images(&screen, &frame, what);
            }
        }
        screen
            .plain_text()
            .unwrap_or_else(|e| panic!("{what}: plain_text: {e}"));
        screen.resize(80, 24, 10, 20).expect("resize");
        encode_mouse_everywhere(&mut screen, what);
        screen.disable_mouse_reporting();
        assert!(!screen.mouse_tracking(), "{what}");
        screen.resize(13, 5, 9, 18).expect("resize");
        screen.feed(bytes.get(..bytes.len().min(4096)).unwrap_or(&[]));
        screen.resize(120, 40, 0, 0).expect("resize");
        screen
            .plain_text()
            .unwrap_or_else(|e| panic!("{what}: plain_text after resize: {e}"));
        // Selection (also a triple click) and paste on whatever the stream
        // left on the screen.
        let at = |x: f64, y: f64| Pointer { x, y };
        for (i, (from, to)) in [((3.0, 3.0), (400.0, 90.0)), ((-5.0, 1e9), (0.0, 0.0))]
            .into_iter()
            .enumerate()
        {
            for click in 0..3u64 {
                let time = Duration::from_millis((i as u64) * 10_000 + click);
                screen
                    .selection_press(at(from.0, from.1), time)
                    .expect(what);
                screen.selection_release(at(from.0, from.1)).expect(what);
            }
            screen.selection_drag(at(to.0, to.1)).expect(what);
            // Both ends are at or past an edge of the grid (1 x 1 pixel
            // cells after the last resize): autoscroll ticks, before and
            // after output.
            screen
                .selection_autoscroll_tick(at(to.0, to.1))
                .expect(what);
            let _ = screen
                .selected_text()
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            screen.feed(bytes.get(..bytes.len().min(512)).unwrap_or(&[]));
            screen
                .selection_autoscroll_tick(at(to.0, to.1))
                .expect(what);
            let _ = screen
                .selected_text()
                .unwrap_or_else(|e| panic!("{what}: {e}"));
        }
        screen.clear_selection();
        screen
            .encode_paste(&String::from_utf8_lossy(bytes))
            .expect(what);
        let _ = screen.take_events();
        let _ = screen.take_replies();
    }
}

/// Each hostile file leaves valid images and a working screen: the image list
/// and the pixels of every listed image are readable at the end, scrolled up,
/// after a resize with another cell size, on the alternate screen and after
/// animation ticks; each file takes a bounded time.
#[test]
fn hostile_files_leave_valid_images() {
    let dir = fixtures().join("hostile/pty");
    let mut kitty_files = 0;
    for entry in std::fs::read_dir(&dir).expect("hostile directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let what = path.display().to_string();
        let bytes = std::fs::read(&path).expect("read");
        let started = std::time::Instant::now();
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.resize(80, 24, 10, 20).expect("resize");
        for piece in bytes.chunks(4093) {
            screen.feed(piece);
        }
        let check = |screen: &mut Screen| {
            let mut frame = Frame::default();
            screen
                .read_frame(&mut frame, |_, _| true)
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            check_images(screen, &frame, &what);
            frame.images.len()
        };
        let at_end = check(&mut screen);
        let t0 = std::time::Instant::now();
        for step in 0..5u64 {
            let _ = screen.tick_animation(t0 + Duration::from_millis(step * 700));
            check(&mut screen);
        }
        screen.scroll_to_top();
        check(&mut screen);
        screen.scroll_rows(9);
        check(&mut screen);
        screen.scroll_to_bottom();
        screen.resize(33, 7, 7, 13).expect("resize");
        check(&mut screen);
        screen.resize(200, 60, 0, 0).expect("resize");
        check(&mut screen);
        screen.resize(80, 24, 10, 20).expect("resize");
        screen.feed(b"\x1b[?1049h");
        check(&mut screen);
        screen.feed(&bytes);
        check(&mut screen);
        screen.feed(b"\x1b[?1049l\x1bc");
        assert_eq!(check(&mut screen), 0, "{what}: a reset removes the images");
        if what.contains("kitty-") {
            kitty_files += 1;
            // Whatever the stream held, the cap holds and the time is
            // bounded (the largest streams are bombs of 100 MB and more).
            assert!(at_end <= MAX_IMAGE_PLACEMENTS, "{what}");
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "{what}: {:?}",
                started.elapsed()
            );
        }
    }
    assert!(kitty_files >= 12, "only {kitty_files} kitty files");
}

/// The flood files leave a list at its cap or below, and a working screen
/// that shows a new image at once.
#[test]
fn image_floods_leave_a_working_image_path() {
    for name in [
        "kitty-image-flood.bin",
        "kitty-placement-flood.bin",
        "kitty-delete-flood.bin",
        "kitty-animation-flood.bin",
        "kitty-placeholder-garbage.bin",
        "kitty-chunks-unfinished.bin",
        "kitty-png-bomb.bin",
        "kitty-zlib-bomb.bin",
        "kitty-media-requests.bin",
    ] {
        let bytes = fixture(&format!("hostile/pty/{name}"));
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.resize(80, 24, 10, 20).expect("resize");
        screen.feed(&bytes);
        // End any open sequence, start clean, then use the path again.
        screen.feed(b"\x18\x1b\\\x1bc");
        let _ = screen.take_replies();
        screen.feed(b"\x1b_Ga=T,f=24,s=1,v=1,i=4242,q=2;AAAA\x1b\\");
        let mut frame = Frame::default();
        screen.read_frame(&mut frame, |_, _| true).expect(name);
        assert!(
            frame.images.iter().any(|p| p.id == 4242),
            "{name}: {:?}",
            frame.images
        );
        assert!(screen.image_pixels(4242).is_some(), "{name}");
    }
}

#[test]
fn a_placement_flood_leaves_a_working_screen() {
    let bytes = fixture("hostile/pty/kitty-placement-flood.bin");
    let placements = bytes.windows(5).filter(|w| w == b"a=p,i").count();
    assert!(
        placements > MAX_IMAGE_PLACEMENTS,
        "the fixture has {placements} placements"
    );
    let mut screen = Screen::new(80, 24).expect("screen");
    screen.resize(80, 24, 10, 20).expect("resize");
    screen.feed(&bytes);
    let mut frame = Frame::default();
    screen.read_frame(&mut frame, |_, _| true).expect("read");
    // Most placements scrolled away (the fixture moves the cursor and
    // scrolls); the list is bounded and not empty. The cap itself is
    // reached in `images.rs` (`the_image_list_has_a_cap`).
    assert_ne!(frame.images.len(), 0);
    assert!(frame.images.len() <= MAX_IMAGE_PLACEMENTS);
    // The screen still works.
    screen.feed(b"\x1bc\x1b[2J\x1b[Hok");
    screen.read_frame(&mut frame, |_, _| true).expect("read");
    assert_eq!(frame.images.len(), 0);
    assert!(screen.plain_text().expect("text").starts_with("ok"));
}

#[test]
fn mouse_mode_streams_leave_a_working_encoder() {
    let bytes = fixture("hostile/pty/mouse-modes.bin");
    for chunk in [bytes.len(), 4093, 7, 1] {
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.resize(80, 24, 10, 20).expect("resize");
        for (i, piece) in bytes.chunks(chunk).enumerate() {
            screen.feed(piece);
            // Encode in the middle of the stream, at a few places.
            if i % 997 == 0 {
                encode_mouse_everywhere(&mut screen, "mouse-modes (chunk)");
            }
        }
        encode_mouse_everywhere(&mut screen, "mouse-modes");
        // The stream ends with modes on; the switch off clears them all.
        assert!(screen.mouse_tracking());
        screen.disable_mouse_reporting();
        assert!(!screen.mouse_tracking());
        let press = MouseEvent {
            action: MouseAction::Press,
            button: Some(MouseButton::Left),
            mods: Mods::empty(),
            x: 5.0,
            y: 5.0,
            any_button_pressed: true,
        };
        let report = screen.encode_mouse(&press).expect("encode");
        assert!(report.is_empty(), "{report:?}");
        // A full reset clears them too.
        screen.feed(b"\x1b[?1003h\x1b[?1006h");
        assert!(screen.mouse_tracking());
        screen.feed(b"\x1bc");
        assert!(!screen.mouse_tracking());
    }
}

/// The mouse reset at every split point of a stream: it never panics and
/// is applied before the next enable sequence.
#[test]
fn mouse_reset_at_every_split_point() {
    let bytes = fixture("hostile/pty/mouse-modes.bin");
    let head = bytes.get(..bytes.len().min(600)).unwrap_or(&[]);
    for split in 0..=head.len() {
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.resize(80, 24, 10, 20).expect("resize");
        screen.feed(head.get(..split).unwrap_or(&[]));
        screen.disable_mouse_reporting();
        assert!(!screen.mouse_tracking(), "split {split}");
        screen.feed(head.get(split..).unwrap_or(&[]));
        encode_mouse_everywhere(&mut screen, "mouse reset split");
        // Whatever state the stream left, a new enable after a finished
        // sequence is honoured.
        screen.feed(b"\x1b\\\x18\x1b[?1000h");
        assert!(screen.mouse_tracking(), "split {split}");
    }
}

#[test]
fn hostile_files_do_not_panic() {
    let dir = fixtures().join("hostile/pty");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).expect("hostile directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_some_and(|e| e == "bin") {
            let bytes = std::fs::read(&path).expect("read");
            feed_and_check(&bytes, &path.display().to_string());
            count += 1;
        }
    }
    assert!(
        count >= 15,
        "only {count} hostile files found in {}",
        dir.display()
    );
}

/// Hit-tests every viewport cell and checks what a returned link promises
/// (ADR 0019): a valid target, spans inside the grid, the cell in the spans.
fn check_links(screen: &Screen, what: &str) -> usize {
    let (cols, rows) = (screen.cols(), screen.rows());
    let mut found = 0;
    for row in 0..rows {
        for col in 0..cols {
            let p = Pointer {
                x: f64::from(col) * 10.0 + 5.0,
                y: f64::from(row) * 20.0 + 10.0,
            };
            let Some(link) = screen.link_at(p) else {
                continue;
            };
            found += 1;
            let t = &link.target;
            assert!(
                !t.is_empty() && t.len() <= sat_term::link::MAX_TARGET_BYTES,
                "{what}: {} bytes",
                t.len()
            );
            assert!(!t.chars().any(char::is_control), "{what}: {t:?}");
            assert!(!link.spans.is_empty(), "{what}");
            for s in &link.spans {
                assert!(s.row < rows, "{what}: {s:?}");
                assert!(
                    s.first_col <= s.last_col && s.last_col < cols,
                    "{what}: {s:?}"
                );
            }
            assert!(
                link.spans
                    .iter()
                    .any(|s| s.row == row && s.first_col <= col && col <= s.last_col),
                "{what}: ({col}, {row}) is not in {:?}",
                link.spans
            );
            // The shown form of the target has no hidden character.
            let shown = sat_term::display_target(t);
            assert!(!shown.chars().any(char::is_control), "{what}");
        }
    }
    found
}

/// Replays each hostile file, in the middle (scrolled up) and at the end,
/// and hit-tests every cell for links.
#[test]
fn hostile_files_leave_valid_links() {
    let dir = fixtures().join("hostile/pty");
    for entry in std::fs::read_dir(&dir).expect("hostile directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let what = path.display().to_string();
        let bytes = std::fs::read(&path).expect("read");
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.resize(80, 24, 10, 20).expect("resize");
        for piece in bytes.chunks(4093) {
            screen.feed(piece);
        }
        check_links(&screen, &what);
        screen.scroll_to_top();
        check_links(&screen, &what);
        screen.scroll_rows(7);
        check_links(&screen, &what);
        // A narrow screen wraps differently.
        screen.resize(13, 5, 10, 20).expect("resize");
        screen.scroll_to_bottom();
        check_links(&screen, &what);
    }
}

#[test]
fn osc8_garbage_leaves_the_good_links() {
    let bytes = fixture("hostile/pty/osc8-garbage.bin");
    let mut screen = Screen::new(80, 24).expect("screen");
    screen.resize(80, 24, 10, 20).expect("resize");
    screen.feed(&bytes);
    // The stream ends with an OSC 8 link that is never closed. Text that
    // follows it, a plain URL too, is part of that link and reports the
    // OSC 8 target.
    assert!(check_links(&screen, "osc8-garbage") > 0);
    // After a reset, a plain URL is found again.
    screen.feed(b"\x1bc\x1b[2J\x1b[Hhttps://ok.org/x");
    let link = screen.link_at(Pointer { x: 5.0, y: 5.0 }).expect("link");
    assert_eq!(link.target, "https://ok.org/x");
}

#[test]
fn hostile_generated_streams() {
    const MIB: usize = 1 << 20;
    let mut unterminated_osc = b"\x1b]2;".to_vec();
    unterminated_osc.resize(MIB, b'a');
    let mut unterminated_dcs = b"\x1bP1;2|".to_vec();
    unterminated_dcs.resize(MIB, b'b');
    let mut unterminated_apc = b"\x1b_Gf=100;".to_vec();
    unterminated_apc.resize(MIB, b'c');
    let mut osc52 = b"\x1b]52;c;".to_vec();
    osc52.resize(MIB, b'Q');
    let mut csi = b"\x1b[".to_vec();
    csi.resize(MIB, b'1');
    let mut csi_semicolons = b"\x1b[".to_vec();
    csi_semicolons.resize(MIB, b';');
    for (name, stream) in [
        ("unterminated OSC", unterminated_osc),
        ("unterminated DCS", unterminated_dcs),
        ("unterminated APC", unterminated_apc),
        ("OSC 52 without end", osc52),
        ("CSI digits without final byte", csi),
        ("CSI semicolons", csi_semicolons),
    ] {
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.feed(&stream);
        // The terminal still works afterwards.
        screen.feed(b"\x18\x1b\\\x1b[0m\x1bc\r\nafter");
        let text = screen.plain_text().expect(name);
        assert!(text.contains("after"), "{name}: {text:?}");
        let _ = screen.take_events();
        let _ = screen.take_replies();
    }
}

/// M5 exit test (works item 7): generated OSC 8 streams (an unterminated
/// target of 1 MiB, a closed target of 1 MiB, one just over the limit, a
/// flood of 100,000 different links, a flood of link starts without text)
/// leave a working terminal and only valid links, at once and fast.
#[test]
fn hostile_generated_osc8_streams() {
    const MIB: usize = 1 << 20;
    let mut unterminated = b"\x1b]8;;https://a.org/".to_vec();
    unterminated.resize(MIB, b'a');
    let mut long = b"\x1b]8;;https://a.org/".to_vec();
    long.resize(MIB, b'b');
    long.extend_from_slice(b"\x1b\\text\x1b]8;;\x1b\\");
    let mut over = b"\x1b]8;;https://a.org/".to_vec();
    over.resize(2084, b'c');
    over.extend_from_slice(b"\x1b\\text\x1b]8;;\x1b\\");
    let mut flood = Vec::new();
    for n in 0..100_000 {
        flood.extend_from_slice(
            format!("\x1b]8;;https://a.org/{n}\x1b\\w{n}\x1b]8;;\x1b\\ ").as_bytes(),
        );
    }
    let mut starts = Vec::new();
    for n in 0..100_000 {
        starts.extend_from_slice(format!("\x1b]8;;https://a.org/{n}\x1b\\").as_bytes());
    }
    // The streams with many distinct links fill the link table of the
    // terminal's pages: later links may be lost (see the ignored test
    // below), so they only have to leave valid links.
    for (name, stream, good_link) in [
        ("unterminated target", unterminated, true),
        ("target of 1 MiB", long, true),
        ("target over the limit", over, true),
        ("flood of links", flood, false),
        ("flood of link starts", starts, false),
    ] {
        let start = std::time::Instant::now();
        let mut screen = Screen::new(80, 24).expect("screen");
        screen.resize(80, 24, 10, 20).expect("resize");
        for piece in stream.chunks(4093) {
            screen.feed(piece);
        }
        // Closes a link that is still open.
        screen.feed(
            b"\x1b]8;;\x1b\\\x1b[2J\x1b[Hbefore \x1b]8;;https://ok.org/\x1b\\ok\x1b]8;;\x1b\\",
        );
        let found = check_links(&screen, name);
        assert!(
            !good_link || found >= 2,
            "{name}: the good link is not found"
        );
        screen.scroll_to_top();
        check_links(&screen, name);
        // A reset gives the links back, and the terminal works.
        screen.feed(
            b"\x1bc\x1b[2J\x1b[Hhttps://plain.org/ \x1b]8;;https://ok.org/\x1b\\ok\x1b]8;;\x1b\\",
        );
        assert!(
            check_links(&screen, name) >= 20,
            "{name}: no links after a reset"
        );
        screen.feed(b"\x1bc\r\nafter");
        let text = screen.plain_text().expect(name);
        assert!(text.contains("after"), "{name}: {text:?}");
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{name}: {:?}",
            start.elapsed()
        );
    }
}

/// 3,000 different OSC 8 links in a few hundred rows.
fn feed_a_page_full_of_links(screen: &mut Screen) {
    for k in 0..3000 {
        screen.feed(format!("\x1b]8;;https://a.org/{k}\x1b\\w{k}\x1b]8;;\x1b\\ ").as_bytes());
    }
}

/// Found by the M5 exit test, a limit of libghostty-vt 1.0.2: the link
/// table of one page (a block of rows) holds about 2,000 different links.
/// After 3,000 different links in a few hundred rows (1,000 are fine), a
/// new OSC 8 link on the same page is shown as text but is not a link,
/// also after a clear of the screen (`ESC [ 2 J`), which stays on the
/// page. ADR 0019, backlog. Run it after an engine upgrade.
#[test]
#[ignore = "libghostty-vt 1.0.2 limit: about 2,000 different links per page (ADR 0019)"]
fn links_work_after_a_flood_of_other_links() {
    let mut screen = Screen::new(80, 24).expect("screen");
    screen.resize(80, 24, 10, 20).expect("resize");
    feed_a_page_full_of_links(&mut screen);
    screen.feed(b"\x1b[2J\x1b[Hbefore \x1b]8;;https://ok.org/\x1b\\ok\x1b]8;;\x1b\\");
    assert!(check_links(&screen, "after the flood") >= 2);
}

/// The limit above is per page: once the output has moved on to the next
/// page, links work again.
#[test]
fn links_come_back_on_the_next_page_after_a_flood_of_links() {
    let mut screen = Screen::new(80, 24).expect("screen");
    screen.resize(80, 24, 10, 20).expect("resize");
    feed_a_page_full_of_links(&mut screen);
    // More rows than a page holds at 80 columns.
    for _ in 0..1000 {
        screen.feed(b"plain line\r\n");
    }
    screen.feed(b"before \x1b]8;;https://ok.org/\x1b\\ok\x1b]8;;\x1b\\");
    assert!(check_links(&screen, "on the next page") >= 2);
}

/// xorshift64*: a small, seeded generator, so that a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// A byte stream that is mostly random bytes with many escape sequence
/// parts, so that the parser reaches its states.
fn random_stream(seed: u64, len: usize) -> Vec<u8> {
    const PARTS: &[&[u8]] = &[
        b"\x1b[",
        b"\x1b]",
        b"\x1bP",
        b"\x1b_",
        b"\x1b^",
        b"\x1bX",
        b"\x1b\\",
        b"\x07",
        b"\x9c",
        b"\x9b",
        b";",
        b":",
        b"?",
        b"!",
        b"$",
        b"0",
        b"1",
        b"65535",
        b"99999999999",
        b"m",
        b"H",
        b"r",
        b"h",
        b"l",
        b"t",
        b"n",
        b"c",
        b"q",
        b"2;",
        b"7;file://",
        b"9;4;1;",
        b"52;c;",
        b"G",
        b"\r\n",
        b"\x08",
        b"\t",
        b"\xe2\x82",
        b"\xf0\x9f\x91\x8d\xf0\x9f\x8f\xbd",
        b"\xe2\x80\x8d",
        b"\xcc\x81",
    ];
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        if rng.below(3) == 0 {
            out.push(rng.next().to_le_bytes()[0]);
        } else if let Some(part) = PARTS.get(rng.below(PARTS.len() as u64) as usize) {
            out.extend_from_slice(part);
        }
    }
    out.truncate(len);
    out
}

fn env_number(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn random_streams_do_not_panic() {
    let streams = env_number("SAT_RANDOM_STREAMS", 20);
    let bytes = env_number("SAT_RANDOM_STREAM_BYTES", 256 * 1024);
    for seed in 1..=streams as u64 {
        let stream = random_stream(seed, bytes);
        let mut screen = Screen::new(80, 24).expect("screen");
        let mut frame = Frame::default();
        for (i, piece) in stream.chunks(8191).enumerate() {
            screen.feed(piece);
            let _ = screen.take_events();
            let _ = screen.take_replies();
            if screen.needs_redraw() {
                screen
                    .read_frame(&mut frame, |_, dirty| dirty)
                    .unwrap_or_else(|e| panic!("seed {seed}: read_frame: {e}"));
            }
            // Select now and then (positions inside and outside the grid,
            // set by seed and chunk), so that the check that runs after each
            // feed sees random output. The selection stays over later chunks.
            if i % 5 == 2 {
                let n = seed * 31 + i as u64;
                let at = |k: u64| Pointer {
                    // From -40 px to 760 px by 8 px; the 80 x 24 grid is
                    // 640 x 384 px at 8 x 16 px cells, or smaller after a resize.
                    x: ((n * k) % 101) as f64 * 8.0 - 40.0,
                    y: ((n * (k + 3)) % 61) as f64 * 16.0 - 48.0,
                };
                let time = Duration::from_millis(n * 1000);
                screen
                    .selection_press(at(7), time)
                    .unwrap_or_else(|e| panic!("seed {seed}: press: {e}"));
                screen
                    .selection_drag(at(11))
                    .unwrap_or_else(|e| panic!("seed {seed}: drag: {e}"));
                screen
                    .selection_autoscroll_tick(at(11))
                    .unwrap_or_else(|e| panic!("seed {seed}: autoscroll: {e}"));
                screen
                    .selection_release(at(13))
                    .unwrap_or_else(|e| panic!("seed {seed}: release: {e}"));
                screen
                    .selected_text()
                    .unwrap_or_else(|e| panic!("seed {seed}: selected_text: {e}"));
            }
            // Change the size now and then, as a window does.
            if i % 16 == 7 {
                let cols = 1 + (seed as u16 * 7 + i as u16) % 200;
                let rows = 1 + (seed as u16 * 3 + i as u16) % 60;
                screen.resize(cols, rows, 8, 16).expect("resize");
            }
        }
        screen
            .plain_text()
            .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        screen
            .selected_text()
            .unwrap_or_else(|e| panic!("seed {seed}: selected_text: {e}"));
    }
}

#[test]
fn random_streams_are_repeatable() {
    assert_eq!(random_stream(5, 4096), random_stream(5, 4096));
    assert_ne!(random_stream(5, 4096), random_stream(6, 4096));
}
