//! Text on the cell grid (ADR 0006).
//!
//! One `pango::itemize` per row, with font attributes for bold and italic
//! runs; `pango::shape_full` per item; then every glyph is moved onto the
//! grid. The glyphs of one cell (or of a ligature that spans cells) form a
//! group; the group is centered in the columns that it covers (two for a
//! wide character), and its glyphs keep their positions relative to each
//! other (combining marks). Each glyph gets an absolute `x_offset` and a
//! width of 0, so that the order of glyphs (right-to-left items) does not
//! matter: each cluster stays in its cell. Fallback fonts (CJK, emoji) stay
//! on the grid the same way.
//!
//! The glyphs of each item become one `GskTextNode` per text run (color).

use gtk::{gdk, graphene, gsk, pango, prelude::*};
use sat_term::frame::Cell;

use super::model::{CellMetrics, DrawCell, FontVariant, Paint, TextRun};

/// Pango units per logical pixel.
const PANGO_UNITS: f64 = 1024.0;

/// The terminal font in its four variants.
#[derive(Debug, Clone)]
pub(crate) struct Fonts {
    variants: [pango::FontDescription; 4],
}

impl Fonts {
    /// The variants of `base`: regular, bold, italic, bold italic.
    pub(crate) fn new(base: &pango::FontDescription) -> Self {
        let variant = |v: FontVariant| {
            let mut d = base.clone();
            match v {
                FontVariant::Regular => {}
                FontVariant::Bold => d.set_weight(pango::Weight::Bold),
                FontVariant::Italic => d.set_style(pango::Style::Italic),
                FontVariant::BoldItalic => {
                    d.set_weight(pango::Weight::Bold);
                    d.set_style(pango::Style::Italic);
                }
            }
            d
        };
        Self {
            variants: FontVariant::ALL.map(variant),
        }
    }

    /// The description of `variant`.
    pub(crate) fn get(&self, variant: FontVariant) -> &pango::FontDescription {
        // `index` is 0..4 by construction.
        self.variants
            .get(variant.index())
            .unwrap_or(&self.variants[0])
    }
}

/// Converts a [`Paint`] to a GDK color.
pub(crate) fn rgba(p: Paint) -> gdk::RGBA {
    gdk::RGBA::new(
        f32::from(p.rgb.r) / 255.0,
        f32::from(p.rgb.g) / 255.0,
        f32::from(p.rgb.b) / 255.0,
        f32::from(p.alpha) / 255.0,
    )
}

/// What text drawing needs besides the row: the Pango context, the fonts
/// and the cell metrics.
pub(crate) struct TextEnv<'a> {
    /// The widget's Pango context.
    pub(crate) pango: &'a pango::Context,
    /// The font variants.
    pub(crate) fonts: &'a Fonts,
    /// The cell metrics.
    pub(crate) metrics: &'a CellMetrics,
}

/// The text of one row, as the shaper needs it.
pub(crate) struct RowText<'a> {
    /// All cell texts in order (see [`sat_term::frame::Row::text`]).
    pub(crate) text: &'a str,
    /// The cells, for the byte offsets of their texts.
    pub(crate) cells: &'a [Cell],
    /// The resolved cells, in the same order as `cells`.
    pub(crate) draw: &'a [DrawCell],
    /// The text runs over `draw`.
    pub(crate) runs: &'a [TextRun],
}

/// Buffers for shaping, kept between rows.
#[derive(Default)]
pub(crate) struct Shaper {
    /// For each byte of the row text: the index of its cell.
    byte_cell: Vec<u32>,
    /// For each cell: the index of its text run.
    cell_run: Vec<u32>,
    /// For each glyph of the current item: the index of its cell.
    glyph_cell: Vec<u32>,
    /// The cells that start a glyph group in the current item, sorted.
    starts: Vec<u32>,
    /// Per group: natural width and the pen position, in Pango units.
    groups: Vec<(i32, i32)>,
}

