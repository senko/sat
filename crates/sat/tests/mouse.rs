//! Mouse reports to programs that ask for the mouse (M4 works items 1 to 6
//! and 9; ADR 0018, addenda "GUI" and "GUI (M4 feature 2b)"), with real
//! pointer and key events (`support::xtest`), so that GTK's own event
//! handling runs.
//!
//! The program is `cat -vT` (`Sat::exec_cat`) after a `printf` that turns
//! on the mouse modes; it prints each byte that it gets in a readable form
//! (`^[` for ESC). Each check clears the screen, acts, then types a marker
//! (`|`): input and reports go through one queue in order, so the text
//! before the marker is everything that the actions sent. Positions are
//! cells of the view (`Sat::cells`); SGR reports count from 1.

mod support;

use std::fmt::Write as _;

use gtk::glib::prelude::*;
use support::{
    CLEAR, Cells, SHELL, Sat, WAIT, fixtures, remote,
    xtest::{self, Xtest, keysym},
};

/// Starts sat with `cat -vT` in shell 1 after the program turned on the
/// DEC private modes `modes` (for example `1000;1006`).
fn start(name: &str, modes: &str) -> Sat {
    let sat = Sat::start_at_prompt(name);
    sat.exec_cat(&format!("printf '\\033[?{modes}h'; "));
    sat
}

/// Clears the screen of shell 1 (the program's output starts at the top
/// left again).
fn clear(sat: &Sat) {
    clear_in(sat, SHELL);
}

/// Clears the screen of shell `id`.
fn clear_in(sat: &Sat, id: u64) {
    sat.feed_output(id, CLEAR.as_bytes());
}

/// Types the marker and returns what `cat -v` printed before it since the
/// last [`clear`] (from the top left), with the soft line breaks removed.
fn printed(sat: &Sat) -> String {
    printed_in(sat, SHELL)
}

/// [`printed`] for shell `id`.
fn printed_in(sat: &Sat, id: u64) -> String {
    sat.send_text(id, "|");
    sat.expect_text(id, "|", WAIT);
    let text = sat.screen_text(id).replace('\n', "");
    let (before, _) = text.split_once('|').expect("the marker");
    before.to_owned()
}

/// Clears the screen, runs `act`, and returns what the program got.
fn reports(sat: &Sat, act: impl FnOnce()) -> String {
    reports_in(sat, SHELL, act)
}

/// [`reports`] for shell `id`.
fn reports_in(sat: &Sat, id: u64, act: impl FnOnce()) -> String {
    clear_in(sat, id);
    act();
    printed_in(sat, id)
}

/// An SGR report as `cat -v` shows it: button code, column and row (from
/// 1), `M` for a press or motion, `m` for a release.
fn sgr(code: u32, col: u32, row: u32, end: char) -> String {
    format!("^[[<{code};{col};{row}{end}")
}

/// The SGR reports in `text`: (code, column, row, final).
fn parse_sgr(text: &str) -> Vec<(u32, u32, u32, char)> {
    text.split("^[[<")
        .filter(|s| !s.is_empty())
        .map(|s| {
            let end = s.chars().last().expect("a final");
            let numbers: Vec<u32> = s
                .trim_end_matches(['M', 'm'])
                .split(';')
                .map(|n| n.parse().unwrap_or_else(|_| panic!("not SGR: {text:?}")))
                .collect();
            let [code, col, row] = numbers[..] else {
                panic!("not SGR: {text:?}");
            };
            (code, col, row, end)
        })
        .collect()
}

/// Presses and releases `button` at the pointer's position.
fn click(x: &Xtest<'_>, button: u8) {
    x.press(button);
    x.release(button);
}

#[test]
fn buttons_are_reported_and_back_and_forward_are_not() {
    let sat = start("m-buttons", "1000;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    x.move_to(cells.center(4, 2));
    let got = reports(&sat, || {
        for button in [xtest::LEFT, xtest::MIDDLE, xtest::RIGHT] {
            click(&x, button);
        }
        click(&x, xtest::BACK);
        click(&x, xtest::FORWARD);
    });
    let want = [
        sgr(0, 5, 3, 'M'),
        sgr(0, 5, 3, 'm'),
        sgr(1, 5, 3, 'M'),
        sgr(1, 5, 3, 'm'),
        sgr(2, 5, 3, 'M'),
        sgr(2, 5, 3, 'm'),
    ]
    .concat();
    assert_eq!(got, want);
}

#[test]
fn the_x10_format_is_used_without_1006() {
    let sat = start("m-x10", "1000");
    let x = Xtest::connect(&sat);
    x.move_to(sat.cells(SHELL).center(4, 2));
    // ESC [ M, then 32 + button (3: release), 32 + column, 32 + row.
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, "^[[M %#^[[M#%#");
}

#[test]
fn a_drag_is_reported_in_1002_with_each_new_cell() {
    let sat = start("m-drag", "1002;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    for (button, code) in [(xtest::LEFT, 0), (xtest::RIGHT, 2)] {
        let got = reports(&sat, || {
            x.drag_with(button, cells.center(2, 2), cells.center(6, 4));
            x.release(button);
        });
        let events = parse_sgr(&got);
        assert_eq!(events.first(), Some(&(code, 3, 3, 'M')), "{got}");
        assert_eq!(events.last(), Some(&(code, 7, 5, 'm')), "{got}");
        let motions = events.get(1..events.len() - 1).expect("motions");
        assert!(!motions.is_empty(), "{got}");
        assert_eq!(motions.last(), Some(&(code + 32, 7, 5, 'M')), "{got}");
        let mut last = (3, 3);
        for &(c, col, row, end) in motions {
            assert_eq!((c, end), (code + 32, 'M'), "{got}");
            assert_ne!((col, row), last, "motion in the same cell: {got}");
            last = (col, row);
        }
    }
    // Motion without a button is not reported in 1002.
    let got = reports(&sat, || {
        x.move_to(cells.center(1, 1));
        x.move_to(cells.center(8, 3));
    });
    assert_eq!(got, "");
}

