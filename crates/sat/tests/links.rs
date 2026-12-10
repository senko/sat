//! Opening links with Ctrl+click (M5 works items 2, 3 and 6; ADR 0019,
//! addendum "GUI (M5 feature 3a)"), with real pointer and key events
//! (`support::xtest`).
//!
//! The harness gives sat recording openers instead of real applications
//! (`support::Opened`): a fake default handler for `https` and `mailto`,
//! and a `link-command` program when the config names
//! `support::RECORDER`. No application of the system can start: GIO in sat
//! sees no system `applications` directory.
//!
//! A check that clicks open nothing ends with a Ctrl+click on the
//! [`SENTINEL`] link, which must open: when its record has come, the
//! clicks before it had their turn (sat handles input in order), and its
//! record must be the only one. The sentinel has its own target, so that a
//! wrong start for the other link cannot pass for it.
//!
//! The text is placed with cursor positioning from column 4 or more: a
//! press in the first pixels of the view goes to the handle of the paned.

mod support;

use support::{
    BY_COMMAND, BY_HANDLER, CLEAR, Cells, Opened, RECORDER, SHELL, Sat, TEST_CONFIG, WAIT,
    xtest::{self, Xtest, keysym},
};

/// The URL in the text of most tests.
const URL: &str = "https://example.com/a?b=1";

/// The link that ends a check that nothing opened.
const SENTINEL: &str = "https://example.com/sentinel";

/// The row of [`SENTINEL`].
const SENTINEL_ROW: u32 = 9;

/// The column where the text starts.
const COL: u32 = 4;

/// `text` at row `row` (0-based) from [`COL`]; the cursor goes back to
/// the top left.
fn at(row: u32, text: &str) -> String {
    format!("\x1b[{};{}H{text}\x1b[H", row + 1, COL + 1)
}

/// [`URL`] in a line of text at row `row`: it starts 4 columns after
/// [`COL`].
fn url_at(row: u32) -> String {
    at(row, &format!("see {URL} here"))
}

/// The line with [`SENTINEL`].
fn sentinel() -> String {
    at(SENTINEL_ROW, &format!("see {SENTINEL} here"))
}

/// An OSC 8 hyperlink to `target` around `text`.
fn osc8(target: &str, text: &str) -> String {
    format!("\x1b]8;;{target}\x1b\\{text}\x1b]8;;\x1b\\")
}

/// The middle of the cell `offset` columns after [`COL`] in row `row`.
fn cell(cells: &Cells, offset: u32, row: u32) -> (f64, f64) {
    cells.center(COL + offset, row)
}

/// A left click at `point` with the keys `modifiers` down.
fn click_with(x: &Xtest<'_>, modifiers: &[u32], point: (f64, f64)) {
    x.move_to(point);
    x.with_keys(modifiers, || x.click_button(xtest::LEFT));
}

/// A Ctrl+click at `point`.
fn ctrl_click(x: &Xtest<'_>, point: (f64, f64)) {
    click_with(x, &[keysym::CONTROL_L], point);
}

/// Who started an opener, and its arguments.
fn summary(opened: &[Opened]) -> Vec<(&str, Vec<&str>)> {
    opened
        .iter()
        .map(|o| (o.by.as_str(), o.args.iter().map(String::as_str).collect()))
        .collect()
}

/// Waits until the fake default handler started for `target`, and checks
/// that this is the only start of an opener.
fn expect_only_handler(sat: &Sat, target: &str) {
    let opened = sat.wait_opened_with(target);
    assert_eq!(summary(&opened), [(BY_HANDLER, vec![target])]);
}

/// Clicks the [`SENTINEL`] link with `modifiers` and checks that it is the
/// only link that opened.
fn open_sentinel(sat: &Sat, x: &Xtest<'_>, modifiers: &[u32]) {
    click_with(x, modifiers, cell(&sat.cells(SHELL), 10, SENTINEL_ROW));
    expect_only_handler(sat, SENTINEL);
}

