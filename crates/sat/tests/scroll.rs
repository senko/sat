//! Scrollback tests (M1 item 6): the wheel and the touchpad (`Scroll`),
//! Shift+PageUp and Shift+PageDown, the return to the bottom on input, the
//! size of the scrollback, and the alternate screen. The tests look at the
//! viewport through `ScreenText` and `ScrollPosition` (ADR 0009).
//!
//! Output that the tests print is `seq`: one number per line, so that the
//! first and last number on the screen say what the viewport shows.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use std::time::Duration;

use support::{Sat, golden};

/// Time that the shell may take to show something.
const WAIT: Duration = Duration::from_secs(30);

const SHELL: u64 = 1;

/// Clears the screen; the cursor goes home.
const CLEAR: &str = "\x1b[2J\x1b[H";

/// Starts sat and prints the numbers 1 to `last`.
fn start_with_numbers(name: &str, last: u32) -> Sat {
    let sat = Sat::start(name);
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, &format!("seq 1 {last}\n"));
    sat.expect_text(SHELL, &format!("\n{last}\n"), WAIT);
    sat
}

/// The numbers on lines of the screen that hold only a number.
fn numbers(sat: &Sat) -> Vec<u32> {
    sat.screen_text(SHELL)
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect()
}

/// True when the viewport shows the bottom.
fn at_bottom(sat: &Sat) -> bool {
    let (offset, total, visible) = sat.scroll_position(SHELL);
    offset + visible >= total
}

