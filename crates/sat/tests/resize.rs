//! Resize tests (works item 6): the grid follows the size of the terminal
//! view, when the window size or the sidebar width changes. Without a
//! window manager, the tests change the size through the automation
//! interface (`SetSidebarWidth`, `SetWindowSize`; ADR 0009).
//!
//! Every wait is on a condition with a deadline: the tests poll the state
//! that sat reports until it matches what the cell size and the view size
//! demand.

#[allow(
    dead_code,
    reason = "the harness is shared by several test binaries; each uses a part"
)]
mod support;

use support::{
    CLEAR, Geometry, SHELL, Sat, WAIT, expect_tput, expected_grid, golden, settle as settle_with,
};

/// The initial width of the sidebar (`SIDEBAR_WIDTH` in main.rs).
const SIDEBAR: i32 = 240;

/// Waits until the view geometry satisfies `want` and the grid is settled
/// (see `support::settle`).
fn settle(sat: &Sat, want: impl Fn(Geometry) -> bool) -> ((u16, u16), Geometry) {
    settle_with(sat, |_, g| want(g))
}

/// Starts sat and waits for the prompt and the first layout.
fn start(name: &str) -> (Sat, (u16, u16), Geometry) {
    let sat = Sat::start_at_prompt(name);
    let (grid, g) = settle(&sat, |g| g.2 > 0 && g.3 > 0);
    (sat, grid, g)
}

#[test]
fn first_layout_gives_the_default_grid() {
    let (sat, grid, g) = start("default");
    assert_eq!(grid, expected_grid(g));
    // The window asks for 100 x 30 cells, plus the header bar and frame.
    assert!(grid.0 >= 98 && grid.0 <= 102, "columns: {grid:?}");
    assert!(grid.1 >= 28 && grid.1 <= 32, "rows: {grid:?}");
    expect_tput(&sat, grid, "t0");
}

#[test]
fn wider_sidebar_gives_fewer_columns() {
    let (sat, grid, g) = start("sidebar");
    sat.set_sidebar_width(SIDEBAR + 200);
    let ((cols, rows), g2) = settle(&sat, |g2| g2.2 < g.2);
    // The GUI tests run at scale 1: 200 logical pixels are 200 pixels.
    assert_eq!(g.2 - g2.2, 200);
    assert!(cols < grid.0, "{cols} columns after {}", grid.0);
    assert_eq!(rows, grid.1, "the height does not change");
    expect_tput(&sat, (cols, rows), "t1");
    // Narrower again: the columns come back.
    sat.set_sidebar_width(SIDEBAR);
    let (back, _) = settle(&sat, |g3| g3.2 == g.2);
    assert_eq!(back, grid);
}

#[test]
fn window_size_changes_the_grid() {
    let (sat, grid, g) = start("window");
    sat.set_window_size(1500, 900);
    let ((cols, rows), g2) = settle(&sat, |g2| g2.2 > g.2 && g2.3 > g.3);
    assert!(cols > grid.0 && rows > grid.1, "{cols}x{rows}");
    // The view is the window minus the sidebar and the header bar.
    assert!(g2.2 > 1100 && g2.3 > 800, "{g2:?}");
    expect_tput(&sat, (cols, rows), "t2");
    sat.set_window_size(700, 400);
    let ((cols, rows), _) = settle(&sat, |g3| g3.2 < g2.2 && g3.3 < g2.3);
    assert!(cols < 60 && rows < 20, "{cols}x{rows}");
    expect_tput(&sat, (cols, rows), "t3");
}

#[test]
fn long_line_reflows_when_narrowed_and_widened() {
    let (sat, _, g) = start("reflow");
    // A wide window first: the line of 150 `x` fits on one row.
    sat.set_window_size(1850, 800);
    let ((wide, _), g_wide) = settle(&sat, |g2| g2.2 > g.2);
    assert!(wide >= 160, "{wide} columns");
    sat.send_text(
        SHELL,
        "printf 'x%.0s' $(seq 150); printf '<END%s>\\n' $((1+2))\n",
    );
    sat.expect_text(SHELL, "<END3>", WAIT);
    let text = sat.screen_text(SHELL);
    assert!(
        text.lines().any(|l| l.starts_with(&"x".repeat(150))),
        "one line of 150 x expected:\n{text}"
    );
    // Narrow: the line wraps at the new width. (The sidebar is at most
    // 600 px wide, so the window narrows.)
    sat.set_window_size(900, 800);
    let ((narrow, _), _) = settle(&sat, |g2| g2.2 < g_wide.2);
    assert!(narrow < 100, "{narrow} columns");
    let text = sat.screen_text(SHELL);
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with('x')).collect();
    assert!(rows.len() >= 2, "the line should wrap:\n{text}");
    assert!(
        rows.iter().all(|r| r.len() <= usize::from(narrow) + 6),
        "no row is wider than {narrow} columns:\n{text}"
    );
    // The text is intact: all x are there, the marker is there.
    let total: usize = text.chars().filter(|&c| c == 'x').count();
    assert!(total >= 150, "{total} x on the screen:\n{text}");
    assert!(text.contains("<END3>"), "{text}");
    // Wide again: the line joins.
    sat.set_window_size(1850, 800);
    settle(&sat, |g2| g2.2 == g_wide.2);
    let text = sat.screen_text(SHELL);
    assert!(
        text.lines().any(|l| l.starts_with(&"x".repeat(150))),
        "the line should join again:\n{text}"
    );
}

