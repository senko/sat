//! Selecting text with the pointer, and copying it out.
//!
//! The selection model is libghostty-vt's: the terminal owns the active
//! selection and keeps its ends as tracked references, so the selection
//! follows its text when the viewport scrolls or output scrolls the screen.
//! A [`libghostty_vt::selection::gesture::Gesture`] turns press, drag and
//! release events into selections: a press selects nothing yet (and clears
//! the old selection), a drag selects by cells, a double click selects a
//! word and a triple click a line (the engine's word boundaries), and a drag
//! after a double or triple click grows the selection by words or lines.
//!
//! Positions are in pixels from the top left of the grid (the same unit as
//! the cell size that [`Screen::resize`] got). While the cell size is
//! unknown, one pixel is one cell. A position outside the grid counts as the
//! nearest edge cell. A position that is not finite is ignored.
//!
//! Autoscroll: a drag at the top edge of the grid (at most 1 pixel from it)
//! or above it, or at the bottom edge (less than 1 pixel from it) or below
//! it, asks to scroll the viewport ([`Screen::selection_autoscroll`]; the
//! rule is libghostty-vt's). The caller then runs a timer that calls
//! [`Screen::selection_autoscroll_tick`]: each tick scrolls one row and
//! extends the selection to the cell under the pointer. Sources: the
//! comment of `ghostty_selection_gesture_event` in libghostty-vt's
//! `include/ghostty/vt/selection.h`, and "Dragging past the edge" in the
//! selection guide of the Rust bindings (`book-src/guides/selection.md`,
//! <https://github.com/Uzaaft/libghostty-rs>).
//!
//! The selected text ([`Screen::selected_text`]) is plain text; soft-wrapped
//! rows are joined, and trailing blanks of each line are trimmed.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};

use libghostty_vt::{
    point::{Coordinate, Point, Space},
    selection::gesture::{
        Autoscroll, AutoscrollTickEvent, DragEvent, Geometry, PressEvent, ReleaseEvent,
    },
};

use crate::{Error, Screen};

/// The longest selection, in rows, whose text is compared after output.
const DIGEST_MAX_ROWS: u32 = 500;

/// The longest time between two clicks that count as a double or triple
/// click.
const REPEAT_INTERVAL: Duration = Duration::from_millis(500);

/// A pointer position in pixels, from the top left of the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    /// Distance from the left edge.
    pub x: f64,
    /// Distance from the top edge.
    pub y: f64,
}

/// A position resolved against the grid.
struct Located {
    cell: Coordinate,
    geometry: Geometry,
    /// The largest distance between two clicks of a double click, in pixels.
    repeat_distance: f64,
}

impl Screen {
    /// The unclamped column and row of `p` (whole numbers, as `f64`, may be
    /// negative or past the grid) and the cell size in pixels. `None` for a
    /// position that is not finite. The cell size is 1 x 1 before the first
    /// resize.
    pub(crate) fn pointer_cell(&self, p: Pointer) -> Option<(f64, f64, u32, u32)> {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        let (cw, ch) = self.cell_px().unwrap_or((1, 1));
        let col = (p.x / f64::from(cw)).floor();
        let row = (p.y / f64::from(ch)).floor();
        Some((col, row, cw, ch))
    }

    /// Resolves `p` to a cell (clamped to the grid) and the geometry that
    /// the gesture needs. `None` for a position that is not finite or a grid
    /// that is empty.
    fn locate(&self, p: Pointer) -> Option<Located> {
        let (col, row, cw, ch) = self.pointer_cell(p)?;
        let (cols, rows) = (self.cols(), self.rows());
        if cols == 0 || rows == 0 {
            return None;
        }
        let col = col.clamp(0.0, f64::from(cols - 1));
        let row = row.clamp(0.0, f64::from(rows - 1));
        Some(Located {
            // The values are clamped to the grid: the casts are exact.
            cell: Coordinate {
                x: col as u16,
                y: row as u32,
            },
            geometry: Geometry {
                columns: u32::from(cols),
                cell_width: cw,
                padding_left: 0,
                screen_height: ch.saturating_mul(u32::from(rows)),
            },
            repeat_distance: f64::from(cw),
        })
    }

