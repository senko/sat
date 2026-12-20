//! Inline images (kitty graphics protocol) as plain data, and the process
//! setup that they need (ADR 0021).
//!
//! libghostty-vt implements the protocol: parsing, chunks, zlib, the
//! storage per screen, placements, Unicode placeholders, deletes, replies
//! and animation. It has no PNG decoder; [`init`] installs the one of the
//! bindings (the `png` crate). The `sat` crate draws with the types here
//! and never sees the engine's API:
//!
//! - [`ImagePlacement`]: one image on the viewport, from the render state
//!   ([`Frame::images`](crate::Frame::images)).
//! - [`ImagePixels`]: an owned copy of the decoded pixels of one image
//!   ([`Screen::image_pixels`](crate::Screen::image_pixels)).
//!
//! Protocol: <https://sw.kovidgoyal.net/kitty/graphics-protocol/>. The
//! engine reads the libghostty-vt headers `kitty_graphics.h` and
//! `render.h`.

use std::sync::{
    Once,
    atomic::{AtomicU64, Ordering},
};

use libghostty_vt::{
    alloc::Allocator,
    kitty::graphics::ImageFormat,
    render::{ImageIterator, ImageLayer as VtLayer, ImageProtocol, Snapshot},
    sys::{self, DecodePng, DecodedImage},
};

use crate::Error;

/// The most image placements that one [`Frame`](crate::Frame) lists. A
/// program can place one image thousands of times; the renderer draws a
/// bounded list. Placements beyond the limit are left out (the first
/// ones in the engine's order are kept) and sat logs one warning per
/// screen.
pub const MAX_IMAGE_PLACEMENTS: usize = 1024;

/// The code point of the character that marks a cell of a placeholder
/// image (kitty graphics, Unicode placeholders).
pub(crate) const PLACEHOLDER: char = '\u{10EEEE}';

/// The default `image-storage-limit`: 32 MB of decoded pixels per screen
/// (about two 2560×1440 screenshots; ground rules, "Decisions for M9").
pub const DEFAULT_IMAGE_STORAGE_LIMIT: u64 = 32_000_000;

static INIT: Once = Once::new();

/// The largest `image_storage_limit` of any screen so far: a PNG whose
/// RGBA pixels would not fit is refused from its header, before any work.
static LARGEST_LIMIT: AtomicU64 = AtomicU64::new(0);

/// Records the storage limit of a new screen (for [`SatPngDecoder`]).
pub(crate) fn note_storage_limit(limit: u64) {
    LARGEST_LIMIT.fetch_max(limit, Ordering::Relaxed);
}

/// The PNG decoder of the bindings, behind a check of the size in the PNG
/// header. A PNG of a few KB can claim 10,000 x 10,000 pixels and inflate
/// 100 MB of zeros; the engine would refuse the result (over its limit),
/// but only after about a second of work on sat's one thread.
struct SatPngDecoder(sys::RustPngDecoder);

/// The width and height in the IHDR chunk of a PNG, when `data` starts
/// like one.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    let w = data.get(16..20)?;
    let h = data.get(20..24)?;
    Some((
        u32::from_be_bytes(w.try_into().ok()?),
        u32::from_be_bytes(h.try_into().ok()?),
    ))
}

/// Whether the PNG in `data` may be decoded: its header has a size whose
/// RGBA pixels (4 bytes each, the decoder's output) fit in `limit` bytes.
fn fits_limit(data: &[u8], limit: u64) -> bool {
    png_size(data).is_some_and(|(w, h)| {
        u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|pixels| pixels.checked_mul(4))
            .is_some_and(|bytes| bytes <= limit)
    })
}

impl DecodePng for SatPngDecoder {
    fn decode_png<'alloc>(
        &self,
        alloc: &'alloc Allocator<'_>,
        data: &[u8],
    ) -> Option<DecodedImage<'alloc>> {
        if !fits_limit(data, LARGEST_LIMIT.load(Ordering::Relaxed)) {
            log::debug!(
                "refusing a PNG of {:?} pixels: no header, or over the image storage limit",
                png_size(data)
            );
            return None;
        }
        self.0.decode_png(alloc, data)
    }
}

