# ADR 0021: Inline images (kitty graphics protocol)

Date: 2026-12-20. Status: accepted (the `sat-term` part, M9 feature 1; the
renderer, M9 feature 2, in the addendum "GUI").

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

## Addendum (2026-12-20): GUI (M9 feature 2)

**Layers.** Each cached row has two render nodes (`render::RowNodes`): the
cell backgrounds, and the text with its decorations (box-drawing
characters included). The cache rules stay: reuse while the row is not
dirty, cleared when the grid, the font or the scale changes. One frame
draws: the default background, images of the layer below the
backgrounds, every row's background node, images below the text, every
row's text node, images above the text, then outside the cache the link
underline, the cursor and the preedit. Within a layer the order of
`Frame::images` (z, stable) holds. Images are not cached as nodes: each
frame appends one clip and one texture node per placement (at most
`MAX_IMAGE_PLACEMENTS`).

**Textures.** `render::image::Textures`, one per view (one view per
terminal): image ID → (generation, `gdk::MemoryTexture`). A placement
whose generation equals the cached one reuses the texture; otherwise
`Screen::image_pixels` copies the pixels and the bytes move into a new
memory texture (`R8g8b8`, `R8g8b8a8` with straight alpha, `G8`, `G8a8`;
the stride is width × bytes per pixel, and a length that does not match
is refused). Only placements that reach the grid get a texture. At the
end of each frame the textures that it did not use are dropped, and an
unmap drops all of them (works item 8: sat keeps a copy only of the
images on the screen). A screenshot of a hidden view drops them at once.

**Geometry.** In device pixels: x = col × cell width + offset_x,
y = row × cell height + offset_y, size width × height (the engine's
size, which follows the cell size); converted to logical pixels with the
view's scale as the rest of the renderer. The whole texture is drawn,
scaled by destination size / source size and moved so that the source
rectangle lands on the destination, with a linear filter
(`append_scaled_texture`), under a clip of the destination cut at the
grid (columns × rows cells from the top left). A source width or height
of 0 means "to the edge of the image". A placement whose scaled texture
would reach beyond ±4,000,000 device pixels is skipped (cairo uses 24.8
fixed-point coordinates); so is one without pixels (chunks still on the
way). Rectangles are `i64`, so no value of the engine overflows.

**Animation.** `Renderer::draw` calls `Screen::tick_animation(now)` before
it reads the frame and returns the next frame time. The view keeps one
GLib timeout for it (at least 8 ms after the draw; an earlier timeout
stays and re-arms at its redraw). No timeout without a next time, and
none while the view is unmapped (the unmap removes it). A hidden view
does not draw (ADR 0014), so it neither ticks nor redraws for an
animation; the engine's clock goes on, and the animation continues at
the next draw after the map.

**Redraws.** Output that changes images makes `Screen::needs_redraw` true,
so the terminal's redraw callback queues a draw as for text: a new
placement, a re-placement, a delete and a new animation frame each lead
to a draw without any text change (GUI test).

**Automation.** `Images(id)` (ADR 0009 addendum "Images") reports the
images of the last drawn frame, the texture count and the timer.

**Measurements** (release, Xvfb, cairo, 200x60, the owner's machine under
load from other programs): the corpus throughput is unchanged by the
two-node rows (4 runs each: base 1.40-1.58 s, mean 1.47 s; with images
1.38-1.62 s, mean 1.50 s; longest gaps 33-50 ms in both). With pi's
image on the screen at the start: 1.41 s, gap 49 ms. `cat` of 100 pi
streams of different 1920x1080 PNGs: 0.55-0.62 s, longest gap 28-46 ms.
A 2560x1440 PNG stream in a hidden shell: no read of 10 ms or more for a
screenshot-like PNG (30 KB), 35 ms for random pixels (17 MB stream); the
visible view's longest gap stayed at one frame interval for the first and
36-50 ms for the second.

**Known limits.** The double-line box-drawing characters fill their gaps
with the cell background; that fill belongs to the text node, so over an
image below the text it shows as background color.

## Addendum (2026-12-20): selection of placeholder cells

libghostty-vt 1.0.2 copies the stored text of a placeholder cell:
U+10EEEE and its row and column marks. A drag across a placeholder
image therefore put private-use characters and combining marks in the
clipboard. `Screen::selected_text` and `Screen::plain_text` now give
one space for each placeholder cell (`image::without_placeholders`), as
the frame draws the cell, and trim the trailing blanks of a line that
had placeholder cells. Cells under a normal placement hold ordinary
text and copy as before: images are not copied. Tests: sat-term
`images.rs` (also the hostile placeholder fixture) and the GUI drag
test in `crates/sat/tests/images.rs`.
