//! What the renderer needs to draw one frame, as plain data.
//!
//! [`Screen::read_frame`](crate::Screen::read_frame) fills a [`Frame`] from
//! the libghostty-vt render state: default colors, cursor, and per row its
//! identity, its dirty flag and (when the caller asks for them) its cells.
//! The types here do not depend on libghostty-vt or GTK, so that the `sat`
//! crate draws without the engine's API, and tests can build frames by
//! hand.
//!
//! Render state API: libghostty-vt `include/ghostty/vt/render.h` (row
//! identity, dirty tracking).

use libghostty_vt::{
    RenderState,
    render::{CellIteration, CellIterator, Dirty, ImageIterator, RowId, RowIterator},
    screen::{Cell as RawCell, CellContentTag, CellWide},
    style::{StyleColor, Underline as VtUnderline},
    terminal::CursorStyle,
};

use crate::{
    Error,
    image::{ImagePlacement, MAX_IMAGE_PLACEMENTS, PLACEHOLDER, read_placements},
};

/// The foreground color when the configuration sets none (Ghostty's
/// default).
pub const DEFAULT_FOREGROUND: Rgb = Rgb::new(0xff, 0xff, 0xff);

/// The background color when the configuration sets none (Ghostty's
/// default).
pub const DEFAULT_BACKGROUND: Rgb = Rgb::new(0x28, 0x2c, 0x34);

/// The longest grapheme cluster text that a cell keeps, in bytes. Longer
/// clusters (a program can attach thousands of combining marks to one
/// cell) are cut at a character boundary, so that one row cannot make
/// shaping arbitrarily slow.
const MAX_CLUSTER_BYTES: usize = 64;

/// An sRGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
}

impl Rgb {
    /// Creates a color from its components.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

impl From<libghostty_vt::color::Rgb> for Rgb {
    fn from(c: libghostty_vt::color::Rgb) -> Self {
        Self::new(c.r, c.g, c.b)
    }
}

impl From<Rgb> for libghostty_vt::color::Rgb {
    fn from(c: Rgb) -> Self {
        Self {
            r: c.r,
            g: c.g,
            b: c.b,
        }
    }
}

/// The underline style of a cell (SGR 4, 4:x, 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Underline {
    /// No underline.
    #[default]
    None,
    /// One straight line.
    Single,
    /// Two straight lines.
    Double,
    /// A wavy line.
    Curly,
    /// A dotted line.
    Dotted,
    /// A dashed line.
    Dashed,
}

/// The attributes of one cell, with palette colors resolved to RGB.
/// `None` colors mean "the default color".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "SGR attributes are independent flags"
)]
pub struct CellStyle {
    /// Foreground color.
    pub fg: Option<Rgb>,
    /// Background color.
    pub bg: Option<Rgb>,
    /// Underline color (SGR 58); `None` means the foreground color.
    pub underline_color: Option<Rgb>,
    /// Bold (SGR 1).
    pub bold: bool,
    /// Italic (SGR 3).
    pub italic: bool,
    /// Faint (SGR 2).
    pub faint: bool,
    /// Inverse (SGR 7).
    pub inverse: bool,
    /// Invisible (SGR 8).
    pub invisible: bool,
    /// Strikethrough (SGR 9).
    pub strikethrough: bool,
    /// Overline (SGR 53).
    pub overline: bool,
    /// Underline style.
    pub underline: Underline,
}

/// One cell that the renderer draws. Spacer cells after wide characters
/// are not listed; the wide cell covers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cell {
    /// Start of the cell's text in [`Row::text`], in bytes. The text ends
    /// where the next cell's text starts (or at the end of the row text).
    pub byte: u32,
    /// Column of the cell.
    pub col: u16,
    /// True for a character that takes two columns.
    pub wide: bool,
    /// The attributes.
    pub style: CellStyle,
}

impl Cell {
    /// Number of columns that the cell covers: 1 or 2.
    pub fn span(&self) -> u16 {
        if self.wide { 2 } else { 1 }
    }
}

/// An opaque identity of a row that stays the same while the row stays
/// on the screen (also when it moves, for example on scroll).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RowKey(RowId);