/// Replaces the shell with `cat -v`, which prints every byte it gets in a
/// readable form, then clears the screen. `prefix` is a command line
/// before that.
fn start_cat(sat: &Sat, prefix: &str) {
    sat.send_text(
        SHELL,
        &format!("{prefix}stty -icanon -echo -icrnl -isig; echo ready-$((40+2)); exec cat -vT\n"),
    );
    sat.expect_text(SHELL, "ready-42", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
}

#[test]
fn wheel_scrolls_the_scrollback() {
    let sat = start_with_numbers("s-wheel", 3000);
    assert!(at_bottom(&sat));
    let (offset, total, visible) = sat.scroll_position(SHELL);
    assert!(total > 3000 && visible > 10, "{total} {visible}");
    let bottom = numbers(&sat);
    assert_eq!(bottom.last(), Some(&3000));

    // One wheel step is 3 rows.
    sat.scroll(SHELL, -1.0);
    assert_eq!(sat.scroll_position(SHELL), (offset - 3, total, visible));
    sat.scroll(SHELL, -4.0);
    let up = numbers(&sat);
    assert!(!up.contains(&3000), "the last number is still visible");
    assert!(up.first() < bottom.first(), "{up:?} {bottom:?}");
    assert!(!at_bottom(&sat));

    sat.scroll(SHELL, 10.0);
    assert!(at_bottom(&sat));
    assert_eq!(numbers(&sat), bottom);
}

#[test]
fn touchpad_fractions_accumulate_and_reversal_resets() {
    let sat = start_with_numbers("s-smooth", 500);
    let (bottom, ..) = sat.scroll_position(SHELL);
    // 0.3 step = 0.9 rows: nothing moves yet; the next event passes 1 row.
    sat.scroll(SHELL, -0.3);
    assert_eq!(sat.scroll_position(SHELL).0, bottom);
    sat.scroll(SHELL, -0.3);
    assert_eq!(sat.scroll_position(SHELL).0, bottom - 1);
    // The remainder is 0.8 rows. A reversal drops it.
    sat.scroll(SHELL, 0.1);
    assert_eq!(sat.scroll_position(SHELL).0, bottom - 1);
    sat.scroll(SHELL, 0.4);
    assert_eq!(sat.scroll_position(SHELL).0, bottom);
}

#[test]
fn shift_page_keys_scroll_one_page() {
    let sat = start_with_numbers("s-pages", 3000);
    let (bottom, total, visible) = sat.scroll_position(SHELL);
    sat.send_keys(SHELL, &["<Shift>Page_Up"]);
    assert_eq!(
        sat.scroll_position(SHELL),
        (bottom - visible, total, visible)
    );
    sat.send_keys(SHELL, &["<Shift>Page_Up"]);
    assert_eq!(
        sat.scroll_position(SHELL),
        (bottom - 2 * visible, total, visible)
    );
    sat.send_keys(SHELL, &["<Shift>Page_Down", "<Shift>Page_Down"]);
    assert_eq!(sat.scroll_position(SHELL), (bottom, total, visible));
    // At the bottom, Shift+PageDown does nothing.
    sat.send_keys(SHELL, &["<Shift>Page_Down"]);
    assert_eq!(sat.scroll_position(SHELL), (bottom, total, visible));
}

#[test]
fn typing_returns_to_the_bottom() {
    let sat = start_with_numbers("s-type", 3000);
    let senders: [fn(&Sat); 4] = [
        |sat| sat.send_keys(SHELL, &["a"]),
        |sat| sat.send_text(SHELL, "b"),
        |sat| sat.send_keys(SHELL, &["Return"]),
        |sat| sat.send_keys(SHELL, &["<Control>a"]),
    ];
    for send in senders {
        sat.scroll(SHELL, -20.0);
        assert!(!at_bottom(&sat));
        send(&sat);
        assert!(at_bottom(&sat));
    }
}

#[test]
fn page_keys_without_shift_go_to_the_program() {
    let sat = Sat::start("s-plainpg");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, "seq 1 300\n");
    sat.expect_text(SHELL, "\n300\n", WAIT);
    start_cat(&sat, "");
    let position = sat.scroll_position(SHELL);
    sat.send_keys(SHELL, &["bar", "Page_Up", "Page_Down", "bar"]);
    sat.expect_text(SHELL, "|^[[5~^[[6~|", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.send_keys(SHELL, &["bar", "<Control>Page_Up", "<Alt>Page_Down", "bar"]);
    sat.expect_text(SHELL, "|^[[5;5~^[[6;3~|", WAIT);
    assert_eq!(sat.scroll_position(SHELL), position);
    assert!(at_bottom(&sat));
}

#[test]
fn a_modifier_alone_does_not_scroll_to_the_bottom() {
    let sat = start_with_numbers("s-mod", 3000);
    sat.scroll(SHELL, -20.0);
    let position = sat.scroll_position(SHELL);
    sat.send_keys(SHELL, &["Shift_L", "Control_L"]);
    assert_eq!(sat.scroll_position(SHELL), position);
}

#[test]
fn the_scrollback_holds_at_least_10000_lines() {
    let sat = start_with_numbers("s-limit", 12_000);
    let (_, total, visible) = sat.scroll_position(SHELL);
    assert!(total >= 10_000 + visible, "{total} rows, {visible} visible");
    // 5000 wheel steps are 15000 rows: the top.
    sat.scroll(SHELL, -5000.0);
    let (offset, ..) = sat.scroll_position(SHELL);
    assert_eq!(offset, 0);
    let first = *numbers(&sat).first().expect("numbers on the screen");
    assert!(first <= 2001, "the oldest line is {first}");
}

#[test]
fn the_wheel_sends_arrow_keys_in_the_alternate_screen() {
    let sat = Sat::start("s-alt");
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, "seq 1 300\n");
    sat.expect_text(SHELL, "\n300\n", WAIT);
    start_cat(&sat, "printf '\\033[?1049h'; ");
    let position = sat.scroll_position(SHELL);
    assert_eq!(
        position.1, position.2,
        "the alternate screen has no scrollback"
    );

    sat.scroll(SHELL, -2.0);
    sat.expect_text(SHELL, "^[[A^[[A^[[A^[[A^[[A^[[A", WAIT);
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.scroll(SHELL, 1.0);
    sat.expect_text(SHELL, "^[[B^[[B^[[B", WAIT);
    assert_eq!(sat.scroll_position(SHELL), position);

    // Shift+PageUp is a key for the program here.
    sat.feed_output(SHELL, CLEAR.as_bytes());
    sat.send_keys(SHELL, &["bar", "<Shift>Page_Up", "bar"]);
    sat.expect_text(SHELL, "|^[[5;2~|", WAIT);
    assert_eq!(sat.scroll_position(SHELL), position);

    // The program turns alternate scroll off: the wheel does nothing.
    sat.feed_output(SHELL, format!("{CLEAR}\x1b[?1007l").as_bytes());
    sat.scroll(SHELL, -3.0);
    sat.send_text(SHELL, "z");
    sat.expect_text(SHELL, "z", WAIT);
    assert_eq!(sat.screen_text(SHELL).trim(), "z");
}

