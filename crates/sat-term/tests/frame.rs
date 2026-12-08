//! Frame tests: what `Screen::read_frame` gives the renderer (cells,
//! colors, cursor, row identity and dirty rows), and when
//! `Screen::needs_redraw` reports a change.

use sat_term::{
    Frame, Screen,
    frame::{CursorShape, DEFAULT_BACKGROUND, DEFAULT_FOREGROUND, Rgb, Underline},
};

fn frame_of(screen: &mut Screen) -> Frame {
    let mut frame = Frame::default();
    screen
        .read_frame(&mut frame, |_, _| true)
        .expect("read_frame");
    frame
}

#[test]
fn default_colors_and_palette() {
    let mut screen = Screen::new(20, 3).unwrap();
    screen.feed(b"\x1b[31ma\x1b[38;5;196mb\x1b[38;2;1;2;3;48;2;4;5;6mc\x1b[0md");
    let frame = frame_of(&mut screen);
    assert_eq!(frame.foreground, DEFAULT_FOREGROUND);
    assert_eq!(frame.background, DEFAULT_BACKGROUND);
    assert_eq!(frame.cols, 20);
    assert_eq!(frame.rows.len(), 3);
    let row = &frame.rows[0];
    assert_eq!(row.text.trim_end(), "abcd");
    // xterm's default palette: color 1 is 0xcd0000 in libghostty-vt's
    // palette; 196 is the cube's pure red.
    let fg: Vec<Option<Rgb>> = row.cells.iter().take(4).map(|c| c.style.fg).collect();
    assert!(fg[0].is_some());
    assert_eq!(fg[1], Some(Rgb::new(0xff, 0, 0)));
    assert_eq!(fg[2], Some(Rgb::new(1, 2, 3)));
    assert_eq!(row.cells[2].style.bg, Some(Rgb::new(4, 5, 6)));
    assert_eq!(fg[3], None);
}

#[test]
fn osc_changes_the_default_colors() {
    let mut screen = Screen::new(10, 2).unwrap();
    screen.feed(b"\x1b]10;rgb:11/22/33\x07\x1b]11;#445566\x07");
    let frame = frame_of(&mut screen);
    assert_eq!(frame.foreground, Rgb::new(0x11, 0x22, 0x33));
    assert_eq!(frame.background, Rgb::new(0x44, 0x55, 0x66));
}

#[test]
fn attributes() {
    let mut screen = Screen::new(20, 2).unwrap();
    screen.feed(b"\x1b[1;3;2;7;8;9;53ma\x1b[0;4:3;58;5;2mb\x1b[0;21mc\x1b[0;4:5md");
    let frame = frame_of(&mut screen);
    let cells = &frame.rows[0].cells;
    let a = cells[0].style;
    assert!(a.bold && a.italic && a.faint && a.inverse && a.invisible);
    assert!(a.strikethrough && a.overline);
    assert_eq!(a.underline, Underline::None);
    assert_eq!(cells[1].style.underline, Underline::Curly);
    assert!(cells[1].style.underline_color.is_some());
    assert_eq!(cells[2].style.underline, Underline::Double);
    assert_eq!(cells[3].style.underline, Underline::Dashed);
}

#[test]
fn wide_characters_and_clusters() {
    let mut screen = Screen::new(20, 2).unwrap();
    screen.feed(
        "a界\u{1f44d}\u{1f3fd}e\u{301}\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}z".as_bytes(),
    );
    let frame = frame_of(&mut screen);
    let row = &frame.rows[0];
    let cols: Vec<(u16, bool)> = row.cells.iter().take(6).map(|c| (c.col, c.wide)).collect();
    assert_eq!(
        cols,
        vec![
            (0, false),
            (1, true),
            (3, true),
            (5, false),
            (6, true),
            (8, false)
        ]
    );
    assert_eq!(row.cell_text(1), "界");
    assert_eq!(row.cell_text(2), "\u{1f44d}\u{1f3fd}");
    assert_eq!(row.cell_text(3), "e\u{301}");
    assert_eq!(
        row.cell_text(4),
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"
    );
    assert_eq!(row.cell_text(5), "z");
    // One cell per column that is not a spacer.
    assert_eq!(row.cells.len(), 20 - 3);
}

