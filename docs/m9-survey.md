# M9 survey: inline images (kitty graphics protocol)

Date: 2026-12-20. Question: what sat needs so that programs, pi first,
can show images with the
[kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/)
(T9).

Method: the orchestrator read the libghostty-vt 1.0.2 headers
(`include/ghostty/vt/kitty_graphics.h`, `render.h`) and parts of its
source, the Rust bindings (rev 89a9fb1: `kitty/graphics.rs`, `render.rs`,
`sys/png.rs`, the guide `book-src/guides/images.md`) and pi's terminal
code (`@earendil-works/pi-coding-agent` 1.10.0, package
`@earendil-works/pi-tui`: `terminal-image.js`, `components/image.js`,
`tui.js`). Two spikes ran against libghostty-vt as sat builds it (release
build); their code is kept in the git-ignored `tmp/m9/` only, because they
are small.

## libghostty-vt

- The protocol is complete in the engine and on by default: parsing,
  chunked transmission, PNG (with a decoder that the embedder installs),
  RGB, RGBA, zlib compression, the storage per screen (main and alternate
  have their own), placements at the cursor, Unicode placeholders
  (U+10EEEE, used by tmux), relative placements, deletes, the replies
  (`OK`, error codes, `q` suppression) and animation (`a=f`, `a=a`; the
  embedder calls `tick_animation(now_ms)` and gets the next frame time).
- Drawing: the render state gives a list of placements to draw: image ID
  and generation, layer (below backgrounds, below text, above text),
  z-index, top-left cell relative to the viewport (it can be negative),
  pixel offset in the cell, destination size in pixels, source rectangle.
  `image_placements_generation` tells when the list changed. Pixels come
  from the storage (`Graphics::image(id)`), always decoded and
  uncompressed, in RGB, RGBA, gray or gray with alpha, valid until the
  next change of the terminal. The image generation is a cache key for
  textures.
- No PNG decoder is built in. The bindings have an optional one
  (`sys::RustPngDecoder`, feature `png`, using the `png` crate). It
  allocates the pixels with libghostty-vt's allocator (so its limits
  apply) and turns a panic of the decoder into a failed decode. sat's
  profiles use `panic = "unwind"` (the default), which that needs. The
  feature adds 10 crates (png, flate2, miniz_oxide, zlib-rs, crc32fast,
  fdeflate, adler2, simd-adler32, cfg-if, and a second miniz_oxide
  version), all MIT or Apache-2.0.
- Limits: the storage limit per screen is 10 MB by default
  (`set_kitty_image_storage_limit`; 0 turns the protocol off); one image
  is at most 10,000 pixels wide and high and 400 MB of data; the APC
  buffer for kitty data has its own limit.
- Transmission from a file, a temporary file or shared memory is off by
  default. The temporary file medium accepts files in a configured
  directory and always in `/tmp` and `/dev/shm`, whose name contains
  `tty-graphics-protocol`, and deletes them after the read.
- sat already passes the cell size in device pixels to the engine
  (`Screen::resize`), which image sizes need, and answers `CSI 16 t`
  (cell size in pixels).

## pi

- pi (1.10.0) picks the kitty protocol when `TERM` contains `ghostty`
  (also for `TERM_PROGRAM=kitty`, `ghostty`, WezTerm and others). sat sets
  `TERM=xterm-ghostty` (ADR 0007), so pi already sends images to sat
  today. `PI_IMAGE_PROTOCOL` or the setting `terminal.images` override
  the detection. Under tmux pi sends no images.
- pi converts every image to PNG and sends `a=T,f=100,q=2,C=1,c=N,r=M`
  with an image ID, in chunks of 4,096 bytes (`m=1`), on the first line
  of the image; the next `r-1` lines are empty. It asks for the cell size
  with `CSI 16 t` and sizes images to at most 60 columns by default
  (`terminal.imageWidthCells`). It re-places stored images with `a=p`,
  crops partly visible images with `y`, `h` and `r`, and deletes them
  with `a=d` (`d=I`, `d=A`, `d=a`).
- So today sat stores nothing (no PNG decoder) and draws nothing (no
  image layer in the renderer).

## Spike 1: pi's bytes in libghostty-vt

The streams came from pi's own encoder (`renderImage` of pi-tui, cell size
9×18, 60 columns), with `RustPngDecoder` installed, on a 120×40 terminal.

| Stream | Result |
|--------|--------|
| 64×32 PNG | stored as RGBA; one placement at the cursor row, 60×15 cells, 540×270 px, layer above text, z 0 |
| 2560×1440 PNG (a text screenshot, 11 KB), default limit | not stored: 14.7 MB decoded is over the 10 MB limit |
| the same, limit 320 MB | stored; `vt_write` of the stream took 19 ms (base64, PNG decode) |
| 2560×1440 PNG of noise (19 MB), limit 320 MB | stored; `vt_write` took 64 ms |

Replies: the 1×1 RGB query that chafa, timg, yazi and `kitten icat` use
for detection, and a PNG query, get `OK`; a file query gets `EINVAL:
unsupported medium`; a broken PNG gets `EINVAL: invalid data`. A
placeholder image (`U=1` and two U+10EEEE cells) is listed in the layer
below the text, z −1.

## Spike 2: temporary file that is a FIFO

With the temporary file medium on, a command that names a FIFO
(`tty-graphics-protocol-x` in the allowed directory) blocks `vt_write`
until a writer opens the FIFO: the spike was still blocked when a 10 s
timeout ended it. libghostty-vt opens the file with a blocking `open()`
before it checks the file type. sat runs every terminal on the GTK main
thread (ADR 0007), so one program could freeze the whole window. In
Ghostty each terminal has its own I/O thread, so only that terminal
stops. The file medium has the same open. The owner chose the stream
only for M9 (ground rules, "Decisions for M9").

## GTK

GTK 4.18 has memory textures in the four pixel formats of the storage
(`R8g8b8`, `R8g8b8a8` with straight alpha, `G8`, `G8a8`) and scaled
texture nodes with a linear filter. The renderer draws each row as one
cached node with backgrounds (only non-default colors) and text together;
the layer "below text" needs the backgrounds and the text of a row as
separate nodes.

## Other protocols

libghostty-vt 1.0.2 has no sixel and no iTerm2 (OSC 1337) images. pi uses
the kitty protocol in sat, so neither is needed for T9.
