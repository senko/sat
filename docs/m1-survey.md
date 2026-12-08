# M1 survey: renderer throughput and main-thread PTY I/O

Date: 2026-12-08. Base commit e182d8a. The spike code is on the branch
`spike/m1-renderer` (crate `crates/spike`; not merged, does not follow the
code conventions). This file is the record of the measurements; the
decisions are in ADR 0006 (renderer) and ADR 0007 (PTY sessions).

- Machine: i5-13500 (20 threads), 125 GB RAM, Debian 13, GTK 4.18, Mesa
  llvmpipe (OpenGL 4.5). Release build. Font "Monospace 11" = DejaVu Sans
  Mono, cell 9x18 px, ascent 14.
- Caveat: other agents ran cargo test and valgrind on the machine at the
  same time (load average 4-5). The medians are stable; maxima and the
  spread of the cat runs are partly noise from this load.
- MB = 10^6 bytes. "Median" = median of the per-run medians, 3 runs, unless
  stated otherwise.

## Corpus

`spike gen tmp/corpus.txt 100000000`: deterministic (xorshift64*, fixed
seed), 100,000,251 bytes, 100,448,919 bytes after "\n" -> "\r\n" (what the
PTY's ONLCR produces). Line mix: 30 % plain ASCII words, 10 % long ASCII
lines (250-600 columns, wrap at 200), 15 % SGR 16 colors with bold, italic,
underline, inverse, faint, strikethrough, 10 % SGR 256 colors (fg and bg),
10 % truecolor (fg and bg), 10 % Latin with diacritics, Greek and Cyrillic,
7 % CJK (some lines wrap with wide characters), 5 % emoji (including skin
tone, ZWJ family, flag, VS16), 3 % box-drawing tables. The corpus was
deleted after the runs; `spike gen` recreates it byte for byte.

## 1. Parser throughput (`spike parse <corpus> <chunk>`, 5 runs)

| vt_write chunk | median MB/s | runs |
|---|---|---|
| 64 KiB | 228.3 | 218.6-229.9 |
| 1 MiB | 230.1 | |
| 4 KiB | 229.0 | |

Terminal 200x60, default scrollback. Chunk size does not matter.

## 2. Render state (`spike rs <corpus>`, 300 frames x 3 runs)

Frame = `RenderState::update` + row iteration + cell reads of the dirty
rows + `clean()`. Full-dirty frames: 70 corpus lines are fed (untimed)
before each frame.

| case | update | iterate | total median | p95 |
|---|---|---|---|---|
| 60 dirty rows, API reads (graphemes_utf8, raw_cell, style, fg, bg per cell) | 13 us | 526 us | 538 us | 570 us |
| 60 dirty rows, bulk `cells_raw()`, API calls only for styled/grapheme cells | 13 us | 297 us | 310 us | 337 us |
| 1 dirty row, API reads | 0.2 us | 9.7 us | 10.0 us | 10.2 us |
| 1 dirty row, raw | 0.2 us | 7.4 us | 7.7 us | 8.5 us |

The cost is the per-cell C calls (~45 ns per cell with 5 calls). Reading
`cells_raw()` in bulk and calling the per-cell API only on a style-id
change saves 40 %.

Scroll check (one frame after each change, 200x60 screen):

| change | global dirty | dirty rows | row ids kept |
|---|---|---|---|
| "\r\n" at the bottom (normal shell output) | Full | 60 | 59/60 |
| CSI S | Full | 60 | 59/60 |
| DECSTBM 10..50, newline in region | Partial | 60 | 0/60 |

So with libghostty-vt 1.0.2 a row cache keyed by row id and dirty flag
helps only for frames without a scroll (typing, cursor, TUI updates of a
few rows, progress lines). Each scroll rebuilds all rows. The third result
(0 ids kept, also outside the region) looks wrong; check it again before
the renderer relies on scroll regions.

## 3. Snapshot build (widget `snapshot()` CPU time)

Widget: `gtk::Widget` subclass (`glib::object_subclass` compiles under
`forbid(unsafe_code)`). Per row: background rects merged per run of equal
color, underline/strikethrough rects, text, then `Snapshot::to_node()`;
cache `HashMap<RowId, RenderNode>`; cursor rect; `snap.clean()`.

Text, "glyphs" variant (recommended): one `pango::itemize` per row with an
`AttrList` (font-desc attrs for bold/italic runs, foreground attrs to split
items at color changes); `pango::shape_full` per item; every glyph width is
set so that each cluster starts at `column * cell_width` (wide = 2 cells),
narrower glyphs are centered with `x_offset`; one `gsk::TextNode` per item.
This keeps CJK, emoji and fallback fonts on the grid.

"layout" variant: one `pango::Layout` per style run + `append_layout`. Not
grid-aligned for fallback fonts and wide characters; only for comparison.

Medians of 3 runs x 300 frames (ngl and cairo runs combined; the renderer
does not change the snapshot cost):

| case | snapshot() median | p95 range |
|---|---|---|
| all 60 rows dirty, glyphs | 2.7 ms (2.6-4.3) | 3.1-6.8 ms |
| all 60 rows dirty, layout | 3.5 ms | 4.0-6.5 ms |
| 1 row dirty, row cache, glyphs | 0.06-0.11 ms | 0.12-0.18 ms |
| 1 row dirty, row cache, layout | 0.08-0.15 ms | 0.11-0.23 ms |
| 1 row dirty, no cache, glyphs | 2.9 ms | 3.0-6.8 ms |

About 0.5 ms of the 2.7 ms is render-state reading (section 2); the rest
is itemize, shaping and node building. Possible later optimization (not
needed now): a shaping cache per (cluster text, font flags), and the bulk
raw-cell read.

## 4. Frame time under Xvfb (software rendering only)

Measured with the frame clock: `paint` = before-paint to after-paint
(snapshot + GSK render + present), `interval` = between after-paint
signals. The screen changes on every tick (tick callback + queue_draw).
Xvfb 2560x1600x24, window 1800x1080.

| renderer | change | paint median | interval median | interval p95 | interval max |
|---|---|---|---|---|---|
| ngl (llvmpipe) | full screen | 10.4 ms | 16.7 ms | 19.5-23.0 ms | 24-28 ms |
| ngl (llvmpipe) | 1 row (cache) | 3.6 ms | 16.6 ms | 17.6-17.9 ms | 19-21 ms |
| ngl (llvmpipe) | 1 row (no cache) | 6.9 ms | 16.6 ms | 18.7-20.5 ms | 21-22 ms |
| cairo | full screen | 11.2 ms | 16.6 ms | 18.3-19.1 ms | 24-25 ms |
| cairo | 1 row (cache) | 0.75 ms | 16.8 ms | 17.0-17.2 ms | 17.4-17.7 ms |

60 frames per second hold in every case, also with software rendering.
The first frames with new glyphs (emoji, CJK) take 30-45 ms (glyph
rasterization into the atlas); this shows as the maximum gap in section 5.

Expected differences on the GPU path (not measured): ngl/Vulkan rasterize
on the GPU, so paint should fall to about the snapshot time plus node
upload (estimate 3-5 ms for a full screen, under 1 ms for one row). The
ngl 1-row case on llvmpipe (3.6 ms against 0.75 ms on cairo) is mostly
llvmpipe fill rate for the redrawn area; a GPU removes that. The snapshot
CPU cost (2.7 ms full) does not change. Higher refresh rates (120/144 Hz)
leave 6.9-8.3 ms per frame, enough for a full rebuild.

## 5. End to end: `cat` of the 100 MB corpus through a PTY

pty-process 0.5.4 (`blocking::open`, `Command::spawn(pts)`), PTY 200x60,
O_NONBLOCK via `rustix::fs::fcntl_setfl`. Timer from spawn to EOF (EIO).
"max gap" = longest interval between frames, counted from the start of the
run. GSK_RENDERER=ngl unless noted.

| I/O | budget per wakeup | source priority | total (median) | runs | frames | max gap |
|---|---|---|---|---|---|---|
| main thread, fd watch | 64 KiB | DEFAULT (0) | 0.50 s | 0.48-0.50 | 2-5 | 217-482 ms (UI frozen) |
| main thread, fd watch | 1 MiB | DEFAULT (0) | 0.50 s | 0.42-0.58 | 1-10 | 289-467 ms (UI frozen) |
| main thread, fd watch | 64 KiB | DEFAULT_IDLE (200) | 1.22 s | 1.17-1.46 | 69-88 | 34-47 ms |
| main thread, fd watch | 1 MiB | DEFAULT_IDLE (200) | 1.28 s | 1.22-1.43 | 73-86 | 31-34 ms |
| reader thread, coalescing | 64 KiB | DEFAULT (0) | 0.42 s | 0.41-0.50 | 8-10 | 82-147 ms |
| reader thread, coalescing | 1 MiB | DEFAULT (0) | 0.54 s | 0.45-0.69 | 10-23 | 79-120 ms |
| reader thread, coalescing | 64 KiB | DEFAULT_IDLE | 1.17 s | 1.17-1.78 | 69-106 | 48-51 ms |
| reader thread, coalescing | 1 MiB | DEFAULT_IDLE | 1.29 s | 1.12-1.40 | 63-79 | 47-52 ms |
| main thread, cairo | 64 KiB | DEFAULT_IDLE | 2.47 s | 1.98-2.64 | 119-157 | 30-42 ms |
| main thread, cairo | 1 MiB | DEFAULT_IDLE | 1.94 s | 1.70-1.95 | 100-114 | 32-45 ms |
| Ghostty 1.2.3 (OpenGL on llvmpipe) | | | 5.27 s | 5.06-5.40 | | not measured |

Notes:

- The priority decides responsiveness, not the thread. GDK's paint source
  runs at GDK_PRIORITY_REDRAW (120). A PTY source at DEFAULT (0) is always
  ready during a flood and starves the frame clock (the reader thread's
  wakeups at DEFAULT do the same). Below 120 (DEFAULT_IDLE), the frame
  clock runs at 60 Hz and the reader uses the time between frames.
- The DEFAULT-priority times (0.42-0.50 s, 200-240 MB/s) are the upper
  bound for PTY + parse on the main thread with no drawing.
- With drawing, ~10 ms of each 16.7 ms frame is paint on llvmpipe, so the
  parser gets ~40 % of the main thread: 1.2 s. With a GPU the paint share
  falls (section 4), so the total should fall toward 0.6-0.8 s (estimate).
- The first reader-thread version (one blocking read per message, bounded
  channel of 16 messages) read ~1.6 KB per message and took 1.3-2.1 s; see
  `bench-cat-ngl.out` (thread rows). The coalescing version (poll, then
  read until EAGAIN or the budget) is the one in the table
  (`bench-cat-ngl-thread2.out`).
- Main-thread reads average 8-13 KB per read() at 64 KiB budget.
- Input events (GDK_PRIORITY_EVENTS = 0) run before a DEFAULT_IDLE reader,
  so a key press (Ctrl+C) waits at most one wakeup budget (64 KiB parse =
  0.3 ms) plus a frame. Not measured with real key events.
- Ghostty ran with `--config-default-files=false`, DejaVu Sans Mono 11,
  `--window-width=200 --window-height=60` (gave 198x56), `-e bash -c
  '{ time cat corpus; }'`. It renders on its own renderer thread; on
  llvmpipe its full-screen OpenGL path is slow. Do not read this as a GPU
  comparison.

## Recommendations

Renderer: GtkSnapshot + Pango glyph runs (itemize per row, shape per
item, glyph widths fixed to the cell grid, one GskTextNode per item), per
row node cache keyed by RowId. Reasons: a full rebuild costs 2.7 ms CPU
(16 % of a 60 Hz frame), a one-row update 0.1 ms; 60 fps hold even with
software rendering; GTK keeps glyph caching, scaling, damage tracking and
the GL/Vulkan backends. A custom OpenGL renderer would need its own glyph
atlas, shaping, HiDPI and context handling, and no measurement asks for
it. Recheck on the GPU path in the renderer feature.

I/O: main thread, `glib_unix::unix_fd_add_local_full` on the non-blocking
PTY at `glib::Priority::DEFAULT_IDLE` (below GDK_PRIORITY_REDRAW), read
until EAGAIN or 64 KiB per wakeup, vt_write each read, queue_draw once per
wakeup. The reader thread gives the same total time and frame gaps, and
adds a channel, cross-thread wakeups and a second buffer. If the GPU
measurement shows the main thread is still the limit, the next step is a
terminal thread (Terminal created and owned on a worker thread, the main
thread receives plain-data dirty rows), not a reader thread; that needs an
ADR.

New dependency: `glib-unix` 0.22 (MIT, gtk-rs; `unix_fd_add_local*` moved
there from `glib`).

Proposed limit for works item 12: the release build with the GPU renderer
prints the 100 MB corpus (`cat`, 200x60 window) in at most 2.0 s; during
the run no gap between frames exceeds 100 ms; Ctrl+C stops the output
within 0.5 s. Basis: 1.2-1.3 s and 31-51 ms here with software rendering;
Ghostty 1.2.3 needs 5.3 s on the same software setup.

## Risks seen

- Fonts: Hangul showed as missing glyphs (no Korean font on this machine;
  Droid Sans Fallback covers CJK ideographs, Symbola covers symbols). Font
  coverage depends on the machine; golden screenshots need a fixed font
  set (plan item 2 already says so).
- Emoji: color emoji (Noto Color Emoji) render in GskTextNode, centered in
  2 cells. Cell widths of emoji sequences come from libghostty-vt: without
  mode 2027 (grapheme clustering), 👍🏽 and 🇭🇷 take more than 2 cells, so
  a table row with them is misaligned (`shot-boxes-zoom.png`). Ghostty
  enables grapheme clustering by default (`grapheme-width-method`); sat
  must decide this (backlog).
- Box drawing: with DejaVu Sans Mono 11 at 9x18 px the lines join without
  gaps at scale 1. Other fonts and cell heights (line spacing, fractional
  scale) can leave gaps; Ghostty draws box drawing and block elements
  itself. Plan for procedural drawing of U+2500-U+259F and braille if the
  golden screenshots show gaps.
- Glyph caching: GTK's renderers cache rasterized glyphs; the first frame
  with new glyphs costs 30-45 ms on llvmpipe. Shaping is not cached by the
  spike: each rebuilt row is itemized and shaped again.
- Row cache: every scroll marks all rows dirty in libghostty-vt 1.0.2
  (section 2), so the cache does not help during output. A safe content
  check (hash of raw cells) would need stable style ids; not checked.
- HiDPI: the spike uses integer logical pixels for the cell size and
  positions. At 200 % this is exact; at fractional scales, cell edges fall
  between device pixels (seams between background rects, blurry box
  lines). Compute metrics in device pixels and draw at 1/scale.
- Main thread: all terminals share one main thread. Several busy terminals
  (M2) divide the parse time between them.

## Code pointers (patch)

- `crates/spike/src/corpus.rs`: corpus generator, CRLF loader.
- `crates/spike/src/bench.rs`: `parse`, `renderstate`, `scroll_check`,
  `visit_row` (API vs raw cell reads).
- `crates/spike/src/gui.rs`: `TermView` widget (`imp::TermView::snapshot`,
  `measure`), `draw` (row cache), `build_row`, `glyph_runs` (grid-aligned
  glyphs), `start_bench` (tick-driven changes), `start_cat` (main-thread
  fd watch), `start_reader_thread` + `pump` (reader thread variant),
  frame-clock instrumentation in `activate`, `screenshot` (WidgetPaintable
  + `render_texture`).
- Runner (a script in the spike's scratch directory, not kept; the GUI
  test harness of M1 replaces it): `xrun.sh` (Xvfb + private D-Bus, clears
  DISPLAY, WAYLAND_DISPLAY, DBUS_SESSION_BUS_ADDRESS, GDK_BACKEND=x11).
  Usage: `xrun.sh ngl mode=bench corpus=tmp/corpus.txt change=full
  frames=300 cache=1 text=glyphs` or `xrun.sh ngl mode=cat
  corpus=tmp/corpus.txt io=main chunk=65536 prio=idle`.

## Sources for docs/credits.md

- Ghostty: the idea of drawing box drawing procedurally and its default
  grapheme width method (`grapheme-width-method`), from its documentation
  and behaviour; no code read or copied. The Ghostty 1.2.3 binary was used
  for the throughput comparison.
- libghostty-vt render API docs (render.rs, render.h): row ids and dirty
  tracking.
- No code from other terminals was read for this spike.

## Checks

`just check` was not run: the spike crate is throwaway and is not merged
(pedantic clippy warnings in it are not fixed). It builds with
`cargo build --release -p spike`.
