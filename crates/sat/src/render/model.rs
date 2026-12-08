//! The parts of the renderer that need no GTK: cell metrics in device
//! pixels, color resolution of cell attributes, and the merging of cells
//! into runs (backgrounds, decorations, text).
//!
//! SGR attributes: <https://invisible-island.net/xterm/ctlseqs/ctlseqs.html>
//! ("Character Attributes"); underline styles 4:x from the kitty
//! documentation, <https://sw.kovidgoyal.net/kitty/underlines/>.

use sat_term::frame::{Cell, CellStyle, CursorShape, Rgb, Underline};

/// Pango units per pixel (`PANGO_SCALE`).
const PANGO_UNITS: f64 = 1024.0;

/// The largest grid (columns, rows) that the widget gives the terminal.
pub(crate) const MAX_GRID: (u16, u16) = (1000, 500);

/// Opacity of faint text (SGR 2), as Ghostty's default `faint-opacity`.
pub(crate) const FAINT_ALPHA: u8 = 128;

/// Font values that Pango reports for the terminal font at the device
/// scale (font size × scale), in Pango units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct FontValues {
    /// Width of a digit: the advance of every cell in a monospace font.
    pub(crate) digit_width: i32,
    /// Distance from the top of the line to the baseline.
    pub(crate) ascent: i32,
    /// Distance from the baseline to the bottom of the line.
    pub(crate) descent: i32,
    /// Distance from the baseline up to the top of the underline
    /// (negative: below the baseline).
    pub(crate) underline_position: i32,
    /// Thickness of the underline.
    pub(crate) underline_thickness: i32,
    /// Distance from the baseline up to the top of the strikethrough.
    pub(crate) strikethrough_position: i32,
    /// Thickness of the strikethrough.
    pub(crate) strikethrough_thickness: i32,
}

/// The size of a cell and the positions of lines in it, in whole device
/// pixels, so that cells, backgrounds and lines align with the pixel grid
/// at any scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CellMetrics {
    /// Device pixels per logical pixel.
    pub(crate) scale: f64,
    /// Cell width.
    pub(crate) width: u32,
    /// Cell height.
    pub(crate) height: u32,
    /// Baseline, from the top of the cell.
    pub(crate) ascent: u32,
    /// Top of the underline, from the top of the cell.
    pub(crate) underline_top: u32,
    /// Thickness of underlines and of the bar and underline cursors.
    pub(crate) line_thickness: u32,
    /// Top of the strikethrough, from the top of the cell.
    pub(crate) strike_top: u32,
    /// Thickness of the strikethrough.
    pub(crate) strike_thickness: u32,
}

/// Pango units to whole device pixels, rounded.
fn round_px(units: i32) -> i64 {
    (f64::from(units) / PANGO_UNITS).round() as i64
}

/// Pango units to whole device pixels, rounded up.
fn ceil_px(units: i32) -> i64 {
    (f64::from(units) / PANGO_UNITS).ceil() as i64
}

/// Clamps a pixel value into `lo..=hi` and converts it.
fn clamp_px(v: i64, lo: u32, hi: u32) -> u32 {
    u32::try_from(v.clamp(i64::from(lo), i64::from(hi.max(lo)))).unwrap_or(lo)
}

impl CellMetrics {
    /// The largest cell side that sat accepts, in device pixels. A broken
    /// font cannot make the grid huge.
    const MAX_SIDE: u32 = 1024;

