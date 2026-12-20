//! Inline images (kitty graphics protocol, ADR 0021) through `Screen`, with
//! real byte streams: hand-built commands and the streams of pi's own
//! encoder (`fixtures/pty/pi-*.bin`, made by `tools/make-image-fixtures.mjs`).
//! No PTY, no display.

#![expect(
    clippy::indexing_slicing,
    reason = "the helpers index data whose size the test knows"
)]

#[allow(
    dead_code,
    reason = "the helpers are shared by several test binaries; each uses a part"
)]
mod common;

use std::time::{Duration, Instant};

use common::{b64, fixture, frame_of};
use sat_term::{ImageLayer, ImagePlacement, PixelFormat, Pointer, Screen, ScreenOptions};

const CELL_W: u32 = 10;
const CELL_H: u32 = 20;
const BELOW_BACKGROUND_Z: i32 = -1_073_741_825;

fn screen_with(cols: u16, rows: u16, options: ScreenOptions) -> Screen {
    let mut s = Screen::with_options(cols, rows, options).expect("screen");
    s.resize(cols, rows, CELL_W, CELL_H).expect("resize");
    s
}

fn screen() -> Screen {
    screen_with(80, 24, ScreenOptions::default())
}

/// One graphics command.
fn gfx(keys: &str, payload: &str) -> String {
    format!("\x1b_G{keys};{payload}\x1b\\")
}

/// A command without payload.
fn gfx0(keys: &str) -> String {
    format!("\x1b_G{keys}\x1b\\")
}

/// RGB bytes of `w` x `h` pixels: pixel i is (i, 2i, 3i) modulo 256.
fn rgb(w: usize, h: usize) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| [i as u8, (i * 2) as u8, (i * 3) as u8])
        .collect()
}

/// A zlib stream of stored (not compressed) blocks: valid input for `o=z`.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(c) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        let len = c.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

fn images(screen: &mut Screen) -> Vec<ImagePlacement> {
    frame_of(screen).images
}

fn replies(screen: &mut Screen) -> String {
    String::from_utf8_lossy(&screen.take_replies()).into_owned()
}

fn read_fixture(name: &str) -> Vec<u8> {
    fixture(&format!("pty/{name}"))
}

fn read_fixture_hostile(name: &str) -> Vec<u8> {
    fixture(&format!("hostile/pty/{name}"))
}

/// Transmits a 2x2 RGB image as `id` and shows it (a=T) at the cursor.
fn show_small(screen: &mut Screen, id: u32, extra: &str) {
    screen.feed(
        gfx(
            &format!("a=T,f=24,s=2,v=2,i={id},q=2{extra}"),
            &b64(&rgb(2, 2)),
        )
        .as_bytes(),
    );
}

fn row_text(screen: &mut Screen, row: usize) -> String {
    let frame = frame_of(screen);
    frame.rows[row].text.trim_end().to_owned()
}

// ---- replies and queries ----

#[test]
fn the_detection_query_gets_ok() {
    let mut s = screen();
    // The 1x1 RGB query of chafa, timg, yazi and `kitten icat`.
    s.feed(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    assert_eq!(replies(&mut s), "\x1b_Gi=31;OK\x1b\\");
    // A query stores nothing and shows nothing.
    assert!(s.image_pixels(31).is_none());
    assert_eq!(images(&mut s).len(), 0);
}

#[test]
fn replies_follow_q() {
    let mut s = screen();
    let ok = |q: &str, id: u32| gfx(&format!("a=t,f=24,s=1,v=1,i={id}{q}"), "AAAA");
    let bad = |q: &str, id: u32| gfx(&format!("a=t,f=24,s=2,v=2,i={id}{q}"), "AAAA");
    s.feed(ok("", 1).as_bytes());
    assert_eq!(replies(&mut s), "\x1b_Gi=1;OK\x1b\\");
    s.feed(ok(",q=1", 2).as_bytes());
    assert_eq!(replies(&mut s), "", "q=1 hides OK");
    s.feed(ok(",q=2", 3).as_bytes());
    assert_eq!(replies(&mut s), "", "q=2 hides OK");
    s.feed(bad("", 4).as_bytes());
    let r = replies(&mut s);
    assert!(r.starts_with("\x1b_Gi=4;E"), "{r:?}");
    s.feed(bad(",q=1", 5).as_bytes());
    let r = replies(&mut s);
    assert!(r.starts_with("\x1b_Gi=5;E"), "q=1 keeps errors: {r:?}");
    s.feed(bad(",q=2", 6).as_bytes());
    assert_eq!(replies(&mut s), "", "q=2 hides errors");
    assert!(s.image_pixels(6).is_none());
}

#[test]
fn no_id_no_reply() {
    let mut s = screen();
    s.feed(gfx("a=T,f=24,s=1,v=1", "AAAA").as_bytes());
    assert_eq!(replies(&mut s), "");
    assert_eq!(images(&mut s).len(), 1, "an image without ID still shows");
}

// ---- formats ----

#[test]
fn raw_rgb_and_rgba_are_stored_as_sent() {
    let mut s = screen();
    let data = rgb(3, 2);
    s.feed(gfx("a=t,f=24,s=3,v=2,i=1", &b64(&data)).as_bytes());
    let p = s.image_pixels(1).expect("pixels");
    assert_eq!((p.width, p.height, p.format), (3, 2, PixelFormat::Rgb));
    assert_eq!(p.data, data);
    let rgba: Vec<u8> = (0..6u8).flat_map(|i| [i, i + 1, i + 2, 255 - i]).collect();
    s.feed(gfx("a=t,f=32,s=3,v=2,i=2", &b64(&rgba)).as_bytes());
    let p = s.image_pixels(2).expect("pixels");
    assert_eq!((p.width, p.height, p.format), (3, 2, PixelFormat::Rgba));
    assert_eq!(p.data, rgba);
    assert!(s.image_pixels(3).is_none(), "no such image");
    assert_eq!(images(&mut s).len(), 0, "a=t does not place");
}

#[test]
fn png_is_decoded_to_rgba() {
    let mut s = screen();
    let png = read_fixture("pi-image-b.png");
    s.feed(gfx("a=t,f=100,i=9", &b64(&png)).as_bytes());
    assert_eq!(replies(&mut s), "\x1b_Gi=9;OK\x1b\\");
    let p = s.image_pixels(9).expect("pixels");
    assert_eq!((p.width, p.height, p.format), (40, 40, PixelFormat::Rgba));
    assert_eq!(p.data.len(), 40 * 40 * 4);
    // Pixel (0, 0): x + y is even so red 255, green 0, blue 0; x < 8 so
    // alpha 128. Pixel (8, 1): x + y is odd so red 0; green 1*255/39 = 6;
    // x >= 8 so alpha 255.
    assert_eq!(&p.data[0..4], &[255, 0, 0, 128]);
    let at = (40 + 8) * 4;
    assert_eq!(&p.data[at..at + 4], &[0, 6, 0, 255]);
}

#[test]
fn zlib_compressed_data_is_inflated() {
    let mut s = screen();
    let data = rgb(4, 4);
    s.feed(gfx("a=t,f=24,s=4,v=4,o=z,i=1", &b64(&zlib_stored(&data))).as_bytes());
    assert_eq!(replies(&mut s), "\x1b_Gi=1;OK\x1b\\");
    assert_eq!(s.image_pixels(1).expect("pixels").data, data);
    // Compressed data of the wrong length is an error.
    s.feed(gfx("a=t,f=24,s=4,v=4,o=z,i=2", &b64(&zlib_stored(&data[..10]))).as_bytes());
    assert!(replies(&mut s).starts_with("\x1b_Gi=2;E"));
    assert!(s.image_pixels(2).is_none());
    // Data that is not zlib is an error.
    s.feed(gfx("a=t,f=24,s=4,v=4,o=z,i=3", &b64(b"not zlib at all")).as_bytes());
    assert!(replies(&mut s).starts_with("\x1b_Gi=3;E"));
}

#[test]
fn chunks_join_and_show_at_the_end() {
    let mut s = screen();
    let data = b64(&rgb(8, 8));
    let (a, rest) = data.split_at(100);
    let (b, c) = rest.split_at(60);
    s.feed(gfx("a=T,f=24,s=8,v=8,i=7,m=1,c=2,r=1", a).as_bytes());
    s.feed(gfx("m=1", b).as_bytes());
    assert!(s.image_pixels(7).is_none(), "pixels are not complete");
    assert_eq!(images(&mut s).len(), 0);
    assert_eq!(replies(&mut s), "", "no reply before the last chunk");
    s.feed(gfx("m=0", c).as_bytes());
    assert_eq!(replies(&mut s), "\x1b_Gi=7;OK\x1b\\");
    assert_eq!(s.image_pixels(7).expect("pixels").data, rgb(8, 8));
    let list = images(&mut s);
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].width, list[0].height), (2 * CELL_W, CELL_H));
}

