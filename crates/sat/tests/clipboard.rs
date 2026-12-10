//! Selection and clipboard tests (works item 4, ADR 0011): drag, double and
//! triple click, copy, paste (plain and bracketed), the primary selection,
//! the middle button, OSC 52, and a golden screenshot of a selection.
//!
//! The pointer is driven with `MouseClick` and `MouseDrag`, which run the
//! code of the real pointer events; the clipboards are read and set with
//! `ClipboardText` and `SetClipboardText`. Text on the screen comes from
//! `FeedOutput` (exact content, no prompt); the paste tests run `cat -v`,
//! which prints each byte that it gets in a readable form.

mod support;

use std::time::{Duration, Instant};

use support::{CLEAR, SHELL, Sat, VIEW, WAIT, golden};

/// Base64 of `bytes` (for OSC 52).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let n = (b(0) << 16) | (b(1) << 8) | b(2);
        for i in 0..4 {
            if i <= chunk.len() {
                let index = usize::try_from((n >> (18 - 6 * i)) & 63).expect("6 bits");
                out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'=')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

const TEXT: &str = "hello world foo.bar baz,qux (paren)\r\nsecond line here\r\nthird";

#[test]
fn drag_selects_the_exact_text() {
    let sat = Sat::start_showing("c-drag", TEXT);
    assert_eq!(sat.selection_text(SHELL), "");
    // Both end cells are included.
    sat.mouse_drag(SHELL, (6, 0), (10, 0));
    assert_eq!(sat.selection_text(SHELL), "world");
    // Backwards.
    sat.mouse_drag(SHELL, (10, 0), (6, 0));
    assert_eq!(sat.selection_text(SHELL), "world");
    // Over two rows.
    sat.mouse_drag(SHELL, (6, 0), (5, 1));
    assert_eq!(
        sat.selection_text(SHELL),
        "world foo.bar baz,qux (paren)\nsecond"
    );
    // Upwards over rows.
    sat.mouse_drag(SHELL, (2, 2), (6, 0));
    assert_eq!(
        sat.selection_text(SHELL),
        "world foo.bar baz,qux (paren)\nsecond line here\nthi"
    );
    // The same cell twice: one character.
    sat.mouse_drag(SHELL, (0, 0), (0, 0));
    assert_eq!(sat.selection_text(SHELL), "h");
}

#[test]
fn a_plain_click_clears_the_selection() {
    let sat = Sat::start_showing("c-click", TEXT);
    sat.mouse_drag(SHELL, (0, 0), (4, 0));
    assert_eq!(sat.selection_text(SHELL), "hello");
    sat.mouse_click(SHELL, 20, 5, 1, 1);
    assert_eq!(sat.selection_text(SHELL), "");
}

#[test]
fn double_click_selects_a_word() {
    let sat = Sat::start_showing("c-word", TEXT);
    sat.mouse_click(SHELL, 1, 0, 1, 2);
    assert_eq!(sat.selection_text(SHELL), "hello");
    // libghostty-vt's boundaries: `.` joins, a comma and brackets split.
    sat.mouse_click(SHELL, 14, 0, 1, 2);
    assert_eq!(sat.selection_text(SHELL), "foo.bar");
    sat.mouse_click(SHELL, 21, 0, 1, 2);
    assert_eq!(sat.selection_text(SHELL), "baz");
    sat.mouse_click(SHELL, 30, 0, 1, 2);
    assert_eq!(sat.selection_text(SHELL), "paren");
    sat.mouse_click(SHELL, 3, 1, 1, 2);
    assert_eq!(sat.selection_text(SHELL), "second");
}

#[test]
fn triple_click_selects_a_line() {
    let sat = Sat::start_showing("c-line", TEXT);
    sat.mouse_click(SHELL, 3, 0, 1, 3);
    assert_eq!(
        sat.selection_text(SHELL),
        "hello world foo.bar baz,qux (paren)"
    );
    sat.mouse_click(SHELL, 3, 1, 1, 3);
    assert_eq!(sat.selection_text(SHELL), "second line here");
}

#[test]
fn bad_pointer_arguments_are_errors() {
    let sat = Sat::start_showing("c-bad", TEXT);
    let (cols, rows) = sat.grid_size(SHELL);
    for (col, row, button, count) in [
        (u32::from(cols), 0, 1, 1),
        (0, u32::from(rows), 1, 1),
        (u32::MAX, u32::MAX, 1, 1),
        (0, 0, 0, 1),
        (0, 0, 4, 1),
        (0, 0, 1, 0),
        (0, 0, 1, 4),
        (0, 0, 1, u32::MAX),
    ] {
        let e = sat
            .try_mouse_click(SHELL, col, row, button, count)
            .expect_err("MouseClick must fail");
        assert!(
            e.to_string().contains("InvalidArgs"),
            "{col} {row} {button} {count}: {e}"
        );
    }
    let e = sat
        .try_mouse_drag(SHELL, (0, 0), (u32::from(cols), 0))
        .expect_err("MouseDrag must fail");
    assert!(e.to_string().contains("InvalidArgs"), "{e}");
    assert!(sat.try_mouse_click(99, 0, 0, 1, 1).is_err());
    assert!(sat.try_clipboard_text("secondary").is_err());
    assert!(sat.try_set_clipboard_text("", "x").is_err());
    assert_eq!(sat.selection_text(SHELL), "");
}

#[test]
fn ctrl_shift_c_copies_to_the_clipboard() {
    let sat = Sat::start_showing("c-copy", TEXT);
    sat.set_clipboard_text("clipboard", "kept");
    // Nothing is selected: the clipboard stays as it is.
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    assert_eq!(sat.clipboard_text("clipboard"), "kept");
    sat.mouse_drag(SHELL, (6, 0), (10, 0));
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    assert_eq!(sat.clipboard_text("clipboard"), "world");
    assert_eq!(sat.clipboard_text("clipboard"), sat.selection_text(SHELL));
    // Soft-wrapped and multi-row text copies as it is selected.
    sat.mouse_drag(SHELL, (0, 1), (5, 1));
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    assert_eq!(sat.clipboard_text("clipboard"), "second");
}

#[test]
fn the_selection_goes_to_the_primary_selection() {
    let sat = Sat::start_showing("c-primary", TEXT);
    sat.set_clipboard_text("primary", "old");
    sat.mouse_drag(SHELL, (6, 0), (10, 0));
    assert_eq!(sat.clipboard_text("primary"), "world");
    // The CLIPBOARD is not touched.
    assert_eq!(sat.clipboard_text("clipboard"), "");
    // A double click selects a word and sets it too.
    sat.mouse_click(SHELL, 1, 0, 1, 2);
    assert_eq!(sat.clipboard_text("primary"), "hello");
    // A click that clears the selection leaves the primary selection.
    sat.mouse_click(SHELL, 1, 5, 1, 1);
    assert_eq!(sat.selection_text(SHELL), "");
    assert_eq!(sat.clipboard_text("primary"), "hello");
}

#[test]
fn ctrl_shift_v_types_the_clipboard_into_the_program() {
    let sat = Sat::start_cat_cleared("c-paste");
    sat.set_clipboard_text("clipboard", "pasted text");
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    sat.expect_text(SHELL, "pasted text", WAIT);
    // Without bracketed paste, newlines are what Enter sends.
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.set_clipboard_text("clipboard", "one\ntwo");
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    sat.expect_text(SHELL, "one^Mtwo", WAIT);
}

#[test]
fn ctrl_shift_v_types_into_the_shell() {
    let sat = Sat::start("c-paste-shell");
    sat.expect_text(SHELL, "$", WAIT);
    sat.set_clipboard_text("clipboard", "echo pasted-$((6*7))");
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    sat.expect_text(SHELL, "echo pasted-$((6*7))", WAIT);
    sat.send_keys(SHELL, &["Return"]);
    sat.expect_text(SHELL, "pasted-42\n", WAIT);
}

#[test]
fn paste_is_bracketed_when_the_program_asks() {
    let sat = Sat::start_cat_cleared("c-bracketed");
    sat.feed_output(SHELL, b"\x1b[?2004h");
    sat.set_clipboard_text("clipboard", "hello\nworld");
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    // The newline stays a newline inside the brackets (`cat -v` prints the
    // line feed as a line break).
    sat.expect_text(SHELL, "^[[200~hello\nworld^[[201~", WAIT);
}

#[test]
fn paste_cannot_end_the_bracket_early() {
    let sat = Sat::start_cat_cleared("c-sanitize");
    sat.feed_output(SHELL, b"\x1b[?2004h");
    // An ESC, the end sequence of the bracket, a control character, a DEL.
    sat.set_clipboard_text("clipboard", "a\x1b[201~b\x1bc\x03d\x7fe");
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    sat.expect_text(SHELL, "^[[200~a [201~b c d e^[[201~", WAIT);
    let text = sat.screen_text(SHELL);
    assert_eq!(text.matches("^[[201~").count(), 1, "{text}");
}

#[test]
fn middle_click_pastes_the_primary_selection() {
    let sat = Sat::start_cat_cleared("c-middle");
    sat.set_clipboard_text("primary", "from-primary");
    sat.set_clipboard_text("clipboard", "from-clipboard");
    sat.mouse_click(SHELL, 5, 5, 2, 1);
    sat.expect_text(SHELL, "from-primary", WAIT);
    assert!(!sat.screen_text(SHELL).contains("from-clipboard"));
    // A selection by dragging, then the middle button pastes it.
    sat.feed_output(SHELL, format!("{CLEAR}sel-text\r\n").as_bytes());
    sat.mouse_drag(SHELL, (0, 0), (7, 0));
    assert_eq!(sat.clipboard_text("primary"), "sel-text");
    sat.mouse_click(SHELL, 0, 5, 2, 1);
    // `cat -v` prints the paste at the cursor, which is on the next row.
    sat.expect_text(SHELL, "sel-text\nsel-text", WAIT);
}

#[test]
fn a_paste_of_20_mib_arrives_completely_without_blocking_the_ui() {
    const SIZE: usize = 20 * 1024 * 1024;
    let sat = Sat::start("c-large");
    sat.expect_text(SHELL, "$", WAIT);
    // `head` ends after exactly SIZE bytes. A terminal in line mode hands
    // out only whole lines (and takes at most 4096 bytes per line): lines of
    // 128 bytes, and SIZE is a multiple of that.
    sat.send_text(
        SHELL,
        &format!("stty -echo; head -c {SIZE} > big.txt; echo done-$(wc -c < big.txt)-end\n"),
    );
    sat.expect_text(SHELL, "stty", WAIT);
    let line = format!("{}\n", "z".repeat(127));
    let text = line.repeat(SIZE / line.len());
    sat.set_clipboard_text("clipboard", &text);
    drop(text);
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    // While the paste drains, the main loop answers calls quickly.
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    let needle = format!("done-{SIZE}-end");
    loop {
        let t = Instant::now();
        let _ = sat.window_title();
        let screen = sat.screen_text(SHELL);
        slowest = slowest.max(t.elapsed());
        if screen.contains(&needle) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "the paste did not arrive; screen:\n{screen}\nlog:\n{}",
            sat.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        // Typical: well under 100 ms. The limit leaves room for a loaded
        // machine (the full test suite runs in parallel).
        slowest < Duration::from_secs(3),
        "the UI was blocked for {slowest:?}"
    );
}

#[test]
fn osc_52_write_sets_the_clipboards() {
    let sat = Sat::start_showing("c-osc52", "");
    let write = |target: &str, text: &str| {
        let seq = format!("\x1b]52;{target};{}\x07", base64(text.as_bytes()));
        sat.feed_output(SHELL, seq.as_bytes());
    };
    write("c", "from the program");
    assert_eq!(sat.clipboard_text("clipboard"), "from the program");
    write("p", "primary text");
    assert_eq!(sat.clipboard_text("primary"), "primary text");
    assert_eq!(sat.clipboard_text("clipboard"), "from the program");
    // `s` is the selection: the primary selection here. Not ASCII.
    write("s", "čćšđž ✓");
    assert_eq!(sat.clipboard_text("primary"), "čćšđž ✓");
    // Too large (over 1 MiB), bad base64 and an empty text change nothing.
    let big = "x".repeat(1024 * 1024 + 1);
    write("c", &big);
    sat.feed_output(SHELL, b"\x1b]52;c;!!!\x07\x1b]52;c;\x07\x1b]52;;\x07");
    assert_eq!(sat.clipboard_text("clipboard"), "from the program");
}

#[test]
fn osc_52_read_gets_no_clipboard_content() {
    let sat = Sat::start_cat_cleared("c-osc52-read");
    let secret = "SECRET-CLIPBOARD-VALUE";
    sat.set_clipboard_text("clipboard", secret);
    sat.set_clipboard_text("primary", secret);
    // Reads of the clipboard and of the primary selection. The answers go
    // to the program (`cat -v` shows them), before the marker that follows.
    sat.feed_output(SHELL, b"\x1b]52;c;?\x07\x1b]52;p;?\x1b\\\x1b]52;;?\x07");
    sat.send_text(SHELL, "|marker|");
    sat.expect_text(SHELL, "|marker|", WAIT);
    let text = sat.screen_text(SHELL);
    assert!(!text.contains(secret), "{text}");
    assert!(!text.contains(&base64(secret.as_bytes())), "{text}");
    // The program got an empty clipboard (`cat -v` prints BEL as ^G).
    assert!(text.contains("^[]52;c;^G"), "{text}");
    assert!(!text.contains("SECRET"), "{text}");
    // The clipboards did not change.
    assert_eq!(sat.clipboard_text("clipboard"), secret);
}

/// Selects "world" on the first row of `TEXT`.
fn select_world(sat: &Sat) {
    sat.mouse_drag(SHELL, (6, 0), (10, 0));
    assert_eq!(sat.selection_text(SHELL), "world");
}

#[test]
fn typing_clears_the_selection_but_not_the_primary_selection() {
    let sat = Sat::start_showing("c-type-clears", TEXT);
    select_world(&sat);
    sat.send_keys(SHELL, &["a"]);
    assert_eq!(sat.selection_text(SHELL), "");
    // The highlight went; PRIMARY and CLIPBOARD are as they were.
    assert_eq!(sat.clipboard_text("primary"), "world");
    assert_eq!(sat.clipboard_text("clipboard"), "");
    // Committed text counts as typing too.
    select_world(&sat);
    sat.send_text(SHELL, "b");
    assert_eq!(sat.selection_text(SHELL), "");
}

#[test]
fn keys_that_send_nothing_and_shortcuts_keep_the_selection() {
    let sat = Sat::start_showing("c-keep-keys", TEXT);
    select_world(&sat);
    // A modifier alone, the copy shortcut, scrolling and font size keys.
    sat.send_keys(SHELL, &["Shift_L"]);
    assert_eq!(sat.selection_text(SHELL), "world");
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    assert_eq!(sat.selection_text(SHELL), "world");
    assert_eq!(sat.clipboard_text("clipboard"), "world");
    sat.send_keys(SHELL, &["<Shift>Page_Up"]);
    assert_eq!(sat.selection_text(SHELL), "world");
    sat.send_keys(SHELL, &["<Control>plus"]);
    sat.send_keys(SHELL, &["<Control>0"]);
    assert_eq!(sat.selection_text(SHELL), "world");
}

#[test]
fn output_elsewhere_keeps_the_selection() {
    let sat = Sat::start_showing("c-keep-output", TEXT);
    select_world(&sat);
    // Another row, and the cursor moves around.
    sat.feed_output(SHELL, b"\x1b[10;1Hbelow\x1b[4;1H");
    assert_eq!(sat.selection_text(SHELL), "world");
    // The same row, outside the selected cells.
    sat.feed_output(SHELL, b"\x1b[1;1HHELLO\x1b[1;40Hend");
    assert_eq!(sat.selection_text(SHELL), "world");
}

#[test]
fn output_that_overwrites_selected_cells_clears_the_selection() {
    let sat = Sat::start_showing("c-output-clears", TEXT);
    select_world(&sat);
    sat.feed_output(SHELL, b"\x1b[1;9HXY");
    assert_eq!(sat.selection_text(SHELL), "");
    assert_eq!(sat.clipboard_text("primary"), "world");
}

#[test]
fn a_paste_clears_the_selection() {
    let sat = Sat::start_cat_cleared("c-paste-clears");
    sat.feed_output(SHELL, format!("{CLEAR}sel-text\r\n").as_bytes());
    sat.mouse_drag(SHELL, (0, 0), (7, 0));
    assert_eq!(sat.selection_text(SHELL), "sel-text");
    sat.set_clipboard_text("clipboard", "from-clipboard");
    sat.send_keys(SHELL, &["<Control><Shift>v"]);
    // The paste is asynchronous: wait for what `cat` printed.
    sat.expect_text(SHELL, "from-clipboard", WAIT);
    assert_eq!(sat.selection_text(SHELL), "");
    // The middle button too.
    sat.feed_output(SHELL, format!("{CLEAR}sel-text\r\n").as_bytes());
    sat.mouse_drag(SHELL, (0, 0), (7, 0));
    assert_eq!(sat.selection_text(SHELL), "sel-text");
    sat.mouse_click(SHELL, 0, 5, 2, 1);
    sat.expect_text(SHELL, "sel-text\nsel-text", WAIT);
    assert_eq!(sat.selection_text(SHELL), "");
}

#[test]
fn golden_selection() {
    let sat = Sat::start("c-golden");
    sat.expect_text(SHELL, "$", WAIT);
    sat.fit_view(SHELL, VIEW, 1, 240);
    sat.feed_output(
        SHELL,
        format!(
            "{CLEAR}The quick brown fox jumps over\r\n\
             the \x1b[31mred\x1b[0m lazy \x1b[7minverse\x1b[0m dog and \x1b[1;42mbold on green\x1b[0m\r\n\
             wide: 日本語 end\r\n\
             last line of text\r\n"
        )
        .as_bytes(),
    );
    // From "brown" over the colored cells to "dog".
    sat.mouse_drag(SHELL, (10, 0), (23, 1));
    golden::check("selection", &sat.screenshot(SHELL, "selection"));
}

/// OSC 52 that writes `text` to `target`.
fn osc_52(target: &str, text: &str) -> Vec<u8> {
    format!("\x1b]52;{target};{}\x07", base64(text.as_bytes())).into_bytes()
}

/// No notification: neither sat's bookkeeping nor a label in the overlay.
fn assert_no_notification(sat: &Sat) {
    assert_eq!(sat.notification(), (String::new(), vec![]));
}

#[test]
fn ctrl_shift_c_shows_the_number_of_characters() {
    let sat = Sat::start_showing("c-notice", "čćš ✓\r\nx\r\nsingle");
    assert_no_notification(&sat);
    // Nothing is selected: no notification.
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    assert_no_notification(&sat);
    // "čćš ✓" is 5 characters, a line break, "x": 7.
    sat.mouse_drag(SHELL, (0, 0), (0, 1));
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    sat.wait_notification("7 characters copied");
    // The text is in the widget tree, under the overlay.
    sat.wait_for(
        "the label in the toast overlay",
        Sat::notification,
        |(_, visible)| visible.iter().any(|t| t == "7 characters copied"),
    );
    // The toast does not take the keyboard focus.
    assert_eq!(sat.focused_widget(), "view-1");
    // One character; the new text replaces the old one.
    sat.mouse_drag(SHELL, (0, 2), (0, 2));
    sat.send_keys(SHELL, &["<Control><Shift>c"]);
    sat.wait_notification("1 character copied");
    sat.wait_for(
        "the old toast is gone from the tree",
        Sat::notification,
        |(_, visible)| visible.iter().all(|t| t != "7 characters copied"),
    );
    // It goes away by itself.
    sat.wait_notification("");
    sat.wait_for(
        "the toast widget is gone",
        Sat::notification,
        |(_, visible)| visible.is_empty(),
    );
}

#[test]
fn the_primary_selection_and_set_clipboard_text_show_no_notification() {
    let sat = Sat::start_showing("c-notice-none", TEXT);
    sat.mouse_drag(SHELL, (6, 0), (10, 0));
    assert_eq!(sat.clipboard_text("primary"), "world");
    assert_no_notification(&sat);
    sat.set_clipboard_text("clipboard", "from a test");
    assert_eq!(sat.clipboard_text("clipboard"), "from a test");
    assert_no_notification(&sat);
    // OSC 52 to the primary selection and the selection.
    sat.feed_output(SHELL, &osc_52("p", "primary"));
    sat.feed_output(SHELL, &osc_52("s", "selection"));
    assert_eq!(sat.clipboard_text("primary"), "selection");
    assert_no_notification(&sat);
}

#[test]
fn osc_52_to_the_clipboard_shows_the_notification_also_from_a_hidden_shell() {
    let sat = Sat::start_with_shells("c-notice-osc", 1, 1);
    sat.feed_output(SHELL, &osc_52("c", "čćšđž ✓"));
    sat.wait_notification("7 characters copied");
    // Shell 2 is not shown.
    sat.feed_output(2, &osc_52("c", "x"));
    sat.wait_notification("1 character copied");
    assert_eq!(sat.clipboard_text("clipboard"), "x");
    sat.feed_output(2, &osc_52("c", "hidden shell"));
    sat.wait_notification("12 characters copied");
    // Bad input and an empty text: no new notification.
    sat.feed_output(2, b"\x1b]52;c;!!!\x07\x1b]52;c;\x07");
    assert_eq!(sat.notification().0, "12 characters copied");
}

#[test]
fn an_osc_52_flood_leaves_one_notification_and_sat_responsive() {
    let sat = Sat::start_showing("c-notice-flood", "");
    let mut flood = Vec::new();
    for i in 0..3000 {
        flood.extend(osc_52("c", &format!("flood write number {i}")));
    }
    sat.feed_output(SHELL, &flood);
    // The last write is the one that shows.
    let text = format!("{} characters copied", "flood write number 2999".len());
    sat.wait_notification(&text);
    assert_eq!(sat.clipboard_text("clipboard"), "flood write number 2999");
    let (_, visible) = sat.notification();
    assert!(visible.len() <= 2, "{visible:?}");
    assert_eq!(sat.focused_widget(), "view-1");
}