#[test]
fn no_stale_content_after_shrink_and_grow() {
    let (sat, _, _) = start("stale");
    // A small grid first, filled with red (cell background, not the
    // default background).
    sat.set_sidebar_width(SIDEBAR + 500);
    let (small, g_small) = settle(&sat, |g| g.2 > 0);
    // The alternate screen does not reflow: a shrink cuts, a grow adds blanks.
    sat.feed_output(
        SHELL,
        format!("\x1b[?1049h{CLEAR}\x1b[41m\x1b[2J\x1b[0m").as_bytes(),
    );
    // Grow: the new columns are blank (default background).
    sat.set_sidebar_width(SIDEBAR);
    let (big, g_big) = settle(&sat, |g| g.2 > g_small.2);
    assert!(big.0 > small.0);
    let shot = sat.screenshot(SHELL, "grown");
    let (w, h, px) = golden::load_rgba(&shot);
    assert_eq!((w as u32, h as u32), (g_big.2, g_big.3));
    let (cw, ch) = (g_big.0 as usize, g_big.1 as usize);
    // Row 0 holds the prompt (bash redraws it after a resize): sample row 3.
    let row3 = ch * 3 + 2;
    let red = golden::pixel(&px, w, 2, row3);
    let blank_col = usize::from(small.0) * cw + 3;
    let background = golden::pixel(&px, w, blank_col, row3);
    assert_ne!(red, background, "the test needs two different colors");
    assert_eq!(golden::pixel(&px, w, blank_col, h - 3), background);
    assert_eq!(
        golden::pixel(&px, w, usize::from(small.0) * cw - 2, row3),
        red
    );
    // Shrink: red inside the grid, only background in the leftover pixels
    // at the right and at the bottom.
    sat.set_sidebar_width(SIDEBAR + 700);
    let (now, g_now) = settle(&sat, |g| g.2 < g_big.2);
    let shot = sat.screenshot(SHELL, "shrunk");
    let (w, h, px) = golden::load_rgba(&shot);
    assert_eq!((w as u32, h as u32), (g_now.2, g_now.3));
    let grid_w = usize::from(now.0) * cw;
    let grid_h = usize::from(now.1) * ch;
    assert_eq!(golden::pixel(&px, w, grid_w - 2, row3), red);
    for x in grid_w..w {
        for y in [0, h / 2, h - 1] {
            assert_eq!(
                golden::pixel(&px, w, x, y),
                background,
                "stale pixel at {x},{y}"
            );
        }
    }
    for y in grid_h..h {
        for x in [0, w / 2, w - 1] {
            assert_eq!(
                golden::pixel(&px, w, x, y),
                background,
                "stale pixel at {x},{y}"
            );
        }
    }
    // Grow again: the columns that came back are blank, not red.
    sat.set_sidebar_width(SIDEBAR);
    let (again, g_again) = settle(&sat, |g| g.2 == g_big.2);
    assert_eq!(again, big);
    let shot = sat.screenshot(SHELL, "regrown");
    let (w, _, px) = golden::load_rgba(&shot);
    assert_eq!(w as u32, g_again.2);
    assert_eq!(golden::pixel(&px, w, grid_w + 3, row3), background);
    assert_eq!(golden::pixel(&px, w, grid_w - 2, row3), red);
}

#[test]
fn many_quick_resizes_end_in_the_right_size() {
    let (sat, _, g) = start("storm");
    for i in 0..50 {
        sat.set_sidebar_width(if i % 2 == 0 { 200 } else { 600 } + i);
    }
    sat.set_sidebar_width(SIDEBAR + 93);
    let (grid, g2) = settle(&sat, |g2| g2.2 == g.2 - 93);
    assert_eq!(grid, expected_grid(g2));
    sat.send_text(SHELL, "echo ok-$((6*7))\n");
    sat.expect_text(SHELL, "ok-42", WAIT);
    expect_tput(&sat, grid, "t4");
}

#[test]
fn tiny_view_has_at_least_one_cell() {
    let (sat, _, _) = start("tiny");
    // The sidebar is at most 600 px wide: the smallest window (GTK keeps
    // the window at its minimum size) makes the view small.
    sat.set_window_size(1, 1);
    let (grid, _) = settle(&sat, |g| g.2 < 200);
    assert!(grid.0 >= 1 && grid.1 >= 1);
    // The shell stays alive: after the window grows, it answers.
    sat.set_window_size(900, 600);
    let (grid, _) = settle(&sat, |g| g.2 > 200);
    assert!(grid.0 > 1);
    sat.send_text(SHELL, "echo alive-$((3*5))\n");
    sat.expect_text(SHELL, "alive-15", WAIT);
}
