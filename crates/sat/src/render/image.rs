//! Inline images (kitty graphics protocol) in the renderer (ADR 0021,
//! addendum "GUI").
//!
//! `sat-term` lists the placements of a frame ([`sat_term::Frame::images`])
//! and copies the decoded pixels of an image on request
//! ([`sat_term::Screen::image_pixels`]). This module keeps one
//! `gdk::MemoryTexture` per image ID and generation ([`Textures`]), built
//! only for images that a frame draws, and computes where each placement
//! goes: the destination in device pixels, cut at the grid, and the bounds
//! of the whole texture scaled so that the source rectangle lands on the
//! destination ([`Geometry`]).
//!
//! Protocol: <https://sw.kovidgoyal.net/kitty/graphics-protocol/>.

use std::collections::HashMap;

use gtk::{gdk, glib};
use sat_term::{ImageLayer, ImagePixels, ImagePlacement, PixelFormat, Screen};

/// The largest coordinate (device pixels, either sign) of the scaled
/// texture bounds that sat draws. A tiny source rectangle stretched over a
/// large destination puts the rest of the texture millions of pixels
/// away; cairo works with 24.8 fixed-point numbers (about ±8 million), so
/// such a placement is skipped.
const MAX_DEVICE_COORD: f64 = 4_000_000.0;

/// A rectangle in whole device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DeviceRect {
    /// Left edge.
    pub(crate) x: i64,
    /// Top edge.
    pub(crate) y: i64,
    /// Width (never negative).
    pub(crate) width: i64,
    /// Height (never negative).
    pub(crate) height: i64,
}

impl DeviceRect {
    /// The common part of `self` and `other`; `None` when it is empty.
    pub(crate) fn intersect(self, other: Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self
            .x
            .saturating_add(self.width)
            .min(other.x.saturating_add(other.width));
        let y1 = self
            .y
            .saturating_add(self.height)
            .min(other.y.saturating_add(other.height));
        (x1 > x0 && y1 > y0).then_some(Self {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }
}

/// A rectangle in device pixels with fractions (the scaled texture).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bounds {
    /// Left edge.
    pub(crate) x: f64,
    /// Top edge.
    pub(crate) y: f64,
    /// Width.
    pub(crate) width: f64,
    /// Height.
    pub(crate) height: f64,
}

/// Where one placement is drawn, in device pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Geometry {
    /// The destination cut at the grid: the clip of the texture.
    pub(crate) clip: DeviceRect,
    /// The whole texture, scaled and moved so that the source rectangle
    /// covers the destination.
    pub(crate) bounds: Bounds,
}

/// The destination of `p` in device pixels: column × cell width + the
/// offset in the cell, the same for rows, and the size that the engine
/// computed. `None` for an empty size.
pub(crate) fn destination(p: &ImagePlacement, cell: (u32, u32)) -> Option<DeviceRect> {
    let (cw, ch) = (i64::from(cell.0), i64::from(cell.1));
    // No overflow: |i32| × u32 + u32 fits in an i64.
    let rect = DeviceRect {
        x: i64::from(p.col) * cw + i64::from(p.offset_x),
        y: i64::from(p.row) * ch + i64::from(p.offset_y),
        width: i64::from(p.width),
        height: i64::from(p.height),
    };
    (rect.width > 0 && rect.height > 0).then_some(rect)
}

/// The destination of `p` cut at a grid of `grid` (width, height in
/// device pixels from the top left); `None` when nothing of it is on the
/// grid.
pub(crate) fn on_grid(
    p: &ImagePlacement,
    cell: (u32, u32),
    grid: (i64, i64),
) -> Option<DeviceRect> {
    destination(p, cell)?.intersect(DeviceRect {
        x: 0,
        y: 0,
        width: grid.0,
        height: grid.1,
    })
}

/// The source rectangle of `p` in an image of `size` pixels: a width or
/// height of 0 means "to the edge of the image" (the protocol's default).
/// `None` when nothing is left.
fn source(p: &ImagePlacement, size: (u32, u32)) -> Option<(f64, f64, f64, f64)> {
    let w = if p.src_width == 0 {
        size.0.saturating_sub(p.src_x)
    } else {
        p.src_width
    };
    let h = if p.src_height == 0 {
        size.1.saturating_sub(p.src_y)
    } else {
        p.src_height
    };
    (w > 0 && h > 0).then_some((
        f64::from(p.src_x),
        f64::from(p.src_y),
        f64::from(w),
        f64::from(h),
    ))
}

