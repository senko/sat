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
//! engine API is in the libghostty-vt headers `kitty_graphics.h` and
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

/// The code points that follow a placeholder (row, column and high-byte
/// marks): the 297 diacritics that the protocol defines
/// (<https://sw.kovidgoyal.net/kitty/_downloads/f0a0de9ec8d9ff4456206db8e0814937/rowcolumn-diacritics.txt>),
/// merged into inclusive ranges. Checked code point by code point against
/// that file (M9 maintenance pass).
#[rustfmt::skip]
const PLACEHOLDER_MARKS: &[(u32, u32)] = &[
    (0x305, 0x305), (0x30D, 0x30E), (0x310, 0x310), (0x312, 0x312),
    (0x33D, 0x33F), (0x346, 0x346), (0x34A, 0x34C), (0x350, 0x352),
    (0x357, 0x357), (0x35B, 0x35B), (0x363, 0x36F), (0x483, 0x487),
    (0x592, 0x595), (0x597, 0x599), (0x59C, 0x5A1), (0x5A8, 0x5A9),
    (0x5AB, 0x5AC), (0x5AF, 0x5AF), (0x5C4, 0x5C4), (0x610, 0x617),
    (0x657, 0x65B), (0x65D, 0x65E), (0x6D6, 0x6DC), (0x6DF, 0x6E2),
    (0x6E4, 0x6E4), (0x6E7, 0x6E8), (0x6EB, 0x6EC), (0x730, 0x730),
    (0x732, 0x733), (0x735, 0x736), (0x73A, 0x73A), (0x73D, 0x73D),
    (0x73F, 0x741), (0x743, 0x743), (0x745, 0x745), (0x747, 0x747),
    (0x749, 0x74A), (0x7EB, 0x7F1), (0x7F3, 0x7F3), (0x816, 0x819),
    (0x81B, 0x823), (0x825, 0x827), (0x829, 0x82D), (0x951, 0x951),
    (0x953, 0x954), (0xF82, 0xF83), (0xF86, 0xF87), (0x135D, 0x135F),
    (0x17DD, 0x17DD), (0x193A, 0x193A), (0x1A17, 0x1A17), (0x1A75, 0x1A7C),
    (0x1B6B, 0x1B6B), (0x1B6D, 0x1B73), (0x1CD0, 0x1CD2), (0x1CDA, 0x1CDB),
    (0x1CE0, 0x1CE0), (0x1DC0, 0x1DC1), (0x1DC3, 0x1DC9), (0x1DCB, 0x1DCC),
    (0x1DD1, 0x1DE6), (0x1DFE, 0x1DFE), (0x20D0, 0x20D1), (0x20D4, 0x20D7),
    (0x20DB, 0x20DC), (0x20E1, 0x20E1), (0x20E7, 0x20E7), (0x20E9, 0x20E9),
    (0x20F0, 0x20F0), (0x2CEF, 0x2CF1), (0x2DE0, 0x2DFF), (0xA66F, 0xA66F),
    (0xA67C, 0xA67D), (0xA6F0, 0xA6F1), (0xA8E0, 0xA8F1), (0xAAB0, 0xAAB0),
    (0xAAB2, 0xAAB3), (0xAAB7, 0xAAB8), (0xAABE, 0xAABF), (0xAAC1, 0xAAC1),
    (0xFE20, 0xFE26), (0x10A0F, 0x10A0F), (0x10A38, 0x10A38),
    (0x1D185, 0x1D189), (0x1D1AA, 0x1D1AD), (0x1D242, 0x1D244),
];

fn is_placeholder_mark(c: char) -> bool {
    let c = u32::from(c);
    PLACEHOLDER_MARKS.iter().any(|&(a, b)| (a..=b).contains(&c))
}

/// `text` with each placeholder cell (U+10EEEE and the marks after it)
/// replaced by one space, as the frame draws the cell. A cell of a
/// placeholder image holds no text that a user could copy (ADR 0021,
/// addendum "Selection"). A line that ends in such cells loses their
/// trailing blanks, as a line of plain blanks does.
pub(crate) fn without_placeholders(text: &str) -> String {
    if !text.contains(PLACEHOLDER) {
        return text.to_owned();
    }
    let mut lines: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if !line.contains(PLACEHOLDER) {
            lines.push(line.to_owned());
            continue;
        }
        let mut out = String::with_capacity(line.len());
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == PLACEHOLDER {
                out.push(' ');
                while chars.next_if(|&m| is_placeholder_mark(m)).is_some() {}
            } else {
                out.push(c);
            }
        }
        out.truncate(out.trim_end_matches(' ').len());
        lines.push(out);
    }
    lines.join("\n")
}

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
///
/// Checked in libghostty-vt 1.0.2 (`terminal/kitty/graphics_command.zig`,
/// `graphics_image.zig`): `f=` accepts only 24, 32 and 100, and a decoded
/// PNG is stored as RGBA. No stream produces `Gray` or `GrayAlpha` today.
/// They stay because the engine's format enum has them (its source calls
/// them "formats that a png may decode to"), so a future engine version
/// can report them and the match stays complete.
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
    fn placeholder_cells_become_spaces() {
        let cell = "\u{10EEEE}\u{305}\u{30D}";
        assert_eq!(
            without_placeholders("plain text\nline 2"),
            "plain text\nline 2"
        );
        assert_eq!(without_placeholders(&format!("A{cell}{cell}B")), "A  B");
        // Trailing blanks of a line with placeholders go; other lines stay.
        assert_eq!(
            without_placeholders(&format!("A {cell}\nB  \n{cell}x")),
            "A\nB  \n x"
        );
        // A placeholder without marks, and a character that is no mark.
        assert_eq!(without_placeholders("\u{10EEEE}\u{301}!"), " \u{301}!");
        assert_eq!(without_placeholders("\u{10EEEE}"), "");
    }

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
