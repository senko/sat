//! Pointer input of the terminal view: selecting text with the left
//! button, pasting with the middle button, and the clipboard commands
//! (ADR 0011).
//!
//! - Left button: press, drag and release go to the selection gesture of
//!   libghostty-vt (`sat_term::Screen::selection_press` and friends): a
//!   drag selects cells, a double click a word, a triple click a line, a
//!   plain click clears the selection. The renderer draws the selected
//!   cells inverted. When the button goes up and a selection exists, its
//!   text becomes the PRIMARY selection.
//! - Middle button: pastes the PRIMARY selection.
//! - Ctrl+Shift+C copies the selection to the CLIPBOARD, Ctrl+Shift+V pastes
//!   the CLIPBOARD ([`crate::input::intercept`]).
//!
//! [`pointer_target`] is the one place that decides where pointer events go:
//! the selection now; mouse reports to programs that ask for them (backlog
//! T4) add a case there (with Shift forcing the selection, as in other
//! terminals).
//!
//! The same code runs for real pointer events and for the automation
//! methods `MouseClick` and `MouseDrag` ([`TerminalView::click_cell`],
//! [`TerminalView::drag_cells`]), which convert cells to view coordinates.
//! Gesture times come from a monotonic clock, not from GDK events.

use anyhow::{anyhow, bail};
use gtk::{gdk, prelude::*, subclass::prelude::ObjectSubclassIsExt as _};
use sat_term::Pointer;

use super::TerminalView;
use crate::clipboard::{self, Kind};

/// The most clicks that one `click_cell` call makes (single, double,
/// triple).
const MAX_CLICKS: u32 = 3;

/// Where pointer events go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PointerTarget {
    /// The selection of the terminal.
    Selection,
}

/// Chooses the target. Mouse reporting (backlog T4) adds `Report` here:
/// when the program turned a mouse mode on and Shift is not held.
fn pointer_target() -> PointerTarget {
    PointerTarget::Selection
}

impl TerminalView {
    /// Connects the click and drag controllers. Grouped, so that the focus
    /// click and the selection drag do not deny each other.
    pub(super) fn setup_pointer(&self) {
        let click = gtk::GestureClick::new();
        click.set_button(0);
        let weak = self.downgrade();
        click.connect_pressed(move |gesture, _, _, _| {
            let Some(view) = weak.upgrade() else { return };
            view.grab_focus();
            if gesture.current_button() == gdk::BUTTON_MIDDLE
                && pointer_target() == PointerTarget::Selection
            {
                view.paste_from(Kind::Primary);
            }
        });

        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        drag.group_with(&click);
        let weak = self.downgrade();
        drag.connect_drag_begin(move |_, x, y| {
            if let Some(view) = weak.upgrade() {
                view.pointer_press(x, y);
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_update(move |gesture, dx, dy| {
            if let (Some(view), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
                view.pointer_drag(x + dx, y + dy);
            }
        });
        let weak = self.downgrade();
        drag.connect_drag_end(move |gesture, dx, dy| {
            if let (Some(view), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
                view.pointer_release(x + dx, y + dy);
            }
        });
        self.add_controller(click);
        self.add_controller(drag);
    }

    /// A view coordinate (logical pixels) as a pointer position in device
    /// pixels from the top left of the grid.
    fn device_point(&self, x: f64, y: f64) -> Pointer {
        let scale = self.scale();
        Pointer {
            x: x * scale,
            y: y * scale,
        }
    }

    /// The left button went down at view coordinates `x`, `y`.
    fn pointer_press(&self, x: f64, y: f64) {
        self.grab_focus();
        if pointer_target() != PointerTarget::Selection {
            return;
        }
        let time = self
            .imp()
            .epoch
            .get_or_init(std::time::Instant::now)
            .elapsed();
        if let Some(terminal) = self.terminal() {
            terminal.selection_press(self.device_point(x, y), time);
        }
    }

    /// The pointer moved to `x`, `y` with the left button down.
    fn pointer_drag(&self, x: f64, y: f64) {
        if let Some(terminal) = self.terminal() {
            terminal.selection_drag(self.device_point(x, y));
        }
    }

    /// The left button went up at `x`, `y`. A selection that exists now
    /// becomes the PRIMARY selection.
    fn pointer_release(&self, x: f64, y: f64) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        terminal.selection_release(self.device_point(x, y));
        match terminal.selected_text() {
            Ok(Some(text)) if !text.is_empty() => {
                clipboard::set_text(&self.display(), Kind::Primary, &text);
            }
            Ok(_) => {}
            Err(e) => log::warn!("cannot read the selection: {e}"),
        }
    }

    /// Copies the selection to the CLIPBOARD. Does nothing without a
    /// selection.
    pub(super) fn copy_selection(&self) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        match terminal.selected_text() {
            Ok(Some(text)) if !text.is_empty() => {
                clipboard::set_text(&self.display(), Kind::Clipboard, &text);
            }
            Ok(_) => {}
            Err(e) => log::warn!("cannot read the selection: {e}"),
        }
    }

    /// Pastes the text of a clipboard into the shell. The read is
    /// asynchronous; a clipboard without text pastes nothing.
    pub(super) fn paste_from(&self, kind: Kind) {
        let weak = self.downgrade();
        clipboard::read_text(&self.display(), kind, move |result| {
            let Some(view) = weak.upgrade() else { return };
            match result {
                Ok(Some(text)) if !text.is_empty() => view.paste_text(&text),
                Ok(_) => {}
                Err(e) => log::debug!("cannot read the clipboard: {e}"),
            }
        });
    }

    /// Pastes `text` into the shell; logs a failure.
    fn paste_text(&self, text: &str) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        if terminal.has_ended() {
            return;
        }
        if let Err(e) = terminal.paste(text) {
            log::warn!("cannot paste: {e}");
        }
    }