/// Where `p` goes on a grid of `grid` (width, height in device pixels)
/// with cells of `cell` device pixels, for a texture of `size` pixels.
/// `None` when nothing of it is on the grid, when its sizes are empty, or
/// when the scaled texture would reach past [`MAX_DEVICE_COORD`].
pub(crate) fn geometry(
    p: &ImagePlacement,
    cell: (u32, u32),
    grid: (i64, i64),
    size: (u32, u32),
) -> Option<Geometry> {
    let dest = destination(p, cell)?;
    let clip = on_grid(p, cell, grid)?;
    let (sx, sy, sw, sh) = source(p, size)?;
    let scale_x = dest.width as f64 / sw;
    let scale_y = dest.height as f64 / sh;
    let bounds = Bounds {
        x: dest.x as f64 - sx * scale_x,
        y: dest.y as f64 - sy * scale_y,
        width: f64::from(size.0) * scale_x,
        height: f64::from(size.1) * scale_y,
    };
    let fits = |v: f64| v.is_finite() && v.abs() <= MAX_DEVICE_COORD;
    let ok = fits(bounds.x)
        && fits(bounds.y)
        && fits(bounds.x + bounds.width)
        && fits(bounds.y + bounds.height)
        && bounds.width > 0.0
        && bounds.height > 0.0;
    ok.then_some(Geometry { clip, bounds })
}

/// The GDK memory format of a pixel format of the storage (straight
/// alpha).
fn memory_format(format: PixelFormat) -> gdk::MemoryFormat {
    match format {
        PixelFormat::Rgb => gdk::MemoryFormat::R8g8b8,
        PixelFormat::Rgba => gdk::MemoryFormat::R8g8b8a8,
        PixelFormat::Gray => gdk::MemoryFormat::G8,
        PixelFormat::GrayAlpha => gdk::MemoryFormat::G8a8,
    }
}

/// A memory texture of `pixels` (the bytes move into the texture). `None`
/// when the size is empty, does not fit GDK's `int` sizes, or does not
/// match the length of the data.
pub(crate) fn memory_texture(pixels: ImagePixels) -> Option<gdk::MemoryTexture> {
    let width = i32::try_from(pixels.width).ok().filter(|w| *w > 0)?;
    let height = i32::try_from(pixels.height).ok().filter(|h| *h > 0)?;
    let stride = usize::try_from(pixels.width)
        .ok()?
        .checked_mul(pixels.format.bytes_per_pixel())?;
    let length = stride.checked_mul(usize::try_from(pixels.height).ok()?)?;
    if pixels.data.len() != length {
        log::debug!(
            "image of {}x{} {:?}: {} bytes, expected {length}",
            pixels.width,
            pixels.height,
            pixels.format,
            pixels.data.len()
        );
        return None;
    }
    let bytes = glib::Bytes::from_owned(pixels.data);
    Some(gdk::MemoryTexture::new(
        width,
        height,
        memory_format(pixels.format),
        &bytes,
        stride,
    ))
}

/// One cached texture.
struct Entry {
    /// The image generation of the pixels.
    generation: u64,
    texture: gdk::MemoryTexture,
    /// The number of the last frame that drew it.
    frame: u64,
}

/// The textures of one terminal, keyed by image ID and generation. Only
/// images that a frame draws get a texture; [`Textures::end_frame`] drops
/// the others, so sat keeps a copy only of the images on the screen.
#[derive(Default)]
pub(crate) struct Textures {
    map: HashMap<u32, Entry>,
    frame: u64,
}

impl Textures {
    /// Starts a frame: textures that this frame does not ask for are
    /// dropped at its end.
    pub(crate) fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    /// The texture of placement `p`: the cached one when its generation is
    /// current, else a new one from the screen's pixels. `None` when the
    /// image has no pixels (not all chunks have arrived, or it is gone).
    pub(crate) fn get(
        &mut self,
        screen: &Screen,
        p: &ImagePlacement,
    ) -> Option<gdk::MemoryTexture> {
        let frame = self.frame;
        if let Some(entry) = self.map.get_mut(&p.id)
            && entry.generation == p.generation
        {
            entry.frame = frame;
            return Some(entry.texture.clone());
        }
        let Some(pixels) = screen.image_pixels(p.id) else {
            self.map.remove(&p.id);
            return None;
        };
        if pixels.generation != p.generation {
            // Not expected: the list and the pixels come from the same
            // screen state. Draw the pixels that exist.
            log::debug!(
                "image {}: generation {} in the list, {} in the storage",
                p.id,
                p.generation,
                pixels.generation
            );
        }
        let generation = pixels.generation;
        let Some(texture) = memory_texture(pixels) else {
            self.map.remove(&p.id);
            return None;
        };
        self.map.insert(
            p.id,
            Entry {
                generation,
                texture: texture.clone(),
                frame,
            },
        );
        Some(texture)
    }

