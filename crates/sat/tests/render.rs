//! Renderer tests: golden screenshots (works items 2 and 13) and other
//! checks of what the terminal widget draws. Each golden case clears the
//! screen, feeds escape sequences with `FeedOutput`, takes a `Screenshot`
//! and compares it with `tests/golden/<name>.png` (see
//! `support/golden.rs` for the workflow).

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use std::{fmt::Write as _, time::Duration};

use gtk::glib::prelude::*;

use support::{Sat, golden};

/// Time that the shell may take to show something.
const WAIT: Duration = Duration::from_secs(30);

const SHELL: u64 = 1;

/// The size of the terminal view in the golden screenshots, in logical
/// pixels (at scale 2: 749 x 480).
const VIEW: (u32, u32) = (749, 644);

/// Hides the cursor, clears the screen and homes the cursor.
const CLEAR: &str = "\x1b[?25l\x1b[2J\x1b[H";

/// Starts sat, waits for the prompt (so that the shell writes nothing
/// more), and feeds `content` after a clear screen.
fn show(name: &str, env: &[(&str, &str)], content: &str) -> Sat {
    let sat = Sat::start_with_env(name, env);
    sat.expect_text(SHELL, "$", WAIT);
    // A fixed view size, so that the screenshots have a fixed size (the
    // window gets no other size without a window manager).
    if env.contains(&("GDK_SCALE", "2")) {
        sat.fit_view(SHELL, (749, 480), 2, 100);
    } else {
        sat.fit_view(SHELL, VIEW, 1, 240);
    }
    sat.feed_output(SHELL, format!("{CLEAR}{content}").as_bytes());
    sat
}

/// Text attributes and 16, 256 and 24-bit colors.
fn attributes() -> String {
    let mut s = String::new();
    s.push_str(
        "plain \x1b[1mbold\x1b[0m \x1b[3mitalic\x1b[0m \x1b[1;3mbold-italic\x1b[0m \
         \x1b[2mfaint\x1b[0m \x1b[7minverse\x1b[0m [\x1b[8minvisible\x1b[0m]\r\n",
    );
    s.push_str(
        "\x1b[4msingle\x1b[0m \x1b[4:2mdouble\x1b[0m \x1b[4:3mcurly\x1b[0m \
         \x1b[4:4mdotted\x1b[0m \x1b[4:5mdashed\x1b[0m \x1b[9mstrike\x1b[0m \
         \x1b[53moverline\x1b[0m \x1b[4:3;58;2;255;64;64mred-curly\x1b[0m\r\n",
    );
    s.push_str(
        "\x1b[1;31mbold red\x1b[0m \x1b[2;32mfaint green\x1b[0m \x1b[7;34minverse blue\x1b[0m \
         \x1b[3;4;33mitalic underlined yellow\x1b[0m \x1b[41;97m white on red \x1b[0m\r\n\r\n",
    );
    // 16 colors: foreground, then background.
    for c in (30..38).chain(90..98) {
        let _ = write!(s, "\x1b[{c}m{c:>3}\x1b[0m ");
    }
    s.push_str("\r\n");
    for c in (40..48).chain(100..108) {
        let _ = write!(s, "\x1b[{c}m {c:>3}\x1b[0m");
    }
    s.push_str("\r\n\r\n");
    // 256 colors: the 16 system colors, the 6x6x6 cube in 6 rows of 36,
    // and the gray ramp.
    for c in 0..16 {
        let _ = write!(s, "\x1b[48;5;{c}m  ");
    }
    s.push_str("\x1b[0m\r\n");
    for row in 0..6 {
        for c in 0..36 {
            let _ = write!(s, "\x1b[48;5;{}m  ", 16 + row * 36 + c);
        }
        s.push_str("\x1b[0m\r\n");
    }
    for c in 232..256 {
        let _ = write!(s, "\x1b[48;5;{c}m  ");
    }
    s.push_str("\x1b[0m\r\n");
    for c in 0..36 {
        let _ = write!(s, "\x1b[38;5;{}m#", 16 + c * 6);
    }
    s.push_str("\x1b[0m\r\n\r\n");
    // 24-bit colors: background gradients and a foreground gradient.
    for x in 0..80u32 {
        let r = x * 255 / 79;
        let _ = write!(s, "\x1b[48;2;{r};96;{}m ", 255 - r);
    }
    s.push_str("\x1b[0m\r\n");
    for x in 0..80u32 {
        let g = x * 255 / 79;
        let _ = write!(s, "\x1b[38;2;255;{g};{}m\u{2588}", 255 - g);
    }
    s.push_str("\x1b[0m\r\n");
    s.push_str("\x1b[38;2;255;128;0;48;2;0;64;128m truecolor text on truecolor \x1b[0m");
    s
}

