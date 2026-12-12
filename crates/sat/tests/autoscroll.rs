//! Selection autoscroll (M7 works items 1 to 5): a selection drag at or
//! past the top or bottom edge of the view scrolls it one row per tick and
//! extends the selection. Real pointer and key events (`support::xtest`),
//! so that GTK's gestures and sat's timer run as on the desktop.
//!
//! The content is `line 001` to `line 100`, fed as output on a screen with
//! an empty scrollback, so that the top of the scrollback is `line 001` and
//! the last row shows `line 100`. The tests wait for the scroll position
//! (`ScrollPosition`) and for the timer (`SelectionAutoscroll`), never for
//! a fixed time. Each test moves the pointer once past the edge and leaves
//! it there: the scrolling goes on without motion.

mod support;

use support::{
    Cells, SHELL, Sat, WAIT,
    xtest::{self, Xtest, keysym},
};

/// The number of lines of the content: more than the rows of the view.
const LINES: u64 = 100;

/// `line {first}` to `line {last}`, joined with line breaks.
fn lines(first: u64, last: u64) -> String {
    (first..=last)
        .map(|i| format!("line {i:03}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Starts sat at the prompt and shows the content (see the module
/// comment). Returns sat, the cells of the view and its number of rows.
fn start_with_lines(name: &str) -> (Sat, Cells, u64) {
    let sat = Sat::start_at_prompt(name);
    let (cells, rows) = show_lines(&sat);
    (sat, cells, rows)
}

/// Shows the content in shell 1. Returns the cells of the view and its
/// number of rows.
fn show_lines(sat: &Sat) -> (Cells, u64) {
    let text = lines(1, LINES).replace('\n', "\r\n");
    sat.feed_output(SHELL, format!("\x1b[2J\x1b[3J\x1b[H{text}").as_bytes());
    let (offset, total, rows) = sat.scroll_position(SHELL);
    assert_eq!(total, LINES, "the scrollback holds only the content");
    assert_eq!(offset + rows, total, "the view shows the bottom");
    (sat.cells(SHELL), rows)
}

/// The row of the view that shows `line {n}` while the view shows the
/// bottom.
fn row_of(n: u64, rows: u64) -> u32 {
    u32::try_from(rows - (LINES - n) - 1).expect("a row of the view")
}

/// The right half of the last character of `line {n}` while the view
/// shows the bottom.
fn end_of(cells: &Cells, n: u64, rows: u64) -> (f64, f64) {
    cells.point(7.0, f64::from(row_of(n, rows)), 0.75, 0.5)
}

/// A point one row above the view (over the header bar), in column 0.
fn above(cells: &Cells) -> (f64, f64) {
    cells.point(0.0, -1.0, 0.25, 0.5)
}

/// Waits until the view shows the top of the scrollback.
fn wait_top(sat: &Sat) {
    sat.wait_for(
        "the top of the scrollback",
        |sat| sat.scroll_position(SHELL).0,
        |offset| *offset == 0,
    );
}

/// Releases the left button and checks the selection and PRIMARY.
fn release_and_expect(sat: &Sat, x: &Xtest<'_>, expected: &str) {
    x.release(xtest::LEFT);
    sat.wait_autoscroll(SHELL, false);
    assert_eq!(sat.selection_text(SHELL), expected);
    sat.wait_for(
        "the selection in PRIMARY",
        |sat| sat.clipboard_text("primary"),
        |text| text == expected,
    );
}

#[test]
fn a_drag_above_the_view_scrolls_up_and_selects_from_the_scrollback() {
    let (sat, cells, rows) = start_with_lines("as-up");
    let x = Xtest::connect(&sat);
    // From the right half of the last character of `line 090` to column 0
    // above the view: the selection includes both ends.
    x.move_to(end_of(&cells, 90, rows));
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    sat.wait_autoscroll(SHELL, true);
    wait_top(&sat);
    // At the top, the timer goes on (the drag still asks) and nothing moves.
    assert!(sat.selection_autoscroll(SHELL));
    release_and_expect(&sat, &x, &lines(1, 90));
    assert_eq!(
        sat.scroll_position(SHELL).0,
        0,
        "the view stays where it is"
    );
}

#[test]
fn a_drag_below_the_view_scrolls_down_to_the_bottom() {
    let (sat, cells, rows) = start_with_lines("as-down");
    sat.scroll(SHELL, -(LINES as f64));
    assert_eq!(sat.scroll_position(SHELL).0, 0);
    let x = Xtest::connect(&sat);
    // From the left half of column 5 of `line 002` (row 1 at the top; not
    // column 0, whose first pixels belong to the handle of the sidebar) to
    // the right half of column 7 one row below the view, outside the
    // window.
    x.move_to(cells.point(5.0, 1.0, 0.25, 0.5));
    x.press(xtest::LEFT);
    x.move_to(cells.point(7.0, rows as f64 + 1.0, 0.75, 0.5));
    sat.wait_autoscroll(SHELL, true);
    sat.wait_for("the bottom", Sat::at_bottom, |bottom| *bottom);
    release_and_expect(&sat, &x, &format!("002\n{}", lines(3, LINES)));
}

#[test]
fn the_last_pixel_row_of_a_view_that_the_grid_fills_scrolls_down() {
    // A view of exactly 20 rows, as a maximized window can have: the
    // pointer cannot go below it, and libghostty-vt's own zone (less than
    // 1 pixel of the grid) misses its last pixel row. sat's zone is 2
    // pixels.
    let sat = Sat::start_at_prompt("as-edge");
    let (_, cell_h, ..) = sat.view_geometry(SHELL);
    sat.fit_view(SHELL, (720, 20 * cell_h), 1, 240);
    let (cells, rows) = show_lines(&sat);
    assert_eq!(rows, 20);
    sat.scroll(SHELL, -(LINES as f64));
    let x = Xtest::connect(&sat);
    x.move_to(cells.point(5.0, 1.0, 0.25, 0.5));
    x.press(xtest::LEFT);
    let view = cells.view;
    x.move_to((view.x + 100.0, view.y + view.height - 1.0));
    sat.wait_autoscroll(SHELL, true);
    sat.wait_for("the bottom", Sat::at_bottom, |bottom| *bottom);
    release_and_expect(&sat, &x, &format!("002\n{}", lines(3, LINES)));
}

#[test]
fn the_autoscroll_stops_when_the_pointer_comes_back_over_the_text() {
    let (sat, cells, rows) = start_with_lines("as-back");
    let bottom = sat.scroll_position(SHELL).0;
    let x = Xtest::connect(&sat);
    x.move_to(end_of(&cells, 95, rows));
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    sat.wait_for(
        "5 rows of autoscroll",
        |sat| sat.scroll_position(SHELL).0,
        |offset| *offset + 5 <= bottom,
    );
    // Back over row 3, column 0.
    x.move_to(cells.point(0.0, 3.0, 0.25, 0.5));
    sat.wait_autoscroll(SHELL, false);
    // A slow runner can reach the top before the move back; the stopped
    // timer is the check.
    let offset = sat.scroll_position(SHELL).0;
    assert!(offset + 5 <= bottom, "{offset} {bottom}");
    // Row 3 shows line `offset + 4` (lines count from 1).
    release_and_expect(&sat, &x, &lines(offset + 4, 95));
    assert_eq!(sat.scroll_position(SHELL).0, offset);
}

#[test]
fn a_drag_after_a_triple_click_scrolls_and_selects_whole_lines() {
    let (sat, cells, rows) = start_with_lines("as-lines");
    let x = Xtest::connect(&sat);
    // The middle of `line 090`: a cell drag would select a part of it.
    x.click(cells.center(2, row_of(90, rows)));
    x.click_button(xtest::LEFT);
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    wait_top(&sat);
    release_and_expect(&sat, &x, &lines(1, 90));
}

#[test]
fn in_the_alternate_screen_the_selection_stops_at_the_top_row() {
    let (sat, cells, rows) = start_with_lines("as-alt");
    let alt: Vec<String> = (1..=rows).map(|i| format!("alt {i:02}")).collect();
    sat.feed_output(
        SHELL,
        format!("\x1b[?1049h\x1b[H{}", alt.join("\r\n")).as_bytes(),
    );
    let before = sat.scroll_position(SHELL);
    let x = Xtest::connect(&sat);
    x.move_to(cells.point(5.0, 4.0, 0.75, 0.5));
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    sat.wait_autoscroll(SHELL, true);
    assert_eq!(sat.scroll_position(SHELL), before);
    let top_five = alt.get(..5).expect("the view has 5 rows").join("\n");
    release_and_expect(&sat, &x, &top_five);
    assert_eq!(sat.scroll_position(SHELL), before);
}

#[test]
fn shift_drag_scrolls_while_a_program_has_the_mouse() {
    let (sat, cells, rows) = start_with_lines("as-shift");
    // Mouse reporting on (modes 1002 and 1006): without Shift the drag
    // would go to the program.
    sat.feed_output(SHELL, b"\x1b[?1002h\x1b[?1006h");
    let x = Xtest::connect(&sat);
    x.move_to(end_of(&cells, 90, rows));
    x.key_down(keysym::SHIFT_L);
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    wait_top(&sat);
    release_and_expect(&sat, &x, &lines(1, 90));
    x.key_up(keysym::SHIFT_L);
}

#[test]
fn typing_during_the_autoscroll_clears_the_selection_and_stops_it() {
    let (sat, cells, rows) = start_with_lines("as-type");
    let bottom = sat.scroll_position(SHELL).0;
    let x = Xtest::connect(&sat);
    x.move_to(end_of(&cells, 95, rows));
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    sat.wait_for(
        "some autoscroll",
        |sat| sat.scroll_position(SHELL).0,
        |offset| *offset + 3 <= bottom,
    );
    // Typing goes to the shell, scrolls to the bottom and clears the
    // selection, which ends the drag.
    x.key(&[], keysym::A);
    sat.wait_autoscroll(SHELL, false);
    assert!(sat.at_bottom());
    assert_eq!(sat.selection_text(SHELL), "");
    x.release(xtest::LEFT);
    sat.expect_text(SHELL, "line 100a", WAIT);
}

#[test]
fn showing_another_shell_stops_the_autoscroll() {
    let (sat, cells, rows) = start_with_lines("as-switch");
    let other = sat.new_shell(1);
    sat.expect_text(other, "$", WAIT);
    sat.show_shell(SHELL);
    let x = Xtest::connect(&sat);
    x.move_to(end_of(&cells, 95, rows));
    x.press(xtest::LEFT);
    x.move_to(above(&cells));
    sat.wait_autoscroll(SHELL, true);
    sat.show_shell(other);
    sat.wait_autoscroll(SHELL, false);
    let offset = sat.scroll_position(SHELL).0;
    x.release(xtest::LEFT);
    sat.show_shell(SHELL);
    // The selection and the scroll position stay as they were.
    assert_eq!(sat.scroll_position(SHELL).0, offset);
    assert!(sat.selection_text(SHELL).ends_with("line 095"));
}