/// Starts sat at the prompt with a `link-command` of the recorder and the
/// arguments `args`.
fn start_with_command(name: &str, args: &str) -> Sat {
    let config = format!("{TEST_CONFIG}link-command = {RECORDER} {args}\n");
    Sat::start_with_config(name, &[], &config)
}

#[test]
fn ctrl_click_on_a_url_opens_it_with_the_default_handler() {
    let sat = Sat::start_at_prompt("l-default");
    sat.show(&[at(2, "hello world"), url_at(5)].concat());
    let x = Xtest::connect(&sat);
    // A selection elsewhere: the link click keeps it.
    sat.mouse_drag(SHELL, (COL, 2), (COL + 4, 2));
    assert_eq!(sat.selection_text(SHELL), "hello");
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 5));
    expect_only_handler(&sat, URL);
    // sat's own environment: no TERM of the shells.
    let opened = sat.opened();
    assert_eq!(opened.first().map(|o| o.term.as_str()), Some(""));
    assert_eq!(sat.selection_text(SHELL), "hello");
    assert_eq!(sat.clipboard_text("primary"), "hello");
}

#[test]
fn the_link_command_gets_the_exact_argument_vector() {
    let sat = start_with_command("l-command", "--new-window %s --url=%s");
    // A target with spaces, quotes, `;` and `$( )` from OSC 8.
    let odd = "https://example.com/a b;c'd\"e$(f)";
    sat.show(&[url_at(3), at(5, &osc8(odd, "odd"))].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    ctrl_click(&x, cell(&cells, 6, 3));
    let url = format!("--url={URL}");
    sat.wait_opened_with(&url);
    ctrl_click(&x, cell(&cells, 1, 5));
    let odd_url = format!("--url={odd}");
    let opened = sat.wait_opened_with(&odd_url);
    assert_eq!(
        summary(&opened),
        [
            (BY_COMMAND, vec!["--new-window", URL, url.as_str()]),
            (BY_COMMAND, vec!["--new-window", odd, odd_url.as_str()]),
        ]
    );
    for o in &opened {
        // sat's own environment, and a startup notification ID (X11).
        assert_eq!(o.term, "", "{o:?}");
        assert!(!o.token.is_empty(), "{o:?}");
    }
    // The commands ended and GIO reaped them: only the shell is left.
    sat.wait_for(
        "only the shell as sat's child",
        Sat::child_processes,
        |children| children.len() == 1 && children.iter().all(|(_, state)| *state != 'Z'),
    );
}

#[test]
fn an_osc8_link_opens_its_target_not_its_text() {
    let sat = Sat::start_at_prompt("l-osc8");
    let real = "https://real.example/x";
    sat.show(&at(5, &osc8(real, "https://fake.example/y")));
    let x = Xtest::connect(&sat);
    ctrl_click(&x, cell(&sat.cells(SHELL), 8, 5));
    expect_only_handler(&sat, real);
}

#[test]
fn a_release_elsewhere_or_a_drag_opens_nothing() {
    let sat = Sat::start_at_prompt("l-drag");
    sat.show(&[url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let on_link = cell(&cells, 6, 5);
    let ctrl = [keysym::CONTROL_L];
    // Released on a cell outside the link.
    x.move_to(on_link);
    x.with_keys(&ctrl, || {
        x.press(xtest::LEFT);
        x.move_to(cell(&cells, 6, 7));
        x.release(xtest::LEFT);
    });
    // Dragged along the link and released on it.
    x.move_to(on_link);
    x.with_keys(&ctrl, || {
        x.press(xtest::LEFT);
        x.move_to(cell(&cells, 9, 5));
        x.move_to(cell(&cells, 14, 5));
        x.release(xtest::LEFT);
    });
    // Dragged away and back to the press position.
    x.move_to(on_link);
    x.with_keys(&ctrl, || {
        x.press(xtest::LEFT);
        x.move_to(cell(&cells, 6, 8));
        x.move_to(on_link);
        x.release(xtest::LEFT);
    });
    // None of them started a selection.
    assert_eq!(sat.selection_text(SHELL), "");
    open_sentinel(&sat, &x, &ctrl);
}

#[test]
fn a_plain_click_on_a_link_selects_and_opens_nothing() {
    let sat = Sat::start_at_prompt("l-plain");
    sat.show(&[url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    // A drag over "https" selects it, as before links.
    x.drag(
        cells.point(f64::from(COL + 4), 5.0, 0.25, 0.5),
        cells.point(f64::from(COL + 8), 5.0, 0.75, 0.5),
    );
    x.release(xtest::LEFT);
    assert_eq!(sat.selection_text(SHELL), "https");
    // A plain click clears the selection, as before links.
    click_with(&x, &[], cell(&cells, 10, 5));
    assert_eq!(sat.selection_text(SHELL), "");
    // A double click selects a word.
    x.move_to(cell(&cells, 1, 5));
    x.click_button(xtest::LEFT);
    x.click_button(xtest::LEFT);
    assert_eq!(sat.selection_text(SHELL), "see");
    open_sentinel(&sat, &x, &[keysym::CONTROL_L]);
}

#[test]
fn ctrl_click_without_a_link_works_as_before() {
    let sat = Sat::start_at_prompt("l-nolink");
    sat.show(&[at(2, "hello world"), url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let ctrl = [keysym::CONTROL_L];
    // A Ctrl+drag selects.
    x.with_keys(&ctrl, || {
        x.drag(
            cells.point(f64::from(COL), 2.0, 0.25, 0.5),
            cells.point(f64::from(COL + 4), 2.0, 0.75, 0.5),
        );
        x.release(xtest::LEFT);
    });
    assert_eq!(sat.selection_text(SHELL), "hello");
    // A Ctrl+click clears the selection.
    ctrl_click(&x, cell(&cells, 8, 2));
    assert_eq!(sat.selection_text(SHELL), "");
    // Ctrl with the middle and the right button on the link: as before.
    x.move_to(cell(&cells, 10, 5));
    x.with_keys(&ctrl, || {
        x.click_button(xtest::MIDDLE);
        x.click_button(xtest::RIGHT);
    });
    open_sentinel(&sat, &x, &ctrl);
}

#[test]
fn the_focus_click_on_a_link_opens_nothing() {
    let sat = Sat::start_at_prompt("l-focus");
    sat.show(&[url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    x.focus_sidebar();
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 5));
    assert_eq!(sat.visible_shell(), (SHELL, true));
    open_sentinel(&sat, &x, &[keysym::CONTROL_L]);
}

/// Starts sat with `cat -vT` after a `printf` that turns on the DEC
/// private modes `modes` (as `mouse.rs`).
fn start_cat(name: &str, modes: &str) -> Sat {
    let sat = Sat::start_at_prompt(name);
    sat.exec_cat(&format!("printf '\\033[?{modes}h'; "));
    sat
}

/// Types `marker` and waits until `cat` printed it: everything sent
/// before it has been printed.
fn sync(sat: &Sat, marker: &str) {
    sat.send_text(SHELL, marker);
    sat.expect_text(SHELL, marker, WAIT);
}

/// Clears the screen and shows [`URL`] and [`SENTINEL`], runs `act`, then
/// types a marker and returns what `cat -v` printed before it (the reports
/// that the program got), from the top left.
fn reports(sat: &Sat, act: impl FnOnce()) -> String {
    sync(sat, "#");
    sat.feed_output(SHELL, [CLEAR, &url_at(5), &sentinel()].concat().as_bytes());
    act();
    sync(sat, "|");
    let text = sat.screen_text(SHELL).replace('\n', "");
    let (before, _) = text.split_once('|').expect("the marker");
    before.to_owned()
}

#[test]
fn a_program_with_the_mouse_gets_ctrl_click() {
    let sat = start_cat("l-program", "1000;1006");
    let x = Xtest::connect(&sat);
    let on_link = cell(&sat.cells(SHELL), 10, 5);
    x.move_to(on_link);
    let got = reports(&sat, || {
        x.with_keys(&[keysym::CONTROL_L], || x.click_button(xtest::LEFT));
    });
    // Ctrl is bit 16; column and row count from 1.
    let (col, row) = (COL + 11, 6);
    assert_eq!(got, format!("^[[<16;{col};{row}M^[[<16;{col};{row}m"));
    let got = reports(&sat, || {
        open_sentinel(&sat, &x, &[keysym::SHIFT_L, keysym::CONTROL_L]);
    });
    assert_eq!(got, "");
}

#[test]
fn shift_ctrl_click_opens_the_link_and_the_program_gets_nothing() {
    // Mode 1003 reports every motion to a new cell, with or without a
    // button.
    let sat = start_cat("l-shift", "1003;1006");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let on_link = cell(&cells, 10, 5);
    let keys = [keysym::SHIFT_L, keysym::CONTROL_L];
    // Moves the pointer to `point` and waits for the report of the motion:
    // it can come after the `WaitFrames` of the motion (seen when the
    // pointer enters the window), and must not land in the reports below.
    let hover = |point, row: u32| {
        x.move_to(point);
        sat.expect_text(SHELL, &format!("^[[<35;{};{}M", COL + 11, row + 1), WAIT);
    };
    hover(on_link, 5);
    // A drag along the link and back: no report, nothing opens.
    let got = reports(&sat, || {
        x.with_keys(&keys, || {
            x.press(xtest::LEFT);
            x.move_to(cell(&cells, 14, 5));
            x.move_to(on_link);
            x.release(xtest::LEFT);
        });
    });
    assert_eq!(got, "");
    // A click: no report, and the link opens.
    hover(cell(&cells, 10, SENTINEL_ROW), SENTINEL_ROW);
    let got = reports(&sat, || {
        x.with_keys(&keys, || x.click_button(xtest::LEFT));
    });
    assert_eq!(got, "");
    expect_only_handler(&sat, SENTINEL);
}

#[test]
fn refused_targets_start_nothing_and_are_logged() {
    let sat = start_with_command("l-refused", "%s");
    let local = format!("file://localhost{}", sat.dir().join("x.txt").display());
    sat.show(
        &[
            at(2, &osc8("ssh://x", "ssh link")),
            at(3, &osc8("file://otherhost/x", "other host")),
            at(4, &osc8("ssh://a\u{202e}b", "hidden")),
            at(6, &osc8(&local, "local file")),
        ]
        .concat(),
    );
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    for row in [2, 3, 4, 6] {
        ctrl_click(&x, cell(&cells, 2, row));
    }
    let opened = sat.wait_opened_with(&local);
    assert_eq!(summary(&opened), [(BY_COMMAND, vec![local.as_str()])]);
    sat.wait_log(&["not opening the link ssh://x:", "scheme \"ssh\""]);
    sat.wait_log(&["not opening the link file://otherhost/x:", "\"otherhost\""]);
    // The log shows the invisible character escaped.
    sat.wait_log(&["not opening the link ssh://a\\u{202E}b:"]);
}

#[test]
fn a_scheme_without_a_handler_starts_nothing() {
    let sat = Sat::start_at_prompt("l-nohandler");
    let http = "http://example.org/x";
    sat.show(&[at(2, &format!("see {http} here")), sentinel()].concat());
    let x = Xtest::connect(&sat);
    // `http` passes sat's checks, but no application handles it in the
    // tests: the system's browser is out of reach.
    ctrl_click(&x, cell(&sat.cells(SHELL), 8, 2));
    sat.wait_log(&["cannot open the link http://example.org/x"]);
    open_sentinel(&sat, &x, &[keysym::CONTROL_L]);
}
