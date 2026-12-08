//! Golden screenshots (docs/testing.md, "Golden screenshots").
//!
//! [`check`] compares a screenshot with `tests/golden/<name>.png`, pixel by
//! pixel, with a small tolerance per color channel. Workflow:
//!
//! - No golden yet: the test writes `<name>.new.png` next to the goldens and
//!   fails. The owner confirms a new golden once; then rename it to
//!   `<name>.png`.
//! - `SAT_UPDATE_GOLDENS=1`: the test writes `<name>.png` and passes (after
//!   an intended change; the owner confirms the new images).
//! - A mismatch fails and leaves `<name>.actual.png` in the test directory.

use std::path::{Path, PathBuf};

use gtk::{gdk, glib, prelude::*};

/// The largest difference per color channel (0-255) that still counts as
/// equal. Covers rounding in antialiasing; any visible change is larger.
const TOLERANCE: u8 = 24;

/// The directory of the golden images.
fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// RGBA pixels of a PNG file: width, height, 4 bytes per pixel, rows
/// without padding.
pub(crate) fn load_rgba(path: &Path) -> (usize, usize, Vec<u8>) {
    let texture = gdk::Texture::from_filename(path)
        .unwrap_or_else(|e| panic!("cannot load {}: {e}", path.display()));
    let mut downloader = gdk::TextureDownloader::new(&texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride): (glib::Bytes, usize) = downloader.download_bytes();
    let (w, h) = (
        usize::try_from(texture.width()).expect("width"),
        usize::try_from(texture.height()).expect("height"),
    );
    let mut pixels = Vec::with_capacity(w * h * 4);
    for row in bytes.chunks(stride).take(h) {
        pixels.extend_from_slice(row.get(..w * 4).expect("a row holds the pixels"));
    }
    (w, h, pixels)
}

/// RGBA of the pixel (`x`, `y`) of an image of width `w` (see
/// [`load_rgba`]).
pub(crate) fn pixel(pixels: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
    let i = (y * w + x) * 4;
    let mut out = [0; 4];
    out.copy_from_slice(pixels.get(i..i + 4).expect("the pixel is inside the image"));
    out
}

/// Number of pixels whose channels differ by more than [`TOLERANCE`].
pub(crate) fn differing_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks(4)
        .zip(b.chunks(4))
        .filter(|(p, q)| {
            p.iter()
                .zip(q.iter())
                .any(|(x, y)| x.abs_diff(*y) > TOLERANCE)
        })
        .count()
}

/// Compares `actual` with the golden `name` (see the module comment).
pub(crate) fn check(name: &str, actual: &Path) {
    let golden = golden_dir().join(format!("{name}.png"));
    if std::env::var_os("SAT_UPDATE_GOLDENS").is_some_and(|v| v == "1") {
        std::fs::copy(actual, &golden).expect("write the golden");
        return;
    }
    if !golden.exists() {
        let new = golden_dir().join(format!("{name}.new.png"));
        std::fs::copy(actual, &new).expect("write the new golden");
        panic!(
            "no golden screenshot {name}.png; wrote {}. The owner confirms new goldens: \
             check the image, then rename it to {name}.png",
            new.display()
        );
    }
    let (gw, gh, gp) = load_rgba(&golden);
    let (aw, ah, ap) = load_rgba(actual);
    let keep = actual.with_file_name(format!("{name}.actual.png"));
    if (gw, gh) != (aw, ah) {
        let _ = std::fs::copy(actual, &keep);
        panic!(
            "{name}: size {aw}x{ah} differs from the golden {gw}x{gh}; see {}",
            keep.display()
        );
    }
    let diff = differing_pixels(&gp, &ap);
    if diff > 0 {
        let _ = std::fs::copy(actual, &keep);
        panic!(
            "{name}: {diff} pixels differ from the golden; see {}",
            keep.display()
        );
    }
}
