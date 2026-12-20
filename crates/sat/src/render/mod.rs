//! The terminal renderer (ADR 0006): turns a [`sat_term::Frame`] into GSK
//! render nodes.
//!
//! Per row: background rectangles merged per color; text as glyph runs on
//! the cell grid ([`text`]), then underline, strikethrough and overline as
//! rectangles (curly underlines as a stroked path). Each row becomes two
//! render nodes (backgrounds; text and decorations), cached by the row's
//! identity and reused while the row is not dirty. Cell metrics are whole
//! device pixels ([`model::CellMetrics`]). A change of the grid size
//! (resize) empties the cache.
//!
//! Order of one frame (ADR 0021, addendum "GUI"): the default background,
//! images below the cell backgrounds, the row backgrounds, images below the
//! text, the row text and decorations, images above the text, then outside
//! the cache the underline of the link under the pointer (ADR 0019), the
//! cursor and the preedit text. Images come from the frame's list
//! ([`image`]); each draw first advances the screen's animations.
//!
//! Nothing here panics on program output: all indexing is checked, and a
//! frame that cannot be read draws the background only.

#![expect(
    clippy::many_single_char_names,
    reason = "geometry code: x, y, w, h, t are the clearest names"
)]

mod boxdraw;
mod image;
mod model;
mod text;

use std::{collections::HashMap, time::Instant};

use gtk::{graphene, gsk, pango, prelude::*};
use sat_term::{
    Frame, ImageLayer, Screen,
    frame::{Cell, CursorShape, Row, RowKey, Underline},
};

pub(crate) use image::{DrawnImage, layer_name};
use image::{Geometry, Textures};
pub(crate) use model::CellMetrics;
use model::{DrawCell, FontValues, Line, Paint, Span, TextRun};
use text::{Fonts, RowText, Shaper, TextEnv, rgba};

/// What the widget passes to [`Renderer::draw`].
pub(crate) struct DrawParams<'a> {
    /// The widget's Pango context.
    pub(crate) pango: &'a pango::Context,
    /// The terminal font.
    pub(crate) font: &'a pango::FontDescription,
    /// Device pixels per logical pixel.
    pub(crate) scale: f64,
    /// The widget has the keyboard focus (filled cursor).
    pub(crate) focused: bool,
    /// Widget width in logical pixels.
    pub(crate) width: f32,
    /// Widget height in logical pixels.
    pub(crate) height: f32,
    /// The text that an input method is composing (preedit); drawn over
    /// the cursor cell. Empty when there is none.
    pub(crate) preedit: &'a str,
    /// The cells of the link that is shown under the pointer (ADR 0019,
    /// addendum "GUI (M5 feature 3b)"): underlined over the cached rows.
    /// Empty when there is none.
    pub(crate) link: &'a [sat_term::Span],
    /// The time of the draw: the clock of the image animations.
    pub(crate) now: Instant,
}

/// The cached nodes of one row, both at y = 0.
#[derive(Clone, Default)]
struct RowNodes {
    /// The cell backgrounds (none when every cell has the default
    /// background).
    background: Option<gsk::RenderNode>,
    /// The text and the decorations.
    text: Option<gsk::RenderNode>,
}

/// Fonts and metrics for one font and scale.
struct Setup {
    font: pango::FontDescription,
    scale: f64,
    fonts: Fonts,
    metrics: CellMetrics,
}

/// The longest preedit text that sat draws, in characters.
const MAX_PREEDIT_CHARS: usize = 256;

/// Counters for logs and measurements.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Stats {
    /// Rows built in the last frame.
    pub(crate) built: usize,
    /// Rows taken from the cache in the last frame.
    pub(crate) reused: usize,
}

/// The renderer of one terminal: the row cache, the image textures and
/// reusable buffers.
#[derive(Default)]
pub(crate) struct Renderer {
    frame: Frame,
    cache: HashMap<RowKey, RowNodes>,
    spare: HashMap<RowKey, RowNodes>,
    /// The nodes of the rows of the current frame with their top edge in
    /// logical pixels (cleared after each frame).
    placed: Vec<(f32, RowNodes)>,
    /// The textures of the images on the screen.
    textures: Textures,
    /// The images of the last frame (automation interface).
    drawn: Vec<DrawnImage>,
    setup: Option<Setup>,
    shaper: Shaper,
    cells: Vec<DrawCell>,
    backgrounds: Vec<Span<sat_term::frame::Rgb>>,
    lines: Vec<Span<(Line, Paint)>>,
    runs: Vec<TextRun>,
    stats: Stats,
    /// The grid size (columns, rows) of the last frame. A different size
    /// empties the row cache.
    grid: (u16, u16),
}