    /// Computes the metrics from the font values of the font at size ×
    /// `scale`. Width: the digit width, rounded. Height: ascent and
    /// descent, each rounded up. Lines are at least one device pixel thick
    /// and stay inside the cell.
    pub(crate) fn from_font(font: &FontValues, scale: f64) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let width = clamp_px(round_px(font.digit_width), 1, Self::MAX_SIDE);
        let ascent = clamp_px(ceil_px(font.ascent), 1, Self::MAX_SIDE);
        let descent = clamp_px(ceil_px(font.descent), 0, Self::MAX_SIDE);
        let height = ascent + descent;
        // The cursor and underlines are at least one logical pixel thick.
        let min_line = clamp_px(scale.round() as i64, 1, height);
        let line_thickness = clamp_px(round_px(font.underline_thickness), min_line, height);
        let underline_top = clamp_px(
            i64::from(ascent) - round_px(font.underline_position),
            0,
            height - line_thickness,
        );
        let strike_thickness = clamp_px(round_px(font.strikethrough_thickness), min_line, height);
        let strike_top = clamp_px(
            i64::from(ascent) - round_px(font.strikethrough_position),
            0,
            height - strike_thickness,
        );
        Self {
            scale,
            width,
            height,
            ascent,
            underline_top,
            line_thickness,
            strike_top,
            strike_thickness,
        }
    }

    /// The grid that fits into a widget of `width` x `height` logical
    /// pixels: whole cells, at least 1 x 1, at most [`MAX_GRID`]. The
    /// leftover pixels at the right and bottom stay background. The
    /// device size rounds down, so that at a fractional scale no column
    /// overhangs the widget.
    pub(crate) fn cells_in(&self, width: i32, height: i32) -> (u16, u16) {
        let device = |logical: i32| (f64::from(logical.max(0)) * self.scale).floor() as u64;
        let fit = |logical: i32, cell: u32, max: u16| {
            let n = device(logical) / u64::from(cell.max(1));
            u16::try_from(n).unwrap_or(max).clamp(1, max)
        };
        (
            fit(width, self.width, MAX_GRID.0),
            fit(height, self.height, MAX_GRID.1),
        )
    }

    /// Device pixels to logical pixels.
    pub(crate) fn logical(&self, device: f64) -> f32 {
        (device / self.scale) as f32
    }

    /// Left edge of column `col`, in logical pixels.
    pub(crate) fn x(&self, col: u16) -> f32 {
        self.logical(f64::from(col) * f64::from(self.width))
    }

    /// Top edge of row `row`, in logical pixels.
    pub(crate) fn y(&self, row: usize) -> f32 {
        self.logical(row as f64 * f64::from(self.height))
    }

    /// Size of a grid of `cols` × `rows` cells, in whole logical pixels
    /// (rounded up).
    pub(crate) fn grid_size(&self, cols: u16, rows: u16) -> (i32, i32) {
        let w = (f64::from(cols) * f64::from(self.width) / self.scale).ceil();
        let h = (f64::from(rows) * f64::from(self.height) / self.scale).ceil();
        (w as i32, h as i32)
    }
}

/// A color with opacity (255 = opaque).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Paint {
    /// The color.
    pub(crate) rgb: Rgb,
    /// Opacity, 0 to 255.
    pub(crate) alpha: u8,
}

impl Paint {
    /// An opaque color.
    pub(crate) const fn opaque(rgb: Rgb) -> Self {
        Self { rgb, alpha: 255 }
    }
}

/// Which font of the family a cell uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum FontVariant {
    /// Regular.
    #[default]
    Regular,
    /// Bold (SGR 1).
    Bold,
    /// Italic (SGR 3).
    Italic,
    /// Bold and italic.
    BoldItalic,
}

impl FontVariant {
    /// All variants, in the order of [`FontVariant::index`].
    pub(crate) const ALL: [Self; 4] = [Self::Regular, Self::Bold, Self::Italic, Self::BoldItalic];

    fn of(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (false, false) => Self::Regular,
            (true, false) => Self::Bold,
            (false, true) => Self::Italic,
            (true, true) => Self::BoldItalic,
        }
    }

    /// Position in [`FontVariant::ALL`].
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Regular => 0,
            Self::Bold => 1,
            Self::Italic => 2,
            Self::BoldItalic => 3,
        }
    }
}

/// A cell with its colors resolved: what the renderer draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrawCell {
    /// Column.
    pub(crate) col: u16,
    /// Columns covered: 1 or 2.
    pub(crate) span: u16,
    /// Text color.
    pub(crate) fg: Paint,
    /// Background, when it is not the default background.
    pub(crate) bg: Option<Rgb>,
    /// Font variant.
    pub(crate) font: FontVariant,
    /// False for invisible text (SGR 8): no text and no lines.
    pub(crate) visible: bool,
    /// Underline style.
    pub(crate) underline: Underline,
    /// Underline color.
    pub(crate) underline_color: Paint,
    /// Strikethrough.
    pub(crate) strike: bool,
    /// Overline.
    pub(crate) overline: bool,
}

/// The cell as it is drawn when the selection covers the columns `range`
/// (first and last, inclusive): the colors inverted, as xterm and Ghostty
/// do by default. The text stays readable on any color, and the selection
/// needs no theme setting. A cell that is inverse already (SGR 7) turns
/// back to normal. A wide cell counts as selected when one of its two
/// columns is.
pub(crate) fn select(cell: &Cell, range: Option<(u16, u16)>) -> Cell {
    let mut cell = *cell;
    if let Some((first, last)) = range
        && cell.col <= last
        && cell.col.saturating_add(cell.span() - 1) >= first
    {
        cell.style.inverse = !cell.style.inverse;
    }
    cell
}

