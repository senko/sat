//! Drag and drop in the sidebar (M2 works item 10; ADR 0015). Real drags
//! go through `XTest` on the test's own Xvfb (`support::xtest`); the drop
//! rules on edge cases go through `DropRow`, which calls the same code as
//! the drop handler after its hit test. `DragState` reports the dragged
//! row, the row under the pointer and the drop line, so that the tests
//! wait for them instead of sleeping.

mod support;

use gtk::glib::prelude::*;
use support::{
    DragState, STATE_FILE, Sat, WAIT, layout, remote,
    xtest::{self, Xtest},
};

/// The project IDs in order.
fn project_order(sat: &Sat) -> Vec<u64> {
    sat.projects().into_iter().map(|p| p.id).collect()
}

/// The names of the selected rows.
fn selected(sat: &Sat) -> Vec<String> {
    sat.sidebar_rows()
        .into_iter()
        .filter(|r| r.selected)
        .map(|r| r.name)
        .collect()
}

/// sat with project 1 (shells 1, 2, 3, 4) and project 2 (shell 5); shell 2
/// is shown and focused.
fn start_with_shells(name: &str) -> Sat {
    Sat::start_with_shells(name, 4, 2)
}

/// Drags the row `dragged` with the pointer to `to` (window surface
/// coordinates) and waits until the drag is over the row `hover` with the
/// drop line at `line` (`("", "")`: no line). The button stays down.
fn drag_over(
    x: &Xtest<'_>,
    sat: &Sat,
    dragged: &str,
    to: (f64, f64),
    hover: &str,
    line: (&str, &str),
) {
    let from = sat.widget_bounds(dragged).at(0.33, 0.5);
    x.drag(from, to);
    let want = DragState {
        dragged: dragged.to_owned(),
        hover: hover.to_owned(),
        line: line.0.to_owned(),
        half: line.1.to_owned(),
    };
    // The drop target may have seen no motion yet (under load, the last
    // XTEST motions can arrive while GTK sets up the drag). While it has
    // not reported the hover, move by one pixel along the row; y stays, so
    // the half stays. Alternating gives a real motion at each poll.
    let nudge = std::cell::Cell::new(false);
    sat.wait_for(
        "the drag state",
        |s| {
            let state = s.drag_state();
            if state.hover != want.hover {
                nudge.set(!nudge.get());
                x.move_to((to.0 + f64::from(u8::from(nudge.get())), to.1));
            }
            state
        },
        |state| *state == want,
    );
}

/// Releases the button and waits until the drag has ended.
fn release(x: &Xtest<'_>, sat: &Sat) {
    // One more frame: the drop target's answer to the last motion reaches
    // the drag source before the release.
    sat.wait_frames(1);
    x.release(xtest::LEFT);
    sat.wait_for("the end of the drag", Sat::drag_state, |state| {
        *state == DragState::default()
    });
}

/// A real drag of `dragged` onto the upper or lower half of `target`,
/// which must move the row; waits until the model has `want`.
fn drag_shell(
    x: &Xtest<'_>,
    sat: &Sat,
    dragged: &str,
    target: &str,
    upper: bool,
    line: (&str, &str),
    want: &[Vec<u64>],
) {
    let bounds = sat.widget_bounds(target);
    let to = if upper {
        bounds.upper()
    } else {
        bounds.lower()
    };
    drag_over(x, sat, dragged, to, target, line);
    release(x, sat);
    sat.wait_for("the order after the drop", layout, |l| l == want);
}

