//! Links in the GUI, with real pointer and key events (`support::xtest`):
//! opening links with Ctrl+click (M5 works items 2, 3 and 6; ADR 0019,
//! addendum "GUI (M5 feature 3a)"), showing the link under the pointer
//! while Ctrl is held, and the link menu of a right click (works items 4,
//! 5 and 6; addendum "GUI (M5 feature 3b)").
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

use gtk::glib::prelude::*;
use support::{
    BY_COMMAND, BY_HANDLER, CLEAR, Cells, LinkHover, Opened, RECORDER, SHELL, Sat, TEST_CONFIG,
    WAIT, golden, remote,
    xtest::{self, Popup, Xtest, keysym},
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
/// only link that opened. Before the check it waits until no opener of sat
/// runs, so that an opener that started wrongly and writes its record late
/// is seen too.
fn open_sentinel(sat: &Sat, x: &Xtest<'_>, modifiers: &[u32]) {
    click_with(x, modifiers, cell(&sat.cells(SHELL), 10, SENTINEL_ROW));
    sat.wait_opened_with(SENTINEL);
    sat.wait_no_openers();
    assert_eq!(summary(&sat.opened()), [(BY_HANDLER, vec![SENTINEL])]);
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
    // Ctrl with the middle button on the link: as before. (The right
    // button on a link opens the link menu, with or without Ctrl.)
    x.move_to(cell(&cells, 10, 5));
    x.with_keys(&ctrl, || x.click_button(xtest::MIDDLE));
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

// M5 exit test: gaps in the works items 1, 3 and 6.

#[test]
fn a_link_command_that_cannot_start_logs_the_program_and_sat_goes_on() {
    let missing = "/nonexistent/sat-no-such-opener";
    let config = format!("{TEST_CONFIG}link-command = {missing} %s\n");
    let sat = Sat::start_with_config("l-missing", &[], &config);
    sat.show(&[at(2, "hello world"), url_at(5)].concat());
    let x = Xtest::connect(&sat);
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 5));
    sat.wait_log(&["cannot start the link command", missing]);
    // Nothing opened, and sat still handles input: the same click logs a
    // second time, a selection works, and the shell takes text.
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 5));
    sat.wait_for("two warnings", Sat::log, |log| {
        log.matches("cannot start the link command").count() == 2
    });
    // No fallback to the default handler either.
    sat.wait_no_openers();
    assert_eq!(summary(&sat.opened()), []);
    sat.mouse_drag(SHELL, (COL, 2), (COL + 4, 2));
    assert_eq!(sat.selection_text(SHELL), "hello");
    sat.send_text(SHELL, "echo alive-$((1+1))\n");
    sat.expect_text(SHELL, "alive-2", WAIT);
}

#[test]
fn a_link_command_that_cannot_be_parsed_warns_and_the_default_opener_runs() {
    // An unclosed quote, on the line after the two of TEST_CONFIG.
    let config = format!("{TEST_CONFIG}link-command = '{RECORDER} %s\n");
    let line = TEST_CONFIG.lines().count() + 1;
    let sat = Sat::start_with_config("l-badcommand", &[], &config);
    sat.wait_log(&[&format!("line {line}"), "link-command"]);
    sat.show(&url_at(5));
    let x = Xtest::connect(&sat);
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 5));
    expect_only_handler(&sat, URL);
}

#[test]
fn a_link_command_without_a_placeholder_gets_the_link_last() {
    let sat = start_with_command("l-noplace", "--new-window -x");
    sat.show(&url_at(5));
    let x = Xtest::connect(&sat);
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 5));
    let opened = sat.wait_opened_with(URL);
    assert_eq!(
        summary(&opened),
        [(BY_COMMAND, vec!["--new-window", "-x", URL])]
    );
}

#[test]
fn a_url_that_the_terminal_wrapped_opens_as_a_whole() {
    let sat = Sat::start_at_prompt("l-wrapped");
    let url = "https://example.com/soft/wrapped/path?q=1";
    let (cols, _) = sat.grid_size(SHELL);
    // The URL starts at the 1-based column `cols - 8` of row 6: its first
    // 9 characters fill the end of that row, and the terminal wraps the
    // rest onto row 7.
    let start = u32::from(cols) - 8;
    sat.show(&format!("\x1b[6;{}Hsee {url}\x1b[H", start - 4));
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    // The click: 0-based column 6 of 0-based row 6 (row 7), in the part
    // of the URL that was wrapped.
    ctrl_click(&x, cells.center(6, 6));
    expect_only_handler(&sat, url);
}

