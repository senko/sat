//! The project palette (M8 feature 1, Ctrl+Shift+O). Keys and clicks are
//! real input (`XTest`, ADR 0015); the palette is read with `PaletteState`
//! (ADR 0009). The look is checked by the owner on the desktop.

mod support;

use support::{
    STATE_FILE, Sat, WAIT, expect_cwd,
    xtest::{Xtest, keysym},
};

const SEARCH: &str = "palette-text";

/// A state file with these projects (name, directory); the IDs are 1, 2, ...
fn state(projects: &[(&str, &str)]) -> String {
    let entries: Vec<String> = projects
        .iter()
        .enumerate()
        .map(|(i, (name, dir))| format!(r#"{{"id":{},"name":{name:?},"dir":{dir:?}}}"#, i + 1))
        .collect();
    format!(r#"{{"version":1,"projects":[{}]}}"#, entries.join(","))
}

/// Starts sat with these projects and no shell, and gives its window the
/// keyboard.
fn start(test: &str, projects: &[(&str, &str)]) -> Sat {
    let state = state(projects);
    Sat::start_with_files(test, &[(STATE_FILE, state.as_bytes())])
}

/// Presses Ctrl+Shift+O.
fn toggle(x: &Xtest<'_>) {
    x.key(&[keysym::CONTROL_L, keysym::SHIFT_L], keysym::O);
}

/// Types `text` (lower-case letters, digits and space).
fn type_text(x: &Xtest<'_>, text: &str) {
    for c in text.chars() {
        x.key(&[], u32::from(c));
    }
}

/// Opens the palette with the key and waits until the search field has the
/// focus.
fn open(sat: &Sat, x: &Xtest<'_>) {
    toggle(x);
    sat.wait_palette(true);
    sat.wait_focus(SEARCH);
}

const WORK: (&str, &str) = ("Work", "/usr");
const WEB: (&str, &str) = ("web", "/etc");
const HOME: (&str, &str) = ("Home", "/var");

#[test]
fn the_key_opens_and_closes_the_palette() {
    let sat = start("pal-toggle", &[WORK, WEB]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    assert!(!sat.palette().open);
    open(&sat, &x);
    toggle(&x);
    sat.wait_palette(false);
    open(&sat, &x);
    x.key(&[], keysym::ESCAPE);
    sat.wait_palette(false);
    // The window action of the key (the automation window keys) toggles too.
    sat.send_keys(0, &["<Ctrl><Shift>o"]);
    sat.wait_palette(true);
    sat.send_keys(0, &["<Ctrl><Shift>o"]);
    sat.wait_palette(false);
    sat.wait_for("the dialogs to be freed", Sat::live_dialogs, |n| *n == 0);
}

#[test]
fn rows_show_name_and_directory_in_sidebar_order() {
    let sat = start("pal-rows", &[HOME, WORK, WEB]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    let palette = sat.palette();
    assert_eq!(palette.names(), ["Home", "Work", "web"]);
    assert_eq!(palette.rows[1].1, "/usr");
    assert_eq!(palette.selected, Some(0));
    assert_eq!(palette.query, "");
    // No "New Project" entry.
    assert!(!palette.names().contains(&"New Project"));
    // The rows are real widgets.
    for id in 1..=3 {
        assert!(sat.widget_state(&format!("palette-row-{id}")).visible);
    }
}

#[test]
fn typing_filters_by_prefix_ignoring_case() {
    let sat = start("pal-filter", &[HOME, WORK, WEB, ("my work", "/")]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    type_text(&x, "w");
    sat.wait_for("the filter", Sat::palette, |p| p.rows.len() == 2);
    let p = sat.palette();
    assert_eq!(p.names(), ["Work", "web"], "sidebar order, not sorted");
    assert_eq!((p.selected, p.query.as_str()), (Some(0), "w"));
    // Upper-case typing matches lower-case names and the other way round.
    x.key(&[], keysym::DOWN);
    sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(1));
    x.key(&[keysym::SHIFT_L], 0x45); // "E": "wE" matches "web"
    sat.wait_for("the filter", Sat::palette, |p| p.rows.len() == 1);
    // The first remaining row is selected again.
    assert_eq!(sat.palette().names(), ["web"]);
    assert_eq!(sat.palette().selected, Some(0));
    // A prefix only: "e" alone matches nothing; the middle does not count.
    for _ in 0..2 {
        x.key(&[], keysym::BACKSPACE);
    }
    type_text(&x, "k");
    sat.wait_for("the filter", Sat::palette, |p| p.rows.is_empty());
    assert_eq!(sat.palette().selected, None);
    // Back to everything.
    x.key(&[], keysym::BACKSPACE);
    sat.wait_for("all rows", Sat::palette, |p| p.rows.len() == 4);
}

#[test]
fn enter_with_no_match_does_nothing() {
    let sat = start("pal-nomatch", &[WORK, WEB]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    type_text(&x, "zz");
    sat.wait_for("no rows", Sat::palette, |p| p.rows.is_empty());
    x.key(&[], keysym::RETURN);
    x.key(&[], keysym::DOWN);
    x.key(&[], keysym::UP);
    sat.wait_frames(3);
    let p = sat.palette();
    assert!(p.open && p.rows.is_empty() && p.selected.is_none());
    assert_eq!(sat.shells().len(), 0);
}

#[test]
fn up_and_down_move_the_selection_and_stop_at_the_ends() {
    let sat = start("pal-updown", &[WORK, WEB, HOME]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    for (key, want) in [
        (keysym::UP, 0),
        (keysym::DOWN, 1),
        (keysym::DOWN, 2),
        (keysym::DOWN, 2),
        (keysym::UP, 1),
    ] {
        x.key(&[], key);
        sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(want));
    }
    // The focus stays in the search field.
    assert_eq!(sat.focused_widget(), SEARCH);
}

/// Whether the row `name` lies inside the visible part of the list.
fn row_in_view(sat: &Sat, name: &str) -> bool {
    let (row, view) = (sat.widget_bounds(name), sat.widget_bounds("palette-scroll"));
    row.y >= view.y - 1.0 && row.y + row.height <= view.y + view.height + 1.0
}

#[test]
fn the_list_scrolls_and_keeps_the_selected_row_in_view() {
    let many: Vec<(String, String)> = (1..=200)
        .map(|i| (format!("project {i}"), "/".to_owned()))
        .collect();
    let refs: Vec<(&str, &str)> = many.iter().map(|(n, d)| (n.as_str(), d.as_str())).collect();
    let sat = start("pal-many", &refs);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    assert_eq!(sat.palette().rows.len(), 200);
    assert!(row_in_view(&sat, "palette-row-1"));
    assert!(
        !row_in_view(&sat, "palette-row-200"),
        "the list must scroll"
    );
    for _ in 0..60 {
        x.key(&[], keysym::DOWN);
    }
    sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(60));
    sat.wait_frames(2);
    assert!(row_in_view(&sat, "palette-row-61"));
    assert!(!row_in_view(&sat, "palette-row-1"));
    for _ in 0..60 {
        x.key(&[], keysym::UP);
    }
    sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(0));
    sat.wait_frames(2);
    assert!(row_in_view(&sat, "palette-row-1"));
    // Typing narrows the 200 rows.
    type_text(&x, "project 19");
    sat.wait_for("the filter", Sat::palette, |p| p.rows.len() == 11);
}

#[test]
fn enter_opens_a_shell_in_the_project_and_the_next_key_goes_to_it() {
    let sat = start("pal-enter", &[WORK, WEB, HOME]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    type_text(&x, "w");
    x.key(&[], keysym::DOWN);
    sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(1));
    x.key(&[], keysym::RETURN);
    sat.wait_for("a shell", Sat::shells, |s| s.len() == 1);
    sat.wait_palette(false);
    // The shell is shown, focused, and in the project's directory.
    assert_eq!(sat.visible_shell(), (1, true));
    assert_eq!(sat.projects()[1].shells, [1]);
    sat.expect_text(1, "$", WAIT);
    // No click: the next key press goes to the new shell.
    type_text(&x, "echo zz");
    sat.expect_text(1, "echo zz", WAIT);
    x.key(&[keysym::CONTROL_L], keysym::A);
    x.key(&[keysym::CONTROL_L], u32::from('k'));
    expect_cwd(&sat, 1, "/etc", "enter");
    sat.wait_for("the dialogs to be freed", Sat::live_dialogs, |n| *n == 0);
}

#[test]
fn enter_works_at_once_after_typing_and_in_a_project_with_shells() {
    let sat = start("pal-twice", &[WORK, WEB]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    // Two shells in the project, from two palettes. Keys follow at once:
    // the text typed right after Enter, before the shell has started,
    // reaches the new shell.
    for want in 1..=2usize {
        toggle(&x);
        x.key(&[], keysym::RETURN);
        type_text(&x, "echo a");
        sat.wait_for("a shell", Sat::shells, |s| s.len() == want);
        sat.expect_text(want as u64, "echo a", WAIT);
    }
    assert_eq!(sat.projects()[0].shells, [1, 2]);
    // The close of the dialog, which ends after its animation, does not move
    // the focus away from the new shell.
    sat.wait_for("the dialogs to be freed", Sat::live_dialogs, |n| *n == 0);
    assert_eq!(sat.visible_shell(), (2, true));
    assert_eq!(sat.focused_widget(), "view-2");
}

#[test]
fn tab_keeps_the_focus_in_the_search_field() {
    let sat = start("pal-tab", &[WORK, WEB]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    x.key(&[], keysym::TAB);
    x.key(&[keysym::SHIFT_L], keysym::TAB);
    x.key(&[], keysym::TAB);
    sat.wait_frames(3);
    assert_eq!(sat.focused_widget(), SEARCH);
    // Typing still filters, Up and Down still move the selection.
    type_text(&x, "w");
    sat.wait_for("the filter", Sat::palette, |p| p.query == "w");
    x.key(&[], keysym::DOWN);
    sat.wait_for("the selection", Sat::palette, |p| p.selected == Some(1));
    // The toggle key still closes it.
    x.key(&[], keysym::TAB);
    toggle(&x);
    sat.wait_palette(false);
}

#[test]
fn a_click_on_a_row_opens_a_shell_there() {
    let sat = start("pal-click", &[WORK, WEB, HOME]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    x.click(sat.widget_bounds("palette-row-3").at(0.5, 0.5));
    sat.wait_for("a shell", Sat::shells, |s| s.len() == 1);
    sat.wait_palette(false);
    assert_eq!(sat.projects()[2].shells, [1]);
    assert_eq!(sat.visible_shell(), (1, true));
    sat.expect_text(1, "$", WAIT);
    type_text(&x, "echo cc");
    sat.expect_text(1, "echo cc", WAIT);
    expect_cwd(&sat, 1, "/var", "click");
}

#[test]
fn escape_and_a_click_outside_close_it_and_the_shell_keeps_the_keys() {
    let sat = start("pal-escape", &[WORK, WEB]);
    let s1 = sat.new_shell(1);
    sat.expect_text(s1, "$", WAIT);
    let s2 = sat.new_shell(2);
    sat.expect_text(s2, "$", WAIT);
    sat.show_shell(s1);
    let x = Xtest::connect(&sat);
    x.focus_window();
    let shells = sat.shells();
    // Escape.
    open(&sat, &x);
    type_text(&x, "w");
    x.key(&[], keysym::ESCAPE);
    sat.wait_palette(false);
    assert_eq!(sat.shells(), shells);
    sat.wait_for("the focus", Sat::visible_shell, |v| *v == (s1, true));
    type_text(&x, "echo e1");
    sat.expect_text(s1, "echo e1", WAIT);
    x.key(&[keysym::CONTROL_L], keysym::A);
    x.key(&[keysym::CONTROL_L], u32::from('k'));
    // The key again.
    open(&sat, &x);
    toggle(&x);
    sat.wait_palette(false);
    sat.wait_for("the focus", Sat::visible_shell, |v| *v == (s1, true));
    // A click outside (on the scrim, at the left edge of the window).
    open(&sat, &x);
    sat.wait_frames(30);
    let list = sat.widget_bounds("palette-scroll");
    x.click((list.x - 40.0, list.y + 10.0));
    sat.wait_palette(false);
    assert_eq!(sat.shells(), shells);
    sat.wait_for("the focus", Sat::visible_shell, |v| *v == (s1, true));
    type_text(&x, "echo e3");
    sat.expect_text(s1, "echo e3", WAIT);
    // The next palette opens again (a new one each time).
    open(&sat, &x);
    assert_eq!(sat.palette().names(), ["Work", "web"]);
    x.key(&[], keysym::ESCAPE);
    sat.wait_palette(false);
    sat.wait_for("the dialogs to be freed", Sat::live_dialogs, |n| *n == 0);
}

#[test]
fn the_key_does_nothing_while_another_dialog_is_open() {
    let sat = start("pal-dialog", &[WORK]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    sat.activate_widget("edit-project-1");
    sat.wait_widget("dialog-save");
    x.click(sat.widget_bounds("project-name").at(0.5, 0.5));
    toggle(&x);
    sat.send_keys(0, &["<Ctrl><Shift>o"]);
    sat.wait_frames(3);
    assert!(!sat.palette().open);
    assert!(sat.try_widget_state("dialog-save").is_ok());
    sat.activate_widget("dialog-cancel");
    sat.wait_no_widget("dialog-save");
    // A confirmation.
    let s = sat.new_shell(1);
    sat.expect_text(s, "$", WAIT);
    sat.send_keys(0, &["<Ctrl><Shift>q"]);
    sat.wait_alert();
    toggle(&x);
    sat.wait_frames(3);
    assert!(!sat.palette().open);
    sat.alert_respond("cancel");
    // And with the palette open, other window keys do nothing.
    sat.wait_palette(false);
    open(&sat, &x);
    x.key(&[keysym::CONTROL_L, keysym::SHIFT_L], keysym::T);
    sat.send_keys(0, &["<Ctrl><Shift>t"]);
    sat.wait_frames(3);
    assert_eq!(sat.shells(), [s]);
    assert!(sat.palette().open);
}

#[test]
fn ctrl_shift_p_reaches_the_program_and_ctrl_shift_o_does_not() {
    let sat = start("pal-keys", &[WORK]);
    let s = sat.new_shell(1);
    sat.expect_text(s, "$", WAIT);
    sat.send_text(
        s,
        "stty -icanon -echo -icrnl -isig -ixon; printf 'ready-%s' $((40+2)); cat -vT\n",
    );
    sat.expect_text(s, "ready-42", WAIT);
    let x = Xtest::connect(&sat);
    x.focus_window();
    x.click(sat.widget_bounds(&format!("view-{s}")).at(0.5, 0.5));
    let both = [keysym::CONTROL_L, keysym::SHIFT_L];
    x.key(&both, keysym::P);
    // No legacy byte exists for Ctrl+Shift+P: the encoder sends CSI u.
    sat.expect_text(s, "^[[112;6u", WAIT);
    assert!(!sat.palette().open, "Ctrl+Shift+P opened the palette");
    // Ctrl+Shift+O opens the palette; the program sees nothing.
    toggle(&x);
    sat.wait_palette(true);
    toggle(&x);
    sat.wait_palette(false);
    x.key(&[], u32::from('z'));
    sat.expect_text(s, "^[[112;6uz", WAIT);
    let text = sat.screen_text(s);
    assert!(!text.contains("^O"), "{text}");
}

#[test]
fn hostile_names_are_plain_text() {
    let long = "x".repeat(190);
    let long_dir = format!("/{}", "d".repeat(300));
    let sat = start(
        "pal-hostile",
        &[
            ("<b>&amp;</b>", "/"),
            ("<span foreground=\"red\">x", "/"),
            (&long, &long_dir),
            ("100% %s {} \\n", "/"),
        ],
    );
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    let p = sat.palette();
    assert_eq!(p.rows.len(), 4);
    assert_eq!(p.rows[0].0, "<b>&amp;</b>");
    assert_eq!(p.rows[2].0, long);
    assert_eq!(p.rows[2].1, long_dir);
    // Long rows do not widen the dialog: the row stays inside the list.
    let (row, view) = (
        sat.widget_bounds("palette-row-3"),
        sat.widget_bounds("palette-scroll"),
    );
    assert!(row.width <= view.width + 1.0, "{row:?} {view:?}");
    // A search with markup characters matches as text.
    x.key(&[keysym::SHIFT_L], u32::from('<'));
    type_text(&x, "b");
    sat.wait_for("the filter", Sat::palette, |p| p.rows.len() == 1);
    assert_eq!(sat.palette().names(), ["<b>&amp;</b>"]);
    x.key(&[], keysym::RETURN);
    sat.wait_for("a shell", Sat::shells, |s| s.len() == 1);
}

#[test]
fn no_projects_gives_an_empty_list() {
    let sat = start("pal-none", &[]);
    let x = Xtest::connect(&sat);
    x.focus_window();
    open(&sat, &x);
    let p = sat.palette();
    assert!(p.rows.is_empty() && p.selected.is_none());
    x.key(&[], keysym::RETURN);
    sat.wait_frames(3);
    assert!(sat.palette().open);
    assert_eq!(sat.shells().len(), 0);
    assert_eq!(sat.projects().len(), 0);
    x.key(&[], keysym::ESCAPE);
    sat.wait_palette(false);
}