#[test]
fn a_shell_moves_within_its_project_with_a_real_drag() {
    let sat = start_with_shells("drag-shell");
    let x = Xtest::connect(&sat);
    // The last shell to the first place (upper half of the first shell).
    drag_shell(
        &x,
        &sat,
        "shell-4",
        "shell-1",
        true,
        ("shell-1", "above"),
        &[vec![4, 1, 2, 3], vec![5]],
    );
    // The rows follow the model; the visible shell, its selection and its
    // focus stay.
    assert_eq!(
        sat.row_names(),
        [
            "project-1",
            "shell-4",
            "shell-1",
            "shell-2",
            "shell-3",
            "project-2",
            "shell-5"
        ]
    );
    assert_eq!(sat.visible_shell(), (2, true));
    assert_eq!(selected(&sat), ["shell-2"]);
    // The first shell to the last place (lower half of the last shell).
    drag_shell(
        &x,
        &sat,
        "shell-4",
        "shell-3",
        false,
        ("shell-3", "below"),
        &[vec![1, 2, 3, 4], vec![5]],
    );
    // Down by one: the lower half of the next row is the upper edge of the
    // row after it.
    drag_shell(
        &x,
        &sat,
        "shell-1",
        "shell-2",
        false,
        ("shell-3", "above"),
        &[vec![2, 1, 3, 4], vec![5]],
    );
    // Onto the project's header: first place.
    drag_shell(
        &x,
        &sat,
        "shell-3",
        "project-1",
        false,
        ("shell-2", "above"),
        &[vec![3, 2, 1, 4], vec![5]],
    );
    // The visible shell itself, to the last place.
    drag_shell(
        &x,
        &sat,
        "shell-2",
        "shell-4",
        false,
        ("shell-4", "below"),
        &[vec![3, 1, 4, 2], vec![5]],
    );
    assert_eq!(sat.visible_shell(), (2, true));
    assert_eq!(selected(&sat), ["shell-2"]);
    // A shell move does not change the saved state (shells are not saved).
    assert!(!sat.state_text().contains("shells"), "{}", sat.state_text());
}

#[test]
fn a_project_moves_with_its_shells_with_a_real_drag() {
    let sat = start_with_shells("drag-project");
    let (p3, s6) = sat.new_project();
    sat.expect_text(s6, "$", WAIT);
    sat.show_shell(2);
    let x = Xtest::connect(&sat);
    // Project 3 to the top.
    let to = sat.widget_bounds("project-1").upper();
    drag_over(
        &x,
        &sat,
        &format!("project-{p3}"),
        to,
        "project-1",
        ("project-1", "above"),
    );
    release(&x, &sat);
    sat.wait_for("project 3 first", project_order, |o| *o == [p3, 1, 2]);
    assert_eq!(
        sat.row_names(),
        [
            "project-3",
            "shell-6",
            "project-1",
            "shell-1",
            "shell-2",
            "shell-3",
            "shell-4",
            "project-2",
            "shell-5"
        ]
    );
    assert_eq!(layout(&sat), [vec![s6], vec![1, 2, 3, 4], vec![5]]);
    // Project 1 dropped on a shell of project 2 lands after project 2: the
    // line is below project 2's last row, not at the shell.
    let to = sat.widget_bounds("shell-5").upper();
    drag_over(&x, &sat, "project-1", to, "shell-5", ("shell-5", "below"));
    release(&x, &sat);
    sat.wait_for("project 1 last", project_order, |o| *o == [p3, 2, 1]);
    assert_eq!(layout(&sat), [vec![s6], vec![5], vec![1, 2, 3, 4]]);
    // The visible shell, the selection and the focus stay.
    assert_eq!(sat.visible_shell(), (2, true));
    assert_eq!(selected(&sat), ["shell-2"]);
    // The new order is saved.
    let saved = sat.state_text();
    let at = |id: u64| {
        saved
            .find(&format!("\"id\": {id}"))
            .unwrap_or_else(|| panic!("project {id} in {saved}"))
    };
    assert!(at(p3) < at(2) && at(2) < at(1), "{saved}");
}

#[test]
fn a_shell_dropped_on_another_project_does_nothing() {
    let sat = start_with_shells("drag-refused");
    let x = Xtest::connect(&sat);
    let before = (sat.row_names(), layout(&sat), sat.state_text());
    // Over a shell of project 2, and over its header: no line.
    let to = sat.widget_bounds("shell-5").upper();
    drag_over(&x, &sat, "shell-1", to, "shell-5", ("", ""));
    let to = sat.widget_bounds("project-2").lower();
    x.move_to(to);
    sat.wait_for("the drag over project 2", Sat::drag_state, |s| {
        s.hover == "project-2"
    });
    assert_eq!(sat.drag_state().line, "", "a refused drop shows no line");
    release(&x, &sat);
    sat.wait_frames(2);
    assert_eq!((sat.row_names(), layout(&sat), sat.state_text()), before);
    assert_eq!(sat.visible_shell(), (2, true));
    assert_eq!(selected(&sat), ["shell-2"]);
}

