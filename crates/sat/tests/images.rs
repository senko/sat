//! Inline images in the GUI (M9 works list; ADR 0021, addendum "GUI"):
//! real kitty graphics bytes reach the view through the shell (`cat` of
//! the fixtures) or `FeedOutput`, and `Images` (ADR 0009 addendum) reports
//! what the last frame drew: image, layer, z, the destination cut at the
//! grid, and whether a texture was drawn; the number of textures; and
//! whether the animation timer runs. `Images` changes only when the view
//! draws, so a changed list also proves a draw.
//!
//! The pi streams are made by pi's own encoder (`fixtures/pty/README.md`):
//! image 1234 in 20 x 5 cells on the second row, after "before".

mod support;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gtk::glib::prelude::*;

use support::{
    Images, SHELL, Sat, WAIT,
    kitty::{self, BELOW_BACKGROUND_Z},
};

/// A drawn image as the tests compare it: the image ID and the rectangle
/// (x, y, width, height in device pixels).
type Drawn = (u32, (i32, i32, u32, u32));

/// The image ID of pi's image in `pi-image.bin`.
const PI_ID: u32 = 1234;

/// The vim that the alternate screen test runs (as `mouse_vim.rs`).
const VIM: &str = "/usr/bin/vim";

/// `fixtures/pty`, absolute.
fn pty_fixtures() -> PathBuf {
    support::fixtures()
        .join("pty")
        .canonicalize()
        .expect("the fixture directory")
}

/// Starts sat at the prompt and goes to `fixtures/pty` in shell `SHELL`.
fn start_in_fixtures(name: &str) -> Sat {
    let sat = Sat::start_at_prompt(name);
    cd_fixtures(&sat, SHELL);
    sat
}

/// Goes to `fixtures/pty` in shell `id`, through a link `~/fx`, so that
/// the prompt (with the directory) and the command lines stay short.
fn cd_fixtures(sat: &Sat, id: u64) {
    sat.run_marked(
        id,
        &format!("ln -sfn '{}' ~/fx && cd ~/fx", pty_fixtures().display()),
        "cd",
    );
}

/// Clears the screen of shell `id` and `cat`s pi's image: "before" on the
/// first row, the image on rows 1 to 5, "after" on row 6.
fn cat_pi_image(sat: &Sat, id: u64) {
    sat.send_text(id, "clear; cat pi-image.bin\n");
    sat.expect_text(id, "after", WAIT);
}

/// The cell size of the view of shell `id` in device pixels.
fn cell(sat: &Sat, id: u64) -> (u32, u32) {
    let (cw, ch, ..) = sat.view_geometry(id);
    (cw, ch)
}