#[test]
fn mailto_links_in_the_text_open() {
    let sat = Sat::start_at_prompt("l-mailto");
    let mail = "mailto:someone@example.com";
    sat.show(&at(2, &format!("write {mail}, please")));
    let x = Xtest::connect(&sat);
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 2));
    expect_only_handler(&sat, mail);
}

#[test]
fn local_file_links_in_the_text_open() {
    // `file:` has no fake handler: the command records it.
    let sat = start_with_command("l-file", "%s");
    let file = format!("file://{}", sat.dir().join("note.txt").display());
    sat.show(&at(2, &format!("open {file} now")));
    let x = Xtest::connect(&sat);
    ctrl_click(&x, cell(&sat.cells(SHELL), 10, 2));
    let opened = sat.wait_opened_with(&file);
    assert_eq!(summary(&opened), [(BY_COMMAND, vec![file.as_str()])]);
}

// Feature 3b: the link under the pointer while Ctrl is held, and the link
// menu.

/// The span of [`URL`] in [`url_at`]`(row)`.
fn url_span(row: u32) -> (u16, u16, u16) {
    let first = u16::try_from(COL + 4).expect("a small column");
    let len = u16::try_from(URL.len()).expect("a short URL");
    (
        u16::try_from(row).expect("a small row"),
        first,
        first + len - 1,
    )
}

/// The link that is shown for [`URL`] in [`url_at`]`(row)`.
fn url_hover(row: u32) -> LinkHover {
    LinkHover {
        target: URL.to_owned(),
        spans: vec![url_span(row)],
        tooltip: URL.to_owned(),
    }
}

/// No link shown.
fn no_hover() -> LinkHover {
    LinkHover {
        target: String::new(),
        spans: Vec::new(),
        tooltip: String::new(),
    }
}

/// A right click at `point` with the keys `modifiers` down.
fn right_click_with(x: &Xtest<'_>, modifiers: &[u32], point: (f64, f64)) {
    x.move_to(point);
    x.with_keys(modifiers, || x.click_button(xtest::RIGHT));
}

/// Waits until `count` popup windows (a tooltip, a menu) are shown, and
/// returns them.
fn wait_popups(sat: &Sat, x: &Xtest<'_>, count: usize) -> Vec<Popup> {
    sat.wait_for(
        &format!("{count} popups"),
        |_| x.popups(),
        |p| p.len() == count,
    )
}

/// Waits until the CLIPBOARD has `want`.
fn wait_clipboard(sat: &Sat, want: &str) {
    sat.wait_for(
        "the clipboard",
        |sat| sat.clipboard_text("clipboard"),
        |text| text == want,
    );
}

/// Waits until the terminal view has the keyboard focus again.
fn wait_view_focus(sat: &Sat) {
    sat.wait_for("the focus on the terminal", Sat::focused_widget, |f| {
        f == "view-1"
    });
}