/// Prepares the process for libghostty-vt: installs the PNG decoder.
///
/// The bindings accept the decoder only before the first call into
/// libghostty-vt, so `sat` calls this first thing in `main`. It is safe
/// to call more than once and from several threads (only the first call
/// does anything), and every constructor in this crate that creates an
/// engine object calls it, so tests in parallel threads install it
/// first. A failed install is logged; PNG images are then refused by the
/// engine and everything else works.
pub fn init() {
    INIT.call_once(|| {
        let result = sys::PNG_DECODER
            .install_with(|| Box::leak(Box::new(SatPngDecoder(sys::RustPngDecoder::new()))));
        if let Err(e) = result {
            log::warn!("cannot install the PNG decoder, PNG images will not show: {e}");
        }
    });
}

/// Where an image is drawn relative to the text of the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImageLayer {
    /// Under the cell backgrounds (z below -1,073,741,824), over the
    /// default background.
    BelowBackground,
    /// Over the cell backgrounds, under the text (z from -1,073,741,824
    /// to -1). Placeholder images are here (z -1).
    BelowText,
    /// Over the text (z 0 and above).
    AboveText,
}

/// One image placement on the viewport, ready to draw. Positions are
/// relative to the top-left of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImagePlacement {
    /// The image ID. Look the pixels up with
    /// [`Screen::image_pixels`](crate::Screen::image_pixels).
    pub id: u32,
    /// Changes when the pixels of the image change (a new transmission,
    /// an animation frame). A texture cache key together with `id`.
    pub generation: u64,
    /// The layer.
    pub layer: ImageLayer,
    /// The z-index; lower draws first within a layer.
    pub z: i32,
    /// Column of the top-left cell; negative when the image starts left
    /// of the viewport.
    pub col: i32,
    /// Row of the top-left cell; negative when the image starts above the
    /// viewport (it moved up with the text).
    pub row: i32,
    /// Offset of the image from the left edge of that cell, in pixels.
    pub offset_x: u32,
    /// Offset of the image from the top edge of that cell, in pixels.
    pub offset_y: u32,
    /// The width to draw, in pixels.
    pub width: u32,
    /// The height to draw, in pixels.
    pub height: u32,
    /// Left edge of the part of the image to draw, in image pixels.
    pub src_x: u32,
    /// Top edge of the part of the image to draw, in image pixels.
    pub src_y: u32,
    /// Width of the part of the image to draw, in image pixels.
    pub src_width: u32,
    /// Height of the part of the image to draw, in image pixels.
    pub src_height: u32,
}

/// The pixel layout of an image in storage. Always 8 bits per channel,
/// not compressed, straight (not premultiplied) alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// Red, green, blue (3 bytes per pixel).
    Rgb,
    /// Red, green, blue, alpha (4 bytes).
    Rgba,
    /// One gray channel (1 byte).
    Gray,
    /// Gray and alpha (2 bytes).
    GrayAlpha,
}

impl PixelFormat {
    /// Bytes per pixel.
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }

    pub(crate) fn from_vt(format: ImageFormat) -> Option<Self> {
        match format {
            ImageFormat::Rgb => Some(Self::Rgb),
            ImageFormat::Rgba => Some(Self::Rgba),
            ImageFormat::Gray => Some(Self::Gray),
            ImageFormat::GrayAlpha => Some(Self::GrayAlpha),
            // `Png` is decoded before storage; others do not exist.
            _ => None,
        }
    }
}

/// An owned copy of the decoded pixels of one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePixels {
    /// The image generation at the time of the copy.
    pub generation: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The layout of `data`.
    pub format: PixelFormat,
    /// The pixels, row by row from the top; its length is
    /// `width * height * format.bytes_per_pixel()`.
    pub data: Vec<u8>,
}