// ---- actions and placement ----

#[test]
fn transmit_then_put() {
    let mut s = screen();
    s.feed(gfx("a=t,f=24,s=2,v=2,i=5", &b64(&rgb(2, 2))).as_bytes());
    assert_eq!(images(&mut s).len(), 0);
    s.feed(b"\x1b[3;4H");
    s.feed(gfx0("a=p,i=5,p=1,c=3,r=2,C=1").as_bytes());
    s.feed(gfx0("a=p,i=5,p=2,c=1,r=1,C=1").as_bytes());
    let list = images(&mut s);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|p| p.id == 5 && (p.col, p.row) == (3, 2)));
    let sizes: Vec<_> = list.iter().map(|p| (p.width, p.height)).collect();
    assert!(
        sizes.contains(&(30, 40)) && sizes.contains(&(10, 20)),
        "{sizes:?}"
    );
    // Put of an image that does not exist.
    s.feed(gfx0("a=p,i=99").as_bytes());
    assert!(replies(&mut s).contains("ENOENT"));
}

#[test]
fn size_in_cells_and_in_pixels() {
    let mut s = screen();
    s.feed(b"\x1b[2;3H");
    show_small(&mut s, 1, "");
    let p = images(&mut s)[0];
    assert_eq!((p.col, p.row), (2, 1));
    assert_eq!(
        (p.width, p.height),
        (2, 2),
        "one image pixel is one device pixel"
    );
    assert_eq!((p.src_x, p.src_y, p.src_width, p.src_height), (0, 0, 2, 2));
    assert_eq!((p.layer, p.z), (ImageLayer::AboveText, 0));
    show_small(&mut s, 2, ",c=5,r=3");
    let p = images(&mut s)
        .into_iter()
        .find(|p| p.id == 2)
        .expect("image 2");
    assert_eq!((p.width, p.height), (5 * CELL_W, 3 * CELL_H));
    // Only c: the height follows the aspect ratio.
    show_small(&mut s, 3, ",c=4");
    let p = images(&mut s)
        .into_iter()
        .find(|p| p.id == 3)
        .expect("image 3");
    assert_eq!((p.width, p.height), (4 * CELL_W, 4 * CELL_W));
}

#[test]
fn source_rectangle_and_offsets() {
    let mut s = screen();
    let data = b64(&rgb(8, 6));
    s.feed(gfx("a=T,f=24,s=8,v=6,i=1,x=2,y=1,w=4,h=3,X=3,Y=5,q=2", &data).as_bytes());
    let p = images(&mut s)[0];
    assert_eq!((p.src_x, p.src_y, p.src_width, p.src_height), (2, 1, 4, 3));
    assert_eq!((p.offset_x, p.offset_y), (3, 5));
    assert_eq!((p.width, p.height), (4, 3));
    // An offset of a cell or more is cut to less than a cell.
    s.feed(gfx("a=T,f=24,s=8,v=6,i=2,X=400,Y=400,q=2", &data).as_bytes());
    let p = images(&mut s)
        .into_iter()
        .find(|p| p.id == 2)
        .expect("image 2");
    assert!(p.offset_x < CELL_W && p.offset_y < CELL_H, "{p:?}");
    // A rectangle outside the image is cut or refused, never a panic.
    s.feed(gfx("a=T,f=24,s=8,v=6,i=3,x=100,y=100,w=5,h=5,q=2", &data).as_bytes());
    for p in images(&mut s) {
        assert!(
            p.src_x + p.src_width <= 8 && p.src_y + p.src_height <= 6,
            "{p:?}"
        );
    }
}

#[test]
fn cursor_movement_follows_c() {
    // C=0 (default): the cursor goes past the image (2 rows, 3 columns).
    let mut s = screen();
    s.feed(b"x");
    show_small(&mut s, 1, ",c=3,r=2");
    s.feed(b"|");
    // The cursor goes to the cell after the image's last cell: column 3
    // (the image started at column 1) of the last row (row 1).
    assert_eq!(row_text(&mut s, 0), "x");
    assert_eq!(row_text(&mut s, 1), "    |");
    // C=1: the cursor stays.
    let mut s = screen();
    s.feed(b"x");
    show_small(&mut s, 1, ",c=3,r=2,C=1");
    s.feed(b"|");
    assert_eq!(row_text(&mut s, 0), "x|");
}