    /// The left button went down at `p`, `time` after some fixed start
    /// (monotonic). A second press near the first within 500 ms is a double
    /// click, a third a triple click. The old selection goes away; a
    /// double or triple click selects the word or line at once.
    pub fn selection_press(&mut self, p: Pointer, time: Duration) -> Result<(), Error> {
        let Some(at) = self.locate(p) else {
            return Ok(());
        };
        let grid_ref = self.terminal.grid_ref(Point::Viewport(at.cell))?;
        let mut event = PressEvent::new()?;
        event
            .set_position(p.x, p.y)?
            .set_repeat_distance(at.repeat_distance)?
            .set_time(time)?
            .set_repeat_interval(REPEAT_INTERVAL)?;
        let selection = event.apply(&mut self.gesture, &self.terminal, grid_ref)?;
        self.terminal.set_selection(selection)?;
        self.selection_changed();
        Ok(())
    }

    /// The pointer moved to `p` with the left button down: extends the
    /// selection from the press (by cells, words or lines, as the click
    /// count says). A pointer above or below the grid selects up to the
    /// edge row; at the edge or past it, [`Screen::selection_autoscroll`]
    /// then asks to scroll.
    pub fn selection_drag(&mut self, p: Pointer) -> Result<(), Error> {
        let Some(at) = self.locate(p) else {
            return Ok(());
        };
        let grid_ref = self.terminal.grid_ref(Point::Viewport(at.cell))?;
        let mut event = DragEvent::new()?;
        event.set_position(p.x, p.y)?;
        let selection = event.apply(&mut self.gesture, &self.terminal, grid_ref, at.geometry)?;
        if let Some(selection) = selection {
            self.terminal.set_selection(Some(selection))?;
            self.selection_changed();
        }
        Ok(())
    }

    /// Tells whether the selection drag asks to scroll the viewport: the
    /// last drag or autoscroll tick was at the top or bottom edge of the
    /// grid or past it (see the module comment). While it asks, the caller
    /// calls [`Screen::selection_autoscroll_tick`] from a timer. A release,
    /// [`Screen::clear_selection`] and a new press end it.
    pub fn selection_autoscroll(&self) -> bool {
        matches!(
            self.gesture.autoscroll(&self.terminal),
            Ok(Autoscroll::Up | Autoscroll::Down)
        )
    }

    /// One step of the selection autoscroll, with the pointer at `p`:
    /// scrolls the viewport one row in the direction of the drag and
    /// extends the selection to the cell under `p`. A selection equal to
    /// the one that is set is not set again (the top of the scrollback, the
    /// bottom, the alternate screen: no redraw while the pointer is held
    /// there). Output between two ticks can change the cell under `p`;
    /// the tick then sets the new selection. Returns whether the drag still
    /// asks to scroll; `false` also for a position that is not finite.
    pub fn selection_autoscroll_tick(&mut self, p: Pointer) -> Result<bool, Error> {
        let Some(at) = self.locate(p) else {
            return Ok(false);
        };
        let mut event = AutoscrollTickEvent::new()?;
        event.set_position(p.x, p.y)?;
        let selection = event.apply(&mut self.gesture, &self.terminal, at.cell, at.geometry)?;
        if let Some(selection) = selection {
            let same = match self.terminal.selection()? {
                Some(current) => current.equals(&selection)?,
                None => false,
            };
            if !same {
                self.terminal.set_selection(Some(selection))?;
                self.selection_changed();
            }
        }
        Ok(self.selection_autoscroll())
    }

    /// The left button went up at `p`. The selection stays.
    pub fn selection_release(&mut self, p: Pointer) -> Result<(), Error> {
        let grid_ref = match self.locate(p) {
            Some(at) => Some(self.terminal.grid_ref(Point::Viewport(at.cell))?),
            None => None,
        };
        ReleaseEvent::new()?.apply(&mut self.gesture, &self.terminal, grid_ref)?;
        Ok(())
    }

    /// Removes the selection and cancels a click sequence in progress.
    pub fn clear_selection(&mut self) {
        self.gesture.reset(&self.terminal);
        self.selection_digest = None;
        if let Err(e) = self.terminal.set_selection(None) {
            log::debug!("cannot clear the selection: {e}");
        }
    }

