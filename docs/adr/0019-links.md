# ADR 0019: Links

Date: 2026-12-10. Status: accepted (the `sat-term` part; an addendum for the
GUI part, M5 feature 3, follows).

## Context

M5 makes links clickable (T5). The owner's choices are in the ground rules
("Decisions for M5"); the works list is in `docs/roadmap.md`; the survey is
`docs/m5-survey.md`. libghostty-vt stores OSC 8 hyperlinks per cell and
gives the URI through `GridRef::hyperlink_uri`. It has no URL matcher. This
ADR records how `sat-term` finds the link under the pointer, how it checks a
target before it is opened, and how it shows a target. The code is in
`crates/sat-term/src/link.rs` and does not depend on GTK.

OSC 8 spec: <https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda>.

## Decision

**API.** `Screen::link_at(Pointer) -> Option<Link>`. The pointer is in
pixels from the top-left of the grid, as in the selection. It is not
clamped: a position outside the grid, negative or not finite has no link.
`Link { target: String, kind: LinkKind (Osc8 | Plain), spans: Vec<Span> }`;
a `Span` is a viewport row with the first and last column, both inclusive.
There is at most one span per row, in reading order, visible cells only; a
wide character contributes both its cells. The pointer cell is always inside
the spans. All reads go through grid references on `Point::Viewport`.

**OSC 8 first.** When the cell under the pointer has an OSC 8 URI, that URI
is the link, and the plain-text matcher does not run for that cell (a
program that writes `https://fake` as the text of a link to `https://real`
gets `https://real`). The right half of a wide character belongs to the left
half. libghostty-vt does not check the URI bytes, so `sat-term` does:

- strict UTF-8 (no lossy conversion, which would change the target);
- not empty;
- no control characters: C0, DEL and C1 (U+0080 to U+009F, which arrive as
  valid UTF-8);
- at most 2,083 bytes (the engine already drops an OSC 8 sequence of more
  than about 2,040 bytes of URI).

A cell whose URI fails a check has no link, and the text of the cell is not
matched as plain text either.

**OSC 8 extent** (for the underline only; the target is per cell). The
extent is the cells with the same URI bytes that connect in reading order:
on a row, neighbouring cells. Across a row end, the link continues on the
next row when the rest of the row after the last link cell is blank (no text
or a space; a spacer head is blank) and the next row before its first link
cell is blank. The same rule goes upwards. Only visible rows count, and the
scan goes at most 256 rows each way. Blank cells that carry the link (an
indentation that was printed while the link was open) are part of the link.
Known limit: libghostty-vt has no getter for the OSC 8 `id`, so the extent
is found by comparing URIs. Two different links with the same URI that touch
look like one link; a link with an explicit `id` that is split in several
places is not joined. This changes the underline only, not the target.

**Plain-text URLs.** A hand-written scanner (no new dependency, linear time)
runs on the logical line under the pointer: soft-wrapped rows are joined
(`Row::is_wrapped`, `is_wrap_continuation`), a hard line break ends the
line, wide-character spacer heads and tails are skipped, empty cells count
as spaces, and a grapheme cluster is all its code points.

- Prefixes (ASCII case-insensitive): `http://`, `https://`, `mailto:`,
  `file:`. The prefix must start the line or follow a character that cannot
  be part of a scheme (not an ASCII letter, digit, `+`, `-`, `.`), so
  `xhttp://` is no link.
- A URL ends before Unicode whitespace, a control character, `"`, `'`, `<`,
  `>`, a backtick, or a box-drawing or block character (U+2500 to U+259F:
  the frames of TUI programs).
- The end is trimmed, repeatedly: one of `. , : ; ! ?`; a `)` when the URL
  has more `)` than `(`; a `]` when it has more `]` than `[`. So
  `https://en.wikipedia.org/wiki/Rust_(programming_language)` keeps its `)`,
  `(see https://example.com).` gives `https://example.com`, and
  `http://[::1]:8000/` works.
- After trimming, at least one character must follow the prefix. A URL of
  more than 2,083 bytes is not a link. The match that contains the pointer
  cell wins; scanning stops after it.