impl Shaper {
    /// Draws the text of `row` into `snapshot`, with the baseline at
    /// `metrics.ascent`. `color` replaces the run colors (for the text
    /// under a block cursor). Cells for which `skip` is true are not drawn
    /// (drawn in code elsewhere).
    pub(crate) fn draw(
        &mut self,
        snapshot: &gtk::Snapshot,
        env: &TextEnv<'_>,
        row: &RowText<'_>,
        color: Option<Paint>,
        skip: impl Fn(usize) -> bool,
    ) {
        let (ctx, fonts, metrics) = (env.pango, env.fonts, env.metrics);
        let text = row.text;
        let Ok(len) = i32::try_from(text.len()) else {
            return;
        };
        if len == 0 || row.cells.len() != row.draw.len() || row.draw.is_empty() {
            return;
        }
        self.map_bytes(row);
        let attrs = pango::AttrList::new();
        let mut base = pango::AttrFontDesc::new(fonts.get(FontVariant::Regular));
        base.set_start_index(0);
        base.set_end_index(u32::MAX);
        attrs.insert(base);
        for run in row.runs {
            if run.font == FontVariant::Regular {
                continue;
            }
            let (Some(start), Some(end)) = (byte_of(row, run.first), byte_of(row, run.end)) else {
                continue;
            };
            let mut a = pango::AttrFontDesc::new(fonts.get(run.font));
            a.set_start_index(start);
            a.set_end_index(end);
            attrs.insert(a);
        }
        let baseline = metrics.logical(f64::from(metrics.ascent));
        for item in pango::itemize(ctx, text, 0, len, &attrs, None) {
            let (Ok(off), Ok(item_len)) = (
                usize::try_from(item.offset()),
                usize::try_from(item.length()),
            ) else {
                continue;
            };
            let Some(item_text) = text.get(off..off.saturating_add(item_len)) else {
                continue;
            };
            if item_text.bytes().all(|b| b == b' ') {
                continue;
            }
            let mut glyphs = pango::GlyphString::new();
            pango::shape_full(item_text, Some(text), item.analysis(), &mut glyphs);
            if !self.place(&mut glyphs, off, off + item_len, row, metrics) {
                continue;
            }
            let font = item.analysis().font();
            self.emit(snapshot, &font, &glyphs, row, color, baseline, &skip);
        }
    }

    /// Fills `byte_cell` and `cell_run` for `row`.
    fn map_bytes(&mut self, row: &RowText<'_>) {
        let len = row.text.len();
        self.byte_cell.clear();
        self.byte_cell.resize(len + 1, 0);
        for (i, cell) in row.cells.iter().enumerate() {
            let start = (cell.byte as usize).min(len);
            let end = row
                .cells
                .get(i + 1)
                .map_or(len, |n| (n.byte as usize).min(len))
                .max(start);
            if let Some(bytes) = self.byte_cell.get_mut(start..end) {
                bytes.fill(i as u32);
            }
        }
        if let Some(last) = self.byte_cell.last_mut() {
            *last = row.cells.len() as u32;
        }
        self.cell_run.clear();
        self.cell_run.resize(row.draw.len(), u32::MAX);
        for (r, run) in row.runs.iter().enumerate() {
            if let Some(cells) = self.cell_run.get_mut(run.first..run.end) {
                cells.fill(r as u32);
            }
        }
    }