/// Reads the placement list of the render state into `out` (replacing its
/// content), ordered for drawing: layer, then z-index, stable. Skips
/// protocols other than kitty and placements the engine cannot describe.
/// At most [`MAX_IMAGE_PLACEMENTS`] entries; returns true when more
/// existed.
pub(crate) fn read_placements(
    iter: &mut ImageIterator<'static>,
    snap: &Snapshot<'static, '_>,
    out: &mut Vec<ImagePlacement>,
) -> Result<bool, Error> {
    out.clear();
    let mut placements = iter.update(snap)?;
    let mut capped = false;
    while let Some(p) = placements.next() {
        if !matches!(p.protocol(), Ok(ImageProtocol::Kitty)) {
            continue;
        }
        if out.len() >= MAX_IMAGE_PLACEMENTS {
            capped = true;
            break;
        }
        let layer = match p.layer() {
            Ok(VtLayer::BelowBackground) => ImageLayer::BelowBackground,
            Ok(VtLayer::BelowText) => ImageLayer::BelowText,
            Ok(VtLayer::AboveText) => ImageLayer::AboveText,
            _ => continue,
        };
        let read = || -> Result<ImagePlacement, Error> {
            Ok(ImagePlacement {
                id: p.image_id()?,
                generation: p.image_generation()?,
                layer,
                z: p.z()?,
                col: p.viewport_col()?,
                row: p.viewport_row()?,
                offset_x: p.cell_offset_x()?,
                offset_y: p.cell_offset_y()?,
                width: p.pixel_width()?,
                height: p.pixel_height()?,
                src_x: p.source_x()?,
                src_y: p.source_y()?,
                src_width: p.source_width()?,
                src_height: p.source_height()?,
            })
        };
        match read() {
            Ok(placement) => out.push(placement),
            Err(e) => log::debug!("skipping an image placement: {e}"),
        }
    }
    out.sort_by_key(|p| (p.layer, p.z));
    Ok(capped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_is_idempotent() {
        init();
        init();
    }

    /// The start of a PNG up to the end of the IHDR size fields.
    fn png_header(w: u32, h: u32) -> Vec<u8> {
        let mut png = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13];
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&w.to_be_bytes());
        png.extend_from_slice(&h.to_be_bytes());
        png
    }

    #[test]
    fn png_size_reads_the_header() {
        let png = png_header(7, 9);
        assert_eq!(png_size(&png), Some((7, 9)));
        assert_eq!(png_size(&png[..23]), None);
        assert_eq!(png_size(&[]), None);
    }

    #[test]
    fn the_header_check_refuses_what_cannot_fit() {
        let limit = DEFAULT_IMAGE_STORAGE_LIMIT;
        // Two 2560x1440 screenshots fit in the default limit (works item 8).
        assert!(fits_limit(&png_header(2560, 1440), limit));
        assert!(fits_limit(&png_header(2560, 2 * 1440), limit));
        // The bomb of kitty-png-bomb.bin: 400 MB of RGBA.
        assert!(!fits_limit(&png_header(10_000, 10_000), limit));
        // Exactly at the limit, and one row over it.
        assert!(fits_limit(&png_header(1000, 8000), limit));
        assert!(!fits_limit(&png_header(1000, 8001), limit));
        // No overflow at the largest sizes; no header; limit 0.
        assert!(!fits_limit(&png_header(u32::MAX, u32::MAX), u64::MAX / 2));
        assert!(!fits_limit(&[], limit));
        assert!(!fits_limit(&png_header(1, 1), 0));
    }

    #[test]
    fn bytes_per_pixel_matches_the_formats() {
        assert_eq!(PixelFormat::Gray.bytes_per_pixel(), 1);
        assert_eq!(PixelFormat::GrayAlpha.bytes_per_pixel(), 2);
        assert_eq!(PixelFormat::Rgb.bytes_per_pixel(), 3);
        assert_eq!(PixelFormat::Rgba.bytes_per_pixel(), 4);
    }
}