/// Reads the font values of `font` at `scale` from Pango.
fn font_values(pango: &pango::Context, font: &pango::FontDescription, scale: f64) -> FontValues {
    let mut scaled = font.clone();
    let size = (f64::from(font.size()) * scale).round() as i32;
    if font.is_size_absolute() {
        scaled.set_absolute_size(f64::from(size));
    } else {
        scaled.set_size(size);
    }
    let m = pango.metrics(Some(&scaled), None);
    FontValues {
        digit_width: m.approximate_digit_width(),
        ascent: m.ascent(),
        descent: m.descent(),
        underline_position: m.underline_position(),
        underline_thickness: m.underline_thickness(),
        strikethrough_position: m.strikethrough_position(),
        strikethrough_thickness: m.strikethrough_thickness(),
    }
}

/// A rectangle in device pixels, converted to logical pixels.
fn device_rect(m: &CellMetrics, x: f64, y: f64, w: f64, h: f64) -> graphene::Rect {
    graphene::Rect::new(m.logical(x), m.logical(y), m.logical(w), m.logical(h))
}

/// The box-drawing or block character of cell `index`, if its text is
/// one such character ([`boxdraw`] draws it).
fn box_char(row: &Row, index: usize) -> Option<char> {
    let mut chars = row.cell_text(index).chars();
    let c = chars.next()?;
    (chars.next().is_none() && boxdraw::is_drawn(c)).then_some(c)
}

/// The index of the cell that covers column `col`.
fn cell_at(row: &Row, col: u16) -> Option<usize> {
    let i = row.cells.partition_point(|c| c.col <= col).checked_sub(1)?;
    let cell = row.cells.get(i)?;
    (col < cell.col.saturating_add(cell.span())).then_some(i)
}

impl Renderer {
    /// Prepares fonts and metrics for `font` at `scale`, and returns the
    /// metrics. A change of font or scale empties the row cache.
    pub(crate) fn metrics(
        &mut self,
        pango: &pango::Context,
        font: &pango::FontDescription,
        scale: f64,
    ) -> CellMetrics {
        if let Some(setup) = &self.setup
            && setup.scale.to_bits() == scale.to_bits()
            && setup.font == *font
        {
            return setup.metrics;
        }
        let metrics = CellMetrics::from_font(&font_values(pango, font, scale), scale);
        log::debug!(
            "font {font}, scale {scale}: cell {}x{} device px, baseline {}",
            metrics.width,
            metrics.height,
            metrics.ascent
        );
        self.cache.clear();
        self.setup = Some(Setup {
            font: font.clone(),
            scale,
            fonts: Fonts::new(font),
            metrics,
        });
        metrics
    }

    /// Counters of the last frame.
    pub(crate) fn stats(&self) -> Stats {
        self.stats
    }

    /// The images of the last frame, in drawing order.
    pub(crate) fn drawn_images(&self) -> &[DrawnImage] {
        &self.drawn
    }