    /// Tells whether the output that [`Screen::feed`] just processed changed
    /// the selected text.
    ///
    /// Two steps, both bounded however long the selection is:
    ///
    /// 1. Gate. Only the active area can change (scrollback rows are
    ///    read-only for the engine), so the check reads the engine's dirty
    ///    flag of the active rows that the selection covers: at most one
    ///    screen height of rows. No dirty row, no change. The flag is
    ///    conservative: libghostty-vt also sets it when the cursor leaves a
    ///    row and when a write stores the same characters. The render
    ///    state consumes the flags, so this runs after every feed, and
    ///    [`Screen::selection_changed`] consumes stale ones when a
    ///    selection starts.
    /// 2. Compare. With a dirty row, the selected text is compared with the
    ///    digest that was taken when the selection was made. A selection of
    ///    more than [`DIGEST_MAX_ROWS`] rows has no digest (formatting it
    ///    at every dirty feed would cost too much); then a dirty row counts
    ///    as a change. Only the text counts: a change of colors alone does
    ///    not.
    pub(crate) fn selection_touched_by_output(&self) -> bool {
        let Ok(Some(selection)) = self.terminal.selection() else {
            return false;
        };
        let active = |end: libghostty_vt::grid_ref::GridRef<'_>| {
            self.terminal
                .point_from_grid_ref(end, Space::Active)
                .ok()
                .flatten()
        };
        let rows = u32::from(self.rows());
        // An end in the scrollback lies above the active area.
        let (top, bottom) = match (active(selection.start()), active(selection.end())) {
            (Some(a), Some(b)) => (a.y.min(b.y), a.y.max(b.y)),
            (Some(a), None) | (None, Some(a)) => (0, a.y),
            (None, None) => return false,
        };
        let dirty = (top..=bottom.min(rows.saturating_sub(1))).any(|y| {
            self.terminal
                .grid_ref(Point::Active(Coordinate { x: 0, y }))
                .and_then(|r| r.row())
                .and_then(libghostty_vt::screen::Row::is_dirty)
                // When the flag cannot be read, assume the worst.
                .unwrap_or(true)
        });
        if !dirty {
            return false;
        }
        match (self.selection_digest, self.digest_of_selection()) {
            (Some(before), Some(now)) => before != now,
            _ => true,
        }
    }

    /// A digest of the selected text; `None` for a selection of more than
    /// [`DIGEST_MAX_ROWS`] rows or when the text cannot be read.
    fn digest_of_selection(&self) -> Option<u64> {
        let selection = self.terminal.selection().ok()??;
        let screen_y = |end: libghostty_vt::grid_ref::GridRef<'_>| {
            self.terminal
                .point_from_grid_ref(end, Space::Screen)
                .ok()
                .flatten()
                .map(|c| c.y)
        };
        let (a, b) = (screen_y(selection.start())?, screen_y(selection.end())?);
        if a.abs_diff(b) >= DIGEST_MAX_ROWS {
            return None;
        }
        let text = self.selected_text().ok()??;
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        Some(hasher.finish())
    }

    /// Called after the selection was set: takes the digest of its text and
    /// hands the engine's dirty flags that are still set (they belong to
    /// output that came before) to the render state, which keeps them for
    /// the next frame.
    fn selection_changed(&mut self) {
        self.consume_dirty();
        self.selection_digest = self.digest_of_selection();
    }

    /// True while a selection exists.
    pub fn has_selection(&self) -> bool {
        matches!(self.terminal.selection(), Ok(Some(_)))
    }

    /// The selected text, `None` without a selection. Plain text: soft
    /// wrapped rows are joined, trailing blanks are trimmed, invalid UTF-8
    /// became U+FFFD.
    pub fn selected_text(&self) -> Result<Option<String>, Error> {
        let Some(selection) = self.terminal.selection()? else {
            return Ok(None);
        };
        self.format_plain(selection, true).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use crate::frame::Frame;

    /// A 20 x 5 screen with 10 x 20 pixel cells.
    fn screen() -> Screen {
        let mut screen = Screen::new(20, 5).unwrap();
        screen.resize(20, 5, 10, 20).unwrap();
        screen
    }

    /// The pixel position at the left (`frac` near 0) or right (near 1) part
    /// of the cell `col`, `row`.
    fn at(col: u16, row: u16, frac: f64) -> Pointer {
        Pointer {
            x: (f64::from(col) + frac) * 10.0,
            y: (f64::from(row) + 0.5) * 20.0,
        }
    }

    fn at_time(ms: u64) -> Duration {
        Duration::from_millis(1000 + ms)
    }

    fn drag(screen: &mut Screen, from: Pointer, to: Pointer) {
        screen.selection_press(from, at_time(0)).unwrap();
        screen.selection_drag(to).unwrap();
        screen.selection_release(to).unwrap();
    }

    #[test]
    fn drag_selects_cells_inclusive() {
        let mut screen = screen();
        screen.feed(b"hello world\r\nsecond line");
        drag(&mut screen, at(2, 0, 0.2), at(7, 0, 0.8));
        assert_eq!(screen.selected_text().unwrap().as_deref(), Some("llo wo"));
        // Backwards.
        drag(&mut screen, at(7, 0, 0.8), at(2, 0, 0.2));
        assert_eq!(screen.selected_text().unwrap().as_deref(), Some("llo wo"));
    }

    #[test]
    fn drag_over_rows_gives_lines() {
        let mut screen = screen();
        screen.feed(b"hello world\r\nsecond line\r\nthird");
        drag(&mut screen, at(6, 0, 0.2), at(5, 1, 0.8));
        assert_eq!(
            screen.selected_text().unwrap().as_deref(),
            Some("world\nsecond")
        );
    }

    #[test]
    fn a_click_clears_the_selection() {
        let mut screen = screen();
        screen.feed(b"hello world");
        drag(&mut screen, at(0, 0, 0.2), at(4, 0, 0.8));
        assert!(screen.has_selection());
        screen
            .selection_press(at(9, 3, 0.5), at_time(5000))
            .unwrap();
        screen.selection_release(at(9, 3, 0.5)).unwrap();
        assert!(!screen.has_selection());
        assert_eq!(screen.selected_text().unwrap(), None);
    }

    #[test]
    fn double_click_selects_a_word_and_triple_a_line() {
        let mut screen = screen();
        // Space, comma, colon and brackets bound a word; `.` and `-` do not
        // (libghostty-vt's default boundary characters).
        screen.feed(b"foo.bar baz-qux,(x)\r\nnext");
        let p = at(1, 0, 0.5);
        for (i, expected) in [
            (0u64, None),
            (1, Some("foo.bar")),
            (2, Some("foo.bar baz-qux,(x)")),
        ] {
            screen.selection_press(p, at_time(i * 100)).unwrap();
            screen.selection_release(p).unwrap();
            assert_eq!(
                screen.selected_text().unwrap().as_deref(),
                expected,
                "click {}",
                i + 1
            );
        }
    }

    #[test]
    fn a_slow_second_click_is_a_new_single_click() {
        let mut screen = screen();
        screen.feed(b"foo bar");
        let p = at(1, 0, 0.5);
        screen.selection_press(p, at_time(0)).unwrap();
        screen.selection_release(p).unwrap();
        screen.selection_press(p, at_time(2000)).unwrap();
        screen.selection_release(p).unwrap();
        assert!(!screen.has_selection());
    }

    #[test]
    fn the_selection_follows_the_text_when_the_screen_scrolls() {
        let mut screen = screen();
        screen.feed(b"keep this\r\nline 2\r\nline 3\r\nline 4\r\nline 5");
        drag(&mut screen, at(0, 0, 0.2), at(8, 0, 0.8));
        assert_eq!(
            screen.selected_text().unwrap().as_deref(),
            Some("keep this")
        );
        screen.feed(b"\r\nmore\r\nmore");
        assert_eq!(
            screen.selected_text().unwrap().as_deref(),
            Some("keep this")
        );
        // The row left the viewport but the text is still selected.
        screen.scroll_to_top();
        assert_eq!(
            screen.selected_text().unwrap().as_deref(),
            Some("keep this")
        );
    }

    #[test]
    fn soft_wrapped_rows_join() {
        let mut screen = Screen::new(10, 4).unwrap();
        screen.resize(10, 4, 10, 20).unwrap();
        screen.feed(b"0123456789abcdefghij\r\nnext");
        drag(&mut screen, at(0, 0, 0.2), at(9, 1, 0.8));
        assert_eq!(
            screen.selected_text().unwrap().as_deref(),
            Some("0123456789abcdefghij")
        );
    }

    /// Selects the first row from column 2 to 7 ("llo wo").
    fn select_llo_wo(screen: &mut Screen) {
        drag(screen, at(2, 0, 0.2), at(7, 0, 0.8));
        assert_eq!(screen.selected_text().unwrap().as_deref(), Some("llo wo"));
    }

    #[test]
    fn output_on_other_rows_keeps_the_selection() {
        let mut screen = screen();
        screen.feed(b"hello world\r\nsecond line");
        select_llo_wo(&mut screen);
        screen.feed(b"\x1b[4;1Hbelow\x1b[2;1Hsecond");
        assert_eq!(screen.selected_text().unwrap().as_deref(), Some("llo wo"));
    }

    #[test]
    fn output_that_overwrites_a_selected_cell_clears_the_selection() {
        let mut screen = screen();
        screen.feed(b"hello world");
        select_llo_wo(&mut screen);
        screen.feed(b"\x1b[1;4HX");
        assert!(!screen.has_selection());
        assert_eq!(screen.selected_text().unwrap(), None);
    }

    #[test]
    fn erasing_selected_cells_clears_the_selection() {
        let mut screen = screen();
        screen.feed(b"hello world");
        select_llo_wo(&mut screen);
        screen.feed(b"\x1b[1;1H\x1b[K");
        assert!(!screen.has_selection());
    }

    #[test]
    fn dirty_flags_from_before_the_selection_do_not_clear_it() {
        let mut screen = screen();
        // Written, never drawn: the row is dirty when the selection starts.
        screen.feed(b"hello world");
        select_llo_wo(&mut screen);
        screen.feed(b"\x1b[3;1Hother");
        assert!(screen.has_selection());
    }

    #[test]
    fn scrolling_keeps_the_selection() {
        let mut screen = screen();
        screen.feed(b"keep this\r\nline 2\r\nline 3\r\nline 4\r\nline 5");
        drag(&mut screen, at(0, 0, 0.2), at(8, 0, 0.8));
        // Output scrolls the selected row into the scrollback.
        for _ in 0..3 {
            screen.feed(b"\r\nmore");
            assert_eq!(
                screen.selected_text().unwrap().as_deref(),
                Some("keep this")
            );
        }
        // Scrolling the viewport changes no cells.
        screen.scroll_to_top();
        screen.scroll_to_bottom();
        screen.scroll_rows(-1);
        assert!(screen.has_selection());
    }

    #[test]
    fn a_selection_in_the_scrollback_survives_output_at_the_bottom() {
        let mut screen = screen();
        for i in 0..30 {
            screen.feed(format!("row {i}\r\n").as_bytes());
        }
        screen.scroll_to_top();
        drag(&mut screen, at(0, 0, 0.2), at(4, 1, 0.8));
        let text = screen.selected_text().unwrap();
        assert_eq!(text.as_deref(), Some("row 0\nrow 1"));
        screen.feed(b"more\r\nmore\x1b[1;1Hover the top of the screen");
        assert!(screen.has_selection());
    }

    #[test]
    fn a_selection_that_reaches_into_the_screen_is_cleared_by_output_there() {
        let mut screen = screen();
        for i in 0..8 {
            screen.feed(format!("row {i}\r\n").as_bytes());
        }
        screen.scroll_to_top();
        drag(&mut screen, at(0, 0, 0.2), at(4, 4, 0.8));
        screen.scroll_to_bottom();
        screen.feed(b"\x1b[1;1Hx");
        assert!(!screen.has_selection());
    }

    #[test]
    fn output_on_a_selected_row_outside_the_selected_cells_keeps_the_selection() {
        let mut screen = screen();
        screen.feed(b"hello world");
        select_llo_wo(&mut screen);
        // Same characters again, and text after the selected cells; the
        // cursor moves away from the row.
        screen.feed(b"\x1b[1;3Hllo wo\x1b[1;12H!\x1b[4;1H");
        assert_eq!(screen.selected_text().unwrap().as_deref(), Some("llo wo"));
    }

    #[test]
    fn output_that_scrolls_a_long_selection_without_changing_it_keeps_it() {
        let mut screen = Screen::new(80, 24).unwrap();
        screen.resize(80, 24, 10, 20).unwrap();
        let mut text = String::new();
        for i in 0..300 {
            let _ = write!(text, "line {i}\r\n");
        }
        screen.feed(text.as_bytes());
        // From line 100 (in the scrollback) to row 20 of the screen: about
        // 200 rows, so the selection has a digest.
        screen.scroll_to_top();
        screen.scroll_rows(100);
        screen.selection_press(at(0, 0, 0.2), at_time(0)).unwrap();
        screen.scroll_to_bottom();
        screen.selection_drag(at(79, 20, 0.8)).unwrap();
        assert!(screen.selection_digest.is_some());
        let before = screen.selected_text().unwrap();
        // The cursor visits a selected row (which makes it dirty), then
        // output on the last row scrolls the selection up.
        for _ in 0..5 {
            screen.feed(b"\x1b[5;1H\x1b[24;1Hmore\r\n");
            assert_eq!(screen.selected_text().unwrap(), before);
        }
    }

    /// A screen with `lines` lines of scrollback and a selection from the
    /// first line to the last row of the screen (`to_screen`) or to a row
    /// that is 600 lines down in the scrollback.
    fn huge_selection(lines: usize, to_screen: bool) -> Screen {
        let mut screen = Screen::new(80, 24).unwrap();
        screen.resize(80, 24, 10, 20).unwrap();
        for chunk in 0..lines / 1000 {
            let mut text = String::new();
            for i in 0..1000 {
                let _ = write!(text, "line {}\r\n", chunk * 1000 + i);
            }
            screen.feed(text.as_bytes());
        }
        screen.scroll_to_top();
        screen.selection_press(at(0, 0, 0.2), at_time(0)).unwrap();
        if to_screen {
            screen.scroll_to_bottom();
        } else {
            screen.scroll_rows(600);
        }
        screen
            .selection_drag(Pointer { x: 790.0, y: 470.0 })
            .unwrap();
        screen
    }

    #[test]
    fn a_huge_selection_has_no_digest_and_a_dirty_row_clears_it() {
        let mut screen = huge_selection(3000, true);
        assert!(screen.has_selection());
        assert_eq!(screen.selection_digest, None);
        // Output that scrolls, and output that touches no selected row (the
        // selection ends at the last row, so any write is on one).
        screen.feed(b"x\r\nx\r\n");
        assert!(!screen.has_selection());
    }

    #[test]
    fn a_huge_selection_in_the_scrollback_costs_little_per_feed() {
        let mut screen = huge_selection(100_000, false);
        assert!(screen.has_selection());
        // The check looks at the active area only. The output also prunes
        // the scrollback, which shortens the selection but does not clear it.
        let start = std::time::Instant::now();
        for _ in 0..20_000 {
            screen.feed(b"x\r\n");
        }
        let took = start.elapsed();
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert!(screen.has_selection());
    }

    #[test]
    fn positions_outside_the_grid_and_bad_values_do_not_panic() {
        let mut screen = screen();
        screen.feed(b"hello");
        let far = Pointer { x: 1e9, y: -1e9 };
        screen.selection_press(far, at_time(0)).unwrap();
        screen.selection_drag(Pointer { x: -5.0, y: 1e12 }).unwrap();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let p = Pointer { x: bad, y: bad };
            screen.selection_press(p, at_time(1)).unwrap();
            screen.selection_drag(p).unwrap();
            screen.selection_release(p).unwrap();
        }
        screen.selection_release(far).unwrap();
        let _ = screen.selected_text().unwrap();
        screen.clear_selection();
        assert!(!screen.has_selection());
        // Autoscroll ticks without a drag, and with bad positions.
        screen.selection_press(far, at_time(5000)).unwrap();
        screen.selection_drag(far).unwrap();
        for p in [
            Pointer {
                x: f64::NAN,
                y: 0.0,
            },
            Pointer {
                x: 0.0,
                y: f64::NEG_INFINITY,
            },
            far,
        ] {
            let _ = screen.selection_autoscroll_tick(p).unwrap();
        }
        assert!(
            !screen
                .selection_autoscroll_tick(Pointer {
                    x: 0.0,
                    y: f64::NAN
                })
                .unwrap()
        );
    }

    /// The `screen()` with the lines `row 0` to `row 29` printed: the
    /// viewport shows `row 26` to `row 29` and an empty row.
    fn screen_with_rows() -> Screen {
        let mut screen = screen();
        for i in 0..30 {
            screen.feed(format!("row {i}\r\n").as_bytes());
        }
        screen
    }

    /// A position above the grid, in column 0.
    const ABOVE: Pointer = Pointer { x: 2.0, y: -30.0 };

    /// A position below the grid (5 rows of 20 pixels), in the right half
    /// of column 5.
    const BELOW: Pointer = Pointer { x: 58.0, y: 130.0 };

    /// The viewport's offset from the top of the scrollback, in rows.
    fn offset(screen: &Screen) -> usize {
        usize::try_from(screen.scroll_position().unwrap().offset).unwrap()
    }

    /// The selected text, empty without a selection.
    fn selected(screen: &Screen) -> String {
        screen.selected_text().unwrap().unwrap_or_default()
    }

    #[test]
    fn a_drag_above_the_grid_scrolls_up_one_row_per_tick() {
        let mut screen = screen_with_rows();
        let bottom = offset(&screen);
        // From the end of `row 28` up past the top edge.
        screen.selection_press(at(5, 2, 0.8), at_time(0)).unwrap();
        screen.selection_drag(ABOVE).unwrap();
        assert!(screen.selection_autoscroll());
        assert_eq!(selected(&screen), "row 26\nrow 27\nrow 28");
        for rows in 1..=3 {
            assert!(screen.selection_autoscroll_tick(ABOVE).unwrap());
            assert_eq!(offset(&screen), bottom - rows);
        }
        assert_eq!(
            selected(&screen),
            "row 23\nrow 24\nrow 25\nrow 26\nrow 27\nrow 28"
        );
        // The top edge itself (at most 1 pixel from it) also scrolls.
        screen.selection_drag(Pointer { x: 2.0, y: 1.0 }).unwrap();
        assert!(screen.selection_autoscroll());
    }

    #[test]
    fn a_drag_below_the_grid_scrolls_down_one_row_per_tick() {
        let mut screen = screen_with_rows();
        screen.scroll_to_top();
        screen.selection_press(at(0, 1, 0.2), at_time(0)).unwrap();
        screen.selection_drag(BELOW).unwrap();
        assert!(screen.selection_autoscroll());
        assert_eq!(selected(&screen), "row 1\nrow 2\nrow 3\nrow 4");
        for rows in 1..=2 {
            assert!(screen.selection_autoscroll_tick(BELOW).unwrap());
            assert_eq!(offset(&screen), rows);
        }
        assert_eq!(
            selected(&screen),
            "row 1\nrow 2\nrow 3\nrow 4\nrow 5\nrow 6"
        );
        // The last pixel row of the grid also scrolls; the one above it
        // does not.
        screen.selection_drag(Pointer { x: 58.0, y: 99.5 }).unwrap();
        assert!(screen.selection_autoscroll());
        screen.selection_drag(Pointer { x: 58.0, y: 98.5 }).unwrap();
        assert!(!screen.selection_autoscroll());
    }

    #[test]
    fn the_autoscroll_ends_inside_the_grid_at_the_release_and_at_a_clear() {
        let mut screen = screen_with_rows();
        let ends: [fn(&mut Screen); 3] = [
            |s| s.selection_drag(at(0, 1, 0.2)).unwrap(),
            |s| s.selection_release(ABOVE).unwrap(),
            Screen::clear_selection,
        ];
        for (i, end) in ends.into_iter().enumerate() {
            let time = at_time(1000 * u64::try_from(i).unwrap());
            screen.selection_press(at(5, 2, 0.8), time).unwrap();
            screen.selection_drag(ABOVE).unwrap();
            assert!(screen.selection_autoscroll(), "end {i}");
            end(&mut screen);
            assert!(!screen.selection_autoscroll(), "end {i}");
            let before = offset(&screen);
            assert!(!screen.selection_autoscroll_tick(ABOVE).unwrap(), "end {i}");
            assert_eq!(offset(&screen), before, "end {i}");
        }
    }

    #[test]
    fn at_the_top_of_the_scrollback_a_tick_changes_nothing() {
        let mut screen = screen_with_rows();
        screen.scroll_to_top();
        screen.selection_press(at(4, 2, 0.8), at_time(0)).unwrap();
        screen.selection_drag(ABOVE).unwrap();
        assert_eq!(selected(&screen), "row 0\nrow 1\nrow 2");
        let mut frame = Frame::default();
        screen.read_frame(&mut frame, |_, _| true).unwrap();
        assert!(screen.selection_autoscroll_tick(ABOVE).unwrap());
        assert_eq!(offset(&screen), 0);
        assert_eq!(selected(&screen), "row 0\nrow 1\nrow 2");
        // The same selection is not set again: nothing to redraw.
        assert!(!screen.needs_redraw());
    }

    #[test]
    fn output_between_ticks_moves_the_end_to_the_new_row_under_the_pointer() {
        let mut screen = screen();
        // `row 0` to `row 29`; the last row shows `row 29`.
        let rows: Vec<String> = (0..30).map(|i| format!("row {i}")).collect();
        screen.feed(rows.join("\r\n").as_bytes());
        // From `row 27` to below the grid.
        screen.selection_press(at(0, 2, 0.2), at_time(0)).unwrap();
        screen.selection_drag(BELOW).unwrap();
        assert_eq!(selected(&screen), "row 27\nrow 28\nrow 29");
        // A new line under the selection: the selected text stays, and the
        // last row now shows `row 30`.
        screen.feed(b"\r\nrow 30");
        assert_eq!(selected(&screen), "row 27\nrow 28\nrow 29");
        assert!(screen.selection_autoscroll_tick(BELOW).unwrap());
        assert_eq!(selected(&screen), "row 27\nrow 28\nrow 29\nrow 30");
    }

    #[test]
    fn in_the_alternate_screen_a_tick_scrolls_nothing() {
        let mut screen = screen_with_rows();
        screen.feed(b"\x1b[?1049h\x1b[Ha\r\nb\r\nc\r\nd\r\ne");
        let before = screen.scroll_position();
        screen.selection_press(at(0, 3, 0.8), at_time(0)).unwrap();
        screen.selection_drag(ABOVE).unwrap();
        assert!(screen.selection_autoscroll_tick(ABOVE).unwrap());
        assert_eq!(screen.scroll_position(), before);
        assert_eq!(selected(&screen), "a\nb\nc\nd");
    }

    #[test]
    fn word_and_line_drags_grow_by_words_and_lines_while_they_scroll() {
        // A double click on `28` of `row 28`, then a drag to column 0
        // above the grid: the selection starts at the word `row`. A triple
        // click selects whole lines.
        for clicks in [2, 3] {
            let mut screen = screen_with_rows();
            let p = at(4, 2, 0.5);
            for i in 0..clicks {
                if i > 0 {
                    screen.selection_release(p).unwrap();
                }
                screen.selection_press(p, at_time(i * 100)).unwrap();
            }
            screen.selection_drag(ABOVE).unwrap();
            assert_eq!(selected(&screen), "row 26\nrow 27\nrow 28", "{clicks}");
            for _ in 0..2 {
                assert!(screen.selection_autoscroll_tick(ABOVE).unwrap());
            }
            assert_eq!(
                selected(&screen),
                "row 24\nrow 25\nrow 26\nrow 27\nrow 28",
                "{clicks} clicks"
            );
        }
    }

    #[test]
    fn selected_rows_are_dirty_in_the_next_frame() {
        let mut screen = screen();
        screen.feed(b"hello world\r\nsecond line");
        let mut frame = Frame::default();
        screen.read_frame(&mut frame, |_, _| true).unwrap();
        assert!(frame.rows.iter().all(|r| r.selection.is_none()));
        drag(&mut screen, at(2, 0, 0.2), at(4, 0, 0.8));
        assert!(screen.needs_redraw());
        screen.read_frame(&mut frame, |_, _| false).unwrap();
        assert_eq!(frame.rows.first().and_then(|r| r.selection), Some((2, 4)));
        assert!(frame.rows.first().is_some_and(|r| r.dirty));
        // Clearing makes the row dirty again.
        screen.clear_selection();
        assert!(screen.needs_redraw());
        screen.read_frame(&mut frame, |_, _| false).unwrap();
        assert!(
            frame
                .rows
                .first()
                .is_some_and(|r| r.dirty && r.selection.is_none())
        );
    }
}
