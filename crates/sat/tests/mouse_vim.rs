//! vim with the mouse on (M4 works item 8; ADR 0018): clicks, drags and
//! the wheel reach vim through the GUI, with real pointer events
//! (`support::xtest`). The test starts `vim -u NONE -N` with `mouse=a` on
//! a file of numbered lines and reads vim's screen. It is skipped, with a
//! message, when vim is not installed or has no SGR mouse support. The
//! wheel check assumes vim's default `mousescroll` (3 lines per step).

mod support;

use std::{fmt::Write as _, path::Path};

use support::{
    SHELL, Sat, WAIT,
    xtest::{self, Xtest},
};

/// The vim that the test runs.
const VIM: &str = "/usr/bin/vim";

/// True when the vim at [`VIM`] has SGR mouse support (`+mouse_sgr` in
/// `vim --version`); `vim.tiny` and builds without the mouse do not.
fn vim_has_sgr_mouse() -> bool {
    std::process::Command::new(VIM)
        .arg("--version")
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("+mouse_sgr"))
}

/// The first row of the screen of shell 1.
fn first_row(sat: &Sat) -> String {
    let text = sat.screen_text(SHELL);
    text.lines().next().unwrap_or_default().to_owned()
}

/// Types `keys` into vim and waits until the screen contains `want`.
fn vim_keys(sat: &Sat, keys: &str, want: &str) {
    sat.send_text(SHELL, keys);
    sat.expect_text(SHELL, want, WAIT);
}

#[test]
fn vim_gets_clicks_drags_and_the_wheel() {
    if !Path::new(VIM).exists() {
        eprintln!("skipped: {VIM} is not installed");
        return;
    }
    if !vim_has_sgr_mouse() {
        eprintln!("skipped: {VIM} has no SGR mouse support (+mouse_sgr)");
        return;
    }
    let sat = Sat::start_at_prompt("m-vim");
    let mut lines = String::new();
    for i in 1..=200 {
        writeln!(lines, "line {i}").expect("write to a String");
    }
    let file = sat.home().join("lines.txt");
    std::fs::write(&file, lines).expect("write the file for vim");
    // `ttimeoutlen`: an Escape that ends Insert mode takes effect at once.
    sat.send_text(
        SHELL,
        &format!(
            "{VIM} -u NONE -N -c 'set mouse=a ttimeout ttimeoutlen=20' {}\n",
            file.display()
        ),
    );
    sat.expect_text(SHELL, "200L", WAIT);
    // vim has the mouse: the pointer is an arrow.
    sat.wait_for(
        "vim to take the mouse",
        |sat| sat.pointer_shape(SHELL),
        |shape| shape == "default",
    );
    // vim uses the SGR format (the `XM` entry of xterm-ghostty, ADR 0007).
    vim_keys(&sat, ":set ttymouse?\r", "ttymouse=sgr");

    let x = Xtest::connect(&sat);
    let cells = sat.cells(SHELL);
    // A click moves the cursor: "line 5" (row 4), column 2.
    x.click(cells.center(2, 4));
    vim_keys(&sat, "iX\x1b", "liXne 5");

    // A drag makes a visual selection: "ine" of "line 3" (row 2).
    x.drag(cells.center(1, 2), cells.center(3, 2));
    x.release(xtest::LEFT);
    sat.expect_text(SHELL, "-- VISUAL --", WAIT);
    vim_keys(&sat, "y:echo 'reg=' . @\"\r", "reg=ine");

    // The wheel scrolls (three lines per step).
    x.move_to(cells.center(5, 5));
    x.wheel(xtest::WHEEL_DOWN, 1);
    sat.wait_for("vim to scroll down", first_row, |row| row == "line 4");
    x.wheel(xtest::WHEEL_UP, 1);
    sat.wait_for("vim to scroll up", first_row, |row| row == "line 1");

    // After vim, the mouse is sat's again.
    sat.send_text(SHELL, ":q!\r");
    sat.wait_for(
        "the mouse back with sat",
        |sat| sat.pointer_shape(SHELL),
        |shape| shape == "text",
    );
}