    /// Moves the glyphs of one item (bytes `start..end` of the row text)
    /// onto the grid. Returns false when the item has no usable glyphs.
    fn place(
        &mut self,
        glyphs: &mut pango::GlyphString,
        start: usize,
        end: usize,
        row: &RowText<'_>,
        metrics: &CellMetrics,
    ) -> bool {
        let cell_count = row.draw.len() as u32;
        self.glyph_cell.clear();
        for &cluster in glyphs.log_clusters() {
            let byte = start.saturating_add(usize::try_from(cluster).unwrap_or(0));
            let cell = self.byte_cell.get(byte).copied().unwrap_or(cell_count);
            self.glyph_cell.push(cell.min(cell_count.saturating_sub(1)));
        }
        if self.glyph_cell.is_empty() {
            return false;
        }
        self.starts.clear();
        self.starts.extend_from_slice(&self.glyph_cell);
        self.starts.sort_unstable();
        self.starts.dedup();
        let end_cell = self.byte_cell.get(end).copied().unwrap_or(cell_count);

        // Natural width of each group.
        self.groups.clear();
        self.groups.resize(self.starts.len(), (0, 0));
        for (info, cell) in glyphs.glyph_info().iter().zip(&self.glyph_cell) {
            if let Ok(g) = self.starts.binary_search(cell)
                && let Some(group) = self.groups.get_mut(g)
            {
                group.0 = group.0.saturating_add(info.geometry().width());
            }
        }

        // A float-to-int `as` cast saturates; the sums below saturate too, so
        // that extreme sizes cannot overflow (only huge grids get near).
        let to_units = |px: f32| (f64::from(px) * PANGO_UNITS).round() as i32;
        for (info, cell) in glyphs.glyph_info_mut().iter_mut().zip(&self.glyph_cell) {
            let Ok(g) = self.starts.binary_search(cell) else {
                continue;
            };
            let Some(first) = row.draw.get(*cell as usize) else {
                continue;
            };
            // The group covers the columns up to the next group's cell (a
            // ligature), and at least its own cell.
            let next_cell = self.starts.get(g + 1).copied().unwrap_or(end_cell);
            let end_col = row
                .draw
                .get(next_cell as usize)
                .map_or_else(|| last_col(row.draw), |c| c.col);
            let cols = end_col.saturating_sub(first.col).max(first.span);
            let left = to_units(metrics.x(first.col));
            let target = to_units(metrics.x(first.col.saturating_add(cols))).saturating_sub(left);
            let Some(group) = self.groups.get_mut(g) else {
                continue;
            };
            let geometry = info.geometry_mut();
            let x = left
                .saturating_add(target.saturating_sub(group.0) / 2)
                .saturating_add(group.1)
                .saturating_add(geometry.x_offset());
            group.1 = group.1.saturating_add(geometry.width());
            geometry.set_x_offset(x);
            geometry.set_width(0);
        }
        true
    }

    /// Appends one text node per run segment of the placed glyphs.
    #[expect(
        clippy::too_many_arguments,
        reason = "drawing state of one item; a struct would only rename it"
    )]
    fn emit(
        &self,
        snapshot: &gtk::Snapshot,
        font: &pango::Font,
        glyphs: &pango::GlyphString,
        row: &RowText<'_>,
        color: Option<Paint>,
        baseline: f32,
        skip: &impl Fn(usize) -> bool,
    ) {
        let run_of = |k: usize| -> Option<u32> {
            let cell = *self.glyph_cell.get(k)? as usize;
            if skip(cell) {
                return None;
            }
            let run = *self.cell_run.get(cell)?;
            row.runs
                .get(run as usize)
                .filter(|r| r.visible)
                .map(|_| run)
        };
        let n = self.glyph_cell.len();
        let mut k = 0;
        while k < n {
            let Some(run) = run_of(k) else {
                k += 1;
                continue;
            };
            let mut j = k + 1;
            while j < n && run_of(j) == Some(run) {
                j += 1;
            }
            let Some(paint) = color.or_else(|| row.runs.get(run as usize).map(|r| r.fg)) else {
                k = j;
                continue;
            };
            let segment;
            let glyphs_ref = if k == 0 && j == n {
                glyphs
            } else {
                segment = sub_glyphs(glyphs, k, j);
                &segment
            };
            if let Some(node) = gsk::TextNode::new(
                font,
                glyphs_ref,
                &rgba(paint),
                &graphene::Point::new(0.0, baseline),
            ) {
                snapshot.append_node(&node);
            }
            k = j;
        }
    }
}

/// The byte where the text of cell `index` starts (or the text length for
/// the index after the last cell), as a Pango index.
fn byte_of(row: &RowText<'_>, index: usize) -> Option<u32> {
    match row.cells.get(index) {
        Some(cell) => Some(cell.byte),
        None if index == row.cells.len() => u32::try_from(row.text.len()).ok(),
        None => None,
    }
}

/// The column after the last cell.
fn last_col(cells: &[DrawCell]) -> u16 {
    cells.last().map_or(0, |c| c.col.saturating_add(c.span))
}

/// A copy of `glyphs` in which only glyphs `start..end` draw: the others
/// become empty glyphs. A copy keeps the glyph attributes (for example the
/// color-glyph flag that GSK reads).
fn sub_glyphs(glyphs: &pango::GlyphString, start: usize, end: usize) -> pango::GlyphString {
    let mut out = glyphs.clone();
    for (i, info) in out.glyph_info_mut().iter_mut().enumerate() {
        if i < start || i >= end {
            info.set_glyph(pango::GLYPH_EMPTY);
        }
    }
    out
}
