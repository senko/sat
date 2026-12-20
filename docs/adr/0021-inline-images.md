# ADR 0021: Inline images (kitty graphics protocol)

Date: 2026-12-20. Status: accepted (the `sat-term` part, M9 feature 1; the
renderer is feature 2).

## Context

M9 (T9) lets programs show images with the
[kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/)
(pi first). The survey is `docs/m9-survey.md`; the owner's choices are in
the ground rules ("Decisions for M9"). libghostty-vt 1.0.2 implements the
protocol (parsing, chunks, zlib, storage per screen, placements, Unicode
placeholders, deletes, replies, animation). It has no PNG decoder, and its
bindings allow a global decoder only before the first call into the
library. `sat-term` does not depend on GTK; the `sat` crate does not use
the libghostty-vt API.

## Decision

**PNG decoder and the order of set-up.** The bindings' `png` feature is on
(workspace dependency; ten MIT/Apache-2.0/Zlib crates, listed in
`THIRD_PARTY_NOTICES.md`). `sat_term::init()` (`std::sync::Once`) installs
the decoder: the bindings' `RustPngDecoder` behind a small wrapper that
reads the size from the PNG header and refuses a PNG whose RGBA pixels
exceed the largest `image-storage-limit` of any screen (a 130 KB PNG that
claims 10000×10000 otherwise costs about a second of work on the one
thread). `sat`'s `main` calls `init()` first. Every `sat-term`
constructor that creates an engine object (`Screen`, the frame reader,
the mouse encoder, `engine_version`) calls it too, so threads of a test
binary install it before their first engine call. A failed install is a
`warn!`; PNGs are then refused and the rest works. The profiles keep
`panic = "unwind"`: the bindings turn a panic of the decoder into a failed
decode.

**Limit.** `ScreenOptions::image_storage_limit` (bytes of decoded pixels per
screen, primary and alternate each), default 32,000,000
(`DEFAULT_IMAGE_STORAGE_LIMIT`), config key `image-storage-limit` (0 to
4 GiB; 0 turns images off). The engine deletes the oldest images above it.
With 0 the engine ignores graphics commands without a reply (the
detection query is not answered, as in a terminal without the protocol).

**Media.** Only data in the stream (`t=d`). The file, temporary file and
shared memory media are explicitly off. They get an error reply, so
`kitten icat` falls back to the stream. Reason: the engine opens a named
file with a blocking `open()` before it looks at the file type, so a FIFO
with the magic name would freeze `vt_write`, and sat runs all terminals
on the GTK main thread (m9-survey.md, spike 2). Temporary files are in
the backlog.

**The image list in `Frame`.** `Frame::images` is a `Vec<ImagePlacement>`
(plain data: image ID, image generation, layer, z, viewport column and row
as `i32` (negative when the image starts above or left of the viewport),
pixel offset in the cell, destination size in pixels, source rectangle).
`Reader` reads it with the engine's image iterator only when the render
state's `image_placements_generation` differs from
`Frame::images_generation`; otherwise the list of the previous frame
stays. A new `Frame` always reads it. The list is sorted by layer, then
z (stable) and holds at most `MAX_IMAGE_PLACEMENTS` (1024) entries; more
are dropped and sat logs one warning per screen. Protocols other than
kitty are skipped. Layers: below background (z < −1,073,741,824), below
text (z < 0), above text.

**Pixels.** `Screen::image_pixels(id)` returns an owned copy
(`ImagePixels`: generation, width, height, `PixelFormat` (RGB, RGBA, gray,
gray + alpha), bytes), or `None` when the image or its pixels are not
there (chunks still on the way) or when the length is not
width × height × bytes per pixel. The copy is the renderer's: the
engine's buffer is valid only until the next terminal call. The renderer
copies only images that are on the screen and whose generation it does
not have yet.

**Animation clock.** `Screen::tick_animation(now: Instant) -> Option<Instant>`.
`sat-term` reads no clock (as `activity`). The screen keeps the epoch (the
first tick) and gives the engine milliseconds since then, never less than
the last value. The result is the time of the next frame on the caller's
clock, or `None` when nothing plays. An animation frame changes the
image generation, which changes the placement generation, so
`Screen::needs_redraw` is true.

**`needs_redraw`** compares the placement generation of the render state with
the one of the last frame read, so it reports new images, moved or
deleted placements and new pixels (a new transmission, an animation
frame). It can be true when nothing visible changed (the engine's rule:
rewriting a row with placeholder cells).

**Placeholder cells.** A cell whose cluster starts with U+10EEEE has the
text of an empty cell (a space) in the `Frame`: no glyph and no combining
marks reach the shaper. The image comes from the list (layer below text,
z −1).

**Behaviour of the engine that tests pin down** (libghostty-vt 1.0.2): ED 2
and RIS delete placements (RIS also the data); ED 0 and ED 3 do not; a new
transmission of an ID deletes the placements of the old image; the
alternate screen has its own storage and leaving it keeps the main
screen's images; `C=0` puts the cursor after the image's last cell in its
last row.

## Consequences

- The `png` crates are in the binary (about 10 crates).
- One PNG of at most 14.7 MB (2560×1440) per transmission fits in the
  default limit twice; the third deletes the oldest.
- Hostile input: bombs, dimension lies, unfinished chunks, floods of
  images, placements, deletes and animation frames, placeholder garbage
  and media requests are in `fixtures/hostile/pty/kitty-*.bin`. The test
  `hostile_files_leave_valid_images` bounds the time and checks the list.
- The renderer (feature 2) draws `Frame::images` and keeps a texture per
  (ID, generation).
- Not in this ADR: temporary files, sixel, iTerm2 images (libghostty-vt
  1.0.2 has neither).