    /// The number of image textures that the renderer keeps.
    pub(crate) fn texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Drops all image textures (the view is not shown; works item 8: sat
    /// keeps a copy only of the images on the screen).
    pub(crate) fn release_images(&mut self) {
        self.textures.clear();
    }

    /// Draws the screen into `snapshot`: the background over the whole
    /// widget, the rows and images from the top left in their layers, the
    /// link underline, the cursor and the preedit text. First advances the
    /// screen's image animations to `p.now`; returns the time of the next
    /// animation frame (`None`: nothing plays).
    pub(crate) fn draw(
        &mut self,
        screen: &mut Screen,
        snapshot: &gtk::Snapshot,
        p: &DrawParams<'_>,
    ) -> Option<Instant> {
        let next_animation = screen.tick_animation(p.now);
        let metrics = self.metrics(p.pango, p.font, p.scale);
        // After a resize every row can differ (reflow, new width), and
        // libghostty-vt may keep row identities: rebuild all rows. Resizes
        // are rare, so the cost does not matter.
        let grid = (screen.cols(), screen.rows());
        if grid != self.grid {
            self.grid = grid;
            self.cache.clear();
        }
        let cache = &self.cache;
        let read = screen.read_frame(&mut self.frame, |key, dirty| {
            dirty || !cache.contains_key(&key)
        });
        snapshot.append_color(
            &rgba(Paint::opaque(self.frame.background)),
            &graphene::Rect::new(0.0, 0.0, p.width, p.height),
        );
        self.drawn.clear();
        if let Err(e) = read {
            log::debug!("cannot read the terminal frame: {e}");
            self.cache.clear();
            // This frame draws no image, so sat keeps no texture
            // (works item 8).
            self.textures.clear();
            return next_animation;
        }
        self.stats = Stats::default();
        let frame = std::mem::take(&mut self.frame);
        self.collect_rows(&frame, p.pango, &metrics);
        self.textures.begin_frame();
        self.draw_images(
            screen,
            snapshot,
            &frame,
            &metrics,
            ImageLayer::BelowBackground,
        );
        for (top, nodes) in &self.placed {
            append_at(snapshot, *top, nodes.background.as_ref());
        }
        self.draw_images(screen, snapshot, &frame, &metrics, ImageLayer::BelowText);
        for (top, nodes) in &self.placed {
            append_at(snapshot, *top, nodes.text.as_ref());
        }
        self.draw_images(screen, snapshot, &frame, &metrics, ImageLayer::AboveText);
        self.textures.end_frame();
        self.placed.clear();
        draw_link_underline(snapshot, &frame, p.link, &metrics);
        self.draw_cursor(snapshot, &frame, p, &metrics);
        Self::draw_preedit(snapshot, &frame, p, &metrics);
        self.frame = frame;
        next_animation
    }

    /// Takes the nodes of each row of `frame` from the cache, or builds
    /// them, into `self.placed`; the cache then holds exactly the rows of
    /// this frame.
    fn collect_rows(&mut self, frame: &Frame, pango: &pango::Context, metrics: &CellMetrics) {
        let mut spare = std::mem::take(&mut self.spare);
        spare.clear();
        self.placed.clear();
        for (y, row) in frame.rows.iter().enumerate() {
            let Some(key) = row.key else { continue };
            let cached = if row.dirty {
                None
            } else {
                self.cache.remove(&key)
            };
            let nodes = if let Some(nodes) = cached {
                self.stats.reused += 1;
                nodes
            } else if row.has_cells {
                self.stats.built += 1;
                self.build_row(row, frame, pango, metrics)
            } else {
                RowNodes::default()
            };
            if nodes.background.is_some() || nodes.text.is_some() {
                self.placed.push((metrics.y(y), nodes.clone()));
            }
            spare.insert(key, nodes);
        }
        self.spare = std::mem::replace(&mut self.cache, spare);
    }

    /// Draws the images of `layer` in the frame's order (z within the
    /// layer), each cut at its destination and at the grid, and records
    /// them in `self.drawn`.
    fn draw_images(
        &mut self,
        screen: &Screen,
        snapshot: &gtk::Snapshot,
        frame: &Frame,
        m: &CellMetrics,
        layer: ImageLayer,
    ) {
        let cell = (m.width, m.height);
        let grid = (
            i64::from(frame.cols) * i64::from(m.width),
            frame.rows.len() as i64 * i64::from(m.height),
        );
        for placement in frame.images.iter().filter(|p| p.layer == layer) {
            let mut drawn = DrawnImage {
                id: placement.id,
                layer,
                z: placement.z,
                rect: image::on_grid(placement, cell, grid).unwrap_or_default(),
                textured: false,
            };
            // Only an image with something on the grid gets a texture.
            if drawn.rect.width > 0
                && let Some(texture) = self.textures.get(screen, placement)
            {
                let size = (
                    texture.width().unsigned_abs(),
                    texture.height().unsigned_abs(),
                );
                if let Some(geometry) = image::geometry(placement, cell, grid, size) {
                    append_texture(snapshot, m, &texture, &geometry);
                    drawn.textured = true;
                }
            }
            self.drawn.push(drawn);
        }
    }

    /// Draws the preedit text of an input method at the cursor: the
    /// terminal background under it, the foreground color, underlined. It
    /// does not wrap and may run past the right edge of the widget.
    fn draw_preedit(snapshot: &gtk::Snapshot, frame: &Frame, p: &DrawParams<'_>, m: &CellMetrics) {
        if p.preedit.is_empty() {
            return;
        }
        let Some((x, y)) = frame.cursor.position else {
            return;
        };
        // The input method's text is untrusted: one line, no control or
        // hidden characters, a bounded length.
        let text = sat_core::text::strip_hidden(p.preedit, MAX_PREEDIT_CHARS);
        if text.is_empty() {
            return;
        }
        let layout = pango::Layout::new(p.pango);
        layout.set_single_paragraph_mode(true);
        layout.set_font_description(Some(p.font));
        layout.set_text(&text);
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_underline(pango::Underline::Single));
        layout.set_attributes(Some(&attrs));
        let (text_w, _) = layout.pixel_size();
        let left = m.x(x);
        let top = m.y(usize::from(y));
        let cell_w = m.logical(f64::from(m.width));
        let cell_h = m.logical(f64::from(m.height));
        let width = (text_w as f32).max(cell_w);
        snapshot.append_color(
            &rgba(Paint::opaque(frame.background)),
            &graphene::Rect::new(left, top, width, cell_h),
        );
        snapshot.save();
        snapshot.translate(&graphene::Point::new(left, top));
        snapshot.append_layout(&layout, &rgba(Paint::opaque(frame.foreground)));
        snapshot.restore();
    }