#[test]
fn z_layers_and_order() {
    let mut s = screen();
    for (id, z) in [
        (1, 5),
        (2, -1),
        (3, 0),
        (4, BELOW_BACKGROUND_Z),
        (5, -7),
        (6, i32::MIN),
        (7, i32::MAX),
        (8, -1_073_741_824),
    ] {
        show_small(&mut s, id, &format!(",z={z},C=1"));
    }
    let list = images(&mut s);
    assert_eq!(list.len(), 8);
    let order: Vec<_> = list.iter().map(|p| (p.id, p.layer, p.z)).collect();
    let layer = |z: i32| {
        if z < -1_073_741_824 {
            ImageLayer::BelowBackground
        } else if z < 0 {
            ImageLayer::BelowText
        } else {
            ImageLayer::AboveText
        }
    };
    for (id, l, z) in &order {
        assert_eq!(*l, layer(*z), "image {id}");
    }
    assert!(
        order
            .windows(2)
            .all(|w| (w[0].1, w[0].2) <= (w[1].1, w[1].2)),
        "sorted by layer, then z: {order:?}"
    );
    assert_eq!(order[0].0, 6);
    assert_eq!(order[7].0, 7);
}

#[test]
fn equal_z_keeps_a_stable_order_across_frames() {
    let mut s = screen();
    for id in 1..=6 {
        show_small(&mut s, id, &format!(",C=1,p={id}"));
    }
    let first: Vec<_> = images(&mut s).iter().map(|p| p.id).collect();
    s.feed(b"text");
    let second: Vec<_> = images(&mut s).iter().map(|p| p.id).collect();
    assert_eq!(first, second);
}

#[test]
fn placeholders_show_the_image_with_no_glyph() {
    let mut s = screen();
    // A virtual placement of image 35 (id in the foreground color 35), 2x1
    // cells, then two placeholder cells with row/column marks.
    s.feed(gfx("a=T,f=24,s=2,v=1,i=35,U=1,c=2,r=1,q=2", "/wAAAP8A").as_bytes());
    s.feed(
        b"\x1b[38;5;35m\xf4\x8e\xbb\xae\xcc\x85\xcc\x85\xf4\x8e\xbb\xae\xcc\x85\xcc\x8d\x1b[0mab",
    );
    let frame = frame_of(&mut s);
    let row = &frame.rows[0];
    assert_eq!(row.cell_text(0), " ", "no placeholder glyph");
    assert_eq!(row.cell_text(1), " ");
    assert_eq!(row.cell_text(2), "a");
    assert!(!row.text.contains('\u{10EEEE}'));
    assert!(!row.text.contains('\u{305}'));
    assert_eq!(frame.images.len(), 1);
    let p = frame.images[0];
    assert_eq!(p.id, 35);
    assert_eq!((p.layer, p.z), (ImageLayer::BelowText, -1));
    assert_eq!((p.col, p.row), (0, 0));
    assert_eq!(p.width, 2 * CELL_W);
}

#[test]
fn relative_placements_follow_the_parent() {
    let mut s = screen();
    s.feed(b"\x1b[5;10H");
    show_small(&mut s, 1, ",p=1,c=2,r=2,C=1");
    show_small(&mut s, 2, ",p=2,P=1,Q=1,H=3,V=2,c=1,r=1,C=1");
    let list = images(&mut s);
    let parent = list.iter().find(|p| p.id == 1).expect("parent");
    let child = list.iter().find(|p| p.id == 2).expect("child");
    assert_eq!((parent.col, parent.row), (9, 4));
    assert_eq!((child.col, child.row), (12, 6));
    // The child moves with the parent when the text scrolls.
    for _ in 0..20 {
        s.feed(b"\r\n");
    }
    let list = images(&mut s);
    assert_eq!(list.iter().find(|p| p.id == 2).map(|p| p.row), Some(6 - 1));
    assert_eq!(list.iter().find(|p| p.id == 1).map(|p| p.row), Some(4 - 1));
    // A relative placement to a parent that does not exist is an error.
    s.feed(gfx0("a=p,i=1,p=9,P=77,Q=1,q=0").as_bytes());
    let r = replies(&mut s);
    assert!(r.contains(";E"), "unknown parent: {r:?}");
}

// ---- deletes ----

/// Three images at known places: id 1 at (col 0, row 0), 2 at (5, 3), 3 at
/// (10, 6). The cursor ends at the home position.
fn three_images() -> Screen {
    let mut s = screen();
    for (id, col, row, z) in [(1, 1, 1, 0), (2, 6, 4, 1), (3, 11, 7, 2)] {
        s.feed(format!("\x1b[{row};{col}H").as_bytes());
        show_small(&mut s, id, &format!(",c=2,r=2,z={z},C=1"));
    }
    s.feed(b"\x1b[H");
    assert_eq!(images(&mut s).len(), 3);
    s
}

/// IDs left on screen after a delete (sorted), and IDs whose pixels remain.
fn after_delete(command: &str) -> (Vec<u32>, Vec<u32>) {
    let mut s = three_images();
    s.feed(command.as_bytes());
    let mut shown: Vec<u32> = images(&mut s).iter().map(|p| p.id).collect();
    shown.sort_unstable();
    let stored = (1..=3).filter(|&id| s.image_pixels(id).is_some()).collect();
    (shown, stored)
}

#[test]
fn delete_all_placements_keeps_the_data_unless_uppercase() {
    assert_eq!(after_delete(&gfx0("a=d,d=a,q=2")), (vec![], vec![1, 2, 3]));
    assert_eq!(after_delete(&gfx0("a=d,q=2")), (vec![], vec![1, 2, 3]));
    assert_eq!(after_delete(&gfx0("a=d,d=A,q=2")), (vec![], vec![]));
}