/// Resolves the colors of one cell: default colors, inverse (SGR 7: the
/// foreground and background swap, defaults included), faint (SGR 2: the
/// text and its lines at [`FAINT_ALPHA`]), and the underline color (SGR 58;
/// the text color when unset).
pub(crate) fn resolve(cell: &Cell, default_fg: Rgb, default_bg: Rgb) -> DrawCell {
    let style: &CellStyle = &cell.style;
    let (fg, bg) = if style.inverse {
        (
            style.bg.unwrap_or(default_bg),
            Some(style.fg.unwrap_or(default_fg)),
        )
    } else {
        (style.fg.unwrap_or(default_fg), style.bg)
    };
    let alpha = if style.faint { FAINT_ALPHA } else { 255 };
    DrawCell {
        col: cell.col,
        span: cell.span(),
        fg: Paint { rgb: fg, alpha },
        // A background equal to the default draws nothing extra.
        bg: bg.filter(|&c| c != default_bg),
        font: FontVariant::of(style.bold, style.italic),
        visible: !style.invisible,
        underline: style.underline,
        underline_color: Paint {
            rgb: style.underline_color.unwrap_or(fg),
            alpha,
        },
        strike: style.strikethrough,
        overline: style.overline,
    }
}

/// The cursor shape to draw: the program's shape (DECSCUSR) while the
/// widget has the focus, a hollow block without it.
pub(crate) fn cursor_shape(shape: CursorShape, focused: bool) -> CursorShape {
    if focused {
        shape
    } else {
        CursorShape::BlockHollow
    }
}

/// A run of adjacent columns `start..end` with one color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span<T> {
    /// First column.
    pub(crate) start: u16,
    /// Column after the last one.
    pub(crate) end: u16,
    /// What the run draws.
    pub(crate) value: T,
}

/// Merges adjacent cells for which `key` gives the same `Some` value into
/// spans. Cells for which it gives `None` end a span and draw nothing.
fn merge<T: PartialEq + Copy>(
    cells: &[DrawCell],
    key: impl Fn(&DrawCell) -> Option<T>,
    out: &mut Vec<Span<T>>,
) {
    for cell in cells {
        let Some(value) = key(cell) else { continue };
        let end = cell.col.saturating_add(cell.span);
        if let Some(last) = out.last_mut()
            && last.value == value
            && last.end == cell.col
        {
            last.end = end;
            continue;
        }
        out.push(Span {
            start: cell.col,
            end,
            value,
        });
    }
}

/// Background rectangles: adjacent cells with the same background merged.
pub(crate) fn background_spans(cells: &[DrawCell], out: &mut Vec<Span<Rgb>>) {
    out.clear();
    merge(cells, |c| c.bg, out);
}

/// A line that a cell draws over or under its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Line {
    /// An underline of the given style (never `Underline::None`).
    Under(Underline),
    /// A strikethrough.
    Strike,
    /// An overline.
    Over,
}

/// Decoration lines: for each kind, adjacent cells with the same line and
/// color merged.
pub(crate) fn line_spans(cells: &[DrawCell], out: &mut Vec<Span<(Line, Paint)>>) {
    out.clear();
    merge(
        cells,
        |c| {
            (c.visible && c.underline != Underline::None)
                .then_some((Line::Under(c.underline), c.underline_color))
        },
        out,
    );
    merge(
        cells,
        |c| (c.visible && c.strike).then_some((Line::Strike, c.fg)),
        out,
    );
    merge(
        cells,
        |c| (c.visible && c.overline).then_some((Line::Over, c.fg)),
        out,
    );
}

/// A run of adjacent cells with the same text color and font.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextRun {
    /// Index of the first cell.
    pub(crate) first: usize,
    /// Index after the last cell.
    pub(crate) end: usize,
    /// Text color.
    pub(crate) fg: Paint,
    /// Font variant.
    pub(crate) font: FontVariant,
    /// False when the text is invisible.
    pub(crate) visible: bool,
}