#[test]
fn application_cursor_keys_apply_to_the_wheel() {
    let sat = Sat::start("s-alt-app");
    sat.expect_text(SHELL, "$", WAIT);
    start_cat(&sat, "printf '\\033[?1049h\\033[?1h'; ");
    sat.scroll(SHELL, -1.0);
    sat.expect_text(SHELL, "^[OA^[OA^[OA", WAIT);
}

#[test]
fn output_keeps_the_viewport_where_the_user_reads() {
    let sat = start_with_numbers("s-output", 3000);
    sat.scroll(SHELL, -30.0);
    let text = sat.screen_text(SHELL);
    let position = sat.scroll_position(SHELL);
    assert!(!at_bottom(&sat));
    // Output as if the shell wrote it (a command would first scroll to the
    // bottom, because typing does).
    let more = (3001..3101).fold(String::new(), |s, n| s + &format!("{n}\r\n"));
    sat.feed_output(SHELL, more.as_bytes());
    let after = sat.scroll_position(SHELL);
    assert_eq!(sat.screen_text(SHELL), text, "the viewport moved");
    assert_eq!(after.0, position.0, "the offset changed");
    assert_eq!(after.1, position.1 + 100, "the total did not grow");
    sat.scroll(SHELL, 1000.0);
    assert!(at_bottom(&sat));
    assert_eq!(numbers(&sat).last(), Some(&3100));
}

#[test]
fn the_view_redraws_after_scrolling() {
    let sat = start_with_numbers("s-draw", 3000);
    sat.feed_output(SHELL, b"\x1b[?25l");
    let pixels = |name: &str| golden::load_rgba(&sat.screenshot(SHELL, name)).2;
    let bottom = pixels("bottom");
    sat.scroll(SHELL, -10.0);
    let up = pixels("up");
    assert!(
        golden::differing_pixels(&bottom, &up) > 100,
        "the view did not change after scrolling up"
    );
    sat.scroll(SHELL, 10.0);
    let back = pixels("back");
    // The rows came from the row cache or were read again: the same image.
    assert_eq!(golden::differing_pixels(&bottom, &back), 0);
}

#[test]
fn scroll_rejects_hostile_arguments() {
    let sat = Sat::start("s-hostile");
    sat.expect_text(SHELL, "$", WAIT);
    for dy in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -20_000.0] {
        assert!(sat.try_scroll(SHELL, dy).is_err(), "{dy}");
    }
    assert!(sat.try_scroll(99, 1.0).is_err());
    sat.scroll(SHELL, 0.0);
    sat.scroll(SHELL, -10_000.0);
    sat.scroll(SHELL, 10_000.0);
    assert!(at_bottom(&sat));
}

/// `scrollback-lines = 100` in the config file limits the scrollback: after
/// 600 lines the history holds far fewer than 600 rows (libghostty-vt limits
/// by bytes, so it may keep somewhat more than 100), but at least 100. A
/// default sat keeps all of them (`the_scrollback_holds_at_least_10000_lines`).
#[test]
fn scrollback_lines_from_the_config_file_limits_the_history() {
    let sat = Sat::start_with_config(
        "scroll-cfg",
        &[],
        "font-family = DejaVu Sans Mono\nfont-size = 11\nscrollback-lines = 100\n",
    );
    sat.expect_text(SHELL, "$", WAIT);
    sat.send_text(SHELL, "seq 1 600\n");
    sat.expect_text(SHELL, "\n600\n", WAIT);
    let (_, total, visible) = sat.scroll_position(SHELL);
    let history = total - visible;
    assert!(
        (100..300).contains(&history),
        "history {history} rows (total {total}, visible {visible})"
    );
}