#[test]
fn long_clusters_are_cut() {
    let mut screen = Screen::new(10, 2).unwrap();
    let mut s = String::from("e");
    for _ in 0..500 {
        s.push('\u{301}');
    }
    screen.feed(s.as_bytes());
    let frame = frame_of(&mut screen);
    let text = frame.rows[0].cell_text(0);
    assert!(text.len() <= 64, "{}", text.len());
    assert!(text.starts_with('e'));
}

#[test]
fn cursor_shape_and_visibility() {
    let mut screen = Screen::new(10, 3).unwrap();
    screen.feed(b"ab\r\nc");
    let frame = frame_of(&mut screen);
    assert_eq!(frame.cursor.position, Some((1, 1)));
    assert_eq!(frame.cursor.shape, CursorShape::Block);
    for (seq, shape) in [
        (&b"\x1b[6 q"[..], CursorShape::Bar),
        (b"\x1b[4 q", CursorShape::Underline),
        (b"\x1b[2 q", CursorShape::Block),
    ] {
        screen.feed(seq);
        assert!(screen.needs_redraw());
        assert_eq!(frame_of(&mut screen).cursor.shape, shape);
    }
    screen.feed(b"\x1b[?25l");
    assert_eq!(frame_of(&mut screen).cursor.position, None);
    screen.feed(b"\x1b]12;#ff0000\x07");
    assert_eq!(
        frame_of(&mut screen).cursor.color,
        Some(Rgb::new(0xff, 0, 0))
    );
}

#[test]
fn needs_redraw_only_after_a_change() {
    let mut screen = Screen::new(10, 3).unwrap();
    assert!(screen.needs_redraw());
    let _ = frame_of(&mut screen);
    assert!(!screen.needs_redraw());
    // A query changes nothing on the screen.
    screen.feed(b"\x1b[6n");
    assert!(!screen.needs_redraw());
    let _ = screen.take_replies();
    // A cursor move alone is a change.
    screen.feed(b"\x1b[2;2H");
    assert!(screen.needs_redraw());
    let _ = frame_of(&mut screen);
    assert!(!screen.needs_redraw());
    screen.feed(b"x");
    assert!(screen.needs_redraw());
}

#[test]
fn new_default_colors_redraw_every_row() {
    let mut screen = Screen::new(10, 3).unwrap();
    screen.feed(b"one\r\ntwo\r\nthree");
    let _ = frame_of(&mut screen);
    assert!(!screen.needs_redraw());
    for change in [&b"\x1b]11;#445566\x07"[..], b"\x1b]10;#112233\x07"] {
        screen.feed(change);
        assert!(screen.needs_redraw(), "{change:?}");
        let mut asked = Vec::new();
        let mut frame = Frame::default();
        screen
            .read_frame(&mut frame, |_, dirty| {
                asked.push(dirty);
                true
            })
            .unwrap();
        assert_eq!(asked, vec![true, true, true], "{change:?}");
        assert!(!screen.needs_redraw());
    }
}

#[test]
fn rows_keep_their_keys_and_only_changed_rows_are_dirty() {
    let mut screen = Screen::new(10, 3).unwrap();
    screen.feed(b"one\r\ntwo\r\nthree");
    let first = frame_of(&mut screen);
    screen.feed(b"\x1b[1;1Hx");
    let mut asked = Vec::new();
    let mut frame = Frame::default();
    screen
        .read_frame(&mut frame, |key, dirty| {
            asked.push((key, dirty));
            false
        })
        .unwrap();
    let keys: Vec<_> = frame.rows.iter().map(|r| r.key).collect();
    let old: Vec<_> = first.rows.iter().map(|r| r.key).collect();
    assert_eq!(keys, old);
    let dirty: Vec<bool> = asked.iter().map(|a| a.1).collect();
    // Row 0 changed; row 2 lost the cursor, which libghostty-vt also marks
    // dirty; row 1 did not change.
    assert_eq!(dirty, vec![true, false, true]);
    // Not asked for: no cells, except the cursor row (row 0).
    assert!(frame.rows[0].has_cells);
    assert!(!frame.rows[1].has_cells && frame.rows[1].cells.is_empty());
}

#[test]
fn background_only_cells_keep_their_color() {
    let mut screen = Screen::new(10, 2).unwrap();
    // Erase with a background color: cells without text but with a color.
    screen.feed(b"\x1b[44m\x1b[K\x1b[0m");
    let frame = frame_of(&mut screen);
    let row = &frame.rows[0];
    assert!(row.cells.iter().all(|c| c.style.bg.is_some()));
    assert_eq!(row.text, " ".repeat(10));
}
