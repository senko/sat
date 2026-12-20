# ADR 0006: Renderer with GtkSnapshot and Pango glyph runs

Date: 2026-12-08. Status: accepted.

## Context

libghostty-vt has no renderer (ADR 0003). sat draws the terminal itself.
The options were a `GtkWidget` that builds GSK render nodes in
`snapshot()` (GTK draws them with its GL or Vulkan renderer and caches
glyphs), or a custom OpenGL renderer in a `GtkGLArea` with its own glyph
atlas, shaping and HiDPI handling.

The M1 survey spike measured the snapshot design (release build, 200×60
screen, 100 MB corpus with colors, CJK and emoji; Xvfb with Mesa llvmpipe,
so software rendering; medians of 3 or more runs):

| Measurement | Result |
|---|---|
| libghostty-vt parser (`vt_write`) | 228 MB/s |
| Render state, all 60 rows dirty / 1 row dirty | 538 µs / 10 µs per frame |
| `snapshot()` CPU, all rows dirty | 2.7 ms |
| `snapshot()` CPU, 1 row dirty, nodes cached per row ID | 0.1 ms |
| Paint, full screen, GL (llvmpipe) / cairo | 10.4 / 11.2 ms, 60 fps held |

Details: [docs/m1-survey.md](../m1-survey.md). The spike code is on the
branch `spike/m1-renderer` (not merged).

## Decision

- The terminal widget is a `gtk::Widget` subclass that builds render nodes
  in `snapshot()`. No custom OpenGL.
- Text: per row, one `pango::itemize` with an attribute list (font
  variants for bold and italic, colors to split items), `pango::shape_full`
  per item, and every glyph width set so that each cluster starts on its
  cell column (wide characters take two cells; narrower glyphs are
  centered). One `GskTextNode` per item. This keeps CJK, emoji and fallback
  fonts on the grid.
- Backgrounds, underline and strikethrough are color rectangles, merged
  per run of equal color. The cursor is drawn last.
- Cache: one render node per row (two since M9, see the addendum), keyed
  by the libghostty-vt row ID, reused when the row is not dirty.
- Cell metrics come from Pango font metrics and are computed in device
  pixels, so that cells align at fractional scales.
- Grapheme clustering (mode 2027) is on by default, as in Ghostty, so that
  emoji sequences (skin tones, flags) take two cells.
- Box drawing (U+2500–U+259F) and braille use the font first. If the golden
  screenshots show gaps, sat draws these characters in code (an idea from
  Ghostty's documentation; no code read). (The goldens showed gaps: box
  drawing and block elements are drawn in code; see the addendum.)

## Consequences

- GTK keeps glyph caching, scaling, damage tracking and the GPU backends.
  sat keeps no GL state.
- In libghostty-vt 1.0.2, a newline at the bottom marks all rows dirty,
  although the row IDs stay. During heavy output the row cache does not
  help, and each frame costs a full rebuild (2.7 ms CPU). A content check
  per row can make scrolling cheaper later if a measurement asks for it.
- The GPU path (Wayland, NVIDIA) is not measured automatically (owner
  decision 2026-12-08); its frame time is an owner check.
- If a later measurement shows `snapshot()` as the limit, a shaping cache
  per (text, font variant) is the next step, before any custom renderer.

## Addendum: implementation (2026-12-08)

- Data: `sat-term` turns the render state into plain data
  (`sat_term::Frame`); the `sat` crate does not use the libghostty-vt
  API. Default colors #ffffff on #282c34 (Ghostty's), palette from
  libghostty-vt.
- Glyph placement: per item, the glyphs of each cell (or of a ligature
  that spans cells) form a group, centered in its columns; each glyph
  gets an absolute x offset and width 0, so that right-to-left items and
  combining marks stay in their cells. One text node per item and color
  run.
- Box drawing: the golden screenshots with DejaVu Sans Mono showed gaps
  between rows (stacked full blocks, vertical lines) and smudged
  double-line joints at scale 1 and 2. sat draws U+2500-U+259F in code
  (rectangles; arcs and diagonals as stroked paths). Braille stays with
  the font for now.
- Measured (release, Xvfb, 200x60, all rows dirty, survey corpus mix):
  `snapshot()` median 2.8 ms, p95 3.3 ms. With a color change on every
  word: 5.7 ms.
- Screenshots draw the widget's `snapshot()` directly (a
  `WidgetPaintable` gave an empty node before the window was mapped).

## Addendum (2026-12-20): two nodes per row (M9 feature 2)

Inline images can lie between the cell backgrounds and the text, so each
cached row now has two nodes (backgrounds; text and decorations), drawn
in two passes with the image layers between them. The cache rules are
unchanged; the throughput did not change measurably. Details in ADR 0021,
addendum "GUI".