    /// The selected text, `None` without a selection. For the automation
    /// interface.
    pub(crate) fn selection_text(&self) -> anyhow::Result<Option<String>> {
        let terminal = self
            .terminal()
            .ok_or_else(|| anyhow!("the view has no terminal"))?;
        Ok(terminal.selected_text()?)
    }

    /// The center of cell `col`, `row` and the cell size, as view
    /// coordinates (logical pixels). Fails for a cell outside the grid.
    fn cell_point(&self, col: u32, row: u32, fx: f64, fy: f64) -> anyhow::Result<(f64, f64)> {
        let (cols, rows) = self
            .grid_size()
            .ok_or_else(|| anyhow!("the view has no size yet"))?;
        if col >= u32::from(cols) || row >= u32::from(rows) {
            bail!("cell {col},{row} is outside the {cols}x{rows} grid");
        }
        let metrics = self
            .metrics()
            .ok_or_else(|| anyhow!("the renderer is busy"))?;
        let scale = metrics.scale.max(1.0);
        Ok((
            (f64::from(col) + fx) * f64::from(metrics.width) / scale,
            (f64::from(row) + fy) * f64::from(metrics.height) / scale,
        ))
    }

    /// Clicks `count` times (1 to 3) with `button` (1 left, 2 middle, 3
    /// right) at the middle of cell `col`, `row`, through the code of the
    /// real pointer events. The right button does nothing yet. For the
    /// automation interface.
    pub(crate) fn click_cell(
        &self,
        col: u32,
        row: u32,
        button: u32,
        count: u32,
    ) -> anyhow::Result<()> {
        if !(1..=MAX_CLICKS).contains(&count) {
            bail!("the click count must be 1 to {MAX_CLICKS}, not {count}");
        }
        let (x, y) = self.cell_point(col, row, 0.5, 0.5)?;
        match button {
            1 => {
                for _ in 0..count {
                    self.pointer_press(x, y);
                    self.pointer_release(x, y);
                }
            }
            2 => {
                self.grab_focus();
                for _ in 0..count {
                    self.paste_from(Kind::Primary);
                }
            }
            3 => {}
            _ => bail!("the button must be 1, 2 or 3, not {button}"),
        }
        Ok(())
    }

    /// Drags with the left button from cell `from` to cell `to` (column,
    /// row), selecting both cells and everything between them: the press
    /// is in the near part of the first cell and the release in the far
    /// part of the last one, in the direction of the drag. For the
    /// automation interface.
    pub(crate) fn drag_cells(&self, from: (u32, u32), to: (u32, u32)) -> anyhow::Result<()> {
        // Which part of a cell the pointer is in decides whether the
        // selection includes the cell (libghostty-vt: the cell is included
        // when the pointer is in the half that faces the selection).
        let forward = (to.1, to.0) >= (from.1, from.0);
        let (near, far) = if forward { (0.25, 0.75) } else { (0.75, 0.25) };
        let (x0, y0) = self.cell_point(from.0, from.1, near, 0.5)?;
        let (x1, y1) = self.cell_point(to.0, to.1, far, 0.5)?;
        self.pointer_press(x0, y0);
        self.pointer_drag(x1, y1);
        self.pointer_release(x1, y1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_events_go_to_the_selection() {
        assert_eq!(pointer_target(), PointerTarget::Selection);
    }
}