**Bounded work, and the viewport edge.** A target must never be cut. The
logical line can continue above or below the viewport. Reading the rows
outside the viewport needs `Point::Screen`, which may walk the whole
scrollback page list, so its cost depends on the scrollback size. The
decision: read the viewport only. A candidate that touches the first
character of the text while the first row read is a wrap continuation, or
that touches the last character while the last row read is soft-wrapped, is
not a link, because its real extent is unknown. For the same reason, after
a cut at the start no URL starts inside the first run of URL characters:
it can be the tail of a longer URL (`https://a.org/?r=http://b.org/x` cut
after `r=` must not give `http://b.org/x`). A URL that starts after a
space on the first visible row is whole and is found. The cost is bounded
too by a window: from the pointer row, the scan goes at most
`2 * 2083 / columns + 2` rows up and down (a target of 2,083 characters of
up to two cells each, rounded to whole rows, plus one row of slack). The
window edge counts as a cut edge. So the cost depends on neither the line
length nor the scrollback size, and a valid link is never missed because of
the window. Consequence: a URL that is partly scrolled out of view cannot
be opened until the whole line is in view.

**Open policy.** `check_open(target, local_host) -> Result<(), Refused>` is a
pure function that the GUI calls before it opens a target, for the default
application and for the configured `link-command` alike. Allowed: `http`
and `https` with `//` and a host, `mailto` with an address (the scheme in
any case); `file` with no authority
(`file:/p`), an empty one (`file:///p`), `localhost`, or the local host name
(ASCII case-insensitive, the whole authority, so a port or user info is
refused), and with an absolute path. Everything else is refused: other
schemes, a target without a scheme (which also stops a target that starts
with `-` from becoming an option of the configured program), a target with
control characters, an empty or too long target. `Refused` says why, for a
log message. `local_host_name()` returns the host name from `uname`
(`rustix` with the `system` feature).

**Display.** `display_target(&str) -> String` returns the target with
invisible characters and characters that change the text direction written
as `\u{XXXX}`: control characters, whitespace other than U+0020, U+00AD,
U+034F, U+061C, U+115F, U+1160, U+17B4, U+17B5, U+180B to U+180F, U+200B to
U+200F, U+2028 to U+202E, U+2060 to U+2064, U+2066 to U+206F, U+2800,
U+3164, U+FE00 to U+FE0F, U+FEFF, U+FFA0, U+FFF9 to U+FFFB, the tags
U+E0000 to U+E007F and the variation selectors U+E0100 to U+E01EF. A
backslash is written `\\`, so the text `\u{202E}` in a target does not look
like an escaped character. The GUI shows this form in the tooltip, so the
user sees what a click would open.
Other characters (for example look-alike letters) are shown as they are; the
tooltip is not a defence against homograph links.

**Tests.** Unit tests in `link.rs` feed bytes to a `Screen` for every rule
above. The hostile PTY set has `osc8-garbage.bin` (over-long URI, invalid
UTF-8, C1 and DEL in URIs, an empty URI with an id, 10,000 different links,
a link across wrapped wide characters, a 100,000-character line that starts
with `https://`, an unclosed link followed by thousands of lines).
`crates/sat-term/tests/terminal.rs` replays every hostile file, also scrolled
and at another size, hit-tests every viewport cell, and checks the
invariants: target not empty, no control characters, at most 2,083 bytes,
spans inside the grid, the pointer cell inside the spans.

## Consequences

- No new dependency. `rustix` gets the `system` feature.
- A URL on a wrapped line that is partly out of the viewport is not a link
  until it is whole in view (see above). The backlog may add reading
  rows outside the viewport when the engine offers a cheap way.
- An unclosed OSC 8 link (a program that dies after opening one) leaves the
  cursor link open, so the prompt and the typed text become part of the
  link. Backlog proposal: end the link at the next prompt (OSC 133), as
  `disable_mouse_reporting` does for mouse modes (ADR 0018). Not done in M5.
- The GUI part (hover, Ctrl+click, tooltip, opening, copy) is an addendum
  to this ADR.