    /// Builds the render nodes of one row (at y = 0): the backgrounds, and
    /// the text with its decorations.
    fn build_row(
        &mut self,
        row: &Row,
        frame: &Frame,
        pango: &pango::Context,
        m: &CellMetrics,
    ) -> RowNodes {
        let Some(setup) = &self.setup else {
            return RowNodes::default();
        };
        self.cells.clear();
        self.cells.extend(row.cells.iter().map(|c| {
            model::resolve(
                &model::select(c, row.selection),
                frame.foreground,
                frame.background,
            )
        }));
        model::background_spans(&self.cells, &mut self.backgrounds);
        model::line_spans(&self.cells, &mut self.lines);
        model::text_runs(&self.cells, &mut self.runs);

        let back = gtk::Snapshot::new();
        let h = f64::from(m.height);
        let cw = f64::from(m.width);
        for span in &self.backgrounds {
            back.append_color(
                &rgba(Paint::opaque(span.value)),
                &device_rect(
                    m,
                    f64::from(span.start) * cw,
                    0.0,
                    f64::from(span.end.saturating_sub(span.start)) * cw,
                    h,
                ),
            );
        }
        let sub = gtk::Snapshot::new();
        let text = RowText {
            text: &row.text,
            cells: &row.cells,
            draw: &self.cells,
            runs: &self.runs,
        };
        let env = TextEnv {
            pango,
            fonts: &setup.fonts,
            metrics: m,
        };
        self.shaper
            .draw(&sub, &env, &text, None, |i| box_char(row, i).is_some());
        let background = Paint::opaque(frame.background);
        for (i, cell) in self.cells.iter().enumerate() {
            if !cell.visible {
                continue;
            }
            if let Some(c) = box_char(row, i) {
                let bg = cell.bg.map_or(background, Paint::opaque);
                let one = boxdraw::BoxCell {
                    left: f64::from(cell.col) * cw,
                    width: f64::from(cell.span) * cw,
                    fg: &rgba(cell.fg),
                    bg: &rgba(bg),
                };
                boxdraw::draw(&sub, m, c, &one);
            }
        }
        for span in &self.lines {
            draw_line(&sub, m, span);
        }
        RowNodes {
            background: back.to_node(),
            text: sub.to_node(),
        }
    }