/// One row of a [`Frame`].
#[derive(Debug, Clone, Default)]
pub struct Row {
    /// The row identity; `None` only in a row that was never read.
    pub key: Option<RowKey>,
    /// The row changed since the last frame, or the whole frame must be
    /// redrawn.
    pub dirty: bool,
    /// True when `text` and `cells` hold this row's content. Rows that the
    /// caller did not ask for keep them empty.
    pub has_cells: bool,
    /// The text of all cells, one grapheme cluster (or a space for an empty
    /// cell) per cell.
    pub text: String,
    /// The cells, in column order.
    pub cells: Vec<Cell>,
    /// The columns that the selection covers in this row, first and last
    /// (inclusive); `None` when the row has no selected cell. Set for every
    /// row, whether or not its cells were read. libghostty-vt marks the
    /// rows dirty when the selection changes.
    pub selection: Option<(u16, u16)>,
}

impl Row {
    /// The text of cell `index`, or `""` when there is no such cell.
    pub fn cell_text(&self, index: usize) -> &str {
        let Some(cell) = self.cells.get(index) else {
            return "";
        };
        let end = self
            .cells
            .get(index + 1)
            .map_or(self.text.len(), |next| next.byte as usize);
        self.text.get(cell.byte as usize..end).unwrap_or("")
    }
}

/// The cursor shape (DECSCUSR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CursorShape {
    /// A filled block.
    #[default]
    Block,
    /// A vertical bar at the left edge of the cell.
    Bar,
    /// A line at the bottom of the cell.
    Underline,
    /// The outline of a block.
    BlockHollow,
}

/// The cursor as the renderer draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Cursor {
    /// Column and row in the viewport, when the cursor is in the viewport
    /// and visible (DECTCEM).
    pub position: Option<(u16, u16)>,
    /// The cursor is on the second cell of a wide character.
    pub at_wide_tail: bool,
    /// The shape.
    pub shape: CursorShape,
    /// The cursor color that the program set (OSC 12), if any.
    pub color: Option<Rgb>,
}

/// Everything that the renderer needs for one frame. Reuse one value for
/// all frames: [`Screen::read_frame`](crate::Screen::read_frame) keeps the
/// allocations of its rows.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// Columns of the screen.
    pub cols: u16,
    /// Default foreground color.
    pub foreground: Rgb,
    /// Default background color.
    pub background: Rgb,
    /// The cursor.
    pub cursor: Cursor,
    /// The rows of the viewport, top to bottom.
    pub rows: Vec<Row>,
    /// The image placements on the viewport in drawing order (layer, then
    /// z-index), at most [`MAX_IMAGE_PLACEMENTS`]. libghostty-vt reads
    /// them again only when `images_generation` is out of date; otherwise
    /// the list of the previous frame stays.
    pub images: Vec<ImagePlacement>,
    /// The render state generation that `images` was read at; `None` for
    /// a frame that was never read.
    pub images_generation: Option<u64>,
}

/// The render state and the iterators that read it, kept between frames.
pub(crate) struct Reader {
    state: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    grapheme: String,
    images: ImageIterator<'static>,
    /// The image list generation of the last frame that
    /// [`Reader::read`] produced.
    last_images: Option<u64>,
    /// The warning about a capped image list was logged.
    cap_logged: bool,
    /// The cursor of the last frame that [`Reader::read`] produced.
    last_cursor: Option<Cursor>,
    /// The default colors (foreground, background) of that frame.
    /// libghostty-vt does not mark rows dirty when a program changes them
    /// (OSC 10, OSC 11), but every row that uses them looks different.
    last_defaults: Option<(Rgb, Rgb)>,
}

fn rgb_opt(c: Option<libghostty_vt::color::Rgb>) -> Option<Rgb> {
    c.map(Rgb::from)
}

fn cursor_shape(style: CursorStyle) -> CursorShape {
    match style {
        CursorStyle::Bar => CursorShape::Bar,
        CursorStyle::Underline => CursorShape::Underline,
        CursorStyle::BlockHollow => CursorShape::BlockHollow,
        // `Block`, and styles that a later libghostty-vt may add.
        _ => CursorShape::Block,
    }
}

impl From<CursorShape> for CursorStyle {
    fn from(shape: CursorShape) -> Self {
        match shape {
            CursorShape::Block => CursorStyle::Block,
            CursorShape::Bar => CursorStyle::Bar,
            CursorShape::Underline => CursorStyle::Underline,
            CursorShape::BlockHollow => CursorStyle::BlockHollow,
        }
    }
}

fn underline(u: VtUnderline) -> Underline {
    match u {
        VtUnderline::Single => Underline::Single,
        VtUnderline::Double => Underline::Double,
        VtUnderline::Curly => Underline::Curly,
        VtUnderline::Dotted => Underline::Dotted,
        VtUnderline::Dashed => Underline::Dashed,
        // `None`, and kinds that a later libghostty-vt may add.
        _ => Underline::None,
    }
}