/// CJK, emoji (skin tone, flag, ZWJ sequence, VS16) and combining marks,
/// over alternating backgrounds that show the cells, with a ruler.
fn wide_text() -> String {
    let mut s = String::new();
    let ruler: String = (0..80).map(|i| char::from(b'0' + (i % 10) as u8)).collect();
    s.push_str(&ruler);
    s.push_str("\r\n");
    let lines: [&[&str]; 4] = [
        &[
            "漢", "字", "テ", "ス", "ト", "中", "文", "日", "本", "a", "b",
        ],
        &[
            "\u{1f600}",
            "\u{1f44d}",
            "\u{1f44d}\u{1f3fd}",
            "\u{1f1ed}\u{1f1f7}",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
            "\u{2764}\u{fe0f}",
            "\u{2728}",
            "x",
        ],
        &[
            "e\u{301}",
            "a\u{308}",
            "n\u{303}",
            "o\u{302}",
            "c\u{327}",
            "x\u{336}",
            "Z\u{335}\u{323}",
            "q\u{30a}\u{301}",
            "y",
        ],
        &[
            "a",
            "漢",
            "b",
            "\u{1f44d}\u{1f3fd}",
            "c",
            "e\u{301}",
            "d",
            "\u{1f1ed}\u{1f1f7}",
            "e",
        ],
    ];
    for cells in lines {
        for (i, cell) in cells.iter().enumerate() {
            let bg = if i % 2 == 0 { 24 } else { 53 };
            let _ = write!(s, "\x1b[48;5;{bg}m{cell}");
        }
        s.push_str("\x1b[0m|\r\n");
    }
    s.push_str(&ruler);
    s.push_str("\r\n\r\n");
    s.push_str("CJK: 漢字テスト 中文 日本語 | emoji: \u{1f600}\u{1f44d}\u{1f3fd}\u{1f1ed}\u{1f1f7}\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467} | marks: e\u{301}a\u{308}n\u{303}\r\n");
    s.push_str("\x1b[1mbold 漢字 \u{1f600}\x1b[0m \x1b[3mitalic 漢字 e\u{301}\x1b[0m \x1b[4munder 漢字\x1b[0m\r\n");
    s
}