#[test]
fn delete_by_id_and_number() {
    assert_eq!(
        after_delete(&gfx0("a=d,d=i,i=2,q=2")),
        (vec![1, 3], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=I,i=2,q=2")),
        (vec![1, 3], vec![1, 3])
    );
    // An ID that does not exist deletes nothing.
    assert_eq!(
        after_delete(&gfx0("a=d,d=I,i=77,q=2")),
        (vec![1, 2, 3], vec![1, 2, 3])
    );
}

#[test]
fn delete_at_the_cursor_and_at_a_cell() {
    // d=c: placements that cross the cursor. Cursor at (col 1, row 1) = id 1.
    assert_eq!(
        after_delete(&gfx0("a=d,d=c,q=2")),
        (vec![2, 3], vec![1, 2, 3])
    );
    assert_eq!(after_delete(&gfx0("a=d,d=C,q=2")), (vec![2, 3], vec![2, 3]));
    // d=p: placements that cross the cell (x, y), 1-based.
    assert_eq!(
        after_delete(&gfx0("a=d,d=p,x=7,y=5,q=2")),
        (vec![1, 3], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=P,x=7,y=5,q=2")),
        (vec![1, 3], vec![1, 3])
    );
    // d=q: the cell and the z-index.
    assert_eq!(
        after_delete(&gfx0("a=d,d=q,x=7,y=5,z=1,q=2")),
        (vec![1, 3], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=q,x=7,y=5,z=9,q=2")),
        (vec![1, 2, 3], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=Q,x=7,y=5,z=1,q=2")),
        (vec![1, 3], vec![1, 3])
    );
}

#[test]
fn delete_by_column_row_and_z() {
    assert_eq!(
        after_delete(&gfx0("a=d,d=x,x=12,q=2")),
        (vec![1, 2], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=X,x=12,q=2")),
        (vec![1, 2], vec![1, 2])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=y,y=5,q=2")),
        (vec![1, 3], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=Y,y=5,q=2")),
        (vec![1, 3], vec![1, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=z,z=2,q=2")),
        (vec![1, 2], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=Z,z=2,q=2")),
        (vec![1, 2], vec![1, 2])
    );
}

#[test]
fn delete_by_id_range() {
    assert_eq!(
        after_delete(&gfx0("a=d,d=r,x=2,y=3,q=2")),
        (vec![1], vec![1, 2, 3])
    );
    assert_eq!(
        after_delete(&gfx0("a=d,d=R,x=2,y=3,q=2")),
        (vec![1], vec![1])
    );
}

#[test]
fn delete_by_image_number() {
    // An image sent with a number (I=) and no ID gets an ID from the engine.
    for (command, data_stays) in [("a=d,d=n,I=11,q=2", true), ("a=d,d=N,I=11,q=2", false)] {
        let mut s = screen();
        s.feed(gfx("a=T,f=24,s=1,v=1,I=11,C=1", "AAAA").as_bytes());
        let reply = replies(&mut s);
        assert!(
            reply.contains("I=11") && reply.ends_with(";OK\x1b\\"),
            "{reply:?}"
        );
        let id: u32 = reply
            .split("i=")
            .nth(1)
            .and_then(|r| r.split([',', ';']).next())
            .and_then(|n| n.parse().ok())
            .expect("an assigned ID in the reply");
        assert_eq!(images(&mut s).len(), 1);
        s.feed(gfx0(command).as_bytes());
        assert_eq!(images(&mut s).len(), 0);
        assert_eq!(s.image_pixels(id).is_some(), data_stays, "{command}");
    }
}

// ---- pi's streams ----

fn pi_screen() -> Screen {
    let mut s = Screen::new(120, 40).expect("screen");
    s.resize(120, 40, 9, 18).expect("resize");
    s
}

#[test]
fn pi_image_appears_at_its_place_and_size() {
    let mut s = pi_screen();
    s.feed(&read_fixture("pi-image.bin"));
    // pi asked for 20 x 5 cells (96x48 px, 9x18 px cells, at most 20 columns).
    let list = images(&mut s);
    assert_eq!(list.len(), 1);
    let p = list[0];
    assert_eq!(p.id, 1234);
    assert_eq!((p.col, p.row), (0, 1), "on the line after \"before\"");
    assert_eq!((p.width, p.height), (20 * 9, 5 * 18));
    assert_eq!((p.offset_x, p.offset_y), (0, 0));
    assert_eq!((p.layer, p.z), (ImageLayer::AboveText, 0));
    assert_eq!(
        (p.src_x, p.src_y, p.src_width, p.src_height),
        (0, 0, 96, 48)
    );
    // The text is where pi wrote it (the image lines are empty).
    assert_eq!(row_text(&mut s, 0), "before");
    assert_eq!(row_text(&mut s, 6), "after");
    // The pixels are the PNG, decoded: the top row is a gradient from
    // (0, 40, 255) to (255, 40, 0).
    let pixels = s.image_pixels(1234).expect("pixels");
    assert_eq!(
        (pixels.width, pixels.height, pixels.format),
        (96, 48, PixelFormat::Rgba)
    );
    assert_eq!(&pixels.data[0..4], &[0, 40, 255, 255]);
    let last = (95) * 4;
    assert_eq!(&pixels.data[last..last + 4], &[255, 40, 0, 255]);
    assert_eq!(pixels.generation, p.generation);
}

#[test]
fn pi_image_survives_every_chunking() {
    let bytes = read_fixture("pi-image.bin");
    for chunk in [bytes.len(), 4093, 64, 7, 1] {
        let mut s = pi_screen();
        for piece in bytes.chunks(chunk) {
            s.feed(piece);
        }
        assert_eq!(images(&mut s).len(), 1, "chunk {chunk}");
        assert!(s.image_pixels(1234).is_some(), "chunk {chunk}");
    }
}

#[test]
fn pi_scenario_replace_crop_and_deletes() {
    let mut s = pi_screen();
    let stage = |name: &str| read_fixture(&format!("pi-scenario-{name}.bin"));
    let find = |list: &[ImagePlacement], id| list.iter().copied().find(|p| p.id == id);

    // 1: image A (20x5 cells) on row 1, image B (6x3 cells) after "between".
    s.feed(&stage("1-show"));
    let list = images(&mut s);
    assert_eq!(list.len(), 2);
    let a = find(&list, 1234).expect("A");
    let b = find(&list, 77).expect("B");
    assert_eq!((a.col, a.row, a.width, a.height), (0, 1, 180, 90));
    assert_eq!((b.col, b.row, b.width, b.height), (0, 7, 54, 54));
    assert_eq!(row_text(&mut s, 6), "between");

    // 2: pi deletes the placements and places the same images again.
    s.feed(&stage("2-replace"));
    let list = images(&mut s);
    assert_eq!(list.len(), 2);
    assert_eq!(
        find(&list, 1234),
        Some(ImagePlacement {
            generation: a.generation,
            ..a
        })
    );
    assert_eq!(
        find(&list, 77).map(|p| (p.col, p.row, p.width, p.height)),
        Some((0, 7, 54, 54))
    );
    assert!(s.image_pixels(1234).is_some() && s.image_pixels(77).is_some());

    // 3: pi sends A again, cropped: the top 2 of 5 rows hidden, 2 visible.
    // The source starts at y = floor(48 * 2 / 5) = 19 and is
    // ceil(48 * 4 / 5) - 19 = 20 pixels high; B has no placement now.
    s.feed(&stage("3-crop"));
    let cropped = |list: &[ImagePlacement]| {
        assert_eq!(list.len(), 1, "{list:?}");
        let a = list[0];
        assert_eq!(a.id, 1234);
        assert_eq!((a.col, a.row), (0, 1));
        assert_eq!(
            (a.src_x, a.src_y, a.src_width, a.src_height),
            (0, 19, 96, 20)
        );
        assert_eq!((a.width, a.height), (180, 2 * 18));
    };
    cropped(&images(&mut s));

    // 4: the cropped image placed again without its data.
    s.feed(&stage("4-crop-replace"));
    cropped(&images(&mut s));

    // 5: all placements deleted, the data stays.
    s.feed(&stage("5-delete-placements"));
    assert_eq!(images(&mut s).len(), 0);
    assert!(s.image_pixels(1234).is_some() && s.image_pixels(77).is_some());

    // 6: A placed again (whole), B deleted with its data.
    s.feed(&stage("6-delete-image"));
    let list = images(&mut s);
    assert_eq!(list.iter().map(|p| p.id).collect::<Vec<_>>(), [1234]);
    assert_eq!((list[0].src_y, list[0].src_height), (0, 48));
    assert!(s.image_pixels(77).is_none());
    assert!(s.image_pixels(1234).is_some());

    // 7: everything deleted.
    s.feed(&stage("7-delete-all"));
    assert_eq!(images(&mut s).len(), 0);
    assert!(s.image_pixels(1234).is_none());
    // No error replies came back (pi sends q=2).
    assert_eq!(replies(&mut s), "");
}

// ---- images move with the text ----

/// An image of 4 columns and 3 rows at the top left, then `n` more lines.
fn image_then_lines(s: &mut Screen, n: usize) {
    s.feed(b"\x1b[H");
    show_small(s, 1, ",c=4,r=3,C=1");
    for i in 0..n {
        s.feed(format!("\r\nline {i}").as_bytes());
    }
}

#[test]
fn output_scrolls_the_image_up_and_into_the_scrollback() {
    let mut s = screen();
    image_then_lines(&mut s, 23); // the cursor is on the last row, no scroll yet
    assert_eq!(images(&mut s)[0].row, 0);
    s.feed(b"\r\nmore"); // one scroll: the image starts one row above
    let p = images(&mut s)[0];
    assert_eq!(p.row, -1);
    assert_eq!(p.height, 3 * CELL_H, "full size, cut by the renderer");
    s.feed(b"\r\nmore\r\nmore"); // 3 rows scrolled: the image is gone
    assert_eq!(images(&mut s).len(), 0);
    // The pixels stay; scrolling back shows the placement again.
    assert!(s.image_pixels(1).is_some());
    s.scroll_to_top();
    let p = images(&mut s)[0];
    assert_eq!(p.row, 0);
    s.scroll_rows(1);
    assert_eq!(images(&mut s)[0].row, -1);
    s.scroll_to_bottom();
    assert_eq!(images(&mut s).len(), 0);
}

#[test]
fn resize_keeps_the_image_with_its_text() {
    let mut s = screen();
    image_then_lines(&mut s, 3);
    s.resize(40, 24, CELL_W, CELL_H).expect("resize");
    let p = images(&mut s)[0];
    assert_eq!((p.col, p.row), (0, 0));
    assert_eq!((p.width, p.height), (4 * CELL_W, 3 * CELL_H));
    // A shorter screen scrolls the top rows away; the placement moves too.
    s.resize(40, 3, CELL_W, CELL_H).expect("resize");
    let list = images(&mut s);
    assert!(list.iter().all(|p| p.row <= 0), "{list:?}");
}

#[test]
fn a_new_cell_size_scales_an_image_that_has_a_size_in_cells() {
    let mut s = screen();
    show_small(&mut s, 1, ",c=4,r=3,C=1");
    let p = images(&mut s)[0];
    assert_eq!((p.width, p.height), (40, 60));
    s.resize(80, 24, 15, 30).expect("resize");
    let p = images(&mut s)[0];
    assert_eq!((p.width, p.height), (60, 90));
    // An image without a size in cells keeps its pixel size.
    show_small(&mut s, 2, ",C=1,p=2");
    s.resize(80, 24, 20, 40).expect("resize");
    let p = images(&mut s)
        .into_iter()
        .find(|p| p.id == 2)
        .expect("image 2");
    assert_eq!((p.width, p.height), (2, 2));
}

#[test]
fn the_alternate_screen_has_its_own_images() {
    let mut s = screen();
    show_small(&mut s, 1, ",C=1");
    assert_eq!(images(&mut s).len(), 1);
    s.feed(b"\x1b[?1049h");
    assert_eq!(images(&mut s).len(), 0, "a full-screen program sees none");
    assert!(s.image_pixels(1).is_none());
    show_small(&mut s, 2, ",C=1");
    assert_eq!(images(&mut s).iter().map(|p| p.id).collect::<Vec<_>>(), [2]);
    s.feed(b"\x1b[?1049l");
    assert_eq!(images(&mut s).iter().map(|p| p.id).collect::<Vec<_>>(), [1]);
    assert!(s.image_pixels(2).is_none());
    // The alternate screen is empty again when entered a second time? The
    // engine decides: a program that leaves does not leave images behind.
    s.feed(b"\x1b[?1049h");
    assert_eq!(images(&mut s).len(), 0);
}

#[test]
fn clear_screen_and_reset() {
    let mut s = screen();
    show_small(&mut s, 1, ",C=1");
    s.feed(b"\x1b[2J");
    assert_eq!(images(&mut s).len(), 0, "ED 2 removes the placements");
    // ED 3 (the scrollback) does not touch the visible images.
    let mut s = screen();
    show_small(&mut s, 1, ",C=1");
    s.feed(b"\x1b[3J");
    assert_eq!(images(&mut s).len(), 1, "ED 3");
    let mut s = screen();
    show_small(&mut s, 1, ",C=1");
    s.feed(b"\x1bc");
    assert_eq!(images(&mut s).len(), 0, "RIS");
    assert!(s.image_pixels(1).is_none());
    // Images still work after a reset.
    show_small(&mut s, 2, ",C=1");
    assert_eq!(images(&mut s).len(), 1);
}

// ---- memory ----

fn big_image(id: u32) -> String {
    // 2560x1440 RGBA = 14,745,600 bytes, in the chunks that clients send.
    let data = b64(&vec![7u8; 2560 * 1440 * 4]);
    let mut out = String::new();
    let mut chunks = data.as_bytes().chunks(4096).peekable();
    let mut first = true;
    while let Some(c) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        let text = std::str::from_utf8(c).expect("base64 is ASCII");
        if first {
            out.push_str(&gfx(
                &format!("a=t,f=32,s=2560,v=1440,i={id},m={more},q=2"),
                text,
            ));
            first = false;
        } else {
            out.push_str(&gfx(&format!("m={more},q=2"), text));
        }
    }
    out
}

#[test]
fn a_screenshot_fits_the_default_limit_and_the_oldest_image_goes_first() {
    let mut s = screen();
    s.feed(big_image(1).as_bytes());
    assert_eq!(
        s.image_pixels(1).expect("first").data.len(),
        2560 * 1440 * 4
    );
    s.feed(big_image(2).as_bytes());
    assert!(
        s.image_pixels(1).is_some() && s.image_pixels(2).is_some(),
        "2 x 14.7 MB < 32 MB"
    );
    s.feed(big_image(3).as_bytes());
    assert!(s.image_pixels(1).is_none(), "the oldest image was dropped");
    assert!(s.image_pixels(2).is_some() && s.image_pixels(3).is_some());
}

#[test]
fn limit_zero_turns_images_off() {
    let options = ScreenOptions {
        image_storage_limit: 0,
        ..ScreenOptions::default()
    };
    let mut s = screen_with(80, 24, options);
    s.feed(gfx("a=T,f=24,s=1,v=1,i=1,q=0", "AAAA").as_bytes());
    let r = replies(&mut s);
    assert!(!r.contains("OK"), "{r:?}");
    assert!(s.image_pixels(1).is_none());
    assert_eq!(images(&mut s).len(), 0);
    // The detection query gets no OK, so clients see no image support.
    s.feed(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    assert!(!replies(&mut s).contains("OK"), "no OK for a query");
}

#[test]
fn a_small_limit_applies_to_the_alternate_screen_too() {
    let options = ScreenOptions {
        image_storage_limit: 100,
        ..ScreenOptions::default()
    };
    let mut s = screen_with(80, 24, options);
    let big = gfx("a=t,f=24,s=10,v=10,i=1,q=0", &b64(&rgb(10, 10)));
    s.feed(big.as_bytes());
    assert!(s.image_pixels(1).is_none(), "300 bytes over a limit of 100");
    s.feed(b"\x1b[?1049h");
    s.feed(big.as_bytes());
    assert!(
        s.image_pixels(1).is_none(),
        "the alternate screen has the limit"
    );
}

// ---- media ----

#[test]
fn file_temp_file_and_shared_memory_are_refused() {
    let mut s = screen();
    let path = |p: &str| b64(p.as_bytes());
    for (medium, target) in [
        ("f", "/etc/hostname"),
        ("f", "/dev/zero"),
        ("t", "/tmp/tty-graphics-protocol-sat-test-nothing"),
        ("t", "/dev/shm/tty-graphics-protocol-sat-test-nothing"),
        ("s", "sat-test-no-such-shm"),
        ("f", "/nonexistent/image.png"),
    ] {
        for format in ["24", "100"] {
            s.feed(
                gfx(
                    &format!("a=T,t={medium},f={format},s=10,v=10,i=5,q=0"),
                    &path(target),
                )
                .as_bytes(),
            );
            let r = replies(&mut s);
            assert!(r.starts_with("\x1b_Gi=5;E"), "{medium} {target}: {r:?}");
            assert!(s.image_pixels(5).is_none());
        }
    }
    assert_eq!(images(&mut s).len(), 0);
}

/// A temporary file with the magic name is refused and left alone: not
/// read, not deleted. (With the medium on, the engine reads it and deletes
/// it.)
#[test]
fn a_temporary_file_is_not_read_or_deleted() {
    let path = std::path::PathBuf::from(format!(
        "/tmp/tty-graphics-protocol-sat-test-{}",
        std::process::id()
    ));
    if std::fs::write(&path, rgb(2, 2)).is_err() {
        return; // no writable /tmp: nothing to test
    }
    let mut s = screen();
    let target = path.to_string_lossy().into_owned();
    s.feed(gfx("a=T,t=t,f=24,s=2,v=2,i=1,q=0", &b64(target.as_bytes())).as_bytes());
    assert!(replies(&mut s).starts_with("\x1b_Gi=1;E"));
    assert!(s.image_pixels(1).is_none());
    assert!(path.exists(), "the file was not deleted");
    let _ = std::fs::remove_file(&path);
}

/// A FIFO with the magic name does not block `feed` (the engine would open it
/// with a blocking call if the medium were on).
#[test]
fn a_fifo_as_a_temporary_file_does_not_block() {
    use rustix::fs::{CWD, FileType, Mode, mknodat};
    let path = std::path::PathBuf::from(format!(
        "/tmp/tty-graphics-protocol-sat-fifo-{}",
        std::process::id()
    ));
    if mknodat(CWD, &path, FileType::Fifo, Mode::from_raw_mode(0o600), 0).is_err() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let target = path.to_string_lossy().into_owned();
    let worker = std::thread::spawn(move || {
        let mut s = screen();
        s.feed(gfx("a=T,t=t,f=24,s=2,v=2,i=1,q=0", &b64(target.as_bytes())).as_bytes());
        let _ = tx.send(replies(&mut s));
    });
    let result = rx.recv_timeout(Duration::from_secs(10));
    if result.is_err() {
        // Unblock the worker so that the test ends.
        let _ = std::fs::OpenOptions::new().write(true).open(&path);
    }
    let _ = worker.join();
    let _ = std::fs::remove_file(&path);
    let r = result.expect("feed did not return: the engine blocked on the FIFO");
    assert!(r.starts_with("\x1b_Gi=1;E"), "{r:?}");
}

// ---- the frame ----

#[test]
fn needs_redraw_counts_image_changes() {
    let mut s = screen();
    let mut frame = sat_term::Frame::default();
    s.read_frame(&mut frame, |_, _| true).expect("read");
    assert!(!s.needs_redraw());
    show_small(&mut s, 1, ",C=1");
    assert!(s.needs_redraw(), "a new image");
    s.read_frame(&mut frame, |_, _| true).expect("read");
    assert_eq!(frame.images.len(), 1);
    assert!(!s.needs_redraw());
    // New pixels for the same ID (the engine drops the placements of the
    // old image), and a placement again.
    s.feed(gfx("a=t,f=24,s=2,v=2,i=1,q=2", &b64(&[9u8; 12])).as_bytes());
    assert!(s.needs_redraw(), "new pixels");
    s.read_frame(&mut frame, |_, _| true).expect("read");
    assert!(
        frame.images.is_empty(),
        "the old image's placements are gone"
    );
    assert!(!s.needs_redraw());
    s.feed(gfx0("a=p,i=1,C=1,q=2").as_bytes());
    assert!(s.needs_redraw(), "a placement");
    s.read_frame(&mut frame, |_, _| true).expect("read");
    assert_eq!(frame.images.len(), 1);
    assert!(!s.needs_redraw());
    s.feed(gfx0("a=d,d=A,q=2").as_bytes());
    assert!(s.needs_redraw(), "a delete");
    s.read_frame(&mut frame, |_, _| true).expect("read");
    assert_eq!(frame.images.len(), 0);
}

#[test]
fn the_image_list_is_kept_while_nothing_changes() {
    let mut s = screen();
    let mut frame = sat_term::Frame::default();
    show_small(&mut s, 1, ",C=1");
    s.read_frame(&mut frame, |_, _| true).expect("read");
    let generation = frame.images_generation;
    assert!(generation.is_some());
    s.feed(b"plain text\r\n");
    s.read_frame(&mut frame, |_, _| false).expect("read");
    assert_eq!(frame.images_generation, generation, "not read again");
    assert_eq!(frame.images.len(), 1);
    // A fresh frame reads the list.
    assert_eq!(frame_of(&mut s).images.len(), 1);
}

#[test]
fn the_image_list_has_a_cap() {
    let mut s = screen_with(200, 60, ScreenOptions::default());
    s.feed(gfx("a=t,f=24,s=1,v=1,i=1,q=2", "AAAA").as_bytes());
    let mut bytes = String::new();
    for p in 1..=3000 {
        bytes.push_str(&gfx0(&format!("a=p,i=1,p={p},c=1,r=1,C=1,z={},q=2", p % 5)));
    }
    s.feed(bytes.as_bytes());
    let list = images(&mut s);
    assert!(
        list.len() <= sat_term::MAX_IMAGE_PLACEMENTS,
        "{}",
        list.len()
    );
    assert_ne!(list.len(), 0);
    assert!(
        list.windows(2)
            .all(|w| (w[0].layer, w[0].z) <= (w[1].layer, w[1].z))
    );
}

// ---- animation ----

/// Image 1 with two frames (red, then green) that last 100 ms each, running
/// in a loop.
fn animated() -> Screen {
    let mut s = screen();
    let red = b64(&[255, 0, 0, 255, 0, 0]);
    let green = b64(&[0, 255, 0, 0, 255, 0]);
    s.feed(gfx("a=T,f=24,s=2,v=1,i=1,C=1,q=2", &red).as_bytes());
    s.feed(gfx("a=f,i=1,f=24,s=2,v=1,z=100,q=2", &green).as_bytes());
    // Root frame: 100 ms. Then run the loop (s=3), infinite (v=1).
    s.feed(gfx0("a=a,i=1,r=1,z=100,q=2").as_bytes());
    s.feed(gfx0("a=a,i=1,s=3,v=1,q=2").as_bytes());
    s
}

#[test]
fn animation_plays_with_the_clock_of_the_caller() {
    let mut s = animated();
    let t0 = Instant::now();
    let first = s.image_pixels(1).expect("pixels").data;
    assert_eq!(&first[0..3], &[255, 0, 0]);
    // The first call sets the epoch; the next frame is 100 ms later.
    let next = s.tick_animation(t0).expect("an animation plays");
    assert_eq!(next, t0 + Duration::from_millis(100));
    assert_eq!(images(&mut s).len(), 1);
    let g0 = frame_of(&mut s).images[0].generation;
    // Before the time: nothing changes.
    let next = s
        .tick_animation(t0 + Duration::from_millis(50))
        .expect("playing");
    assert_eq!(next, t0 + Duration::from_millis(100));
    assert!(!s.needs_redraw());
    // At the time: frame 2.
    let next = s
        .tick_animation(t0 + Duration::from_millis(100))
        .expect("playing");
    assert_eq!(next, t0 + Duration::from_millis(200));
    assert!(s.needs_redraw(), "a new frame is a change");
    let frame = frame_of(&mut s);
    assert_ne!(frame.images[0].generation, g0);
    let second = s.image_pixels(1).expect("pixels");
    assert_eq!(&second.data[0..3], &[0, 255, 0]);
    assert_eq!(second.generation, frame.images[0].generation);
    // The loop goes back to frame 1.
    s.tick_animation(t0 + Duration::from_millis(200));
    assert_eq!(&s.image_pixels(1).expect("pixels").data[0..3], &[255, 0, 0]);
}

#[test]
fn a_clock_that_goes_back_does_not_confuse_the_animation() {
    let mut s = animated();
    let t0 = Instant::now() + Duration::from_secs(10);
    s.tick_animation(t0);
    s.tick_animation(t0 + Duration::from_millis(100));
    let before = s.image_pixels(1).expect("pixels").generation;
    // An earlier time: no new frame, a next time that is not in the past.
    let earlier = t0
        .checked_sub(Duration::from_secs(5))
        .expect("an earlier time");
    let next = s.tick_animation(earlier);
    assert_eq!(s.image_pixels(1).expect("pixels").generation, before);
    assert!(next.is_some_and(|n| n >= earlier));
}

#[test]
fn nothing_plays_means_no_next_time() {
    let mut s = screen();
    let now = Instant::now();
    assert_eq!(s.tick_animation(now), None);
    show_small(&mut s, 1, "");
    assert_eq!(s.tick_animation(now + Duration::from_secs(1)), None);
    // An animation that was stopped.
    let mut s = animated();
    s.feed(gfx0("a=a,i=1,s=1,q=2").as_bytes());
    assert_eq!(s.tick_animation(now), None);
}

// ---- the decoder and its setup ----

#[test]
fn screens_made_in_parallel_threads_all_decode_png() {
    let png = read_fixture("pi-image-b.png");
    let threads: Vec<_> = (0..8)
        .map(|i| {
            let png = png.clone();
            std::thread::spawn(move || {
                // The first thing that a thread does with the engine.
                let mut s = screen();
                s.feed(gfx("a=t,f=100,i=1,q=2", &b64(&png)).as_bytes());
                (i, s.image_pixels(1).is_some())
            })
        })
        .collect();
    for t in threads {
        let (i, decoded) = t.join().expect("thread");
        assert!(decoded, "thread {i}");
    }
}

#[test]
fn a_png_bomb_is_refused_from_its_header() {
    let bytes = fixture("hostile/pty/kitty-png-bomb.bin");
    let mut s = screen();
    // The PNG inflates to 100 MB and decodes to 400 MB; the header check
    // refuses it at once (without it: about a second of `feed`). The check
    // itself has a unit test in `image.rs`; no time limit here, so that a
    // slow machine cannot fail the test.
    s.feed(&bytes);
    assert!(s.image_pixels(1).is_none());
    assert_eq!(images(&mut s).len(), 0);
}

#[test]
fn bad_pngs_get_error_replies() {
    let bytes = fixture("hostile/pty/kitty-png-invalid.bin");
    let mut s = screen();
    s.feed(&bytes);
    let r = replies(&mut s);
    // q=1 hides OK and keeps errors: every reply is an error.
    assert!(r.matches("\x1b_G").count() >= 10, "{r:?}");
    assert!(!r.contains(";OK"), "{r:?}");
}

// ---- selection (works item 6: images are not copied) ----

/// Drags from the first to the last cell of row `row`.
fn select_row(s: &mut Screen, row: u16) {
    let y = (f64::from(row) + 0.5) * f64::from(CELL_H);
    let from = Pointer { x: 1.0, y };
    let to = Pointer {
        x: 79.0 * f64::from(CELL_W),
        y,
    };
    s.selection_press(from, Duration::from_millis(1000))
        .expect("press");
    s.selection_drag(to).expect("drag");
}

#[test]
fn selected_text_has_no_placeholder_marks() {
    let mut s = screen();
    s.feed(gfx("a=T,f=24,s=2,v=1,i=35,U=1,c=2,r=1,q=2", "/wAAAP8A").as_bytes());
    s.feed(
        b"A\x1b[38;5;35m\xf4\x8e\xbb\xae\xcc\x85\xcc\x85\xf4\x8e\xbb\xae\xcc\x85\xcc\x8d\x1b[0mB",
    );
    select_row(&mut s, 0);
    let text = s.selected_text().expect("text").expect("a selection");
    assert_eq!(text, "A  B");
}

#[test]
fn selected_text_under_a_normal_image_is_the_text() {
    let mut s = screen();
    s.feed(b"under the image");
    s.feed(b"\x1b[1;1H");
    show_small(&mut s, 1, ",c=4,r=1,C=1");
    assert_eq!(images(&mut s).len(), 1);
    select_row(&mut s, 0);
    assert_eq!(
        s.selected_text().expect("text").as_deref(),
        Some("under the image")
    );
}

#[test]
fn hostile_placeholder_output_selects_and_reads_as_text_without_placeholders() {
    let mut s = screen();
    s.feed(&read_fixture_hostile("kitty-placeholder-garbage.bin"));
    for row in 0..24 {
        select_row(&mut s, row);
        let text = s.selected_text().expect("text").unwrap_or_default();
        assert!(!text.contains('\u{10EEEE}'), "row {row}: {text:?}");
    }
    assert!(!s.plain_text().expect("plain").contains('\u{10EEEE}'));
}

#[test]
fn after_the_image_flood_the_stored_pixels_are_within_the_limit() {
    // 6000 one-pixel RGB images (3 bytes each, 18,000 bytes), half of them
    // with the IDs 2, 4, ..., 6000 and half with image numbers (the engine
    // picks their IDs: probe a wide range).
    let limit = 6000;
    let options = ScreenOptions {
        image_storage_limit: limit,
        ..ScreenOptions::default()
    };
    let mut s = screen_with(80, 24, options);
    s.feed(&fixture("hostile/pty/kitty-image-flood.bin"));
    let mut stored = 0u64;
    let mut count = 0;
    for id in 1..=100_000 {
        if let Some(px) = s.image_pixels(id) {
            stored += px.data.len() as u64;
            count += 1;
        }
    }
    assert!(count > 0, "some images are kept");
    assert!(count < 6000, "the oldest were dropped: {count} kept");
    assert!(stored <= limit, "{stored} bytes stored, limit {limit}");
    // The newest image is kept.
    assert!(s.image_pixels(6000).is_some());
}

#[test]
fn a_composed_frame_has_the_pixels_of_the_source() {
    let mut s = screen();
    // Image 1, 2 x 1 pixels. Frame 1: red, red. Frame 2: green, blue.
    s.feed(gfx("a=t,f=24,s=2,v=1,i=1,q=2", &b64(&[255, 0, 0, 255, 0, 0])).as_bytes());
    s.feed(gfx("a=f,i=1,f=24,s=2,v=1,q=2", &b64(&[0, 255, 0, 0, 0, 255])).as_bytes());
    let rgb_at = |s: &Screen, i: usize| {
        let px = s.image_pixels(1).expect("pixels");
        let n = px.format.bytes_per_pixel();
        px.data[i * n..i * n + 3].to_vec()
    };
    assert_eq!(rgb_at(&s, 0), [255, 0, 0]);
    // Frame 2 (r) onto frame 1 (c): the right pixel (X=1) to the left
    // (x=0), overwriting (C=1).
    s.feed(gfx0("a=c,i=1,c=1,r=2,x=0,y=0,w=1,h=1,X=1,Y=0,C=1").as_bytes());
    assert_eq!(replies(&mut s), "\x1b_Gi=1;OK\x1b\\");
    assert_eq!(rgb_at(&s, 0), [0, 0, 255], "the source pixel");
    assert_eq!(rgb_at(&s, 1), [255, 0, 0], "the rest is unchanged");
    // The change makes a new frame to draw.
    assert!(s.needs_redraw());
}

#[test]
fn composing_with_a_bad_rectangle_or_frame_is_an_error_reply() {
    let mut s = screen();
    s.feed(gfx("a=t,f=24,s=2,v=1,i=1,q=2", &b64(&[255, 0, 0, 255, 0, 0])).as_bytes());
    s.feed(gfx("a=f,i=1,f=24,s=2,v=1,q=2", &b64(&[0, 255, 0, 0, 0, 255])).as_bytes());
    let before = s.image_pixels(1).expect("pixels").data;
    for keys in [
        "a=c,i=1,c=1,r=2,w=5",         // too wide
        "a=c,i=1,c=1,r=9",             // no such source frame
        "a=c,i=1,c=7,r=2",             // no such destination frame
        "a=c,i=77,c=1,r=2",            // no such image
        "a=c,i=1,c=1,r=1,w=1,X=0,x=0", // overlapping, same frame
    ] {
        s.feed(gfx0(keys).as_bytes());
        let reply = replies(&mut s);
        assert!(reply.contains('E'), "{keys}: {reply:?}");
        assert!(!reply.contains("OK"), "{keys}: {reply:?}");
    }
    assert_eq!(s.image_pixels(1).expect("pixels").data, before);
}

#[test]
fn a_query_with_a_png_payload_is_answered_and_stores_nothing() {
    let mut s = screen();
    let png = read_fixture("pi-image-b.png");
    s.feed(gfx("a=q,i=31,f=100,t=d", &b64(&png)).as_bytes());
    assert_eq!(replies(&mut s), "\x1b_Gi=31;OK\x1b\\");
    assert!(s.image_pixels(31).is_none());
    assert_eq!(images(&mut s).len(), 0);
    // A payload that is no PNG: an error, not OK.
    s.feed(gfx("a=q,i=32,f=100,t=d", &b64(b"this is not a PNG file")).as_bytes());
    let reply = replies(&mut s);
    assert!(reply.starts_with("\x1b_Gi=32;E"), "{reply:?}");
    assert!(!reply.contains("OK"));
    assert!(s.image_pixels(32).is_none());
}