/// The rectangle of an image of `cols` x `rows` cells whose top-left cell
/// is (`col`, `row`) (the row may be negative), cut at the grid of the
/// view of shell `id`; `None` when nothing of it is on the grid.
fn cut_rect(
    sat: &Sat,
    id: u64,
    (col, row): (i64, i64),
    (cols, rows): (i64, i64),
) -> Option<(i32, i32, u32, u32)> {
    let (cw, ch) = cell(sat, id);
    let (gc, gr) = sat.grid_size(id);
    let (cw, ch) = (i64::from(cw), i64::from(ch));
    let x0 = (col * cw).max(0);
    let y0 = (row * ch).max(0);
    let x1 = ((col + cols) * cw).min(i64::from(gc) * cw);
    let y1 = ((row + rows) * ch).min(i64::from(gr) * ch);
    (x1 > x0 && y1 > y0).then(|| (x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// Waits until the view of shell `id` draws exactly the textured images
/// `want` (id, rect; in any order), and returns the report.
fn expect_drawn(sat: &Sat, id: u64, want: &[Drawn]) -> Images {
    let mut want = want.to_vec();
    want.sort_unstable();
    sat.wait_images(id, &format!("the images {want:?}"), |images| {
        let mut drawn = images.textured();
        drawn.sort_unstable();
        drawn == want
    })
}

/// Waits until the view of shell `id` draws no image and keeps no
/// texture.
fn expect_no_images(sat: &Sat, id: u64) -> Images {
    sat.wait_images(id, "no image and no texture", |images| {
        images.textured().is_empty() && images.textures == 0
    })
}

/// pi's image with its top-left cell on viewport row `row`.
fn pi_at(sat: &Sat, id: u64, row: i64) -> Vec<Drawn> {
    cut_rect(sat, id, (0, row), (20, 5))
        .map(|rect| vec![(PI_ID, rect)])
        .unwrap_or_default()
}

/// The rows above the viewport (`ScrollPosition`'s offset).
fn offset(sat: &Sat) -> i64 {
    i64::try_from(sat.scroll_position(SHELL).0).expect("offset")
}

#[test]
fn b64_matches_known_values() {
    assert_eq!(kitty::b64(b""), "");
    assert_eq!(kitty::b64(b"f"), "Zg==");
    assert_eq!(kitty::b64(b"fo"), "Zm8=");
    assert_eq!(kitty::b64(b"foo"), "Zm9v");
    assert_eq!(kitty::b64(b"foobar"), "Zm9vYmFy");
}

#[test]
fn the_pi_stream_helper_writes_the_bytes_of_pi_encoder() {
    let fixture = std::fs::read(pty_fixtures().join("pi-image.bin")).expect("fixture");
    let png = std::fs::read(pty_fixtures().join("pi-image-a.png")).expect("png");
    let inner = fixture
        .strip_prefix(b"before\r\n")
        .and_then(|f| f.strip_suffix(b"after\r\n"))
        .expect("the fixture is before, the image, after");
    assert!(
        kitty::pi_stream(PI_ID, &png, 20, 5) == inner,
        "the helper differs from pi's encoder"
    );
}

#[test]
fn pi_image_through_the_shell_appears_at_its_cells() {
    let sat = start_in_fixtures("img-pi");
    cat_pi_image(&sat, SHELL);
    // Works item 1: at its place in the output (the row after "before"),
    // scaled to the 20 x 5 cells that pi asks for.
    let images = expect_drawn(&sat, SHELL, &pi_at(&sat, SHELL, 1));
    assert_eq!(images.textures, 1);
    assert_eq!(images.drawn[0].layer, "above-text");
    assert_eq!(images.drawn[0].z, 0);
    assert!(!images.animating, "a still image needs no timer");
}

#[test]
fn pi_scenarios_change_the_drawn_list() {
    let sat = start_in_fixtures("img-pi-steps");
    let (cw, ch) = cell(&sat, SHELL);
    let (cw, ch) = (cw as i32, ch as i32);
    let a = (PI_ID, (0, ch, 20 * cw as u32, 5 * ch as u32));
    let b = (77, (0, 7 * ch, 6 * cw as u32, 3 * ch as u32));
    // Cropped by pi: two of five rows, still on row 1.
    let cropped = (PI_ID, (0, ch, 20 * cw as u32, 2 * ch as u32));
    let stage = |file: &str, tag: &str| {
        sat.run_marked(SHELL, &format!("cat pi-scenario-{file}.bin"), tag);
    };
    stage("1-show", "s1");
    expect_drawn(&sat, SHELL, &[a, b]);
    stage("2-replace", "s2");
    expect_drawn(&sat, SHELL, &[a, b]);
    stage("3-crop", "s3");
    expect_drawn(&sat, SHELL, &[cropped]);
    stage("4-crop-replace", "s4");
    expect_drawn(&sat, SHELL, &[cropped]);
    stage("5-delete-placements", "s5");
    expect_no_images(&sat, SHELL);
    stage("6-delete-image", "s6");
    expect_drawn(&sat, SHELL, &[a]);
    stage("7-delete-all", "s7");
    expect_no_images(&sat, SHELL);
}

#[test]
fn output_moves_the_image_and_the_scrollback_shows_it_again() {
    let sat = start_in_fixtures("img-scroll");
    cat_pi_image(&sat, SHELL);
    expect_drawn(&sat, SHELL, &pi_at(&sat, SHELL, 1));
    let rows = i64::from(sat.grid_size(SHELL).1);
    // Works item 5: output that scrolls a few rows moves the image up; it
    // is cut at the top edge.
    // The markers have no line break after them, so that no scroll
    // follows the marker (docs/testing.md, "Flaky tests").
    let before = offset(&sat);
    sat.run_marked_inline(SHELL, &format!("seq 1 {}", rows - 7), "few");
    let scrolled = offset(&sat) - before;
    assert!((1..=4).contains(&scrolled), "scrolled {scrolled} rows");
    expect_drawn(&sat, SHELL, &pi_at(&sat, SHELL, 1 - scrolled));
    // More output: the image leaves the screen, and its texture goes.
    sat.run_marked_inline(SHELL, &format!("seq 1 {rows}"), "many");
    expect_no_images(&sat, SHELL);
    let bottom = offset(&sat);
    // Shift+PgUp, one page up: the image is back.
    sat.send_keys(SHELL, &["<Shift>Page_Up"]);
    let top = sat.wait_for("the viewport to move up", offset, |o| *o < bottom);
    let want = pi_at(&sat, SHELL, 1 - (top - before));
    assert!(
        !want.is_empty(),
        "one page does not reach the image: offsets {before}, {bottom}, {top}; {rows} rows"
    );
    expect_drawn(&sat, SHELL, &want);
    sat.send_keys(SHELL, &["<Shift>Page_Down"]);
    sat.wait_for("the bottom", offset, |o| *o == bottom);
    expect_no_images(&sat, SHELL);
    // The wheel (3 rows per step), up to the first row of the image.
    let steps = ((bottom - before - 1) as f64 / 3.0).ceil();
    sat.scroll(SHELL, -steps);
    let wheel = sat.wait_for("the wheel scroll", offset, |o| *o < bottom);
    let want = pi_at(&sat, SHELL, 1 - (wheel - before));
    assert!(!want.is_empty(), "the wheel does not reach the image");
    expect_drawn(&sat, SHELL, &want);
}

#[test]
fn font_size_and_resize_keep_the_image_at_its_cell() {
    let sat = start_in_fixtures("img-size");
    cat_pi_image(&sat, SHELL);
    expect_drawn(&sat, SHELL, &pi_at(&sat, SHELL, 1));
    let (cw0, _) = cell(&sat, SHELL);
    // Ctrl+=: larger cells; the image keeps its 20 x 5 cells (works item
    // 5).
    sat.send_keys(SHELL, &["<Control>equal"]);
    support::settle(&sat, |sat, _| (sat.font_size(SHELL) - 12.0).abs() < 1e-6);
    let (cw1, ch1) = cell(&sat, SHELL);
    assert!(cw1 > cw0, "the cells grew");
    expect_drawn(&sat, SHELL, &[(PI_ID, (0, ch1 as i32, 20 * cw1, 5 * ch1))]);
    // A narrower view: fewer columns, the image stays at its cell.
    let (cols, _) = sat.grid_size(SHELL);
    sat.set_sidebar_width(sat.sidebar_width() + 200);
    sat.wait_for(
        "fewer columns",
        |sat| sat.grid_size(SHELL).0,
        |c| *c < cols && *c > 20,
    );
    support::settle(&sat, |_, _| true);
    expect_drawn(&sat, SHELL, &pi_at(&sat, SHELL, 1));
    // Ctrl+0: back to the configured size.
    sat.send_keys(SHELL, &["<Control>0"]);
    support::settle(&sat, |sat, _| (sat.font_size(SHELL) - 11.0).abs() < 1e-6);
    expect_drawn(&sat, SHELL, &pi_at(&sat, SHELL, 1));
}

#[test]
fn a_full_screen_program_hides_the_shells_images_until_it_ends() {
    if !Path::new(VIM).exists() {
        eprintln!("skipped: {VIM} is not installed");
        return;
    }
    let sat = start_in_fixtures("img-alt");
    cat_pi_image(&sat, SHELL);
    let want = pi_at(&sat, SHELL, 1);
    expect_drawn(&sat, SHELL, &want);
    // Works item 5: vim has the alternate screen, with its own images.
    sat.send_text(
        SHELL,
        "vim -u NONE -N -c 'set shortmess+=I' alt-check.txt\n",
    );
    let images = sat.wait_images(SHELL, "no image in vim", |i| i.drawn.is_empty());
    assert_eq!(images.textures, 0, "{images:?}");
    // vim's empty lines: it is ready for keys.
    sat.expect_text(SHELL, "~", WAIT);
    sat.send_text(SHELL, ":q!\r");
    sat.expect_text(SHELL, "$", WAIT);
    expect_drawn(&sat, SHELL, &want);
}

#[test]
fn a_hidden_shell_keeps_images_and_draws_them_when_shown() {
    let sat = start_in_fixtures("img-hidden");
    let project = sat.projects()[0].id;
    let hidden = sat.new_shell(project);
    sat.expect_text(hidden, "$", WAIT);
    cd_fixtures(&sat, hidden);
    sat.show_shell(SHELL);
    sat.frame_stats(hidden, true);
    // Works item 11: the hidden shell receives the image.
    cat_pi_image(&sat, hidden);
    sat.run_marked(SHELL, "", "visible");
    let (frames, _) = sat.frame_stats(hidden, false);
    assert_eq!(frames, 0, "the hidden view drew");
    let images = sat.images(hidden);
    assert_eq!(
        (images.textures, images.animating),
        (0, false),
        "{images:?}"
    );
    // Shown: drawn at its place.
    sat.show_shell(hidden);
    let images = expect_drawn(&sat, hidden, &pi_at(&sat, hidden, 1));
    assert_eq!(images.textures, 1);
    // Hidden again: its texture goes (works item 8).
    sat.show_shell(SHELL);
    sat.wait_images(hidden, "no texture while hidden", |i| i.textures == 0);
}

#[test]
fn changes_of_images_alone_lead_to_a_draw() {
    // Works item 5 of the feature plan: a new placement, a re-placement and
    // a delete redraw although no text and no cursor changes (`C=1`).
    let sat = Sat::start_at_prompt("img-redraw");
    sat.show("x");
    let (cw, _) = cell(&sat, SHELL);
    let image = kitty::rgba(16, 8, |x, _| [x as u8 * 16, 0, 0, 255]);
    // Transmit only: nothing to draw.
    sat.feed_output(
        SHELL,
        kitty::gfx("a=t,f=32,s=16,v=8,i=5,q=2", &kitty::b64(&image)).as_bytes(),
    );
    sat.wait_frames(2);
    assert_eq!(sat.images(SHELL).drawn, []);
    // A placement at the cursor (row 0, column 1).
    sat.feed_output(SHELL, kitty::gfx0("a=p,i=5,p=1,C=1,q=2").as_bytes());
    expect_drawn(&sat, SHELL, &[(5, (cw as i32, 0, 16, 8))]);
    // The same placement again with an offset of 3 px in its cell.
    sat.feed_output(SHELL, kitty::gfx0("a=p,i=5,p=1,X=3,C=1,q=2").as_bytes());
    expect_drawn(&sat, SHELL, &[(5, (cw as i32 + 3, 0, 16, 8))]);
    // A second placement, then a delete of the first one.
    sat.feed_output(SHELL, kitty::gfx0("a=p,i=5,p=2,Y=4,C=1,q=2").as_bytes());
    expect_drawn(
        &sat,
        SHELL,
        &[(5, (cw as i32 + 3, 0, 16, 8)), (5, (cw as i32, 4, 16, 8))],
    );
    sat.feed_output(SHELL, kitty::gfx0("a=d,d=i,i=5,p=1,q=2").as_bytes());
    expect_drawn(&sat, SHELL, &[(5, (cw as i32, 4, 16, 8))]);
    // One texture for both placements of one image.
    assert_eq!(sat.images(SHELL).textures, 1);
    // A delete of the image: nothing left.
    sat.feed_output(SHELL, kitty::gfx0("a=d,d=I,i=5,q=2").as_bytes());
    expect_no_images(&sat, SHELL);
}

#[test]
fn layers_follow_the_z_index() {
    let sat = Sat::start_at_prompt("img-layers");
    sat.show("layers");
    let data = kitty::rgba(4, 4, |_, _| [0, 0, 255, 255]);
    for (id, z) in [(1, 3), (2, -1), (3, BELOW_BACKGROUND_Z), (4, 0)] {
        sat.feed_output(
            SHELL,
            kitty::show_rgba(id, 4, 4, &data, &format!(",z={z},C=1")).as_bytes(),
        );
    }
    let images = sat.wait_images(SHELL, "four images", |i| i.drawn.len() == 4);
    let order: Vec<_> = images
        .drawn
        .iter()
        .map(|d| (d.id, d.layer.as_str(), d.z))
        .collect();
    assert_eq!(
        order,
        [
            (3, "below-background", BELOW_BACKGROUND_Z),
            (2, "below-text", -1),
            (4, "above-text", 0),
            (1, "above-text", 3),
        ]
    );
    assert_eq!(images.textures, 4);
}

#[test]
fn the_animation_timer_runs_only_while_an_animation_plays_in_view() {
    let sat = Sat::start_at_prompt("img-anim");
    let project = sat.projects()[0].id;
    let other = sat.new_shell(project);
    sat.expect_text(other, "$", WAIT);
    sat.show_shell(SHELL);
    sat.show("still: ");
    let still = kitty::rgba(2, 2, |_, _| [9, 9, 9, 255]);
    sat.feed_output(SHELL, kitty::show_rgba(1, 2, 2, &still, ",C=1").as_bytes());
    let images = sat.wait_images(SHELL, "the still image", |i| i.textured().len() == 1);
    assert!(!images.animating, "nothing plays: no timer");
    // Works item 7: an animation (two frames of 100 ms) plays: the timer
    // runs, and the view draws its frames with no other change.
    sat.feed_output(SHELL, b"\r\nanimated: ");
    sat.feed_output(SHELL, kitty::animation(2, 4, 2).as_bytes());
    sat.wait_images(SHELL, "the timer", |i| i.animating && i.drawn.len() == 2);
    sat.frame_stats(SHELL, true);
    sat.wait_for(
        "frames of the animation",
        |sat| sat.frame_stats(SHELL, false).0,
        |frames| *frames >= 4,
    );
    // Hidden: no timer, no draws.
    sat.show_shell(other);
    sat.wait_images(SHELL, "no timer while hidden", |i| {
        !i.animating && i.textures == 0
    });
    sat.frame_stats(SHELL, true);
    // A timeout must pass: three frame times of the animation.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(sat.frame_stats(SHELL, false).0, 0, "the hidden view drew");
    // Shown again: it plays on.
    sat.show_shell(SHELL);
    sat.wait_images(SHELL, "the timer again", |i| i.animating);
    // Stopped: no timer.
    sat.feed_output(SHELL, kitty::stop_animation(2).as_bytes());
    sat.wait_images(SHELL, "no timer after the stop", |i| !i.animating);
}

/// A program that reads file names, one per line, and `cat`s each, then
/// resets the terminal (RIS) and prints `done-NAME `. Lines that name no
/// file are skipped: the terminal's replies to the graphics commands of a
/// stream (`OK`, error codes) arrive on its input too.
const CAT_LOOP: &str = "exec sh -c 'stty -echo; while IFS= read -r f; do \
                        [ -f \"$f\" ] || continue; cat \"$f\"; printf \"\\033c\"; \
                        printf \"done-%s \" \"${f##*/}\"; done'\n";

#[test]
fn hostile_image_streams_leave_sat_responsive_and_other_shells_alone() {
    // Shells 1 and 2 in project 1 (1 shown), shell 3 in project 2.
    let sat = Sat::start_with_shells("img-hostile", 2, 1);
    let dir = support::fixtures()
        .join("hostile/pty")
        .canonicalize()
        .expect("the hostile directory");
    sat.run_marked(3, "", "quiet");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("hostile directory")
        .map(|e| e.expect("directory entry").path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("kitty-"))
                && p.extension().is_some_and(|e| e == "bin")
        })
        .collect();
    files.sort();
    assert!(files.len() >= 10, "only {} kitty files", files.len());
    for id in [SHELL, 2] {
        sat.send_text(id, CAT_LOOP);
    }
    for file in &files {
        let name = file.file_name().and_then(|n| n.to_str()).expect("name");
        // Visible shell 1 and hidden shell 2, through the PTY. The line
        // break first ends a line of replies that may be pending.
        for id in [SHELL, 2] {
            sat.send_text(id, &format!("\n{}\n", file.display()));
            sat.expect_text(id, &format!("done-{name}"), WAIT);
        }
        // Every drawn image is on the grid.
        let (cw, ch) = cell(&sat, SHELL);
        let (cols, rows) = sat.grid_size(SHELL);
        let images = sat.images(SHELL);
        for d in &images.drawn {
            let (x, y, w, h) = d.rect;
            assert!(
                x >= 0
                    && y >= 0
                    && u64::from(x as u32) + u64::from(w) <= u64::from(cols) * u64::from(cw)
                    && u64::from(y as u32) + u64::from(h) <= u64::from(rows) * u64::from(ch),
                "{name}: {d:?}"
            );
        }
        assert_eq!(
            sat.images(2).textures,
            0,
            "{name}: hidden shell 2 has textures"
        );
    }
    // sat answers, and the shell that got nothing is unchanged.
    assert!(sat.screen_text(3).contains("quiet-42"));
    sat.run_marked(3, "", "after");
    assert_eq!(sat.images(3).drawn.len(), 0);
    sat.show_shell(2);
    sat.wait_frames(2);
    sat.images(2);
}

#[test]
fn a_storage_limit_of_zero_shows_no_images() {
    let config = format!("{}image-storage-limit = 0\n", support::TEST_CONFIG);
    let sat = Sat::start_with_config("img-limit0", &[], &config);
    sat.expect_text(SHELL, "$", WAIT);
    cd_fixtures(&sat, SHELL);
    cat_pi_image(&sat, SHELL);
    sat.wait_frames(3);
    let images = sat.images(SHELL);
    assert!(images.drawn.is_empty(), "{images:?}");
    assert_eq!(images.textures, 0);
    // The text around the image is there.
    let text = sat.screen_text(SHELL);
    assert!(text.contains("before") && text.contains("after"), "{text}");
}

#[test]
fn images_errors_are_dbus_errors() {
    let sat = Sat::start_at_prompt("img-errors");
    let err = sat.try_images(99).expect_err("shell 99 does not exist");
    assert_eq!(support::remote(&err), "net.senko.Sat.Error.UnknownShell");
    for params in [
        ("1",).to_variant(),
        (1u32,).to_variant(),
        (1u64, 2u64).to_variant(),
    ] {
        let err = sat
            .call("Images", Some(&params), WAIT)
            .expect_err("bad arguments");
        assert_eq!(
            support::remote(&err),
            "org.freedesktop.DBus.Error.InvalidArgs",
            "{err}"
        );
    }
    // A view that has not drawn an image reports nothing.
    let images = sat.images(SHELL);
    assert_eq!(
        (images.drawn.len(), images.textures, images.animating),
        (0, 0, false)
    );
}