#[test]
fn drag_scrolls_near_the_edges_of_a_long_list() {
    // No wheel event in this test: the wheel quirk of the M2 survey (GTK
    // sets the scroll position back for 1-3 s after wheel events) would
    // stop the autoscroll.
    let state = support_state(40);
    let sat = Sat::start_with_files("autoscroll", &[(STATE_FILE, state.as_bytes())]);
    let (_, upper, page, _) = sat.wait_for(
        "the sidebar layout",
        Sat::sidebar_scroll,
        |&(_, upper, page, _)| page > 0.0 && upper > page + 400.0,
    );
    let list = sat.widget_bounds("sidebar-list");
    let x = Xtest::connect(&sat);
    // Hold project 1 within 10 px of the bottom edge: the list scrolls down.
    let bottom = (list.x + list.width / 3.0, list.y + list.height - 10.0);
    let from = sat.widget_bounds("project-1").at(0.33, 0.5);
    x.drag(from, bottom);
    sat.wait_for("the drag", Sat::drag_state, |s| s.dragged == "project-1");
    let (down, ..) = sat.wait_for("autoscroll down", Sat::sidebar_scroll, |&(value, ..)| {
        value > 200.0
    });
    // The drop line follows the rows under the pointer.
    sat.wait_for("a drop line", Sat::drag_state, |s| !s.line.is_empty());
    // In the middle the scrolling stops.
    x.move_to(list.at(0.33, 0.5));
    let stopped = wait_scroll_stop(&sat);
    assert!(stopped >= down && stopped <= upper - page);
    // Near the top edge it scrolls up.
    x.move_to((list.x + list.width / 3.0, list.y + 5.0));
    sat.wait_for("autoscroll up", Sat::sidebar_scroll, |&(value, ..)| {
        value < stopped - 100.0
    });
    // Out of the list (into the pane): the drag leaves the list, the line
    // goes and the scrolling stops.
    x.move_to((list.x + list.width + 200.0, list.y + list.height / 2.0));
    sat.wait_for("the drag out of the list", Sat::drag_state, |s| {
        s.hover.is_empty() && s.line.is_empty()
    });
    wait_scroll_stop(&sat);
    // A release outside the list changes nothing.
    let before = project_order(&sat);
    release(&x, &sat);
    assert_eq!(project_order(&sat), before);
    assert_eq!(before.first(), Some(&1));
}

/// Waits until the sidebar's scroll position stays the same for 5 frames
/// (the autoscroll moves it every frame while it runs); returns it.
fn wait_scroll_stop(sat: &Sat) -> f64 {
    let value = |sat: &Sat| sat.sidebar_scroll().0;
    let (_, now) = sat.wait_for(
        "the autoscroll to stop",
        |sat| {
            let before = value(sat);
            sat.wait_frames(5);
            (before, value(sat))
        },
        // The same value, unchanged: no tick moved it.
        |(before, after)| before.to_bits() == after.to_bits(),
    );
    now
}