/// Box drawing (U+2500-U+257F) and block elements (U+2580-U+259F): every
/// character in rows without gaps, and tables.
fn box_drawing() -> String {
    let mut s = String::new();
    for row in 0..4u32 {
        for i in 0..32u32 {
            let c = char::from_u32(0x2500 + row * 32 + i).unwrap_or('?');
            s.push(c);
            s.push(c);
        }
        s.push_str("\r\n");
    }
    for i in 0..32u32 {
        let c = char::from_u32(0x2580 + i).unwrap_or('?');
        s.push(c);
        s.push(c);
    }
    s.push_str("\r\n\r\n");
    let tables = [
        "┌───┬───┐ ┏━━━┳━━━┓ ╔═══╦═══╗ ╭───┬───╮ ███▀▀▀▄▄▄ ░░▒▒▓▓██",
        "│ a │ b │ ┃ a ┃ b ┃ ║ a ║ b ║ │ a │ b │ ███▀▀▀▄▄▄ ░░▒▒▓▓██",
        "├───┼───┤ ┣━━━╋━━━┫ ╠═══╬═══╣ ├───┼───┤ ▌▐▌▐▌▐▖▗▘▝ ▁▂▃▄▅▆▇█",
        "│ c │ d │ ┃ c ┃ d ┃ ║ c ║ d ║ │ c │ d │ ▌▐▌▐▌▐▙▟▛▜ █▉▊▋▌▍▎▏",
        "└───┴───┘ ┗━━━┻━━━┛ ╚═══╩═══╝ ╰───┴───╯ ▔▔▔▕▕▕▏▏▏ ╱╲╳╱╲╳",
        "╒═══╤═══╕ ╓───╥───╖ ┍━━━┯━━━┑ ┎───┰───┒ ╌╌╍╍┄┄┅┅┈┈┉┉ ╴╵╶╷",
        "╞═══╪═══╡ ╟───╫───╢ ┝━━━┿━━━┥ ┠───╂───┨ ╎╏┆┇┊┋ ╸╹╺╻╼╽╾╿",
        "╘═══╧═══╛ ╙───╨───╜ ┕━━━┷━━━┙ ┖───┸───┚",
    ];
    for line in tables {
        s.push_str(line);
        s.push_str("\r\n");
    }
    // Solid blocks on several rows: vertical gaps would show as lines.
    for _ in 0..3 {
        s.push_str("\x1b[36m████████\x1b[0m ││││││ ┃┃┃┃ ║║║║ ▐▌▐▌\r\n");
    }
    s
}

#[test]
fn golden_attributes_and_colors() {
    let sat = show("g-attrs", &[], &attributes());
    golden::check("attributes", &sat.screenshot(SHELL, "attributes"));
}

#[test]
fn golden_attributes_and_colors_at_scale_two() {
    let sat = show("g-attrs2", &[("GDK_SCALE", "2")], &attributes());
    golden::check(
        "attributes-scale2",
        &sat.screenshot(SHELL, "attributes-scale2"),
    );
}

#[test]
fn golden_wide_characters_and_emoji() {
    let sat = show("g-wide", &[], &wide_text());
    golden::check("wide", &sat.screenshot(SHELL, "wide"));
}

#[test]
fn golden_box_drawing() {
    let sat = show("g-box", &[], &box_drawing());
    golden::check("box-drawing", &sat.screenshot(SHELL, "box-drawing"));
}

#[test]
fn golden_box_drawing_at_scale_two() {
    let sat = show("g-box2", &[("GDK_SCALE", "2")], &box_drawing());
    golden::check(
        "box-drawing-scale2",
        &sat.screenshot(SHELL, "box-drawing-scale2"),
    );
}

#[test]
fn golden_cursor_styles() {
    let sat = show("g-cursor", &[], "cursor: block bar underline");
    // The cursor sits on the "c" of "cursor" (row 1, column 1).
    for (name, seq) in [
        ("cursor-block", "\x1b[2 q"),
        ("cursor-bar", "\x1b[6 q"),
        ("cursor-underline", "\x1b[4 q"),
    ] {
        sat.feed_output(SHELL, format!("{seq}\x1b[1;1H\x1b[?25h").as_bytes());
        golden::check(name, &sat.screenshot(SHELL, name));
    }
}

#[test]
fn typing_changes_the_screenshot() {
    let sat = Sat::start("typing");
    sat.expect_text(SHELL, "$", WAIT);
    let before = sat.screenshot(SHELL, "before");
    sat.send_text(SHELL, "echo typed-$((6*7))\n");
    sat.expect_text(SHELL, "typed-42", WAIT);
    let after = sat.screenshot(SHELL, "after");
    let (bw, bh, bp) = golden::load_rgba(&before);
    let (aw, ah, ap) = golden::load_rgba(&after);
    assert_eq!((bw, bh), (aw, ah));
    assert!(
        golden::differing_pixels(&bp, &ap) > 100,
        "the screenshot did not change after typing"
    );
}

