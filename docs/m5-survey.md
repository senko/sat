# M5 survey: clickable links

Date: 2026-12-09. Question: how sat can open and copy links (URLs in the
output and OSC 8 hyperlinks), with the GNOME default application or a
command from the config file (T5).

Method: two read-only research agents. One read the libghostty-vt 1.0.2
source, the Rust bindings (rev 89a9fb1) and sat's code. The other read the
source and documentation of Ghostty, GNOME Terminal (VTE), kitty, foot,
WezTerm, Alacritty and iTerm2, the OSC 8 specification, and Claude Code's
documentation and changelog. Nothing was run.

## Engine and sat

- libghostty-vt parses OSC 8 and stores the link per cell. The bindings
  give the URI of a cell (`GridRef::hyperlink_uri`) without unsafe code.
  The `id` parameter has no getter: the extent of a link comes from
  comparing the URIs of neighbouring cells. An OSC 8 sequence longer than
  2,047 bytes is dropped. The library does not check URIs (any scheme,
  spaces, invalid UTF-8): sat must.
- Finding URLs in plain text is not part of libghostty-vt (Ghostty does it
  in the app with a regular expression). The `regex` crate is already in
  sat's binary through `env_logger`, so a direct dependency adds no code.
  The text of a logical line with cell positions needs a new `Screen`
  method that joins soft-wrapped rows and handles wide characters.
- GTK 4.18 has `gtk::UriLauncher` (the desktop portal or GIO): the GNOME
  default application. A configured command can run without a shell:
  `glib::shell_parse_argv` splits it, `%s` becomes the URI as one argument,
  `gio::SubprocessLauncher` starts it.
- The clipboard code of M1 (`clipboard::set_text`) serves "copy link".
- The M4 mouse routing decides at each press (`route::pointer_target`);
  Ctrl is not looked at today. Right click does nothing; sat has no menu
  code yet.

## Other terminals

| Topic | Practice |
|-------|----------|
| Open | Ghostty, GNOME Terminal: Ctrl+click (Ghostty on release). kitty, WezTerm, Alacritty: plain click. foot: keyboard only. |
| Underline | Ghostty: while Ctrl is held, with a hand pointer and a preview of the target. GNOME Terminal: on hover. |
| Opener command | Ghostty: none (portal, then `xdg-open`). kitty `open_url_with`, Alacritty `command`: the URL is appended. foot: `${url}`. No terminal uses `%s`. |
| Copy a link | GNOME Terminal: right-click menu "Copy Link". Ghostty: key action `copy_url_to_clipboard` (since 1.1.0, OSC 8 fixed in 1.2.0), no default key, only while the link is hovered with Ctrl; its right-click "Copy Link" is an open pull request. kitty, foot, Alacritty: keyboard hint modes. No terminal copies with a click modifier. |
| Program has the mouse | Ghostty, kitty, WezTerm, Alacritty, foot: Ctrl+click goes to the program; Shift gives the terminal's link handling. GNOME Terminal opens on press and the program gets the release: links in Claude Code opened twice (Claude Code issues #76110, #109156). |
| Plain-text matching | On hover, on the logical line (soft wraps joined). Trailing `.` `,` and unmatched `)` are not part of the URL; quotes and `<>` end it. |
| Safety | The OSC 8 spec: show the target before opening; terminals may allow only known schemes. Ghostty 1.4.0 fixed a macOS advisory (GHSA-cw69-wm67-5pv8) about custom schemes and local files. A `file://` URI with another host must not open the local file of the same name (GNOME Terminal refuses it). VTE limits URIs to 2,083 bytes. |

Claude Code (full-screen mode) opens URLs and file paths itself on
Ctrl+click (since 2.1.181) with the system default browser. It emits OSC 8
for some elements; whether it does so in sat (`TERM_PROGRAM=sat`) is not
known.

## Owner decisions

See the ground rules, "Decisions for M5": a right-click menu with "Open
Link" and "Copy Link"; while a program has the mouse, Ctrl+click goes to
the program and Shift gives sat's link handling; sat opens web, mail and
local-file links only; links are underlined only while Ctrl is held.

## Sources

Ghostty source (`src/config/url.zig`, `src/Surface.zig`,
`src/terminal/osc/parsers/hyperlink.zig`, `src/apprt/gtk/`) and advisory
GHSA-cw69-wm67-5pv8; VTE `src/vte.cc`, `terminal-regex.hh`, GNOME
Terminal `terminal_util_uri_fixup`; kitty `kitty/line.c` and the
[kitty configuration](https://sw.kovidgoyal.net/kitty/conf/); foot
`foot.ini(5)` and issue #2016; WezTerm hyperlink rules; Alacritty
`alacritty/src/display/hint.rs`; the
[OSC 8 specification](https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda);
[Claude Code fullscreen docs](https://code.claude.com/docs/en/fullscreen),
changelog and issues #76110, #109156.