#[test]
fn ctrl_over_a_resting_pointer_shows_the_link_and_its_release_hides_it() {
    let sat = Sat::start_at_prompt("l-hover");
    // A zero-width space in the target: escaped in the tooltip.
    let hidden = "https://example.com/a\u{200b}b";
    sat.show(&[url_at(5), at(7, &osc8(hidden, "hidden link"))].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    x.move_to(cell(&cells, 10, 5));
    assert_eq!(sat.link_hover(SHELL), no_hover());
    sat.wait_pointer_shape(SHELL, "text");
    // The key alone, without pointer motion.
    x.key_down(keysym::CONTROL_L);
    assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
    sat.wait_pointer_shape(SHELL, "pointer");
    // GTK shows the tooltip after its delay.
    wait_popups(&sat, &x, 1);
    x.key_up(keysym::CONTROL_L);
    assert_eq!(sat.wait_link_hover(SHELL, ""), no_hover());
    sat.wait_pointer_shape(SHELL, "text");
    wait_popups(&sat, &x, 0);
    // Shift as well: the link still shows (no program has the mouse).
    x.move_to(cell(&cells, 2, 7));
    x.with_keys(&[keysym::SHIFT_L, keysym::CONTROL_L], || {
        let col = u16::try_from(COL).expect("a small column");
        assert_eq!(
            sat.wait_link_hover(SHELL, hidden),
            LinkHover {
                target: hidden.to_owned(),
                spans: vec![(7, col, col + 10)],
                tooltip: "https://example.com/a\\u{200B}b".to_owned(),
            }
        );
    });
    sat.wait_link_hover(SHELL, "");
}

#[test]
fn the_tooltip_of_a_long_target_wraps_and_stays_on_the_screen() {
    let sat = Sat::start_at_prompt("l-long");
    // No character where a line could break.
    let long = format!("https://example.com/{}", "a".repeat(2000));
    sat.show(&at(5, &osc8(&long, "long link")));
    let x = Xtest::connect(&sat);
    x.move_to(cell(&sat.cells(SHELL), 2, 5));
    x.with_keys(&[keysym::CONTROL_L], || {
        let hover = sat.wait_link_hover(SHELL, &long);
        assert_eq!(hover.tooltip.chars().count(), 501);
        assert!(hover.tooltip.ends_with("aa…"), "{}", hover.tooltip);
        let popups = wait_popups(&sat, &x, 1);
        let &[
            Popup {
                screen: (px, py, w, h),
                ..
            },
        ] = popups.as_slice()
        else {
            panic!("one tooltip: {popups:?}");
        };
        // The virtual screen is 1920 x 1080 (support::SCREEN).
        let (right, bottom) = (i32::from(px) + i32::from(w), i32::from(py) + i32::from(h));
        assert!(
            px >= 0 && py >= 0 && right <= 1920 && bottom <= 1080,
            "{popups:?}"
        );
        // Wrapped: several lines, narrower than the screen.
        assert!(w < 1000 && h > 60, "{popups:?}");
    });
    wait_popups(&sat, &x, 0);
}

#[test]
fn the_shown_link_follows_the_pointer() {
    let sat = Sat::start_at_prompt("l-motion");
    let other = "https://other.example/";
    sat.show(&[url_at(5), at(7, &osc8(other, "other"))].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let sidebar = sat.widget_bounds("project-1").at(0.33, 0.5);
    x.move_to(cell(&cells, 10, 5));
    x.with_keys(&[keysym::CONTROL_L], || {
        assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
        // Off the link, on its row.
        x.move_to(cell(&cells, 1, 5));
        assert_eq!(sat.wait_link_hover(SHELL, ""), no_hover());
        sat.wait_pointer_shape(SHELL, "text");
        // Another link, after an empty row.
        x.move_to(cell(&cells, 10, 3));
        x.move_to(cell(&cells, 2, 7));
        sat.wait_link_hover(SHELL, other);
        sat.wait_pointer_shape(SHELL, "pointer");
        // Out of the view, and back.
        x.move_to(sidebar);
        sat.wait_link_hover(SHELL, "");
        x.move_to(cell(&cells, 20, 5));
        assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
    });
    sat.wait_link_hover(SHELL, "");
}

#[test]
fn with_a_program_that_has_the_mouse_links_show_with_ctrl_and_shift() {
    let sat = start_cat("l-hover-program", "1000;1006");
    let x = Xtest::connect(&sat);
    x.move_to(cell(&sat.cells(SHELL), 10, 5));
    let got = reports(&sat, || {
        x.with_keys(&[keysym::CONTROL_L], || {
            // Ctrl and Shift show the link; Ctrl alone does not (the
            // release of Shift hides it).
            x.with_keys(&[keysym::SHIFT_L], || {
                assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
                sat.wait_pointer_shape(SHELL, "pointer");
            });
            sat.wait_link_hover(SHELL, "");
            sat.wait_pointer_shape(SHELL, "default");
        });
        // Shift and Ctrl in the other order.
        x.with_keys(&[keysym::SHIFT_L, keysym::CONTROL_L], || {
            sat.wait_link_hover(SHELL, URL);
        });
        sat.wait_link_hover(SHELL, "");
        sat.wait_pointer_shape(SHELL, "default");
    });
    // The keys alone send nothing.
    assert_eq!(got, "");
}

#[test]
fn output_under_a_resting_pointer_updates_the_shown_link() {
    let sat = Sat::start_at_prompt("l-output");
    sat.show(&url_at(5));
    let x = Xtest::connect(&sat);
    x.move_to(cell(&sat.cells(SHELL), 10, 5));
    x.key_down(keysym::CONTROL_L);
    assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
    // A line inserted above moves the link down, away from the pointer.
    sat.feed_output(SHELL, b"\x1b[5;1H\x1b[L\x1b[H");
    sat.wait_link_hover(SHELL, "");
    // A line deleted above moves it back.
    sat.feed_output(SHELL, b"\x1b[5;1H\x1b[M\x1b[H");
    assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
    // Another link replaces it.
    let other = "https://other.example/";
    let text = osc8(other, "a longer text of another link");
    sat.feed_output(
        SHELL,
        format!("\x1b[6;1H\x1b[2K{}", at(5, &text)).as_bytes(),
    );
    let col = u16::try_from(COL).expect("a small column");
    assert_eq!(
        sat.wait_link_hover(SHELL, other).spans,
        [(5, col, col + 28)]
    );
    x.key_up(keysym::CONTROL_L);
    sat.wait_link_hover(SHELL, "");
}

#[test]
fn the_underline_is_drawn_while_the_link_is_shown() {
    let sat = Sat::start_at_prompt("l-underline");
    sat.show(&url_at(5));
    let x = Xtest::connect(&sat);
    x.move_to(cell(&sat.cells(SHELL), 10, 5));
    let before = sat.screenshot(SHELL, "before");
    x.key_down(keysym::CONTROL_L);
    assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
    let shown = sat.screenshot(SHELL, "shown");
    x.key_up(keysym::CONTROL_L);
    sat.wait_link_hover(SHELL, "");
    let after = sat.screenshot(SHELL, "after");
    let (w, _, before) = golden::load_rgba(&before);
    let (_, _, shown) = golden::load_rgba(&shown);
    let (_, _, after) = golden::load_rgba(&after);
    assert_eq!(golden::differing_pixels(&before, &after), 0);
    // Every changed pixel is in the cells of the link; together they are
    // at least one full line under them.
    let (cw, ch, _, _) = sat.view_geometry(SHELL);
    let (row, first, last) = url_span(5);
    let (cw, ch) = (cw as usize, ch as usize);
    let xs = usize::from(first) * cw..(usize::from(last) + 1) * cw;
    let ys = usize::from(row) * ch..(usize::from(row) + 1) * ch;
    let mut changed = 0;
    for (i, (a, b)) in before.chunks(4).zip(shown.chunks(4)).enumerate() {
        if a != b {
            let (px, py) = (i % w, i / w);
            assert!(
                xs.contains(&px) && ys.contains(&py),
                "pixel {px},{py} changed outside the link"
            );
            changed += 1;
        }
    }
    assert!(changed >= xs.len(), "{changed} pixels changed");
}

#[test]
fn right_click_on_a_link_opens_the_menu() {
    let sat = Sat::start_at_prompt("l-menu");
    sat.show(&[url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let on_link = cell(&cells, 10, 5);
    right_click_with(&x, &[], on_link);
    let menu = sat.wait_link_menu(SHELL, true);
    assert_eq!(menu.target, URL);
    assert_eq!(menu.summary(), [("Open Link", true), ("Copy Link", true)]);
    // Output while the menu is open: the menu keeps the target.
    sat.feed_output(SHELL, at(5, "no link here any more, only text").as_bytes());
    x.click(menu.item("Copy Link"));
    sat.wait_link_menu(SHELL, false);
    wait_clipboard(&sat, URL);
    wait_view_focus(&sat);

    // "Open Link" opens it with the opener; Ctrl does not matter.
    sat.show(&[url_at(5), sentinel()].concat());
    right_click_with(&x, &[keysym::CONTROL_L], on_link);
    let menu = sat.wait_link_menu(SHELL, true);
    x.click(menu.item("Open Link"));
    sat.wait_link_menu(SHELL, false);
    expect_only_handler(&sat, URL);
    wait_view_focus(&sat);

    // Escape closes it.
    right_click_with(&x, &[], on_link);
    sat.wait_link_menu(SHELL, true);
    x.key(&[], keysym::ESCAPE);
    sat.wait_link_menu(SHELL, false);
    wait_view_focus(&sat);
    // A click outside closes it.
    right_click_with(&x, &[], on_link);
    sat.wait_link_menu(SHELL, true);
    x.click(cell(&cells, 10, 2));
    sat.wait_link_menu(SHELL, false);
    wait_view_focus(&sat);
    // Neither opened nor copied anything.
    sat.wait_no_openers();
    assert_eq!(sat.opened().len(), 1);
    assert_eq!(sat.clipboard_text("clipboard"), URL);
}

#[test]
fn a_shell_switch_closes_the_menu() {
    let sat = Sat::start_at_prompt("l-menu-switch");
    sat.show(&[url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    right_click_with(&x, &[], cell(&sat.cells(SHELL), 10, 5));
    sat.wait_link_menu(SHELL, true);
    // Another shell comes to the front while the menu is open, then the
    // first one again: the menu does not come back with it.
    let other = sat.new_shell(1);
    sat.show_shell(other);
    sat.wait_for("the other shell", Sat::visible_shell, |&(v, _)| v == other);
    sat.show_shell(SHELL);
    sat.wait_for(
        "the first shell with the focus",
        Sat::visible_shell,
        |&(v, focus)| v == SHELL && focus,
    );
    assert!(!sat.link_menu(SHELL).open);
    assert_eq!(x.popups().len(), 0);
}

#[test]
fn right_click_elsewhere_shows_no_menu() {
    let sat = Sat::start_at_prompt("l-menu-none");
    sat.show(&[at(2, "hello world"), url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    sat.mouse_drag(SHELL, (COL, 2), (COL + 4, 2));
    // On text, on an empty cell, and next to the link.
    for point in [cell(&cells, 8, 2), cell(&cells, 10, 3), cell(&cells, 1, 5)] {
        right_click_with(&x, &[], point);
        assert!(!sat.link_menu(SHELL).open, "{point:?}");
    }
    // As before links: the selection stays.
    assert_eq!(sat.selection_text(SHELL), "hello");
    open_sentinel(&sat, &x, &[keysym::CONTROL_L]);
    // Bad arguments of the automation methods are errors.
    for method in ["LinkHover", "LinkMenu"] {
        for (params, want) in [
            ((99u64,).to_variant(), "net.senko.Sat.Error.UnknownShell"),
            (
                ("one",).to_variant(),
                "org.freedesktop.DBus.Error.InvalidArgs",
            ),
        ] {
            let err = sat
                .call(method, Some(&params), WAIT)
                .expect_err("bad arguments");
            assert_eq!(remote(&err), want, "{method}: {err}");
        }
    }
}

#[test]
fn a_program_with_the_mouse_gets_right_click_and_shift_right_click_opens_the_menu() {
    let sat = start_cat("l-menu-program", "1000;1006");
    let x = Xtest::connect(&sat);
    x.move_to(cell(&sat.cells(SHELL), 10, 5));
    let got = reports(&sat, || x.click_button(xtest::RIGHT));
    // The right button is 2; column and row count from 1.
    let (col, row) = (COL + 11, 6);
    assert_eq!(got, format!("^[[<2;{col};{row}M^[[<2;{col};{row}m"));
    assert!(!sat.link_menu(SHELL).open);
    let got = reports(&sat, || {
        x.with_keys(&[keysym::SHIFT_L], || x.click_button(xtest::RIGHT));
        assert_eq!(sat.wait_link_menu(SHELL, true).target, URL);
        // Escape goes to the menu, not to the program.
        x.key(&[], keysym::ESCAPE);
        sat.wait_link_menu(SHELL, false);
    });
    assert_eq!(got, "");
}

#[test]
fn a_refused_target_can_be_copied_but_not_opened() {
    let sat = Sat::start_at_prompt("l-menu-refused");
    let ssh = "ssh://a\u{200b}b";
    sat.show(&[at(5, &osc8(ssh, "ssh link")), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let on_link = cell(&sat.cells(SHELL), 2, 5);
    right_click_with(&x, &[], on_link);
    let menu = sat.wait_link_menu(SHELL, true);
    assert_eq!(menu.target, ssh);
    assert_eq!(menu.summary(), [("Open Link", false), ("Copy Link", true)]);
    // The insensitive item does nothing.
    x.click(menu.item("Open Link"));
    if sat.link_menu(SHELL).open {
        x.key(&[], keysym::ESCAPE);
        sat.wait_link_menu(SHELL, false);
    }
    // "Copy Link" copies the raw target, not its escaped form.
    right_click_with(&x, &[], on_link);
    let menu = sat.wait_link_menu(SHELL, true);
    x.click(menu.item("Copy Link"));
    sat.wait_link_menu(SHELL, false);
    wait_clipboard(&sat, ssh);
    open_sentinel(&sat, &x, &[keysym::CONTROL_L]);
    assert!(!sat.log().contains("not opening the link"), "{}", sat.log());
}

#[test]
fn the_tooltip_does_not_take_the_pointer_from_the_view() {
    let sat = Sat::start_at_prompt("l-tooltip-input");
    let other = "https://other.example/";
    let line = osc8(other, "the other link, on the row under the first one");
    sat.show(&[url_at(5), at(6, &line)].concat());
    let x = Xtest::connect(&sat);
    x.move_to(cell(&sat.cells(SHELL), 10, 5));
    x.with_keys(&[keysym::CONTROL_L], || {
        let popups = wait_popups(&sat, &x, 1);
        let &[
            Popup {
                screen: (px, py, w, _),
                input_rects,
            },
        ] = popups.as_slice()
        else {
            panic!("one tooltip: {popups:?}");
        };
        // The tooltip takes no pointer input: the pointer events go to the
        // view under it.
        assert_eq!(input_rects, 0, "{popups:?}");
        // Onto the tooltip, below the first link, over the other one: the
        // view sees the motion.
        let (ox, oy) = x.origin();
        let on_tooltip = (
            f64::from(i32::from(px) - ox) + f64::from(w) / 2.0,
            f64::from(i32::from(py) - oy) + 2.0,
        );
        x.move_to(on_tooltip);
        sat.wait_link_hover(SHELL, other);
    });
}

#[test]
fn a_second_button_during_a_link_click_cancels_it() {
    let sat = Sat::start_at_prompt("l-second");
    sat.show(&[url_at(5), sentinel()].concat());
    let x = Xtest::connect(&sat);
    let ctrl = [keysym::CONTROL_L];
    x.move_to(cell(&sat.cells(SHELL), 10, 5));
    x.with_keys(&ctrl, || {
        x.press(xtest::LEFT);
        // The right button on the link: no menu while the left is down.
        x.click_button(xtest::RIGHT);
        assert!(!sat.link_menu(SHELL).open);
        x.release(xtest::LEFT);
    });
    open_sentinel(&sat, &x, &ctrl);
}

/// Checks what sat may show of a link that a program wrote: a target of at
/// most 2,083 bytes without control characters, spans inside the grid, a
/// tooltip of at most 501 characters.
fn check_shown_link(sat: &Sat, hover: &LinkHover) {
    let (cols, rows) = sat.grid_size(SHELL);
    assert!(hover.target.len() <= 2083, "{hover:?}");
    assert!(!hover.target.chars().any(char::is_control), "{hover:?}");
    assert!(hover.tooltip.chars().count() <= 501, "{hover:?}");
    for &(row, first, last) in &hover.spans {
        assert!(row < rows && first <= last && last < cols, "{hover:?}");
    }
}

#[test]
fn hostile_links_under_the_pointer_break_nothing() {
    let sat = Sat::start_at_prompt("l-hostile");
    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    let file = support::fixtures().join("hostile/pty/osc8-garbage.bin");
    let file = file.to_str().expect("a UTF-8 path");
    // A background loop prints the hostile OSC 8 stream until the file
    // `stop` exists, then resets the terminal.
    sat.send_text(
        SHELL,
        &format!(
            "cd; rm -f stop; stty -echo; \
             (while [ ! -e stop ]; do cat '{file}'; done; printf '\\033c'; \
             printf 'flood-%s' $((40+2))) & exec cat >/dev/null\n"
        ),
    );
    x.with_keys(&[keysym::CONTROL_L], || {
        for i in 0..24 {
            x.move_to(cells.center(2 + i * 3, 1 + i % 12));
            check_shown_link(&sat, &sat.link_hover(SHELL));
        }
    });
    for i in 0..8 {
        right_click_with(&x, &[], cells.center(4 + i * 7, 2 + i));
        let menu = sat.link_menu(SHELL);
        if menu.open {
            assert!(menu.target.len() <= 2083 && !menu.target.chars().any(char::is_control));
            x.key(&[], keysym::ESCAPE);
            sat.wait_link_menu(SHELL, false);
        }
    }
    std::fs::write(sat.home().join("stop"), b"").expect("write the stop file");
    sat.expect_text(SHELL, "flood-42", WAIT);
    // Links still show.
    sat.show(&url_at(5));
    x.move_to(cell(&cells, 10, 5));
    x.with_keys(&[keysym::CONTROL_L], || {
        assert_eq!(sat.wait_link_hover(SHELL, URL), url_hover(5));
    });
    assert!(!sat.log().contains("panicked"), "{}", sat.log());
}