/// Splits the cells of a row into text runs.
pub(crate) fn text_runs(cells: &[DrawCell], out: &mut Vec<TextRun>) {
    out.clear();
    for (i, cell) in cells.iter().enumerate() {
        if let Some(last) = out.last_mut()
            && last.fg == cell.fg
            && last.font == cell.font
            && last.visible == cell.visible
        {
            last.end = i + 1;
            continue;
        }
        out.push(TextRun {
            first: i,
            end: i + 1,
            fg: cell.fg,
            font: cell.font,
            visible: cell.visible,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FG: Rgb = Rgb::new(0xff, 0xff, 0xff);
    const BG: Rgb = Rgb::new(0x28, 0x2c, 0x34);
    const RED: Rgb = Rgb::new(0xff, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 0xff);

    fn cell(col: u16, style: CellStyle) -> Cell {
        Cell {
            byte: u32::from(col),
            col,
            wide: false,
            style,
        }
    }

    fn metrics(scale: f64, width: u32, height: u32) -> CellMetrics {
        CellMetrics {
            scale,
            width,
            height,
            ascent: height,
            underline_top: 0,
            line_thickness: 1,
            strike_top: 0,
            strike_thickness: 1,
        }
    }

    #[test]
    fn grid_rounds_down_to_whole_cells() {
        let m = metrics(1.0, 9, 18);
        assert_eq!(m.cells_in(900, 540), (100, 30));
        assert_eq!(m.cells_in(908, 557), (100, 30));
        assert_eq!(m.cells_in(909, 558), (101, 31));
    }

    #[test]
    fn grid_is_at_least_one_cell() {
        let m = metrics(1.0, 9, 18);
        assert_eq!(m.cells_in(0, 0), (1, 1));
        assert_eq!(m.cells_in(-5, 3), (1, 1));
        assert_eq!(m.cells_in(8, 17), (1, 1));
    }

    #[test]
    fn grid_is_capped() {
        let m = metrics(1.0, 1, 1);
        assert_eq!(m.cells_in(i32::MAX, i32::MAX), MAX_GRID);
        assert_eq!(m.cells_in(1000, 501), (1000, 500));
        let big = metrics(2.0, 1, 1);
        assert_eq!(big.cells_in(i32::MAX, 10), (MAX_GRID.0, 20));
    }

    #[test]
    fn grid_counts_device_pixels() {
        // Scale 2: cells are 18 x 36 device pixels, 9 x 18 logical.
        let m = metrics(2.0, 18, 36);
        assert_eq!(m.cells_in(900, 540), (100, 30));
        assert_eq!(m.cells_in(899, 539), (99, 29));
        // Scale 1.5: 1000 logical pixels are 1500 device pixels.
        let f = metrics(1.5, 10, 20);
        assert_eq!(f.cells_in(1000, 100), (150, 7));
        // 13 logical pixels are 19.5 device pixels: one column of 10.
        // Rounding up to 20 would give a second column that overhangs.
        assert_eq!(f.cells_in(13, 20), (1, 1));
        assert_eq!(f.cells_in(14, 20), (2, 1));
    }

    #[test]
    fn grid_with_zero_cell_size_does_not_divide_by_zero() {
        let m = metrics(1.0, 0, 0);
        assert_eq!(m.cells_in(10, 10), (10, 10));
    }

    /// `DejaVu Sans Mono` 11 pt at 96 dpi, as Pango reports it (rounded).
    fn dejavu(scale: i32) -> FontValues {
        FontValues {
            digit_width: 9042 * scale,
            ascent: 13926 * scale,
            descent: 3544 * scale,
            underline_position: -1792 * scale,
            underline_thickness: 676 * scale,
            strikethrough_position: 4364 * scale,
            strikethrough_thickness: 676 * scale,
        }
    }

    #[test]
    fn metrics_round_to_device_pixels() {
        let m = CellMetrics::from_font(&dejavu(1), 1.0);
        assert_eq!((m.width, m.height, m.ascent), (9, 18, 14));
        assert_eq!(m.underline_top, 16);
        assert_eq!(m.line_thickness, 1);
        assert_eq!(m.strike_top, 10);
        assert_eq!(m.grid_size(80, 24), (720, 432));
        assert!((m.x(3) - 27.0).abs() < 1e-6);
        assert!((m.y(2) - 36.0).abs() < 1e-6);
    }

    #[test]
    fn metrics_at_scale_two_are_whole_device_pixels() {
        let m = CellMetrics::from_font(&dejavu(2), 2.0);
        assert_eq!((m.width, m.height, m.ascent), (18, 35, 28));
        assert_eq!(m.line_thickness, 2);
        // Columns fall on device pixels: 18 device px = 9 logical px.
        assert!((m.x(1) - 9.0).abs() < 1e-6);
        assert!((m.y(1) - 17.5).abs() < 1e-6);
        assert_eq!(m.grid_size(80, 24), (720, 420));
    }

    #[test]
    fn metrics_at_a_fractional_scale() {
        let m = CellMetrics::from_font(&dejavu(1), 1.25);
        // Column edges are whole device pixels divided by the scale.
        assert!((m.x(5) * 1.25 - 5.0 * m.width as f32).abs() < 1e-3);
    }

    #[test]
    fn broken_font_values_give_a_usable_cell() {
        let m = CellMetrics::from_font(&FontValues::default(), f64::NAN);
        assert_eq!(m.scale, 1.0);
        assert!(m.width >= 1 && m.height >= 1);
        assert!(m.underline_top + m.line_thickness <= m.height);
        let huge = FontValues {
            digit_width: i32::MAX,
            ascent: i32::MAX,
            descent: i32::MAX,
            underline_position: i32::MIN,
            underline_thickness: i32::MAX,
            strikethrough_position: i32::MAX,
            strikethrough_thickness: -5,
        };
        let m = CellMetrics::from_font(&huge, 1.0);
        assert!(m.width <= 1024 && m.height <= 2048);
        assert!(m.underline_top + m.line_thickness <= m.height);
        assert!(m.strike_top + m.strike_thickness <= m.height);
    }

    #[test]
    fn cursor_is_hollow_without_focus() {
        for shape in [CursorShape::Block, CursorShape::Bar, CursorShape::Underline] {
            assert_eq!(cursor_shape(shape, true), shape);
            assert_eq!(cursor_shape(shape, false), CursorShape::BlockHollow);
        }
    }

    #[test]
    fn default_colors() {
        let d = resolve(&cell(0, CellStyle::default()), FG, BG);
        assert_eq!(d.fg, Paint::opaque(FG));
        assert_eq!(d.bg, None);
        assert_eq!(d.font, FontVariant::Regular);
        assert!(d.visible);
    }

    #[test]
    fn inverse_swaps_colors_including_defaults() {
        let style = CellStyle {
            inverse: true,
            ..CellStyle::default()
        };
        let d = resolve(&cell(0, style), FG, BG);
        assert_eq!(d.fg.rgb, BG);
        assert_eq!(d.bg, Some(FG));
        let style = CellStyle {
            inverse: true,
            fg: Some(RED),
            bg: Some(BLUE),
            ..CellStyle::default()
        };
        let d = resolve(&cell(0, style), FG, BG);
        assert_eq!(d.fg.rgb, BLUE);
        assert_eq!(d.bg, Some(RED));
    }

    #[test]
    fn selected_cells_are_inverted_and_inverse_cells_turn_back() {
        let plain = cell(3, CellStyle::default());
        assert!(!select(&plain, None).style.inverse);
        assert!(!select(&plain, Some((0, 2))).style.inverse);
        assert!(!select(&plain, Some((4, 9))).style.inverse);
        for range in [(3, 3), (0, 3), (3, 9), (0, 9)] {
            assert!(select(&plain, Some(range)).style.inverse, "{range:?}");
        }
        let inverse = cell(
            3,
            CellStyle {
                inverse: true,
                ..CellStyle::default()
            },
        );
        assert!(!select(&inverse, Some((3, 3))).style.inverse);
        // A wide cell on the columns 3 and 4 is selected by either column.
        let wide = Cell {
            wide: true,
            ..plain
        };
        assert!(select(&wide, Some((4, 6))).style.inverse);
        assert!(!select(&wide, Some((5, 6))).style.inverse);
        // A cell at the last column does not overflow.
        let last = cell(u16::MAX, CellStyle::default());
        assert!(select(&last, Some((0, u16::MAX))).style.inverse);
    }

    #[test]
    fn faint_invisible_bold_italic_and_underline_color() {
        let style = CellStyle {
            faint: true,
            bold: true,
            italic: true,
            fg: Some(RED),
            underline: Underline::Curly,
            ..CellStyle::default()
        };
        let d = resolve(&cell(0, style), FG, BG);
        assert_eq!(d.fg.alpha, FAINT_ALPHA);
        assert_eq!(d.font, FontVariant::BoldItalic);
        assert_eq!(d.underline_color.rgb, RED);
        let style = CellStyle {
            underline_color: Some(BLUE),
            invisible: true,
            ..style
        };
        let d = resolve(&cell(0, style), FG, BG);
        assert_eq!(d.underline_color.rgb, BLUE);
        assert!(!d.visible);
    }

    #[test]
    fn background_equal_to_the_default_draws_nothing() {
        let style = CellStyle {
            bg: Some(BG),
            ..CellStyle::default()
        };
        assert_eq!(resolve(&cell(0, style), FG, BG).bg, None);
    }

    fn draw_cells(styles: &[CellStyle]) -> Vec<DrawCell> {
        styles
            .iter()
            .enumerate()
            .map(|(i, s)| resolve(&cell(i as u16, *s), FG, BG))
            .collect()
    }

    #[test]
    fn backgrounds_merge_per_color() {
        let red = CellStyle {
            bg: Some(RED),
            ..CellStyle::default()
        };
        let blue = CellStyle {
            bg: Some(BLUE),
            ..CellStyle::default()
        };
        let plain = CellStyle::default();
        let cells = draw_cells(&[red, red, blue, plain, red, red, red]);
        let mut out = Vec::new();
        background_spans(&cells, &mut out);
        let got: Vec<(u16, u16, Rgb)> = out.iter().map(|s| (s.start, s.end, s.value)).collect();
        assert_eq!(got, vec![(0, 2, RED), (2, 3, BLUE), (4, 7, RED)]);
    }

    #[test]
    fn wide_cells_cover_two_columns_in_spans() {
        let red = CellStyle {
            bg: Some(RED),
            ..CellStyle::default()
        };
        let mut cells = vec![
            resolve(
                &Cell {
                    byte: 0,
                    col: 0,
                    wide: true,
                    style: red,
                },
                FG,
                BG,
            ),
            resolve(&cell(2, red), FG, BG),
            // A gap in the columns (a missing cell) ends the span.
            resolve(&cell(4, red), FG, BG),
        ];
        let mut out = Vec::new();
        background_spans(&cells, &mut out);
        let got: Vec<(u16, u16)> = out.iter().map(|s| (s.start, s.end)).collect();
        assert_eq!(got, vec![(0, 3), (4, 5)]);
        cells.clear();
        background_spans(&cells, &mut out);
        assert_eq!(out, Vec::new());
    }

    #[test]
    fn lines_merge_per_kind_and_color() {
        let under = CellStyle {
            underline: Underline::Single,
            ..CellStyle::default()
        };
        let under_red = CellStyle {
            fg: Some(RED),
            ..under
        };
        let strike = CellStyle {
            strikethrough: true,
            underline: Underline::Double,
            ..CellStyle::default()
        };
        let hidden = CellStyle {
            invisible: true,
            ..under
        };
        let cells = draw_cells(&[under, under, under_red, strike, hidden]);
        let mut out = Vec::new();
        line_spans(&cells, &mut out);
        let got: Vec<(u16, u16, Line, Rgb)> = out
            .iter()
            .map(|s| (s.start, s.end, s.value.0, s.value.1.rgb))
            .collect();
        assert_eq!(
            got,
            vec![
                (0, 2, Line::Under(Underline::Single), FG),
                (2, 3, Line::Under(Underline::Single), RED),
                (3, 4, Line::Under(Underline::Double), FG),
                (3, 4, Line::Strike, FG),
            ]
        );
    }

    #[test]
    fn text_runs_split_on_color_font_and_visibility() {
        let bold = CellStyle {
            bold: true,
            ..CellStyle::default()
        };
        let red = CellStyle {
            fg: Some(RED),
            ..CellStyle::default()
        };
        let hidden = CellStyle {
            invisible: true,
            ..CellStyle::default()
        };
        // Background and lines do not split text runs.
        let plain_bg = CellStyle {
            bg: Some(BLUE),
            underline: Underline::Single,
            ..CellStyle::default()
        };
        let plain = CellStyle::default();
        let cells = draw_cells(&[plain, plain_bg, bold, bold, red, hidden, plain]);
        let mut out = Vec::new();
        text_runs(&cells, &mut out);
        let got: Vec<(usize, usize)> = out.iter().map(|r| (r.first, r.end)).collect();
        assert_eq!(got, vec![(0, 2), (2, 4), (4, 5), (5, 6), (6, 7)]);
        assert!(!out[3].visible);
        assert_eq!(out[1].font, FontVariant::Bold);
    }
}