#[test]
fn screenshot_and_feed_errors_are_dbus_errors() {
    let sat = Sat::start("shot-err");
    let err = sat
        .call(
            "Screenshot",
            Some(&(SHELL, "/nonexistent-dir/x.png").to_variant()),
            WAIT,
        )
        .expect_err("the directory does not exist");
    assert_eq!(
        gtk::gio::DBusError::remote_error(&err).as_deref(),
        Some("net.senko.Sat.Error.Failed"),
        "{err}"
    );
    let path = sat.dir().join("x.png");
    let path = path.to_str().expect("UTF-8 path");
    let err = sat
        .call("Screenshot", Some(&(99u64, path).to_variant()), WAIT)
        .expect_err("shell 99 does not exist");
    assert_eq!(
        gtk::gio::DBusError::remote_error(&err).as_deref(),
        Some("net.senko.Sat.Error.UnknownShell"),
        "{err}"
    );
    for (method, params) in [
        ("Screenshot", (SHELL, "relative.png").to_variant()),
        ("Screenshot", ("not an ID",).to_variant()),
        ("FeedOutput", (SHELL, "a string, not bytes").to_variant()),
    ] {
        let err = sat
            .call(method, Some(&params), WAIT)
            .expect_err("bad arguments");
        assert_eq!(
            gtk::gio::DBusError::remote_error(&err).as_deref(),
            Some("org.freedesktop.DBus.Error.InvalidArgs"),
            "{method}: {err}"
        );
    }
}

#[test]
fn feed_output_shows_text_and_answers_queries() {
    let sat = Sat::start("feed");
    sat.expect_text(SHELL, "$", WAIT);
    sat.feed_output(SHELL, b"\x1b[2J\x1b[Hfed-\x1b[1mtext\x1b[0m");
    assert!(sat.screen_text(SHELL).starts_with("fed-text"));
}

#[test]
fn hostile_output_renders_without_a_panic() {
    let sat = Sat::start("hostile");
    sat.expect_text(SHELL, "$", WAIT);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hostile/pty");
    let mut count = 0;
    for entry in std::fs::read_dir(&dir).expect("hostile directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read");
        for chunk in bytes.chunks(1 << 20) {
            sat.feed_output(SHELL, chunk);
        }
        sat.screenshot(SHELL, &format!("hostile-{count}"));
        count += 1;
    }
    assert!(count >= 15, "only {count} hostile files");
    // sat still answers and draws.
    sat.feed_output(SHELL, b"\x18\x1b\\\x1bc\x1b[0mafter");
    sat.screenshot(SHELL, "hostile-after");
    assert!(sat.screen_text(SHELL).contains("after"), "{}", sat.log());
}

/// The test config of the colors golden: other colors, a palette entry and
/// a bar cursor, with the font lines that the harness writes by default.
const COLORS_CONFIG: &str = "font-family = DejaVu Sans Mono\nfont-size = 11\n\
                             background = #ffffcc\nforeground = 223344\n\
                             palette = 1 = #00aa00\ncursor-style = bar\n";

/// The pixel at (`x`, `y`) of a PNG file as `[r, g, b]`.
fn pixel(path: &std::path::Path, x: usize, y: usize) -> [u8; 3] {
    let (w, h, px) = golden::load_rgba(path);
    assert!(x < w && y < h, "pixel ({x}, {y}) is outside {w}x{h}");
    let at = (y * w + x) * 4;
    let get = |i: usize| *px.get(at + i).expect("the pixel is in the image");
    [get(0), get(1), get(2)]
}

#[test]
fn golden_config_colors_and_cursor_style() {
    let sat = Sat::start_with_config("g-config", &[], COLORS_CONFIG);
    sat.expect_text(SHELL, "$", WAIT);
    sat.fit_view(SHELL, VIEW, 1, 240);
    // The cursor stays at the start of the first row and is visible; no
    // DECSCUSR, so the configured bar shows.
    sat.feed_output(
        SHELL,
        b"\x1b[2J\x1b[H\x1b[?25hconfig: plain \x1b[31mpalette-1\x1b[0m \
          \x1b[1;7minverse\x1b[0m\x1b[1;1H",
    );
    let shot = sat.screenshot(SHELL, "config");
    // The default background is the configured one at the bottom right.
    let corner = pixel(&shot, VIEW.0 as usize - 2, VIEW.1 as usize - 2);
    assert_eq!(corner, [0xff, 0xff, 0xcc]);
    golden::check("config-colors", &shot);
    // A program that resets the cursor style (DECSCUSR 0) gets the
    // configured one, not a block.
    sat.feed_output(SHELL, b"\x1b[4 q\x1b[0 q");
    let reset = sat.screenshot(SHELL, "config-reset");
    let (_, _, a) = golden::load_rgba(&shot);
    let (_, _, b) = golden::load_rgba(&reset);
    assert_eq!(
        golden::differing_pixels(&a, &b),
        0,
        "DECSCUSR 0 changed the cursor"
    );
}