    /// Draws the cursor: filled block (with the text under it in the
    /// background color), bar or underline while the widget has the focus;
    /// a hollow block without it.
    fn draw_cursor(
        &mut self,
        snapshot: &gtk::Snapshot,
        frame: &Frame,
        p: &DrawParams<'_>,
        m: &CellMetrics,
    ) {
        let Some((x, y)) = frame.cursor.position else {
            return;
        };
        let Some(row) = frame.rows.get(usize::from(y)) else {
            return;
        };
        let col = if frame.cursor.at_wide_tail {
            x.saturating_sub(1)
        } else {
            x
        };
        let index = cell_at(row, col);
        let (col, span) = index
            .and_then(|i| row.cells.get(i))
            .map_or((col, 1), |c| (c.col, c.span()));
        let color = Paint::opaque(frame.cursor.color.unwrap_or(frame.foreground));
        let shape = model::cursor_shape(frame.cursor.shape, p.focused);
        let (cw, h) = (f64::from(m.width), f64::from(m.height));
        let left = f64::from(col) * cw;
        let top = f64::from(y) * h;
        let width = f64::from(span) * cw;
        // Cursor lines are about two logical pixels thick.
        let thick = (2.0 * m.scale).round().clamp(1.0, cw.min(h));
        let rect = |x: f64, y: f64, w: f64, h: f64| device_rect(m, x, y, w, h);
        let color_rgba = rgba(color);
        match shape {
            CursorShape::Bar => snapshot.append_color(&color_rgba, &rect(left, top, thick, h)),
            CursorShape::Underline => {
                snapshot.append_color(&color_rgba, &rect(left, top + h - thick, width, thick));
            }
            CursorShape::BlockHollow => {
                let t = m.scale.round().clamp(1.0, cw.min(h));
                for r in [
                    rect(left, top, width, t),
                    rect(left, top + h - t, width, t),
                    rect(left, top, t, h),
                    rect(left + width - t, top, t, h),
                ] {
                    snapshot.append_color(&color_rgba, &r);
                }
            }
            CursorShape::Block => {
                snapshot.append_color(&color_rgba, &rect(left, top, width, h));
                if let Some(index) = index {
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(0.0, m.logical(top)));
                    self.draw_cursor_text(snapshot, row, index, frame, p.pango, m);
                    snapshot.restore();
                }
            }
        }
    }

    /// Draws the text of cell `index` (under a block cursor) in the
    /// background color, at the top of `snapshot`.
    fn draw_cursor_text(
        &mut self,
        snapshot: &gtk::Snapshot,
        row: &Row,
        index: usize,
        frame: &Frame,
        pango: &pango::Context,
        m: &CellMetrics,
    ) {
        let (Some(setup), Some(cell)) = (&self.setup, row.cells.get(index)) else {
            return;
        };
        let text = row.cell_text(index);
        if text.trim().is_empty() {
            return;
        }
        let draw = model::resolve(cell, frame.foreground, frame.background);
        if !draw.visible {
            return;
        }
        let mut chars = text.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && boxdraw::is_drawn(c)
        {
            let cw = f64::from(m.width);
            let one = boxdraw::BoxCell {
                left: f64::from(cell.col) * cw,
                width: f64::from(cell.span()) * cw,
                fg: &rgba(Paint::opaque(frame.background)),
                bg: &rgba(Paint::opaque(
                    frame.cursor.color.unwrap_or(frame.foreground),
                )),
            };
            boxdraw::draw(snapshot, m, c, &one);
            return;
        }
        let cells = [Cell { byte: 0, ..*cell }];
        let draws = [draw];
        let runs = [TextRun {
            first: 0,
            end: 1,
            fg: draw.fg,
            font: draw.font,
            visible: true,
        }];
        let one = RowText {
            text,
            cells: &cells,
            draw: &draws,
            runs: &runs,
        };
        let env = TextEnv {
            pango,
            fonts: &setup.fonts,
            metrics: m,
        };
        self.shaper.draw(
            snapshot,
            &env,
            &one,
            Some(Paint::opaque(frame.background)),
            |_| false,
        );
    }
}

/// Appends a cached row node with its top edge at `top` (logical pixels).
fn append_at(snapshot: &gtk::Snapshot, top: f32, node: Option<&gsk::RenderNode>) {
    let Some(node) = node else { return };
    snapshot.save();
    snapshot.translate(&graphene::Point::new(0.0, top));
    snapshot.append_node(node);
    snapshot.restore();
}