    /// Ends a frame: drops the textures that it did not draw.
    pub(crate) fn end_frame(&mut self) {
        let frame = self.frame;
        self.map.retain(|_, entry| entry.frame == frame);
    }

    /// Drops all textures (the view is not shown).
    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }

    /// The number of textures.
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

/// One image of the last frame, for the automation interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrawnImage {
    /// The image ID.
    pub(crate) id: u32,
    /// The layer.
    pub(crate) layer: ImageLayer,
    /// The z-index.
    pub(crate) z: i32,
    /// The destination after the cut at the grid, in device pixels; empty
    /// (zero size) when nothing of it is on the grid.
    pub(crate) rect: DeviceRect,
    /// A texture was drawn (false: no pixels, or nothing to draw).
    pub(crate) textured: bool,
}

/// The name of a layer in the automation interface.
pub(crate) fn layer_name(layer: ImageLayer) -> &'static str {
    match layer {
        ImageLayer::BelowBackground => "below-background",
        ImageLayer::BelowText => "below-text",
        ImageLayer::AboveText => "above-text",
    }
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;

    use super::*;

    fn placement() -> ImagePlacement {
        ImagePlacement {
            id: 1,
            generation: 1,
            layer: ImageLayer::AboveText,
            z: 0,
            col: 2,
            row: 3,
            offset_x: 0,
            offset_y: 0,
            width: 100,
            height: 50,
            src_x: 0,
            src_y: 0,
            src_width: 100,
            src_height: 50,
        }
    }

    const CELL: (u32, u32) = (10, 20);
    const GRID: (i64, i64) = (800, 480);

    fn rect(x: i64, y: i64, width: i64, height: i64) -> DeviceRect {
        DeviceRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn the_destination_is_the_cell_plus_the_offset() {
        let mut p = placement();
        assert_eq!(destination(&p, CELL), Some(rect(20, 60, 100, 50)));
        p.offset_x = 3;
        p.offset_y = 7;
        assert_eq!(destination(&p, CELL), Some(rect(23, 67, 100, 50)));
        // Above and left of the viewport.
        p.col = -4;
        p.row = -1;
        assert_eq!(destination(&p, CELL), Some(rect(-37, -13, 100, 50)));
        p.width = 0;
        assert_eq!(destination(&p, CELL), None);
    }

    #[test]
    fn the_whole_image_maps_one_to_one() {
        let g = geometry(&placement(), CELL, GRID, (100, 50)).expect("on the grid");
        assert_eq!(g.clip, rect(20, 60, 100, 50));
        assert_eq!(
            g.bounds,
            Bounds {
                x: 20.0,
                y: 60.0,
                width: 100.0,
                height: 50.0
            }
        );
    }

    #[test]
    fn a_source_rectangle_lands_on_the_destination() {
        // The right half of the top half of a 100x50 image, drawn into
        // 100x50 pixels: scaled 2x2, the texture starts 100 px further left.
        let mut p = placement();
        p.src_x = 50;
        p.src_width = 50;
        p.src_height = 25;
        let g = geometry(&p, CELL, GRID, (100, 50)).expect("on the grid");
        assert_eq!(g.clip, rect(20, 60, 100, 50));
        assert_eq!(
            g.bounds,
            Bounds {
                x: -80.0,
                y: 60.0,
                width: 200.0,
                height: 100.0
            }
        );
        // A zero size means "to the edge of the image".
        p.src_width = 0;
        p.src_height = 0;
        let g = geometry(&p, CELL, GRID, (100, 50)).expect("on the grid");
        assert_eq!((g.bounds.x, g.bounds.width), (-80.0, 200.0));
        assert_eq!((g.bounds.y, g.bounds.height), (60.0, 50.0));
        // Nothing left of the image.
        p.src_x = 100;
        assert_eq!(geometry(&p, CELL, GRID, (100, 50)), None);
    }

    #[test]
    fn images_are_cut_at_the_grid() {
        let mut p = placement();
        // Past the right and bottom edges.
        p.col = 75;
        p.row = 22;
        let g = geometry(&p, CELL, GRID, (100, 50)).expect("on the grid");
        assert_eq!(g.clip, rect(750, 440, 50, 40));
        assert_eq!((g.bounds.width, g.bounds.height), (100.0, 50.0));
        // Above the top edge.
        p.col = 0;
        p.row = -2;
        let g = geometry(&p, CELL, GRID, (100, 50)).expect("on the grid");
        assert_eq!(g.clip, rect(0, 0, 100, 10));
        // Wholly outside.
        p.row = -3;
        assert_eq!(geometry(&p, CELL, GRID, (100, 50)), None);
        p.row = 24;
        assert_eq!(geometry(&p, CELL, GRID, (100, 50)), None);
        p.row = 0;
        p.col = 80;
        assert_eq!(geometry(&p, CELL, GRID, (100, 50)), None);
        // An empty grid.
        assert_eq!(geometry(&placement(), CELL, (0, 0), (100, 50)), None);
    }

    #[test]
    fn hostile_sizes_are_skipped_not_drawn_far_away() {
        let mut p = placement();
        // One source pixel of a 10000 px image stretched over 4000 px.
        p.width = 4000;
        p.height = 4000;
        p.src_x = 5000;
        p.src_y = 5000;
        p.src_width = 1;
        p.src_height = 1;
        assert_eq!(geometry(&p, CELL, GRID, (10_000, 10_000)), None);
        // The largest values do not overflow.
        let mut p = placement();
        p.col = i32::MIN;
        p.row = i32::MAX;
        p.offset_x = u32::MAX;
        p.offset_y = u32::MAX;
        p.width = u32::MAX;
        p.height = u32::MAX;
        p.src_x = u32::MAX;
        p.src_width = u32::MAX;
        assert_eq!(
            geometry(&p, (u32::MAX, u32::MAX), GRID, (u32::MAX, 1)),
            None
        );
        let mut p = placement();
        p.col = -1;
        p.width = u32::MAX;
        p.height = u32::MAX;
        assert_eq!(geometry(&p, CELL, GRID, (1, 1)), None, "scale too large");
    }

    #[test]
    fn rectangles_intersect() {
        let a = rect(0, 0, 10, 10);
        assert_eq!(a.intersect(rect(5, 5, 10, 10)), Some(rect(5, 5, 5, 5)));
        assert_eq!(a.intersect(rect(10, 0, 5, 5)), None);
        assert_eq!(a.intersect(rect(-5, -5, 5, 20)), None);
        assert_eq!(a.intersect(a), Some(a));
    }

    #[test]
    fn textures_need_a_matching_length() {
        let pixels = |format: PixelFormat, len: usize| ImagePixels {
            generation: 1,
            width: 3,
            height: 2,
            format,
            data: vec![7; len],
        };
        for (format, bpp) in [
            (PixelFormat::Rgb, 3),
            (PixelFormat::Rgba, 4),
            (PixelFormat::Gray, 1),
            (PixelFormat::GrayAlpha, 2),
        ] {
            let texture = memory_texture(pixels(format, 6 * bpp)).expect("a texture");
            assert_eq!((texture.width(), texture.height()), (3, 2));
            assert_eq!(texture.format(), memory_format(format));
            assert!(memory_texture(pixels(format, 6 * bpp - 1)).is_none());
            assert!(memory_texture(pixels(format, 6 * bpp + 1)).is_none());
        }
        let mut empty = pixels(PixelFormat::Rgb, 0);
        empty.width = 0;
        assert!(memory_texture(empty).is_none());
        let mut huge = pixels(PixelFormat::Gray, 6);
        huge.width = u32::MAX;
        assert!(memory_texture(huge).is_none());
    }

    #[test]
    fn layer_names() {
        assert_eq!(layer_name(ImageLayer::BelowBackground), "below-background");
        assert_eq!(layer_name(ImageLayer::BelowText), "below-text");
        assert_eq!(layer_name(ImageLayer::AboveText), "above-text");
    }
}
