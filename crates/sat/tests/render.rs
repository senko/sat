//! Renderer tests: golden screenshots (works items 2 and 13; M9 images)
//! and other checks of what the terminal widget draws. Each golden case
//! clears the screen, feeds escape sequences with `FeedOutput`, takes a
//! `Screenshot` and compares it with `tests/golden/<name>.png` (see
//! `support/golden.rs` for the workflow).

mod support;

use std::fmt::Write as _;

use gtk::glib::prelude::*;

use support::{
    SHELL, Sat, VIEW, WAIT, golden,
    kitty::{self, BELOW_BACKGROUND_Z},
};

/// Starts sat, waits for the prompt (so that the shell writes nothing
/// more), and feeds `content` after a clear screen.
fn show(name: &str, env: &[(&str, &str)], content: &str) -> Sat {
    let sat = Sat::start_at_prompt_with_env(name, env);
    // A fixed view size, so that the screenshots have a fixed size (the
    // window gets no other size without a window manager).
    if env.contains(&("GDK_SCALE", "2")) {
        sat.fit_view(SHELL, (749, 480), 2, 100);
    } else {
        sat.fit_view(SHELL, VIEW, 1, 240);
    }
    sat.show(content);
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

/// The stream of `fixtures/pty/pi-image.bin` ("before", pi's image of
/// 20 x 5 cells, "after").
fn pi_image() -> String {
    let bytes = std::fs::read(support::fixtures().join("pty/pi-image.bin")).expect("fixture");
    String::from_utf8(bytes).expect("the fixture is ASCII")
}

/// Lines of colored text, with cell backgrounds in the middle of each
/// line, to put images over and under.
fn colored_lines(rows: usize) -> String {
    let mut s = String::new();
    for row in 0..rows {
        let fg = 31 + row % 7;
        let bg = 41 + (row + 3) % 7;
        let _ = write!(
            s,
            "\x1b[1;{fg}m{row:02} The quick brown fox \x1b[{bg};97m jumps over \x1b[0;{fg}m \
             the lazy dog, 0123456789 \x1b[0m\r\n"
        );
    }
    s
}

/// A `w` x `h` RGBA test pattern: a hue gradient from left to right, darker
/// towards the bottom, with a white grid line every 16 pixels; `alpha(x, y)`
/// gives the alpha.
fn pattern(w: u32, h: u32, alpha: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    kitty::rgba(w, h, |x, y| {
        if x % 16 == 0 || y % 16 == 0 {
            return [255, 255, 255, alpha(x, y)];
        }
        let t = x * 255 / w.max(2).saturating_sub(1);
        let shade = 255 - y * 128 / h.max(1);
        [
            (t * shade / 255) as u8,
            ((255 - t) * shade / 255) as u8,
            (128 * shade / 255) as u8,
            alpha(x, y),
        ]
    })
}

#[test]
fn golden_pi_image() {
    let sat = show("g-pi", &[], &pi_image());
    golden::check("image-pi", &sat.screenshot(SHELL, "image-pi"));
    let images = sat.images(SHELL);
    assert_eq!(images.textured().len(), 1, "{images:?}");
}

#[test]
fn golden_pi_image_at_scale_two() {
    let sat = show("g-pi2", &[("GDK_SCALE", "2")], &pi_image());
    golden::check("image-pi-scale2", &sat.screenshot(SHELL, "image-pi-scale2"));
    // At scale 2 the cells, and so the image, have twice the device pixels.
    let (cw, ch, ..) = sat.view_geometry(SHELL);
    let images = sat.images(SHELL);
    assert_eq!(
        images.textured(),
        [(1234, (0, ch as i32, 20 * cw, 5 * ch))],
        "{images:?}"
    );
}

#[test]
fn golden_transparent_image_over_text() {
    // Transparent at the left, opaque at the right, over colored text.
    let image = pattern(120, 60, |x, _| (x * 255 / 119) as u8);
    let content = format!(
        "{}\x1b[2;5H{}\x1b[12;1H",
        colored_lines(10),
        kitty::show_rgba(1, 120, 60, &image, ",c=60,r=7,C=1")
    );
    let sat = show("g-alpha", &[], &content);
    golden::check(
        "image-transparency",
        &sat.screenshot(SHELL, "image-transparency"),
    );
}

#[test]
fn golden_image_below_text() {
    // z < 0 (works item 3): the image is over the cell backgrounds and
    // under the text.
    let image = pattern(160, 80, |_, _| 255);
    let content = format!(
        "{}\x1b[2;5H{}\x1b[12;1H",
        colored_lines(10),
        kitty::show_rgba(1, 160, 80, &image, ",c=60,r=7,z=-5,C=1")
    );
    let sat = show("g-below-text", &[], &content);
    golden::check(
        "image-below-text",
        &sat.screenshot(SHELL, "image-below-text"),
    );
    let images = sat.images(SHELL);
    assert_eq!(images.drawn[0].layer, "below-text", "{images:?}");
}

#[test]
fn golden_image_below_backgrounds() {
    // The cell backgrounds cover the image; the default background does
    // not.
    let image = pattern(160, 80, |_, _| 255);
    let content = format!(
        "{}\x1b[2;5H{}\x1b[12;1H",
        colored_lines(10),
        kitty::show_rgba(
            1,
            160,
            80,
            &image,
            &format!(",c=60,r=7,z={BELOW_BACKGROUND_Z},C=1")
        )
    );
    let sat = show("g-below-bg", &[], &content);
    golden::check(
        "image-below-background",
        &sat.screenshot(SHELL, "image-below-background"),
    );
    let images = sat.images(SHELL);
    assert_eq!(images.drawn[0].layer, "below-background", "{images:?}");
}

/// The combining marks that number the rows and columns of placeholder
/// cells (the first entries of kitty's `rowcolumn-diacritics.txt`).
const DIACRITICS: [char; 8] = [
    '\u{305}', '\u{30d}', '\u{30e}', '\u{310}', '\u{312}', '\u{33d}', '\u{33e}', '\u{33f}',
];

#[test]
fn golden_placeholder_image() {
    // A virtual placement (U=1) of image 42 in 8 x 4 cells, shown by
    // placeholder cells (U+10EEEE with row and column marks, the image ID
    // in the foreground color) between text, with a cell background
    // around them.
    let image = pattern(64, 64, |_, _| 255);
    let mut content = kitty::show_rgba(42, 64, 64, &image, ",U=1,c=8,r=4");
    for (row, row_mark) in DIACRITICS.iter().take(4).enumerate() {
        let _ = write!(content, "\x1b[{};3Hleft \x1b[44m \x1b[38;5;42m", row + 2);
        for col_mark in DIACRITICS {
            let _ = write!(content, "\u{10EEEE}{row_mark}{col_mark}");
        }
        content.push_str("\x1b[39m \x1b[0m right");
    }
    content.push_str("\x1b[8;1H");
    let sat = show("g-placeholder", &[], &content);
    golden::check(
        "image-placeholder",
        &sat.screenshot(SHELL, "image-placeholder"),
    );
    // libghostty-vt lists one placement per row of placeholder cells; all
    // use the one texture.
    let (cw, ch, ..) = sat.view_geometry(SHELL);
    let images = sat.images(SHELL);
    let rows: Vec<_> = (1..=4)
        .map(|row| (42, (8 * cw as i32, row * ch as i32, 8 * cw, ch)))
        .collect();
    assert_eq!(images.textured(), rows, "{images:?}");
    assert_eq!(images.textures, 1, "{images:?}");
}

#[test]
fn golden_source_rectangle_and_cell_offset() {
    // Four quadrants of 32 x 32 pixels: red, green, blue, white.
    let image = kitty::rgba(64, 64, |x, y| match (x < 32, y < 32) {
        (true, true) => [220, 40, 40, 255],
        (false, true) => [40, 200, 40, 255],
        (true, false) => [40, 80, 230, 255],
        (false, false) => [240, 240, 240, 255],
    });
    let data = kitty::b64(&image);
    let content = format!(
        "\x1b[2;3Hwhole, 1:1:\x1b[2;30Hgreen quadrant, 6x3 cells:\x1b[2;60Hoffset 4,6 px:\
         \x1b[3;3H{}\x1b[3;30H{}\x1b[3;60H{}\x1b[12;1H",
        kitty::gfx("a=T,f=32,s=64,v=64,i=1,C=1,q=2", &data),
        // The source rectangle covers the green quadrant and 8 pixels of
        // the white one below it.
        kitty::gfx(
            "a=T,f=32,s=64,v=64,i=2,x=32,y=0,w=32,h=40,c=6,r=3,C=1,q=2",
            &data
        ),
        kitty::gfx("a=T,f=32,s=64,v=64,i=3,X=4,Y=6,C=1,q=2", &data),
    );
    let sat = show("g-source", &[], &content);
    golden::check(
        "image-source-offset",
        &sat.screenshot(SHELL, "image-source-offset"),
    );
}

#[test]
fn golden_image_cut_at_the_edges() {
    // From 10 columns left of the last one and 3 rows above the last row,
    // an image of 20 x 8 cells reaches past the right and bottom edges.
    let image = pattern(160, 80, |_, _| 255);
    let content = format!(
        "\x1b[999;1Hbottom left\x1b[999;999H\x1b[10D\x1b[3A{}\x1b[1;1Htop left",
        kitty::show_rgba(1, 160, 80, &image, ",c=20,r=8,C=1")
    );
    let sat = show("g-edges", &[], &content);
    golden::check("image-cut-edges", &sat.screenshot(SHELL, "image-cut-edges"));
    let (cols, rows) = sat.grid_size(SHELL);
    let (cw, ch, ..) = sat.view_geometry(SHELL);
    let (cols, rows) = (u32::from(cols), u32::from(rows));
    let images = sat.images(SHELL);
    let x = (cols - 11) * cw;
    let y = (rows - 4) * ch;
    assert_eq!(
        images.textured(),
        [(1, (x as i32, y as i32, cols * cw - x, rows * ch - y))],
        "cut to the grid: {images:?}"
    );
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
    let dir = support::fixtures().join("hostile/pty");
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
    let (width, height, pixels) = golden::load_rgba(path);
    assert!(
        x < width && y < height,
        "pixel ({x}, {y}) is outside {width}x{height}"
    );
    let [red, green, blue, _] = golden::pixel(&pixels, width, x, y);
    [red, green, blue]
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