/// Draws `texture` scaled to `g.bounds` with a linear filter, cut at
/// `g.clip` (the destination on the grid).
fn append_texture(
    snapshot: &gtk::Snapshot,
    m: &CellMetrics,
    texture: &gtk::gdk::MemoryTexture,
    g: &Geometry,
) {
    let clip = device_rect(
        m,
        g.clip.x as f64,
        g.clip.y as f64,
        g.clip.width as f64,
        g.clip.height as f64,
    );
    let bounds = device_rect(m, g.bounds.x, g.bounds.y, g.bounds.width, g.bounds.height);
    snapshot.push_clip(&clip);
    snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Linear, &bounds);
    snapshot.pop();
}

/// The cells of `spans` that are inside a grid of `cols` x `rows`, as
/// (row, first column, end column exclusive). Spans come from a hit test
/// of an earlier screen state, so they are clipped, not trusted.
fn clip_spans(
    spans: &[sat_term::Span],
    cols: u16,
    rows: usize,
) -> impl Iterator<Item = (usize, u16, u16)> + '_ {
    spans.iter().filter_map(move |s| {
        let row = usize::from(s.row);
        let end = s.last_col.saturating_add(1).min(cols);
        (row < rows && s.first_col < end).then_some((row, s.first_col, end))
    })
}

/// Draws the underline of the link under the pointer: one line per span
/// at the font's underline position and thickness, in the terminal's
/// foreground color. Drawn after the cached rows, so that showing and
/// hiding it rebuilds no row.
fn draw_link_underline(
    snapshot: &gtk::Snapshot,
    frame: &Frame,
    spans: &[sat_term::Span],
    m: &CellMetrics,
) {
    let color = rgba(Paint::opaque(frame.foreground));
    let cw = f64::from(m.width);
    for (row, first, end) in clip_spans(spans, frame.cols, frame.rows.len()) {
        let top = f64::from(m.height) * row as f64 + f64::from(m.underline_top);
        snapshot.append_color(
            &color,
            &device_rect(
                m,
                f64::from(first) * cw,
                top,
                f64::from(end - first) * cw,
                f64::from(m.line_thickness),
            ),
        );
    }
}

/// Draws one decoration line span.
fn draw_line(sub: &gtk::Snapshot, m: &CellMetrics, span: &Span<(Line, Paint)>) {
    let (line, paint) = span.value;
    let color = rgba(paint);
    let cw = f64::from(m.width);
    let x = f64::from(span.start) * cw;
    let w = f64::from(span.end.saturating_sub(span.start)) * cw;
    let t = f64::from(m.line_thickness);
    let h = f64::from(m.height);
    let ul = f64::from(m.underline_top);
    let rect = |x: f64, y: f64, w: f64, h: f64| device_rect(m, x, y, w, h);
    match line {
        Line::Strike => sub.append_color(
            &color,
            &rect(x, f64::from(m.strike_top), w, f64::from(m.strike_thickness)),
        ),
        Line::Over => sub.append_color(&color, &rect(x, 0.0, w, t)),
        Line::Under(Underline::Double) => {
            // Two lines with a gap of one thickness; both inside the cell.
            let top = ul.min(h - 3.0 * t).max(0.0);
            sub.append_color(&color, &rect(x, top, w, t));
            sub.append_color(&color, &rect(x, top + 2.0 * t, w, t));
        }
        Line::Under(Underline::Dotted) => {
            let mut dx = x;
            while dx < x + w {
                sub.append_color(&color, &rect(dx, ul, t.min(x + w - dx), t));
                dx += 2.0 * t;
            }
        }
        Line::Under(Underline::Dashed) => {
            // Two dashes per cell.
            let dash = (cw / 4.0).round().max(1.0);
            let mut dx = x;
            while dx < x + w {
                sub.append_color(&color, &rect(dx + dash / 2.0, ul, dash.min(x + w - dx), t));
                dx += 2.0 * dash;
            }
        }
        Line::Under(Underline::Curly) => draw_curly(sub, m, x, w, &color),
        Line::Under(_) => sub.append_color(&color, &rect(x, ul, w, t)),
    }
}