#[test]
fn broken_config_starts_with_defaults_and_logs_the_lines() {
    let config = "font-size = huge\nbogus = 1\nbackground = nothex\ngarbage line\n\
                  font-family = DejaVu Sans Mono\nfont-size = 11\n";
    let sat = Sat::start_with_config("cfg-broken", &[], config);
    sat.expect_text(SHELL, "$", WAIT);
    let log = sat.log();
    for needle in [
        "line 1: bad value `huge` for `font-size`",
        "line 2: unknown key `bogus`",
        "line 3: bad value `nothex` for `background`",
        "line 4: expected `key = value`",
    ] {
        assert!(
            log.contains(needle),
            "missing `{needle}` in the log:\n{log}"
        );
    }
    assert!(!log.contains("line 5") && !log.contains("line 6"), "{log}");
    sat.fit_view(SHELL, VIEW, 1, 240);
    let shot = sat.screenshot(SHELL, "broken");
    // The default background #282c34.
    let corner = pixel(&shot, VIEW.0 as usize - 2, VIEW.1 as usize - 2);
    assert_eq!(corner, [0x28, 0x2c, 0x34]);
}

#[test]
fn config_font_size_changes_the_grid() {
    let cols = |config: &str, name: &str| {
        let sat = Sat::start_with_config(name, &[], config);
        sat.expect_text(SHELL, "$", WAIT);
        sat.fit_view(SHELL, VIEW, 1, 240);
        sat.grid_size(SHELL).0
    };
    let small = cols(
        "font-family = DejaVu Sans Mono\nfont-size = 11\n",
        "cfg-size11",
    );
    let large = cols(
        "font-family = DejaVu Sans Mono\nfont-size = 22\n",
        "cfg-size22",
    );
    assert!(
        large * 3 / 2 < small,
        "11 pt: {small} columns, 22 pt: {large}"
    );
}

/// The config `font-family` reaches the view. Pango falls back to the default
/// font without an error, so the test also checks the fallback: an unknown
/// family gives the cell of `DejaVu Sans Mono` (the fonts.conf default), and
/// only a family that exists in the test font set and is not that one
/// changes the cell.
#[test]
fn config_font_family_changes_the_cell() {
    let cell = |family: &str, name: &str| {
        let config = format!("font-family = {family}\nfont-size = 11\n");
        let sat = Sat::start_with_config(name, &[], &config);
        sat.expect_text(SHELL, "$", WAIT);
        let (w, h, ..) = sat.view_geometry(SHELL);
        (w, h)
    };
    let dejavu = cell("DejaVu Sans Mono", "fam-dejavu");
    let unknown = cell("No Such Family For Sat", "fam-unknown");
    let droid = cell("Droid Sans Fallback", "fam-droid");
    assert_eq!(
        unknown, dejavu,
        "an unknown family falls back to DejaVu Sans Mono"
    );
    assert_ne!(
        droid, dejavu,
        "Droid Sans Fallback gives another cell size than DejaVu Sans Mono"
    );
}

#[test]
fn missing_config_file_is_fine() {
    // XDG_CONFIG_HOME points at a directory without a sat config.
    let sat = Sat::start_with_env(
        "cfg-missing",
        &[("XDG_CONFIG_HOME", "/nonexistent-for-sat-test")],
    );
    sat.expect_text(SHELL, "$", WAIT);
    assert!(!sat.log().contains("sat::settings"), "{}", sat.log());
}
