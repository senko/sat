# ADR 0019: Links

Date: 2026-12-10. Status: accepted (the `sat-term` part; addenda for the
GUI part 3a, opening links, and the GUI part 3b, hover and menu).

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
- (M5 exit test) libghostty-vt 1.0.2 keeps OSC 8 links in a table per
  page (a block of rows), and the table of one page holds about 2,000
  different links. A link that a program starts on a full page is not
  stored: its text shows, but it is no link. A clear of the screen
  (`ESC [ 2 J`) stays on the page; links work again once the output has
  moved on to the next page (between 100 and 300 more rows at 80
  columns), or after `ESC [ 3 J` or a reset. No panic, no slowdown. A
  realistic case is `ls --hyperlink` in a directory with thousands of
  files. Tests: `links_work_after_a_flood_of_other_links` (ignored; run
  it after an engine upgrade) and
  `links_come_back_on_the_next_page_after_a_flood_of_links`
  (`crates/sat-term/tests/terminal.rs`).

## Addendum: GUI (M5 feature 3a, 2026-12-10)

Works items 2, 3 and 6 in the GTK view: Ctrl+click opens a link. The
hover underline, the hand pointer, the tooltip, the right-click menu and
copying are feature 3b; the pointer shape stays as M4 has it.

**Routing** (`crates/sat/src/view/route.rs`, `view/pointer.rs`). A new
target `PointerTarget::Link`. `pointer_target` takes the modifiers and the
button of the press and a hit-test closure. A press gets `Link` when all
hold: sat gets the button (no program has the mouse, or Shift is held:
the M4 target would be `Selection`), the button is the left one, Ctrl is
held, the press is not the focus click, and the hit test finds a link.
The hit test (`Terminal::link_at`, which calls `Screen::link_at` at the
press position in device pixels) runs only when the other conditions
hold, so plain clicks and output cost no hit test. `Held` keeps `Link`
until the release. The legacy controller stops the press and the
release of a `Link` button, so GTK's gestures do not see them: the press
starts no selection, does not clear the selection and does not move the
focus. A `Link` button gives no motion reports: motion reports name only
`Report` buttons, and motion without a button goes out only while no
button is held. Consequences, as the owner decided (works item 2):

- No program has the mouse: Ctrl+click on a link opens it; Ctrl+click
  elsewhere selects as before.
- A program has the mouse: Ctrl+click goes to the program with the Ctrl
  bit, as in M4, with no hit test. Shift+Ctrl+click on a link opens it,
  and the program gets nothing of that click (no press, motion or
  release report). Shift+Ctrl+click elsewhere selects (Shift bypass).
- The focus click with Ctrl on a link does what it did in M4 (only focus
  with a program that has the mouse; focus and selection without one).
- The middle and the right button with Ctrl are unchanged.

**Release** (`route::LinkClick`). The press stores the target and the
press position. Each motion marks a drag when the pointer is further
than GTK's drag threshold (`gtk-dnd-drag-threshold`, logical pixels) from
the press on either axis; this is GTK's own rule
(`gtk_drag_check_threshold`), and a position that is not a finite number
counts as a drag. At the release: nothing when the pointer dragged (also
a drag away and back). Otherwise the link is resolved again at the
release position, because output may have moved or replaced the link
between press and release; it opens only when it has the same target.
A release that GTK loses (the button masks say it is up, or the view is
unmapped) opens nothing. The decision of the press holds until the
release: a program that asks for the mouse between press and release
gets nothing of the click, and the link still opens. As Ghostty, sat acts
at the release, not at the press (`Surface.zig`, mouse release handling).

**Opener** (`crates/sat/src/opener.rs`). `opener::open(widget, target)`:

1. `check_open(target, local_host_name())`. A refused target starts
   nothing; `warn!` logs `not opening the link <display_target>: <reason>`.
2. Without `link-command`: `gtk::UriLauncher::launch` with the window as
   the parent. Outside a sandbox and without the `OpenURI` portal, GTK
   calls GIO's default handler with the display's launch context (startup
   notification and activation token); with the portal, the portal
   launches the application. An error (no handler, for example) goes to
   the log with `warn!` and the escaped target.
3. With `link-command`: the argument vector of `LinkCommand::args`
   (program first, `%s` per word, never split again), started by
   `gio::SubprocessLauncher::spawn` without a shell. Flags
   `STDOUT_SILENCE | STDERR_SILENCE`; stdin is `/dev/null` (GSubprocess's
   default); file descriptors other than 0 to 2 are closed (no
   `INHERIT_FDS`); `PATH` is searched; GSubprocess reaps the child when it
   exits (a GUI test checks that no zombie stays). The child gets sat's
   own process environment, not the environment of the shells
   (`sat_term::env`, which adds `TERM` and removes other terminals'
   variables): the opener is a desktop application, not a program in the
   terminal. A start failure goes to the log with the program name.