/// A wavy underline: one period per cell, stroked with the line thickness,
/// kept inside the cell.
fn draw_curly(sub: &gtk::Snapshot, m: &CellMetrics, x: f64, w: f64, color: &gtk::gdk::RGBA) {
    let t = f64::from(m.line_thickness);
    let h = f64::from(m.height);
    let amplitude = (t * 1.5).max(1.0);
    let mid = (f64::from(m.underline_top) + t / 2.0)
        .min(h - amplitude - t / 2.0)
        .max(amplitude + t / 2.0);
    let half = f64::from(m.width) / 2.0;
    let builder = gsk::PathBuilder::new();
    builder.move_to(m.logical(x), m.logical(mid));
    let mut dx = x;
    let mut up = true;
    while dx < x + w - 0.5 {
        let peak = if up {
            mid - 2.0 * amplitude
        } else {
            mid + 2.0 * amplitude
        };
        builder.quad_to(
            m.logical(dx + half / 2.0),
            m.logical(peak),
            m.logical(dx + half),
            m.logical(mid),
        );
        dx += half;
        up = !up;
    }
    let stroke = gsk::Stroke::new(m.logical(t));
    sub.append_stroke(&builder.to_path(), &stroke, color);
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write as _, time::Instant};

    use sat_term::frame::Cell;

    use super::*;

    fn row_of(cells: &[(u16, bool)], text: &str) -> Row {
        Row {
            key: None,
            dirty: true,
            has_cells: true,
            selection: None,
            text: text.into(),
            cells: cells
                .iter()
                .zip(text.char_indices())
                .map(|(&(col, wide), (byte, _))| Cell {
                    byte: byte as u32,
                    col,
                    wide,
                    ..Cell::default()
                })
                .collect(),
        }
    }

    #[test]
    fn cell_at_finds_wide_cells_by_either_column() {
        let row = row_of(&[(0, false), (1, true), (3, false)], "a界b");
        assert_eq!(cell_at(&row, 0), Some(0));
        assert_eq!(cell_at(&row, 1), Some(1));
        assert_eq!(cell_at(&row, 2), Some(1));
        assert_eq!(cell_at(&row, 3), Some(2));
        assert_eq!(cell_at(&row, 4), None);
        assert_eq!(cell_at(&row_of(&[], ""), 0), None);
    }

    #[test]
    fn link_spans_are_clipped_to_the_grid() {
        let span = |row, first_col, last_col| sat_term::Span {
            row,
            first_col,
            last_col,
        };
        let spans = [
            span(0, 2, 5),
            span(1, 0, 9),
            // Partly or wholly outside a 8 x 3 grid (a resize after the hit
            // test), or reversed.
            span(2, 7, 20),
            span(2, 8, 9),
            span(3, 0, 1),
            span(1, 5, 4),
            span(u16::MAX, u16::MAX, u16::MAX),
        ];
        let clipped: Vec<_> = clip_spans(&spans, 8, 3).collect();
        assert_eq!(clipped, [(0, 2, 6), (1, 0, 8), (2, 7, 8)]);
        assert_eq!(clip_spans(&spans, 0, 3).count(), 0);
    }

    #[test]
    fn box_characters_are_single_characters_in_the_range() {
        let row = row_of(&[(0, false), (1, false), (2, false), (3, false)], "─a█┼");
        assert_eq!(box_char(&row, 0), Some('─'));
        assert_eq!(box_char(&row, 1), None);
        assert_eq!(box_char(&row, 2), Some('█'));
        assert_eq!(box_char(&row, 3), Some('┼'));
        assert_eq!(box_char(&row, 9), None);
        // A box character with a combining mark is text.
        let row = row_of(&[(0, false)], "─\u{301}");
        assert_eq!(box_char(&row, 0), None);
    }

    /// xorshift64*, so that the content repeats.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % n.max(1)
        }

        fn words(&mut self, out: &mut String, min: u64, range: u64) {
            let n = (min + self.below(range)) as usize;
            let start = out.len();
            while out.len() - start < n {
                for _ in 0..=self.below(9) {
                    out.push(char::from(b'a' + self.below(26) as u8));
                }
                out.push(' ');
            }
        }

        fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
            items
                .get(self.below(items.len() as u64) as usize)
                .copied()
                .unwrap_or("")
        }
    }

    /// One line with the mix of the survey corpus (ADR 0006): plain and long ASCII
    /// lines, 16, 256 and 24-bit colors with attributes, Latin, Greek and
    /// Cyrillic, CJK, emoji, box drawing.
    fn mixed_line(rng: &mut Rng) -> String {
        let mut s = String::new();
        match rng.below(100) {
            0..30 => rng.words(&mut s, 20, 160),
            30..40 => rng.words(&mut s, 250, 350),
            40..55 => {
                for _ in 0..3 + rng.below(8) {
                    let attr = rng.pick(&["", "1;", "3;", "4;", "1;4;", "7;", "2;", "9;"]);
                    let _ = write!(s, "\x1b[{attr}{}m", 30 + rng.below(8));
                    if rng.below(4) == 0 {
                        let _ = write!(s, "\x1b[{}m", 40 + rng.below(8));
                    }
                    rng.words(&mut s, 5, 20);
                    s.push_str("\x1b[0m ");
                }
            }
            55..75 => {
                for _ in 0..3 + rng.below(10) {
                    let (r, g, b) = (rng.below(256), rng.below(256), rng.below(256));
                    let _ = write!(s, "\x1b[38;2;{r};{g};{b}m");
                    if rng.below(3) == 0 {
                        let _ = write!(s, "\x1b[48;5;{}m", rng.below(256));
                    }
                    rng.words(&mut s, 3, 15);
                    s.push_str("\x1b[0m");
                }
            }
            75..85 => {
                for _ in 0..5 + rng.below(25) {
                    s.push_str(rng.pick(&["čaša", "šuma", "Grüße", "λόγος", "привет", "Ελλάδα"]));
                    s.push(' ');
                }
            }
            85..92 => {
                for _ in 0..5 + rng.below(70) {
                    s.push_str(rng.pick(&["中文", "日本語", "漢字テスト", "東京都", "数据"]));
                }
            }
            92..97 => {
                for _ in 0..5 + rng.below(30) {
                    s.push_str(rng.pick(&[
                        "\u{1f600}",
                        "\u{1f44d}\u{1f3fd}",
                        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
                        "\u{1f1ed}\u{1f1f7}",
                        "\u{2764}\u{fe0f}",
                    ]));
                    s.push(' ');
                    rng.words(&mut s, 1, 9);
                }
            }
            _ => {
                let seg = "─".repeat(4 + rng.below(30) as usize);
                let _ = write!(s, "├{}┤", vec![seg; 2 + rng.below(5) as usize].join("┼"));
            }
        }
        s.push_str("\r\n");
        s
    }

    /// Measures `Renderer::draw` for a 200x60 screen with every row dirty
    /// (ADR 0006: 2.7 ms in its design spike). Needs a display. GUI programs
    /// run only under the test harness (`crates/sat/tests/support`), which
    /// starts sat, not unit tests, and a bare `xvfb-run` is not allowed
    /// (docs/testing.md). So this test has no runner now (backlog); the
    /// throughput test (`crates/sat/tests/throughput.rs`) measures the
    /// renderer end to end.
    #[test]
    #[ignore = "needs a display (the test harness)"]
    fn snapshot_time_full_rebuild() {
        gtk::init().expect("gtk::init (is DISPLAY set?)");
        let label = gtk::Label::new(None);
        let pango = label.pango_context();
        let font = crate::font::parse_font("Monospace 11");
        let mut screen = Screen::new(200, 60).expect("screen");
        let mut renderer = Renderer::default();
        let mut rng = Rng(0x5a7_c0de);
        let mut times = Vec::new();
        for frame in 0..330 {
            for _ in 0..70 {
                screen.feed(mixed_line(&mut rng).as_bytes());
            }
            let snapshot = gtk::Snapshot::new();
            let params = DrawParams {
                pango: &pango,
                font: &font,
                scale: 1.0,
                focused: true,
                width: 1800.0,
                height: 1080.0,
                preedit: "",
                link: &[],
                now: Instant::now(),
            };
            let start = Instant::now();
            renderer.draw(&mut screen, &snapshot, &params);
            let elapsed = start.elapsed();
            assert_eq!(renderer.stats().built, 60);
            drop(snapshot.to_node());
            // The first frames rasterize and cache glyphs.
            if frame >= 30 {
                times.push(elapsed.as_secs_f64() * 1e3);
            }
        }
        times.sort_by(f64::total_cmp);
        let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
        println!(
            "snapshot, 200x60, all rows dirty: median {:.2} ms, p95 {:.2} ms, max {:.2} ms ({} frames)",
            at(0.5),
            at(0.95),
            at(1.0),
            times.len()
        );
    }
}