#[test]
fn motion_without_a_button_is_reported_in_1003() {
    let sat = start("m-hover", "1003;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let got = reports(&sat, || {
        x.move_to(cells.center(3, 3));
        // The same cell: no report.
        x.move_to(cells.point(3.0, 3.0, 0.9, 0.9));
        x.move_to(cells.center(8, 3));
    });
    assert_eq!(got, [sgr(35, 4, 4, 'M'), sgr(35, 9, 4, 'M')].concat());
}

#[test]
fn the_wheel_sends_one_step_per_notch_in_four_directions() {
    let sat = start("m-wheel", "1000;1006");
    let x = Xtest::connect(&sat);
    x.move_to(sat.cells(SHELL).center(4, 2));
    let got = reports(&sat, || {
        x.wheel(xtest::WHEEL_UP, 2);
        x.wheel(xtest::WHEEL_DOWN, 1);
        x.wheel(xtest::WHEEL_LEFT, 1);
        x.wheel(xtest::WHEEL_RIGHT, 1);
    });
    let want = [
        sgr(64, 5, 3, 'M'),
        sgr(64, 5, 3, 'M'),
        sgr(65, 5, 3, 'M'),
        sgr(66, 5, 3, 'M'),
        sgr(67, 5, 3, 'M'),
    ]
    .concat();
    assert_eq!(got, want);
}

#[test]
fn modifiers_are_reported() {
    let sat = start("m-mods", "1000;1006");
    let x = Xtest::connect(&sat);
    x.move_to(sat.cells(SHELL).center(4, 2));
    let got = reports(&sat, || {
        x.with_keys(&[keysym::CONTROL_L], || click(&x, xtest::LEFT));
        x.with_keys(&[keysym::ALT_L], || click(&x, xtest::RIGHT));
        // Shift+wheel goes to the program, still vertical, with Shift.
        x.with_keys(&[keysym::SHIFT_L], || x.wheel(xtest::WHEEL_UP, 1));
        x.with_keys(&[keysym::CONTROL_L], || x.wheel(xtest::WHEEL_DOWN, 1));
    });
    let want = [
        sgr(16, 5, 3, 'M'),
        sgr(16, 5, 3, 'm'),
        sgr(10, 5, 3, 'M'),
        sgr(10, 5, 3, 'm'),
        sgr(68, 5, 3, 'M'),
        sgr(81, 5, 3, 'M'),
    ]
    .concat();
    assert_eq!(got, want);
}