/// A state file with `n` projects named `P1`, `P2`, ...
fn support_state(n: u64) -> String {
    let entries: Vec<String> = (1..=n)
        .map(|i| format!(r#"{{"id":{i},"name":"P{i}","dir":"/"}}"#))
        .collect();
    format!(r#"{{"version":1,"projects":[{}]}}"#, entries.join(","))
}

#[test]
fn drop_row_follows_the_drop_rules() {
    let sat = start_with_shells("drop-row");
    let (p3, s6) = sat.new_project();
    sat.expect_text(s6, "$", WAIT);
    sat.show_shell(2);
    assert_eq!(layout(&sat), [vec![1, 2, 3, 4], vec![5], vec![s6]]);
    // Drops that change nothing.
    for (dragged, target, half) in [
        ("shell-1", "shell-1", "above"),
        ("shell-1", "shell-1", "below"),
        ("shell-1", "shell-2", "above"),
        ("shell-2", "shell-1", "below"),
        ("shell-1", "project-1", "above"),
        ("shell-1", "project-1", "below"),
        ("project-1", "project-1", "above"),
        ("project-1", "shell-3", "below"),
        ("project-1", "project-2", "above"),
        ("project-2", "shell-4", "below"),
    ] {
        assert!(
            !sat.drop_row(dragged, target, half),
            "{dragged} on {target} {half}"
        );
    }
    // A shell on another project's rows: refused.
    for (target, half) in [
        ("shell-5", "above"),
        ("shell-5", "below"),
        ("project-2", "above"),
        ("project-3", "below"),
        ("shell-6", "below"),
    ] {
        assert!(!sat.drop_row("shell-1", target, half), "{target} {half}");
    }
    assert_eq!(layout(&sat), [vec![1, 2, 3, 4], vec![5], vec![s6]]);
    // Several drops in one frame: no hit test, so no stale layout.
    assert!(sat.drop_row("shell-4", "project-1", "above"));
    assert!(sat.drop_row("shell-1", "shell-3", "below"));
    assert!(sat.drop_row("project-3", "project-1", "above"));
    assert!(sat.drop_row("project-1", "shell-5", "above"));
    assert_eq!(layout(&sat), [vec![s6], vec![5], vec![4, 2, 3, 1]]);
    assert_eq!(project_order(&sat), [p3, 2, 1]);
    assert_eq!(
        sat.row_names(),
        [
            "project-3",
            "shell-6",
            "project-2",
            "shell-5",
            "project-1",
            "shell-4",
            "shell-2",
            "shell-3",
            "shell-1"
        ]
    );
    // No drag: no line, and the shown shell stays.
    assert_eq!(sat.drag_state(), DragState::default());
    assert_eq!(sat.visible_shell(), (2, true));
    assert_eq!(selected(&sat), ["shell-2"]);
    let saved = sat.state_text();
    assert!(
        saved.find("\"id\": 3") < saved.find("\"id\": 2"),
        "the order is saved: {saved}"
    );
    // A shell that ended is no row any more.
    sat.send_text(3, "exit\n");
    sat.wait_for("shell 3 to end", Sat::shells, |s| !s.contains(&3));
    let err = sat
        .try_drop_row("shell-3", "shell-1", "above")
        .expect_err("gone");
    assert_eq!(remote(&err), "org.freedesktop.DBus.Error.InvalidArgs");
}

#[test]
fn hostile_drop_arguments_are_refused() {
    let sat = Sat::start("drop-hostile");
    let long = "shell-".to_owned() + &"9".repeat(10_000);
    for (dragged, target, half) in [
        ("shell-1", "shell-1", "middle"),
        ("shell-1", "shell-1", ""),
        ("shell-1", "shell-1", "ABOVE"),
        ("shell-99", "project-1", "above"),
        ("project-99", "project-1", "above"),
        ("shell-1", "project-0", "above"),
        ("", "project-1", "above"),
        ("shell-", "project-1", "above"),
        ("shell-+1", "project-1", "above"),
        ("\u{202e}shell-1", "project-1", "above"),
        ("new-project", "project-1", "above"),
        ("sidebar-list", "project-1", "above"),
        (long.as_str(), "project-1", "above"),
    ] {
        let err = sat
            .try_drop_row(dragged, target, half)
            .expect_err("a bad drop");
        assert_eq!(
            remote(&err),
            "org.freedesktop.DBus.Error.InvalidArgs",
            "{dragged:.20} {target} {half}: {err}"
        );
    }
    for (method, params) in [
        ("DropRow", Some(("shell-1", "project-1").to_variant())),
        ("DropRow", Some((1u64, 1u64, "above").to_variant())),
        ("DragState", Some((1u64,).to_variant())),
        ("WidgetBounds", None),
        ("WidgetBounds", Some((1u64,).to_variant())),
        ("WaitFrames", Some((0u32,).to_variant())),
        ("WaitFrames", Some((1001u32,).to_variant())),
        ("WaitFrames", Some(("1",).to_variant())),
        ("FocusedWidget", Some((1u32,).to_variant())),
    ] {
        let err = sat
            .call(method, params.as_ref(), WAIT)
            .expect_err("bad arguments");
        assert_eq!(
            remote(&err),
            "org.freedesktop.DBus.Error.InvalidArgs",
            "{method} {params:?}: {err}"
        );
    }
    // WidgetBounds: only widgets that sat named and that are shown.
    for name in ["", "nope", "GtkPaned", "\u{202e}project-1"] {
        assert!(
            sat.call("WidgetBounds", Some(&(name,).to_variant()), WAIT)
                .is_err(),
            "{name}"
        );
    }
    assert_eq!(sat.drag_state(), DragState::default());
    assert_eq!(layout(&sat), [vec![1]]);
}