`std::process::Command` was not chosen: it needs its own reaping (a child
watch per start) and does not take the activation token from GDK.
`gio::AppInfo::create_from_commandline` with `launch_uris` was not
chosen: GIO would expand desktop-entry field codes (`%u`, `%f`), not
`%s`, so the command line would need another quoting layer.

**Activation token** (Wayland focus of the browser window). For the
`link-command` program, sat asks the display's launch context
(`gdk::Display::app_launch_context`) for a startup notification ID, with
an in-memory `AppInfo` for the program
(`gio::AppInfo::create_from_commandline`, which starts nothing; the X11
backend takes the name from it). On Wayland GDK requests an
xdg-activation token for the latest input serial of sat's window; on X11
it is a startup notification ID. sat sets it in `XDG_ACTIVATION_TOKEN`
and `DESKTOP_STARTUP_ID` of the child (as GIO does for the applications
that it starts) and calls `launch_failed` when the start fails. No unsafe
code is needed. The GUI tests (X11) check that the program gets a token;
whether the browser window comes to the front on GNOME Wayland is an
owner check, for both openers.

**Test harness** (docs/testing.md, "GUI tests" and "Link tests"). The
harness sets `XDG_DATA_DIRS` to mirrors of the system data directories
without `applications`, so GIO in a GUI test knows only the fake handlers
in the private `XDG_DATA_HOME/applications` and can never start an
application of the system; GTK still finds schemas, icons, themes and
MIME data through the mirrors. Two recording scripts write their label,
`XDG_ACTIVATION_TOKEN`, `TERM` and arguments, NUL-separated, into one new
file per start: the fake default handler for `https` and `mailto`, and
the `link-command` program (the token `@recorder@` in a test's config).
`http` has no handler in the tests; a test shows that an `http` link
starts nothing. A check that clicks open nothing ends with a Ctrl+click
on a sentinel link with its own target, whose record must be the only
one, so no fixed pause is needed.

**Limits.**

- The child inherits sat's signal dispositions; Rust sets `SIGPIPE` to
  ignored, so the opener starts with `SIGPIPE` ignored (GIO's own launches
  from a Rust program do the same). Browsers ignore it themselves.
- The child is in sat's process group and session: a sat started from a
  terminal passes that terminal's Ctrl+C to the opened browser. Not an
  issue when sat starts from GNOME.
- Whether `gtk::UriLauncher` uses the portal on the owner's desktop
  depends on GTK; both ways give GNOME's default application.
- On X11 the startup notification ID starts a startup sequence. A
  `link-command` program that does not end it (no startup notification
  support) leaves the busy pointer of the desktop until its timeout, as
  for applications that GIO starts without `StartupNotify`. On Wayland
  there is no such sequence.

## Addendum: GUI (M5 feature 3b, 2026-12-10)

Works items 4, 5 and 6 in the GTK view: the link under the pointer is
shown while Ctrl is held, and a right click on a link opens a menu with
"Open Link" and "Copy Link". Code: `crates/sat/src/view/link.rs`, with
the routing in `view/route.rs` and the underline in `render/mod.rs`.

**Link modifiers** (`route::link_mods_held`). Ctrl is held and, while a
program has the mouse, Shift too: the same keys as a link click there.
Without a program that has the mouse, Ctrl with or without Shift counts;
Alt and Super do not matter. The view tracks Ctrl as M4 tracks Shift
(ADR 0018, addendum "GUI (M4 feature 2b)"): a press or release of
`Control_L` or `Control_R` sets or clears it, other key events and every
button and motion event take it from the event's modifier state. A key
release that goes to another widget is not seen, so the view clears Ctrl
when it loses the keyboard focus; the next pointer event says whether it
is still held.

**Hover** (works item 5). While the link modifiers are held and the
pointer is over the view (an `EventControllerMotion` gives enter and
leave), the view keeps the link under the pointer (`Hover`: the
`sat_term::Link` and the tooltip text):

- the renderer draws an underline under every span of the link, at the
  font's underline position and thickness (`CellMetrics`), in the
  terminal's foreground color. It is an overlay after the cached row
  nodes, before the cursor, not part of them: the row cache rebuilds only
  dirty rows, and showing or hiding the underline rebuilds none. The
  spans come from an earlier hit test and are clipped to the grid;
- the pointer shape is `pointer` (a hand); otherwise the M4 shapes;
- a GTK tooltip shows `display_target(target)`, at most 500 characters,
  then "…". The view answers `query-tooltip` with a label that wraps at
  80 characters, also inside a word (`WordChar`), with Pango's
  `insert-hyphens` off: a line break must not add a `-` that the target
  does not have. GTK keeps the tooltip on the screen. The tooltip's tip
  area is the rectangle around the link's cells, so GTK places the
  tooltip next to the link, not over it, and hides it when the pointer
  leaves the link (without it, GTK kept the tooltip at its first place,
  over the next link). The label sets an empty input region on the
  tooltip's surface when it is realized (as GTK does for drag icons): the
  tooltip lies over the grid, and on X11 an override-redirect window
  that takes input takes the pointer from the view, so the view got a
  leave event, missed motions under the tooltip, and a link click could
  miss its drag. The view has a tooltip only while it shows a link. GTK
  hides tooltips at a key press after the handlers ran, so the view asks
  GTK to query the tooltip again from an idle callback after the event
  (`trigger_tooltip_query`): otherwise a Ctrl press without pointer motion
  shows no tooltip.

When the hit test runs (`Terminal::link_at`): never while the modifiers
are not held (pointer events then cost one check of the modifiers). While
they are held: when they become held, when the pointer enters another
cell (the cell of the last hit test is kept), and once per frame after the
screen changed. The terminal's redraw callback (output, scrolling, a
selection change) and a resize schedule one tick callback, which runs the
hit test before the frame is drawn. The hover ends when the modifiers are
released, the pointer leaves the view, the view loses the keyboard focus,
or the view is unmapped (another shell is shown).