#[test]
fn a_release_outside_the_view_or_the_window_is_reported() {
    let sat = start("m-outside", "1000;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let (cols, rows) = sat.grid_size(SHELL);
    let sidebar = sat.widget_bounds("project-1").at(0.33, 0.5);
    // Over the sidebar: left of the view, so column 1.
    let got = reports(&sat, || {
        x.move_to(cells.center(4, 2));
        x.press(xtest::LEFT);
        x.move_to(sidebar);
        x.release(xtest::LEFT);
    });
    let events = parse_sgr(&got);
    assert_eq!(events.len(), 2, "{got}");
    assert_eq!(events.first(), Some(&(0, 5, 3, 'M')), "{got}");
    let &(code, col, _, end) = events.last().expect("a release");
    assert_eq!((code, col, end), (0, 1, 'm'), "{got}");
    // Beyond the window's bottom right corner: the last cell.
    let view = cells.view;
    let got = reports(&sat, || {
        x.move_to(cells.center(4, 2));
        x.press(xtest::RIGHT);
        x.move_to((view.x + view.width + 40.0, view.y + view.height + 40.0));
        x.release(xtest::RIGHT);
    });
    let want = [
        sgr(2, 5, 3, 'M'),
        sgr(2, u32::from(cols), u32::from(rows), 'm'),
    ]
    .concat();
    assert_eq!(got, want);
}

/// Shows "hello world" in row 5 from column 3 (0-based), with the cursor
/// back at the top left for the program's output. Not in column 0: a press
/// in the first pixels of the view goes to the handle of the paned.
fn show_text(sat: &Sat) {
    clear(sat);
    sat.feed_output(SHELL, b"\x1b[6;4Hhello world\x1b[H");
}

/// Drags over "hello" of [`show_text`] with the left button and the keys
/// `modifiers` down.
fn drag_over_hello(x: &Xtest<'_>, cells: &Cells, modifiers: &[u32]) {
    x.with_keys(modifiers, || {
        x.drag(
            cells.point(3.0, 5.0, 0.25, 0.5),
            cells.point(7.0, 5.0, 0.75, 0.5),
        );
        x.release(xtest::LEFT);
    });
}

/// Drags from right to left over the first `len` cells of row `row`
/// (starts in the cell `len - 1`, away from the paned's handle).
fn drag_back_over(x: &Xtest<'_>, cells: &Cells, row: u32, len: u32) {
    let row = f64::from(row);
    x.drag(
        cells.point(f64::from(len - 1), row, 0.75, 0.5),
        cells.point(0.0, row, 0.25, 0.5),
    );
    x.release(xtest::LEFT);
}

#[test]
fn shift_keeps_the_selection_while_a_program_has_the_mouse() {
    let sat = start("m-shift", "1002;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let shift = [keysym::SHIFT_L];

    show_text(&sat);
    drag_over_hello(&x, &cells, &shift);
    assert_eq!(sat.selection_text(SHELL), "hello");
    assert_eq!(sat.clipboard_text("primary"), "hello");
    x.move_to(cells.center(11, 5));
    x.with_keys(&shift, || {
        click(&x, xtest::LEFT);
        click(&x, xtest::LEFT);
    });
    assert_eq!(sat.selection_text(SHELL), "world");
    // Another cell, so that the next clicks count from one.
    x.move_to(cells.center(5, 5));
    x.with_keys(&shift, || {
        for _ in 0..3 {
            click(&x, xtest::LEFT);
        }
    });
    assert_eq!(sat.selection_text(SHELL), "hello world");
    assert_eq!(printed(&sat), "", "Shift clicks reached the program");

    // The release of a Shift press stays with sat, without Shift too.
    x.move_to(cells.center(4, 2));
    let got = reports(&sat, || {
        x.key_down(keysym::SHIFT_L);
        x.press(xtest::LEFT);
        x.key_up(keysym::SHIFT_L);
        x.release(xtest::LEFT);
    });
    assert_eq!(got, "");
    // A press without Shift: its release goes to the program, with Shift.
    let got = reports(&sat, || {
        x.press(xtest::LEFT);
        x.key_down(keysym::SHIFT_L);
        x.release(xtest::LEFT);
        x.key_up(keysym::SHIFT_L);
    });
    assert_eq!(got, [sgr(0, 5, 3, 'M'), sgr(4, 5, 3, 'm')].concat());

    // Shift+middle pastes the primary selection.
    sat.set_clipboard_text("primary", "pasted");
    clear(&sat);
    x.with_keys(&shift, || click(&x, xtest::MIDDLE));
    sat.expect_text(SHELL, "pasted", WAIT);
    assert_eq!(printed(&sat), "pasted");
}

#[test]
fn a_reported_middle_click_does_not_paste() {
    let sat = start("m-middle", "1000;1006");
    let x = Xtest::connect(&sat);
    sat.set_clipboard_text("primary", "pasted");
    x.move_to(sat.cells(SHELL).center(4, 2));
    let got = reports(&sat, || click(&x, xtest::MIDDLE));
    assert_eq!(got, [sgr(1, 5, 3, 'M'), sgr(1, 5, 3, 'm')].concat());
    // A paste would be asynchronous: another round trip through the
    // program, and still nothing.
    let got = reports(&sat, || click(&x, xtest::RIGHT));
    assert_eq!(got, [sgr(2, 5, 3, 'M'), sgr(2, 5, 3, 'm')].concat());
}

/// Feeds 200 numbered lines (a scrollback) to shell 1.
fn fill_scrollback(sat: &Sat) {
    let mut lines = String::new();
    for i in 1..=200 {
        writeln!(lines, "line {i}\r").expect("write to a String");
    }
    sat.feed_output(SHELL, lines.as_bytes());
}

/// True when the view of shell 1 shows the bottom.
fn at_bottom(sat: &Sat) -> bool {
    let (offset, total, visible) = sat.scroll_position(SHELL);
    offset + visible >= total
}

#[test]
fn the_wheel_goes_to_the_program_not_to_the_scrollback_or_arrow_keys() {
    let sat = start("m-no-scroll", "1000;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    fill_scrollback(&sat);
    assert!(at_bottom(&sat));
    x.move_to(cells.center(4, 2));
    let got = reports(&sat, || x.wheel(xtest::WHEEL_UP, 3));
    assert_eq!(got, sgr(64, 5, 3, 'M').repeat(3));
    assert!(at_bottom(&sat), "{:?}", sat.scroll_position(SHELL));
    // The automation method goes the same way, at the last position.
    let got = reports(&sat, || sat.scroll(SHELL, -1.0));
    assert_eq!(got, sgr(64, 5, 3, 'M'));
    // The alternate screen with alternate scroll (1007): reports, no
    // arrow keys.
    sat.feed_output(SHELL, b"\x1b[?1049h\x1b[?1007h");
    let got = reports(&sat, || x.wheel(xtest::WHEEL_DOWN, 2));
    assert_eq!(got, sgr(65, 5, 3, 'M').repeat(2));
}

#[test]
fn a_reported_press_or_wheel_step_clears_the_selection() {
    let sat = start("m-clear", "1000;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let select = || {
        show_text(&sat);
        drag_over_hello(&x, &cells, &[keysym::SHIFT_L]);
        assert_eq!(sat.selection_text(SHELL), "hello");
    };
    select();
    x.move_to(cells.center(8, 2));
    x.press(xtest::RIGHT);
    assert_eq!(sat.selection_text(SHELL), "");
    x.release(xtest::RIGHT);
    select();
    x.move_to(cells.center(8, 2));
    x.wheel(xtest::WHEEL_DOWN, 1);
    assert_eq!(sat.selection_text(SHELL), "");
    // PRIMARY keeps the text.
    assert_eq!(sat.clipboard_text("primary"), "hello");
}

#[test]
fn a_scrolled_back_view_keeps_the_mouse() {
    let sat = start("m-scrolled", "1000;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    fill_scrollback(&sat);
    sat.send_keys(SHELL, &["<Shift>Page_Up"]);
    assert!(!at_bottom(&sat));
    let (offset, _, _) = sat.scroll_position(SHELL);
    // A drag selects (the row shows "line N").
    drag_back_over(&x, &cells, 2, 4);
    assert_eq!(sat.selection_text(SHELL), "line");
    // The wheel scrolls the scrollback.
    x.wheel(xtest::WHEEL_UP, 1);
    let (after, _, _) = sat.scroll_position(SHELL);
    assert!(after < offset, "{after} {offset}");
    // Nothing reached the program: the marker follows the last fed line
    // directly (it scrolls the view to the bottom).
    sat.send_text(SHELL, "|");
    sat.expect_text(SHELL, "|", WAIT);
    let text = sat.screen_text(SHELL).replace('\n', "");
    let (before, _) = text.split_once('|').expect("the marker");
    assert!(before.ends_with("line 200"), "{before:?}");
    // At the bottom the program gets the mouse again.
    x.move_to(cells.center(4, 2));
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, [sgr(0, 5, 3, 'M'), sgr(0, 5, 3, 'm')].concat());
}

#[test]
fn without_tracking_the_mouse_is_sats() {
    // A program that turned tracking on and off again.
    let sat = start("m-off", "1000;1006");
    sat.feed_output(SHELL, b"\x1b[?1000l");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    show_text(&sat);
    drag_over_hello(&x, &cells, &[]);
    assert_eq!(sat.selection_text(SHELL), "hello");
    // The middle button pastes PRIMARY.
    x.move_to(cells.center(8, 2));
    click(&x, xtest::MIDDLE);
    sat.wait_for(
        "the paste",
        |sat| sat.screen_text(SHELL),
        |text| text.starts_with("hello\n"),
    );
    // The wheel scrolls the scrollback; the right button does nothing.
    fill_scrollback(&sat);
    let (offset, _, _) = sat.scroll_position(SHELL);
    x.wheel(xtest::WHEEL_UP, 1);
    let (after, _, _) = sat.scroll_position(SHELL);
    assert_eq!(after + 3, offset);
    let got = reports(&sat, || {
        click(&x, xtest::RIGHT);
        x.move_to(cells.center(2, 2));
    });
    assert_eq!(got, "");
}

#[test]
fn the_automation_methods_follow_the_same_routing() {
    let sat = start("m-auto", "1002;1006");
    let got = reports(&sat, || sat.mouse_click(SHELL, 4, 2, 3, 2));
    assert_eq!(
        got,
        [
            sgr(2, 5, 3, 'M'),
            sgr(2, 5, 3, 'm'),
            sgr(2, 5, 3, 'M'),
            sgr(2, 5, 3, 'm')
        ]
        .concat()
    );
    let got = reports(&sat, || sat.mouse_drag(SHELL, (1, 1), (6, 2)));
    assert_eq!(
        got,
        [sgr(0, 2, 2, 'M'), sgr(32, 7, 3, 'M'), sgr(0, 7, 3, 'm')].concat()
    );
    // Without tracking, MouseDrag selects as before.
    sat.feed_output(SHELL, b"\x1b[?1002l");
    show_text(&sat);
    sat.mouse_drag(SHELL, (3, 5), (7, 5));
    assert_eq!(sat.selection_text(SHELL), "hello");
}

#[test]
fn a_shell_switch_with_a_button_down_releases_it() {
    let sat = Sat::start_with_shells("m-switch", 1, 1);
    sat.exec_cat("printf '\\033[?1002;1006h'; ");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    clear(&sat);
    x.move_to(cells.center(4, 2));
    x.press(xtest::LEFT);
    // The view goes away while the button is down: the program gets the
    // release at the last position.
    sat.show_shell(2);
    x.move_to(cells.center(6, 3));
    x.release(xtest::LEFT);
    sat.show_shell(1);
    assert_eq!(
        printed(&sat),
        [sgr(0, 5, 3, 'M'), sgr(0, 5, 3, 'm')].concat()
    );
    // The next press is reported as usual; shell 2 got nothing.
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, [sgr(0, 7, 4, 'M'), sgr(0, 7, 4, 'm')].concat());
    let text = sat.screen_text(2);
    assert!(!text.contains("[<"), "{text}");
}

#[test]
fn a_flood_of_mode_changes_breaks_nothing() {
    let sat = Sat::start_with_shells("m-flood", 1, 1);
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let file = fixtures().join("hostile/pty/mouse-modes.bin");
    let file = file.to_str().expect("a UTF-8 path");
    // A background loop prints the hostile mouse stream until the file
    // `stop` exists, then resets the terminal; `cat` reads and drops the
    // reports.
    sat.send_text(
        SHELL,
        &format!(
            "cd; rm -f stop; stty -icanon -echo -isig; \
             (while [ ! -e stop ]; do cat '{file}'; done; printf '\\033c'; \
             printf 'flood-%s' $((40+2))) & exec cat >/dev/null\n"
        ),
    );
    let shift = [keysym::SHIFT_L];
    for i in 0..8 {
        let col = 2 + i;
        x.drag_with(xtest::LEFT, cells.center(col, 2), cells.center(col + 3, 4));
        x.release(xtest::LEFT);
        x.drag_with(xtest::RIGHT, cells.center(col, 3), cells.center(col, 6));
        x.release(xtest::RIGHT);
        x.wheel(xtest::WHEEL_UP, 1);
        x.wheel(xtest::WHEEL_RIGHT, 1);
        x.with_keys(&shift, || click(&x, xtest::LEFT));
        x.move_to(cells.center(col + 5, 1));
    }
    std::fs::write(sat.home().join("stop"), b"").expect("write the stop file");
    sat.expect_text(SHELL, "flood-42", WAIT);
    // No button is stuck: a drag selects.
    drag_back_over(&x, &cells, 0, 5);
    assert_eq!(sat.selection_text(SHELL), "flood");
    // The other shell works and got nothing.
    sat.show_shell(2);
    sat.run_marked(2, "", "two");
    let text = sat.screen_text(2);
    assert!(!text.contains("[<"), "{text}");
    let cells = sat.cells(2);
    x.click(cells.center(2, 0));
    assert!(!sat.log().contains("panicked"), "{}", sat.log());
}

#[test]
fn two_buttons_held_at_once_each_get_one_release() {
    let sat = start("m-two", "1002;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let got = reports(&sat, || {
        x.move_to(cells.center(2, 2));
        x.press(xtest::LEFT);
        x.press(xtest::RIGHT);
        // Motion names the lowest button that is down.
        x.move_to(cells.center(4, 2));
        // The first button goes up first; the motion now names the other.
        x.release(xtest::LEFT);
        x.move_to(cells.center(6, 2));
        x.release(xtest::RIGHT);
    });
    let want = [
        sgr(0, 3, 3, 'M'),
        sgr(2, 3, 3, 'M'),
        sgr(32, 5, 3, 'M'),
        sgr(0, 5, 3, 'm'),
        sgr(34, 7, 3, 'M'),
        sgr(2, 7, 3, 'm'),
    ]
    .concat();
    assert_eq!(got, want);
    // Nothing is left down: the next click is a plain press and release.
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, [sgr(0, 7, 3, 'M'), sgr(0, 7, 3, 'm')].concat());
}