/// Cuts `s` to at most `max` bytes, at a character boundary.
pub(crate) fn truncate_at_char(s: &mut String, max: usize) {
    if s.len() > max {
        let mut end = max;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
}

impl Reader {
    pub(crate) fn new() -> Result<Self, Error> {
        crate::init();
        Ok(Self {
            state: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
            grapheme: String::new(),
            images: ImageIterator::new()?,
            last_images: None,
            cap_logged: false,
            last_cursor: None,
            last_defaults: None,
        })
    }

    /// Updates the render state from `terminal` and tells whether the next
    /// frame differs from the last one that [`Reader::read`] produced.
    pub(crate) fn changed(
        &mut self,
        terminal: &libghostty_vt::Terminal<'static>,
    ) -> Result<bool, Error> {
        let snap = self.state.update(terminal)?;
        if snap.dirty()? != Dirty::Clean {
            return Ok(true);
        }
        // A new image, a moved one, new pixels (an animation frame).
        if self.last_images != Some(snap.image_placements_generation()?) {
            return Ok(true);
        }
        let colors = snap.colors()?;
        let defaults = (colors.foreground.into(), colors.background.into());
        if self.last_defaults != Some(defaults) {
            return Ok(true);
        }
        let cursor = read_cursor(&snap)?;
        Ok(self.last_cursor != Some(cursor))
    }

    /// Fills `frame` (see [`crate::Screen::read_frame`]).
    pub(crate) fn read(
        &mut self,
        terminal: &libghostty_vt::Terminal<'static>,
        frame: &mut Frame,
        mut want: impl FnMut(RowKey, bool) -> bool,
    ) -> Result<(), Error> {
        // Note: `changed` updated the render state already when the caller
        // asked `Screen::needs_redraw` first; a second update is cheap.
        let snap = self.state.update(terminal)?;
        let colors = snap.colors()?;
        let defaults: (Rgb, Rgb) = (colors.foreground.into(), colors.background.into());
        // New default colors change every row that uses them: all dirty.
        let full = snap.dirty()? == Dirty::Full || self.last_defaults != Some(defaults);
        let cursor = read_cursor(&snap)?;
        frame.cols = snap.cols()?;
        (frame.foreground, frame.background) = defaults;
        frame.cursor = cursor;
        let cursor_row = cursor.position.map(|(_, y)| usize::from(y));
        let mut count = 0usize;
        {
            let mut rows = self.rows.update(&snap)?;
            while let Some(row) = rows.next() {
                if frame.rows.len() <= count {
                    frame.rows.push(Row::default());
                }
                let Some(out) = frame.rows.get_mut(count) else {
                    break;
                };
                let key = RowKey(row.id()?);
                out.selection = row.selection()?.map(|s| (s.start_x, s.end_x));
                let dirty = full || row.dirty()?;
                out.key = Some(key);
                out.dirty = dirty;
                out.text.clear();
                out.cells.clear();
                out.has_cells = want(key, dirty) || cursor_row == Some(count);
                if out.has_cells {
                    let mut cells = self.cells.update(row)?;
                    read_cells(&mut cells, &colors.palette, &mut self.grapheme, out)?;
                }
                count += 1;
            }
        }
        frame.rows.truncate(count);
        let generation = snap.image_placements_generation()?;
        if frame.images_generation != Some(generation) {
            let capped = read_placements(&mut self.images, &snap, &mut frame.images)?;
            frame.images_generation = Some(generation);
            if capped && !self.cap_logged {
                self.cap_logged = true;
                log::warn!(
                    "more than {MAX_IMAGE_PLACEMENTS} image placements on the screen: \
                     the rest are not drawn"
                );
            }
        }
        self.last_images = Some(generation);
        snap.clean()?;
        self.last_cursor = Some(cursor);
        self.last_defaults = Some(defaults);
        Ok(())
    }
}

fn read_cursor(snap: &libghostty_vt::render::Snapshot<'_, '_>) -> Result<Cursor, Error> {
    let c = snap.cursor()?;
    let position = c.viewport.filter(|_| c.visible).map(|v| (v.x, v.y));
    Ok(Cursor {
        position,
        at_wide_tail: c.viewport.is_some_and(|v| v.at_wide_tail),
        shape: cursor_shape(c.visual_style),
        color: rgb_opt(snap.cursor_color()?),
    })
}

fn palette_color(color: StyleColor, palette: &[libghostty_vt::color::Rgb; 256]) -> Option<Rgb> {
    match color {
        StyleColor::None => None,
        StyleColor::Rgb(c) => Some(c.into()),
        StyleColor::Palette(index) => palette.get(usize::from(index.0)).map(|&c| c.into()),
    }
}

/// The style of one cell.
fn cell_style(
    raw: RawCell,
    cell: &CellIteration<'static, '_>,
    palette: &[libghostty_vt::color::Rgb; 256],
) -> Result<CellStyle, Error> {
    let mut style = CellStyle::default();
    if raw.has_styling().unwrap_or(false) {
        let s = cell.style()?;
        style = CellStyle {
            fg: rgb_opt(cell.fg_color()?),
            bg: rgb_opt(cell.bg_color()?),
            underline_color: palette_color(s.underline_color, palette),
            bold: s.bold,
            italic: s.italic,
            faint: s.faint,
            inverse: s.inverse,
            invisible: s.invisible,
            strikethrough: s.strikethrough,
            overline: s.overline,
            underline: underline(s.underline),
        };
    } else if matches!(
        raw.content_tag(),
        Ok(CellContentTag::BgColorPalette | CellContentTag::BgColorRgb)
    ) {
        style.bg = rgb_opt(cell.bg_color()?);
    }
    Ok(style)
}

/// Appends the text of one cell to `out.text`: its grapheme cluster, or a
/// space when it has none.
fn push_cell_text(
    raw: RawCell,
    wide: CellWide,
    cell: &CellIteration<'static, '_>,
    grapheme: &mut String,
    out: &mut Row,
) -> Result<(), Error> {
    let mut pushed = false;
    if wide != CellWide::SpacerHead && raw.has_text().unwrap_or(false) {
        cell.graphemes_utf8(grapheme)?;
        truncate_at_char(grapheme, MAX_CLUSTER_BYTES);
        // The terminal executes control characters and does not store
        // them; this keeps NUL and other controls out of the shaper
        // whatever the engine does.
        if grapheme.contains(char::is_control) {
            grapheme.retain(|c| !c.is_control());
        }
        // A cell of a placeholder image (kitty graphics, U=1) shows the
        // image, not the placeholder character or its marks.
        if grapheme.starts_with(PLACEHOLDER) {
            grapheme.clear();
        }
        if !grapheme.is_empty() {
            out.text.push_str(grapheme);
            pushed = true;
        }
    }
    if !pushed {
        out.text.push(' ');
    }
    Ok(())
}

/// Reads the cells of one row into `out`.
fn read_cells(
    cells: &mut CellIteration<'static, '_>,
    palette: &[libghostty_vt::color::Rgb; 256],
    grapheme: &mut String,
    out: &mut Row,
) -> Result<(), Error> {
    let mut col: u16 = 0;
    while let Some(cell) = cells.next() {
        let x = col;
        col = col.saturating_add(1);
        let raw = cell.raw_cell()?;
        let wide = raw.wide().unwrap_or(CellWide::Narrow);
        if wide == CellWide::SpacerTail {
            continue;
        }
        let style = cell_style(raw, cell, palette)?;
        let byte = u32::try_from(out.text.len()).unwrap_or(u32::MAX);
        push_cell_text(raw, wide, cell, grapheme, out)?;
        out.cells.push(Cell {
            byte,
            col: x,
            wide: wide == CellWide::Wide,
            style,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_keeps_whole_characters() {
        let mut s = "aé".repeat(40);
        truncate_at_char(&mut s, 64);
        assert!(s.len() <= 64);
        assert!(s.is_char_boundary(s.len()));
        let mut short = String::from("ab");
        truncate_at_char(&mut short, 64);
        assert_eq!(short, "ab");
    }

    #[test]
    fn cell_text_uses_the_next_cell_start() {
        let row = Row {
            key: None,
            dirty: true,
            has_cells: true,
            selection: None,
            text: "a界b".into(),
            cells: vec![
                Cell {
                    byte: 0,
                    col: 0,
                    ..Cell::default()
                },
                Cell {
                    byte: 1,
                    col: 1,
                    wide: true,
                    ..Cell::default()
                },
                Cell {
                    byte: 4,
                    col: 3,
                    ..Cell::default()
                },
            ],
        };
        assert_eq!(row.cell_text(0), "a");
        assert_eq!(row.cell_text(1), "界");
        assert_eq!(row.cell_text(2), "b");
        assert_eq!(row.cell_text(3), "");
    }
}
