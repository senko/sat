# ADR 0012: Config file

Date: 2026-12-08. Status: accepted.

## Context

Product requirement 6: font, colors and other settings come from a config
file similar to Ghostty's; no settings GUI. M1 works item 8 names the
keys. The owner uses Ghostty, and its syntax is simple.

## Decision

- **One file:** `$XDG_CONFIG_HOME/sat/config`, else `~/.config/sat/config`
  (a relative `XDG_CONFIG_HOME` is ignored, as the XDG Base Directory
  Specification says). A missing file is not an error.
- **Syntax compatible with Ghostty's:** one `key = value` per line, `#`
  comment lines, blank lines, optional double quotes around a value; a
  repeated key: the last one wins, except `palette`, which accumulates; an
  empty value resets the key to its default.
- **Keys (M1):** `font-family`, `font-size`, `background`, `foreground`,
  `palette` (`N=#rrggbb`), `cursor-style` (block, bar, underline),
  `scrollback-lines`. The last one counts lines; Ghostty's
  `scrollback-limit` counts bytes, so sat uses another name. Colors are
  `#rrggbb` or `rrggbb`.
- **Parser:** in the new crate `sat-core` (no GTK), without a parser
  dependency (the format is trivial; ADR 0004).
- **Errors:** the file is untrusted input. The parser never fails and
  never panics. Each problem (unknown key, bad value, bad line, invalid
  UTF-8) is a diagnostic with its line number, which sat logs with
  `warn!`; the line has no effect and the default applies. Caps: 1 MiB per
  file (a larger file is ignored), 4096 bytes per non-comment line, 100
  diagnostics. Only a regular file is read (a FIFO would block the start
  of sat). An unclosed quote is an error for every key.
- **When:** read once at start (`sat::settings`); every terminal gets the
  same settings. No live reload yet.

## Consequences

- A Ghostty config works for the keys that both share; other keys give
  warnings.
- Errors show only in the log; a notice in the UI is backlog.
- Color names, `#rgb`, cursor blinking, theme files and live reload are
  backlog. Later keys (keybindings, M2 settings) use the same parser.
