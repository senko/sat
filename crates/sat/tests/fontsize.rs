//! Font size shortcut tests (works item 7): Ctrl+= / Ctrl++ / Ctrl+- /
//! Ctrl+0 change the font size of the terminal that has the focus, the
//! cell size and the grid follow, the window keeps its size, and the
//! program never sees these keys. Keys go through `SendKeys`, so they use
//! the same `input::intercept` as the keyboard.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use std::time::{Duration, Instant};

use support::Sat;

/// Time that the shell or a resize may take.
const WAIT: Duration = Duration::from_secs(30);

const SHELL: u64 = 1;

/// The configured size of the test harness (`TEST_CONFIG`).
const BASE_PT: f64 = 11.0;

type Geometry = (u32, u32, u32, u32);

/// The grid that fits into the view (as in resize.rs).
fn expected_grid(g: Geometry) -> (u16, u16) {
    let (cw, ch, w, h) = g;
    let fit = |px: u32, cell: u32, max: u32| (px / cell.max(1)).clamp(1, max) as u16;
    (fit(w, cw, 1000), fit(h, ch, 500))
}

/// Waits until the font size is `pt`, the grid matches the geometry, and
/// both stay the same in two reads in a row. Returns the grid and the
/// geometry.
fn settle(sat: &Sat, pt: f64) -> ((u16, u16), Geometry) {
    let deadline = Instant::now() + WAIT;
    let mut last = None;
    loop {
        let size = sat.font_size(SHELL);
        let g = sat.view_geometry(SHELL);
        let grid = sat.grid_size(SHELL);
        let now = (grid, g);
        if (size - pt).abs() < 1e-6 && grid == expected_grid(g) && last == Some(now) {
            return now;
        }
        assert!(
            Instant::now() < deadline,
            "no settled size {pt} pt within {WAIT:?}: size {size}, grid {grid:?}, geometry {g:?}\nlog:\n{}",
            sat.log()
        );
        last = Some(now);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn start(name: &str) -> Sat {
    let sat = Sat::start(name);
    sat.expect_text(SHELL, "$", WAIT);
    sat
}

/// Asks bash for the size that it sees and waits for the answer.
fn expect_tput(sat: &Sat, grid: (u16, u16), tag: &str) {
    sat.send_text(SHELL, &format!("echo {tag}=$(tput cols)x$(tput lines)\n"));
    sat.expect_text(SHELL, &format!("{tag}={}x{}", grid.0, grid.1), WAIT);
}

#[test]
fn keys_change_the_size_and_reset_restores_it() {
    let sat = start("fs-steps");
    let (grid0, g0) = settle(&sat, BASE_PT);
    let window = sat.window_size();

    sat.send_keys(SHELL, &["<Control>equal"]);
    let (grid1, g1) = settle(&sat, BASE_PT + 1.0);
    assert!(g1.0 > g0.0 && g1.1 > g0.1, "cells grow: {g0:?} {g1:?}");
    assert!(
        grid1.0 < grid0.0 && grid1.1 < grid0.1,
        "{grid0:?} {grid1:?}"
    );
    assert_eq!((g1.2, g1.3), (g0.2, g0.3), "the view size stays");
    assert_eq!(sat.window_size(), window, "the window size stays");
    expect_tput(&sat, grid1, "a1");

    // Ctrl+plus (Shift+= on a US layout) and the keypad keys.
    sat.send_keys(SHELL, &["<Control>plus"]);
    settle(&sat, BASE_PT + 2.0);
    sat.send_keys(SHELL, &["<Control>KP_Add"]);
    settle(&sat, BASE_PT + 3.0);
    sat.send_keys(SHELL, &["<Control><Shift>plus"]);
    settle(&sat, BASE_PT + 4.0);

    sat.send_keys(SHELL, &["<Control>minus"]);
    settle(&sat, BASE_PT + 3.0);
    sat.send_keys(SHELL, &["<Control>KP_Subtract"]);
    let (grid, g) = settle(&sat, BASE_PT + 2.0);
    expect_tput(&sat, grid, "a2");
    assert!(g.0 > g0.0);

    sat.send_keys(SHELL, &["<Control>KP_0"]);
    let (grid, g) = settle(&sat, BASE_PT);
    assert_eq!((grid, g), (grid0, g0));
    sat.send_keys(SHELL, &["<Control>minus", "<Control>minus"]);
    let (grid2, g2) = settle(&sat, BASE_PT - 2.0);
    assert!(g2.0 < g0.0 && grid2.0 > grid0.0, "{g0:?} {g2:?}");
    expect_tput(&sat, grid2, "a3");
    sat.send_keys(SHELL, &["<Control>0"]);
    let (grid, g) = settle(&sat, BASE_PT);
    assert_eq!((grid, g), (grid0, g0));
    expect_tput(&sat, grid0, "a4");
    assert_eq!(sat.window_size(), window);
}

#[test]
fn other_modifiers_do_not_change_the_size() {
    let sat = start("fs-others");
    settle(&sat, BASE_PT);
    // These go to bash (some print characters); none may zoom.
    sat.send_keys(
        SHELL,
        &[
            "equal",
            "plus",
            "minus",
            "<Shift>minus",
            "<Alt>equal",
            "<Alt>minus",
            "<Control><Alt>equal",
            "<Control><Shift>minus",
            "<Control><Shift>0",
        ],
    );
    sat.send_text(SHELL, "\necho done-$((6*7))\n");
    sat.expect_text(SHELL, "done-42", WAIT);
    assert!((sat.font_size(SHELL) - BASE_PT).abs() < 1e-6);
}

#[test]
fn size_stays_in_bounds() {
    let sat = start("fs-bounds");
    let (_, g0) = settle(&sat, BASE_PT);
    let window = sat.window_size();
    // 40 presses down: stops at 1 pt.
    sat.send_keys(SHELL, &["<Control>minus"; 40]);
    let (grid, g) = settle(&sat, 1.0);
    assert!(g.0 >= 1 && g.1 >= 1 && g.0 < g0.0, "{g:?}");
    assert!(grid.0 >= 1 && grid.1 >= 1);
    sat.send_keys(SHELL, &["<Control>minus"]);
    settle(&sat, 1.0);
    // 250 presses up: stops at 200 pt.
    sat.send_keys(SHELL, &["<Control>equal"; 250]);
    let (grid, g) = settle(&sat, 200.0);
    assert!(g.0 > g0.0 * 10, "{g:?}");
    assert!(grid.0 >= 1 && grid.1 >= 1);
    sat.send_keys(SHELL, &["<Control>equal"]);
    settle(&sat, 200.0);
    assert_eq!(sat.window_size(), window);
    // Back to the start; the shell still works.
    sat.send_keys(SHELL, &["<Control>0"]);
    let (grid, g) = settle(&sat, BASE_PT);
    assert_eq!(g, g0);
    sat.send_text(SHELL, "echo alive-$((6*7))\n");
    sat.expect_text(SHELL, "alive-42", WAIT);
    expect_tput(&sat, grid, "b1");
}

#[test]
fn the_keys_do_not_reach_the_program() {
    let sat = start("fs-swallow");
    sat.send_text(
        SHELL,
        "stty -icanon -echo -icrnl -isig; echo ready-$((40+2)); exec cat -vT\n",
    );
    sat.expect_text(SHELL, "ready-42", WAIT);
    sat.feed_output(SHELL, b"\x1b[2J\x1b[H");
    sat.send_keys(
        SHELL,
        &[
            "bar",
            "<Control>equal",
            "<Control>plus",
            "<Control>minus",
            "<Control>0",
            "<Control>KP_Add",
            "<Control>KP_Subtract",
            "<Control>KP_0",
            "bar",
        ],
    );
    sat.expect_text(SHELL, "||", WAIT);
    settle(&sat, BASE_PT);
    // Keys that are not font size keys still arrive.
    sat.feed_output(SHELL, b"\x1b[2J\x1b[H");
    sat.send_keys(SHELL, &["bar", "<Control>a", "equal", "bar"]);
    sat.expect_text(SHELL, "|^A=|", WAIT);
}

#[test]
fn zoom_works_in_the_alternate_screen() {
    let sat = start("fs-alt");
    let (_, g0) = settle(&sat, BASE_PT);
    sat.feed_output(SHELL, b"\x1b[?1049h");
    sat.send_keys(SHELL, &["<Control>equal"]);
    let (_, g1) = settle(&sat, BASE_PT + 1.0);
    assert!(g1.0 > g0.0);
}
