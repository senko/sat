//! Kitty graphics bytes for the image tests (golden screenshots, GUI tests,
//! throughput): base64, graphics commands, PNG files (written by GDK), the
//! stream that pi's encoder writes for one image, and an animation.
//!
//! Protocol: <https://sw.kovidgoyal.net/kitty/graphics-protocol/>. pi's
//! format (pi-tui 1.10.0, `terminal-image.js`, see
//! `fixtures/pty/README.md`): `a=T,f=100,q=2,C=1,c=COLS,r=ROWS,i=ID` on the
//! first line of the image, the base64 PNG in chunks of 4096 characters
//! (`m=1`, the last `m=0`), then ROWS - 1 empty lines.

use gtk::{gdk, glib, prelude::*};

/// The z-index of the layer under the cell backgrounds (below
/// -1,073,741,824).
pub(crate) const BELOW_BACKGROUND_Z: i32 = -1_073_741_825;

/// Base64 (standard alphabet, with padding) of `data`. The tests of this
/// crate share this copy; `sat-term` keeps its own in `tests/common` (there
/// is no shared test crate).
pub(crate) fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let byte = |i: usize| u32::from(c.get(i).copied().unwrap_or(0));
        let n = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        for i in 0..4 {
            if i <= c.len() {
                let index = ((n >> (18 - 6 * i)) & 63) as usize;
                out.push(char::from(T.get(index).copied().unwrap_or(b'A')));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// One graphics command with a payload.
pub(crate) fn gfx(keys: &str, payload: &str) -> String {
    format!("\x1b_G{keys};{payload}\x1b\\")
}

/// One graphics command without a payload.
pub(crate) fn gfx0(keys: &str) -> String {
    format!("\x1b_G{keys}\x1b\\")
}

/// RGBA bytes of `w` x `h` pixels from `pixel(x, y)`.
pub(crate) fn rgba(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect()
}

/// A command that transmits `w` x `h` RGBA pixels as image `id` and shows
/// it at the cursor (`a=T`), without a reply; `extra` adds keys (for
/// example `,c=10,r=4,z=-1`).
pub(crate) fn show_rgba(id: u32, w: u32, h: u32, data: &[u8], extra: &str) -> String {
    gfx(
        &format!("a=T,f=32,s={w},v={h},i={id},q=2{extra}"),
        &b64(data),
    )
}

/// A PNG file of `w` x `h` RGBA pixels from `pixel(x, y)` (GDK's PNG
/// writer; it needs no display).
pub(crate) fn png(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let data = rgba(w, h, pixel);
    let texture = gdk::MemoryTexture::new(
        i32::try_from(w).expect("width"),
        i32::try_from(h).expect("height"),
        gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(data),
        w as usize * 4,
    );
    texture.save_to_png_bytes().to_vec()
}

/// The bytes that pi's encoder writes for one PNG image shown in `cols` x
/// `rows` cells as image `id` (see the module comment). Starts at the
/// beginning of a line; ends at the start of the line after the image.
pub(crate) fn pi_stream(id: u32, png: &[u8], cols: u32, rows: u32) -> Vec<u8> {
    let data = b64(png);
    let mut out = String::from("\x1b[2K");
    let chunks: Vec<&str> = data
        .as_bytes()
        .chunks(4096)
        .map(|c| std::str::from_utf8(c).expect("base64 is ASCII"))
        .collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let more = u8::from(i + 1 < chunks.len());
        if i == 0 {
            out.push_str(&gfx(
                &format!("a=T,f=100,q=2,C=1,c={cols},r={rows},i={id},m={more}"),
                chunk,
            ));
        } else {
            out.push_str(&gfx(&format!("m={more}"), chunk));
        }
    }
    out.push_str("\r\n");
    for _ in 1..rows {
        out.push_str("\x1b[2K\r\n");
    }
    out.into_bytes()
}

/// Image `id` shown at the cursor in `cols` x `rows` cells with two frames
/// of 2 x 1 pixels (red, then green) of 100 ms each, playing in a loop.
pub(crate) fn animation(id: u32, cols: u32, rows: u32) -> String {
    let red = b64(&[255, 0, 0, 255, 0, 0]);
    let green = b64(&[0, 255, 0, 0, 255, 0]);
    let mut s = gfx(
        &format!("a=T,f=24,s=2,v=1,i={id},c={cols},r={rows},C=1,q=2"),
        &red,
    );
    s.push_str(&gfx(&format!("a=f,i={id},f=24,s=2,v=1,z=100,q=2"), &green));
    s.push_str(&gfx0(&format!("a=a,i={id},r=1,z=100,q=2")));
    s.push_str(&gfx0(&format!("a=a,i={id},s=3,v=1,q=2")));
    s
}

/// Stops the animation of image `id`.
pub(crate) fn stop_animation(id: u32) -> String {
    gfx0(&format!("a=a,i={id},s=1,q=2"))
}