**Menu** (works items 4 and 6, owner decision). `pointer_target` gives a
right press on a link the target `LinkMenu` where sat gets the button (no
program has the mouse, or Shift is held), the press is not the focus
click, and no other button is down. Ctrl does not matter. The hit test
runs only for such a press. The legacy controller stops its press and
release: the selection does not change, the program gets no report, and
GTK's click gesture does not see it. The press opens a
`gtk::PopoverMenu` from a `gio::Menu` (no arrow, at the pointer, below
it, aligned to its start: GTK's own context menu style, with
libadwaita's look). It is a child of the view: the view presents it at
each allocation and unparents it in `dispose`. Its items run the actions
`link.open` and `link.copy` of an action group on the view. They act on
the target that the press found, kept until the next menu, also when
output changes the screen while the menu is open:

- "Open Link" calls `opener::open`. The action is disabled (the item
  insensitive) when `check_open` refuses the target.
- "Copy Link" puts the raw target, not its escaped display form, into
  the CLIPBOARD (`clipboard::set_text`), for every link, refused ones
  included. Pasting it goes through the paste encoder, which removes
  control characters (ADR 0011).

GTK closes the menu on Escape, on a click outside and when an item is
activated; the view then takes the keyboard focus back. GTK also closes
it when the view is hidden (another shell comes to the front), and it
does not come back with the view (a GUI test checks it). Events in the
popover do not reach the view's controllers (GTK's default propagation
limit is the same `GtkNative`), so keys in the menu never go to the
program.

Consequences, as the owner decided (works item 4):

- No program has the mouse: a right click on a link opens the menu; a
  right click elsewhere does nothing, as before.
- A program has the mouse: a right click goes to the program, with no
  hit test. Shift+right click on a link opens the menu, and the program
  gets nothing of that click (no press, motion or release report).
- A right press while another button is down does not open the menu.

**Link click follow-ups.** A press of any other button while the left
button of a link click is down cancels the link click: its release opens
nothing. GDK merges the motion events of one frame into the last one and
keeps the earlier positions in its history (`gdk_event_get_history`);
each of them counts for the drag too, so a drag away and back within one
frame opens nothing (seen under load in the GUI tests).

**Automation** (ADR 0009): `LinkHover(t id) -> (s, a(qqq), s)` and
`LinkMenu(t id) -> (b, s, a(sbdddd))`, read only. Tests activate the
menu items with real clicks at the bounds that `LinkMenu` gives.

**Tests** (docs/testing.md, "Link tests"). Unit tests: `route.rs`
(modifiers, pointer shape, the menu target), `link.rs` (tooltip text),
`render/mod.rs` (span clipping). GUI tests in `crates/sat/tests/links.rs`
with XTEST; a helper lists the override-redirect windows of the display
with their input shape (SHAPE extension), so the tests see GTK's tooltip
on the screen and that it takes no input (`x11rb` gets its `shape`
feature, tests only, no new crate). The check that nothing
opened also waits until no opener process of sat runs
(`Sat::opener_processes`: processes with sat's environment, the test's
`HOME` without `TERM`; GIO starts the default handler with a double fork,
so it is not a child of sat).

**Limits.**

- While the view does not have the keyboard focus, Ctrl does not reach
  it; the hover follows at the next pointer motion (as Shift for the
  pointer shape).
- The tooltip appears after GTK's tooltip delay. Whether it appears on
  GNOME Wayland as on X11 is part of the owner check.