#[test]
fn tracking_off_between_press_and_release_leaves_nothing_stuck() {
    let sat = start("m-off-between", "1002;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    x.move_to(cells.center(4, 2));
    // The press is reported; the program turns tracking off; the release
    // and the motion after it are not reported.
    let got = reports(&sat, || {
        x.press(xtest::LEFT);
        sat.feed_output(SHELL, b"\x1b[?1002l");
        x.move_to(cells.center(6, 2));
        x.release(xtest::LEFT);
        x.move_to(cells.center(8, 2));
    });
    assert_eq!(got, sgr(0, 5, 3, 'M'));
    // The next press is sat's: a drag selects.
    show_text(&sat);
    drag_over_hello(&x, &cells, &[]);
    assert_eq!(sat.selection_text(SHELL), "hello");
}

#[test]
fn a_reported_press_after_a_shift_selection_clears_it() {
    let sat = start("m-shift-then-press", "1000;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    show_text(&sat);
    drag_over_hello(&x, &cells, &[keysym::SHIFT_L]);
    assert_eq!(sat.selection_text(SHELL), "hello");
    x.move_to(cells.center(8, 2));
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, [sgr(0, 9, 3, 'M'), sgr(0, 9, 3, 'm')].concat());
    assert_eq!(sat.selection_text(SHELL), "");
}

/// Clicks a project row of the sidebar, which takes the keyboard focus
/// from the terminal view.
fn focus_sidebar(sat: &Sat, x: &Xtest<'_>) {
    x.click(sat.widget_bounds("project-1").at(0.33, 0.5));
    sat.wait_for("the focus on project 1", Sat::focused_widget, |f| {
        f == "project-1"
    });
}

#[test]
fn a_focus_click_from_the_sidebar_only_focuses() {
    let sat = start("m-focus-sidebar", "1002;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    sat.set_clipboard_text("primary", "pasted");
    show_text(&sat);
    // A drag: not reported, and no selection.
    focus_sidebar(&sat, &x);
    drag_over_hello(&x, &cells, &[]);
    assert_eq!(sat.visible_shell(), (SHELL, true));
    assert_eq!(sat.selection_text(SHELL), "");
    // The middle and the right button: not reported, no paste.
    for button in [xtest::MIDDLE, xtest::RIGHT] {
        focus_sidebar(&sat, &x);
        x.move_to(cells.center(8, 2));
        click(&x, button);
        assert_eq!(sat.visible_shell(), (SHELL, true));
    }
    // The next click is reported, and nothing came before it.
    x.move_to(cells.center(4, 2));
    click(&x, xtest::LEFT);
    assert_eq!(
        printed(&sat),
        [sgr(0, 5, 3, 'M'), sgr(0, 5, 3, 'm')].concat()
    );
}

#[test]
fn a_focus_click_from_another_window_only_focuses() {
    let sat = start("m-focus-window", "1002;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    sat.set_clipboard_text("primary", "pasted");
    show_text(&sat);
    // The window manager activates the window, then passes the press on
    // (mutter on X11): the view has the focus at the press.
    x.focus_other_window();
    x.move_to(cells.point(3.0, 5.0, 0.25, 0.5));
    x.activate_with_press(xtest::LEFT);
    x.move_to(cells.point(7.0, 5.0, 0.75, 0.5));
    x.release(xtest::LEFT);
    assert_eq!(sat.visible_shell(), (SHELL, true));
    assert_eq!(sat.selection_text(SHELL), "");
    // The next click, without a motion before it, is reported.
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, [sgr(0, 8, 6, 'M'), sgr(0, 8, 6, 'm')].concat());

    // The press reaches the inactive window, and the window manager
    // activates the window after it.
    x.focus_other_window();
    x.move_to(cells.center(8, 2));
    clear(&sat);
    for button in [xtest::MIDDLE, xtest::RIGHT] {
        x.press(button);
        x.focus_window();
        x.release(button);
        x.focus_other_window();
    }
    x.focus_window();
    // The user moves on and clicks: reported, and nothing came before.
    x.move_to(cells.center(4, 2));
    click(&x, xtest::LEFT);
    assert_eq!(
        printed(&sat),
        [sgr(0, 5, 3, 'M'), sgr(0, 5, 3, 'm')].concat()
    );
}

#[test]
fn a_focus_click_without_a_program_that_has_the_mouse_selects() {
    let sat = start("m-focus-select", "1002;1006");
    sat.feed_output(SHELL, b"\x1b[?1002l");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    show_text(&sat);
    focus_sidebar(&sat, &x);
    drag_over_hello(&x, &cells, &[]);
    assert_eq!(sat.visible_shell(), (SHELL, true));
    assert_eq!(sat.selection_text(SHELL), "hello");
}

/// The pointer shapes (CSS cursor names): the arrow and the I-beam.
const ARROW: &str = "default";
const IBEAM: &str = "text";

/// Waits until the pointer shape over the view of shell 1 is `want`.
fn expect_shape(sat: &Sat, want: &str) {
    expect_shape_in(sat, SHELL, want);
}

/// Waits until the pointer shape over the view of shell `id` is `want`.
fn expect_shape_in(sat: &Sat, id: u64, want: &str) {
    sat.wait_for(
        "the pointer shape",
        |sat| sat.pointer_shape(id),
        |shape| shape == want,
    );
}

#[test]
fn the_pointer_is_an_arrow_while_the_program_has_the_mouse() {
    let sat = Sat::start_cat("m-shape");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    assert_eq!(sat.pointer_shape(SHELL), IBEAM);
    // The program switches tracking on and off.
    sat.feed_output(SHELL, b"\x1b[?1000h");
    expect_shape(&sat, ARROW);
    sat.feed_output(SHELL, b"\x1b[?1000l");
    expect_shape(&sat, IBEAM);
    sat.feed_output(SHELL, b"\x1b[?1003h\x1b[?1006h");
    expect_shape(&sat, ARROW);
    // Shift down and up, from the key controller.
    x.move_to(cells.center(4, 2));
    x.key_down(keysym::SHIFT_L);
    expect_shape(&sat, IBEAM);
    x.key_up(keysym::SHIFT_L);
    expect_shape(&sat, ARROW);
    // A motion with Shift held.
    x.with_keys(&[keysym::SHIFT_L], || {
        x.move_to(cells.center(6, 2));
        assert_eq!(sat.pointer_shape(SHELL), IBEAM);
    });
    expect_shape(&sat, ARROW);
    // Scrolled back, the mouse is sat's; at the bottom, the program's.
    fill_scrollback(&sat);
    sat.send_keys(SHELL, &["<Shift>Page_Up"]);
    expect_shape(&sat, IBEAM);
    sat.send_keys(SHELL, &["<Shift>Page_Down"]);
    expect_shape(&sat, ARROW);
    // A full reset switches tracking off.
    sat.feed_output(SHELL, b"\x1bc");
    expect_shape(&sat, IBEAM);
    // Bad arguments are an error.
    for (params, want) in [
        ((99u64,).to_variant(), "net.senko.Sat.Error.UnknownShell"),
        ((u64::MAX,).to_variant(), "net.senko.Sat.Error.UnknownShell"),
        (
            ("one",).to_variant(),
            "org.freedesktop.DBus.Error.InvalidArgs",
        ),
    ] {
        let err = sat
            .call("PointerShape", Some(&params), WAIT)
            .expect_err("bad arguments");
        assert_eq!(remote(&err), want, "{err}");
    }
}

/// Runs `command` in shell 1 (an empty one runs nothing) and waits for
/// the marker that `printf 'TAG-%s ' 42` prints after it (no line break
/// after the marker).
fn run_then_mark(sat: &Sat, command: &str, tag: &str) {
    let mark = format!("printf '{tag}-%s ' $((40+2))");
    let line = if command.is_empty() {
        format!("{mark}\n")
    } else {
        format!("{command}; {mark}\n")
    };
    sat.send_text(SHELL, &line);
    sat.expect_text(SHELL, &format!("{tag}-42"), WAIT);
}

/// Clicks at the prompt after the marker `TAG-42` and types `|`. Returns
/// the text after the marker: the prompt and `|`, with nothing between
/// them when the click was not reported.
fn click_at_prompt(sat: &Sat, x: &Xtest<'_>, tag: &str) -> String {
    x.move_to(sat.cells(SHELL).center(10, 1));
    click(x, xtest::LEFT);
    sat.send_text(SHELL, "|");
    sat.expect_text(SHELL, "|", WAIT);
    let text = sat.screen_text(SHELL);
    let marker = format!("{tag}-42 ");
    text.rsplit(&marker).next().unwrap_or_default().to_owned()
}

#[test]
fn the_mouse_goes_off_when_the_program_ends() {
    let sat = Sat::start_at_prompt("m-switch-off");
    let x = Xtest::connect(&sat);
    // A program turns tracking on and ends without turning it off. It
    // waits for a line, so that sat sees it run.
    sat.send_text(
        SHELL,
        "sh -c \"printf '\\033[?1000h\\033[?1006h'; printf 'started-%s ' 42; read line\"; \
         printf 'ended-%s ' $((40+2))\n",
    );
    sat.expect_text(SHELL, "started-42", WAIT);
    expect_shape(&sat, ARROW);
    sat.send_text(SHELL, "\n");
    sat.expect_text(SHELL, "ended-42", WAIT);
    expect_shape(&sat, IBEAM);
    let after = click_at_prompt(&sat, &x, "ended");
    assert!(after.trim_end().ends_with("$ |"), "{after:?}");
}

#[test]
fn a_program_that_keeps_running_keeps_the_mouse() {
    let sat = Sat::start_at_prompt("m-keeps");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    // A foreground program: `sh` in its own process group, then `cat`.
    sat.send_text(
        SHELL,
        "sh -c \"stty -icanon -echo -icrnl; printf '\\033[?1000;1006h'; \
         printf 'cat-%s' 42; exec cat -vT\"\n",
    );
    sat.expect_text(SHELL, "cat-42", WAIT);
    // Observations while it runs (output, a visibility change) change
    // nothing.
    sat.show_shell(SHELL);
    x.move_to(cells.center(4, 2));
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, [sgr(0, 5, 3, 'M'), sgr(0, 5, 3, 'm')].concat());
    expect_shape(&sat, ARROW);
    // Ctrl+C ends it: back at the prompt, the mouse is off.
    sat.send_text(SHELL, "\x03");
    run_then_mark(&sat, "", "back");
    expect_shape(&sat, IBEAM);
    let after = click_at_prompt(&sat, &x, "back");
    assert!(after.trim_end().ends_with("$ |"), "{after:?}");
}

#[test]
fn touchpad_amounts_add_up_to_whole_steps() {
    // The automation method `Scroll` takes fractions of a step, as a
    // high-resolution wheel gives them, through the code of the scroll
    // controller (`ScrollAmount::Steps`).
    let sat = start("m-fraction", "1000;1006");
    let x = Xtest::connect(&sat);
    x.move_to(sat.cells(SHELL).center(4, 2));
    // Two half steps: exactly one report.
    let got = reports(&sat, || {
        sat.scroll(SHELL, 0.5);
        sat.scroll(SHELL, 0.5);
    });
    assert_eq!(got, sgr(65, 5, 3, 'M'));
    // A half step the other way drops the remainder of the first one: the
    // second half step up makes a whole one.
    let got = reports(&sat, || {
        sat.scroll(SHELL, 0.5);
        sat.scroll(SHELL, -0.5);
        sat.scroll(SHELL, -0.5);
    });
    assert_eq!(got, sgr(64, 5, 3, 'M'));
    // Without a reversal the remainder carries over: 1.5 and 0.5 are two
    // steps.
    let got = reports(&sat, || {
        sat.scroll(SHELL, 1.5);
        sat.scroll(SHELL, 0.5);
    });
    assert_eq!(got, sgr(65, 5, 3, 'M').repeat(2));
    // A reversal by more than the remainder: only the new direction counts.
    let got = reports(&sat, || {
        sat.scroll(SHELL, 0.5);
        sat.scroll(SHELL, -1.0);
    });
    assert_eq!(got, sgr(64, 5, 3, 'M'));
    // Less than a step reports nothing.
    let got = reports(&sat, || sat.scroll(SHELL, 0.25));
    assert_eq!(got, "");
}

#[test]
fn the_pixel_formats_report_what_the_widget_supplies() {
    let sat = start("m-pixels", "1000;1016");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let (cell_w, cell_h, _, _) = sat.view_geometry(SHELL);
    // Device pixels from the top left of the grid; the pointer lands on a
    // whole logical pixel, which the scale can turn into up to 2 device
    // pixels, so allow 3 (much less than a cell).
    for (col, row) in [(4u32, 2u32), (10, 5)] {
        x.move_to(cells.center(col, row));
        let got = reports(&sat, || click(&x, xtest::LEFT));
        let events = parse_sgr(&got);
        assert_eq!(events.len(), 2, "{got}");
        let want_x = (f64::from(col) + 0.5) * f64::from(cell_w);
        let want_y = (f64::from(row) + 0.5) * f64::from(cell_h);
        for &(code, px, py, _) in &events {
            assert_eq!(code, 0, "{got}");
            assert!((f64::from(px) - want_x).abs() <= 3.0, "{got} {want_x}");
            assert!((f64::from(py) - want_y).abs() <= 3.0, "{got} {want_y}");
        }
        let ends: Vec<char> = events.iter().map(|e| e.3).collect();
        assert_eq!(ends, ['M', 'm'], "{got}");
        // Press and release at the same pixel.
        assert_eq!(events[0].1, events[1].1, "{got}");
        assert_eq!(events[0].2, events[1].2, "{got}");
    }
    // 1015 (urxvt): decimal, cells from 1, button code plus 32.
    sat.feed_output(SHELL, b"\x1b[?1016l\x1b[?1015h");
    x.move_to(cells.center(4, 2));
    let got = reports(&sat, || click(&x, xtest::LEFT));
    assert_eq!(got, "^[[32;5;3M^[[35;5;3M");
}

/// Reads the number that the program wrote to the file `name` in the
/// home directory.
fn read_pid(sat: &Sat, name: &str) -> String {
    let pid = std::fs::read_to_string(sat.home().join(name)).expect("the PID file");
    let pid = pid.trim().to_owned();
    assert!(pid.parse::<u32>().is_ok(), "{pid:?}");
    pid
}

#[test]
fn the_mouse_goes_off_when_the_program_ends_in_a_hidden_shell() {
    let sat = Sat::start_with_shells("m-hidden-end", 1, 1);
    let x = Xtest::connect(&sat);
    sat.send_text(
        SHELL,
        "sh -c \"printf '\\033[?1000h\\033[?1006h'; printf 'started-%s ' 42; read line\"; \
         printf 'ended-%s ' $((40+2))\n",
    );
    sat.expect_text(SHELL, "started-42", WAIT);
    expect_shape(&sat, ARROW);
    // The program ends while the shell is hidden. The observation after the
    // shell's output sees the end there: the mouse is off before the shell
    // is shown again (showing it observes the program once more).
    sat.show_shell(2);
    sat.send_text(SHELL, "\n");
    sat.expect_text(SHELL, "ended-42", WAIT);
    expect_shape(&sat, IBEAM);
    sat.show_shell(SHELL);
    expect_shape(&sat, IBEAM);
    let after = click_at_prompt(&sat, &x, "ended");
    assert!(after.trim_end().ends_with("$ |"), "{after:?}");
}

#[test]
fn the_mouse_goes_off_when_the_program_is_killed() {
    let sat = Sat::start_with_shells("m-hidden-kill", 1, 1);
    let x = Xtest::connect(&sat);
    sat.send_text(
        SHELL,
        "cd; sh -c \"echo \\$\\$ > victim; printf '\\033[?1000h\\033[?1006h'; \
         printf 'started-%s ' 42; exec sleep 1000\"; printf 'ended-%s ' $((40+2))\n",
    );
    sat.expect_text(SHELL, "started-42", WAIT);
    expect_shape(&sat, ARROW);
    let pid = read_pid(&sat, "victim");
    sat.show_shell(2);
    let status = std::process::Command::new("kill")
        .args(["-9", &pid])
        .status()
        .expect("run kill");
    assert!(status.success(), "{status}");
    sat.expect_text(SHELL, "ended-42", WAIT);
    // Off while still hidden (see the test above).
    expect_shape(&sat, IBEAM);
    sat.show_shell(SHELL);
    expect_shape(&sat, IBEAM);
    let after = click_at_prompt(&sat, &x, "ended");
    assert!(after.trim_end().ends_with("$ |"), "{after:?}");
}

#[test]
fn the_mouse_goes_off_when_the_program_is_suspended() {
    let sat = Sat::start_at_prompt("m-suspend");
    let x = Xtest::connect(&sat);
    sat.send_text(
        SHELL,
        "sh -c \"printf '\\033[?1000h\\033[?1006h'; printf 'started-%s ' 42; exec sleep 1000\"\n",
    );
    sat.expect_text(SHELL, "started-42", WAIT);
    expect_shape(&sat, ARROW);
    // Ctrl+Z: the shell gets the terminal back.
    sat.send_text(SHELL, "\x1a");
    sat.expect_text(SHELL, "Stopped", WAIT);
    expect_shape(&sat, IBEAM);
    run_then_mark(&sat, "", "stopped");
    let after = click_at_prompt(&sat, &x, "stopped");
    assert!(after.trim_end().ends_with("$ |"), "{after:?}");
    // The stopped job is not left behind (Ctrl+U drops the typed `|`).
    sat.send_text(SHELL, "\x15");
    run_then_mark(&sat, "kill -9 %1", "cleaned");
}

#[test]
fn a_flood_in_one_shell_leaves_the_mouse_of_another_alone() {
    let sat = Sat::start_with_shells("m-isolated", 1, 2);
    let x = Xtest::connect(&sat);
    // Shell 2 has its own program with the mouse.
    sat.send_text(
        2,
        "printf '\\033[?1000;1006h'; exec sh -c 'stty -icanon -echo -icrnl -isig; \
         printf \"ready-%s\" $((40+2)); exec cat -vT'\n",
    );
    sat.expect_text(2, "ready-42", WAIT);
    expect_shape_in(&sat, 2, ARROW);
    // Shell 1 prints the hostile mode stream until `stop` exists.
    let file = fixtures().join("hostile/pty/mouse-modes.bin");
    let file = file.to_str().expect("a UTF-8 path");
    sat.send_text(
        SHELL,
        &format!(
            "cd; rm -f stop; stty -icanon -echo -isig; \
             (while [ ! -e stop ]; do cat '{file}'; done; printf '\\033c'; \
             printf 'flood-%s' $((40+2))) & exec cat >/dev/null\n"
        ),
    );
    // While the flood runs: shell 2 keeps its arrow and its reports.
    let cells = sat.cells(2);
    x.move_to(cells.center(4, 2));
    for _ in 0..3 {
        expect_shape_in(&sat, 2, ARROW);
        let got = reports_in(&sat, 2, || click(&x, xtest::LEFT));
        assert_eq!(got, [sgr(0, 5, 3, 'M'), sgr(0, 5, 3, 'm')].concat());
    }
    std::fs::write(sat.home().join("stop"), b"").expect("write the stop file");
    sat.expect_text(SHELL, "flood-42", WAIT);
    // After it: the same.
    expect_shape_in(&sat, 2, ARROW);
    x.move_to(cells.center(6, 3));
    let got = reports_in(&sat, 2, || click(&x, xtest::RIGHT));
    assert_eq!(got, [sgr(2, 7, 4, 'M'), sgr(2, 7, 4, 'm')].concat());
    // The flood's own shell is back to sat's mouse (the reset at its end).
    sat.show_shell(SHELL);
    expect_shape(&sat, IBEAM);
    assert!(!sat.log().contains("panicked"), "{}", sat.log());
}
