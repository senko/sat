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

## Addendum 2026-12-10: `link-command`

- **Key:** `link-command` replaces the default link opener (GNOME's
  default application) with a program. Example:
  `link-command = firefox --private-window %s`. An empty value resets it.
- **Splitting in `sat-core`:** `LinkCommand::parse` splits the value like a
  POSIX shell splits words, without a shell and without expansion: space
  and tab separate; single quotes are literal; in double quotes a backslash
  escapes only `"`, `\`, `$` and the backtick; outside quotes a backslash
  escapes the next character; `~`, `$VAR`, globs and shell operators are
  ordinary characters. `sat-core` does this (and not GLib in the `sat`
  crate) so that a bad value gives a diagnostic with its line number and
  the tests need no GTK.
- **Bad values** (`BadValue`; the line has no effect, the default opener
  applies): an unclosed quote, a trailing backslash, no words, `%s` in the
  first word, more than 8 `%s` in total.
- **Arguments:** `LinkCommand::args(target)` replaces every `%s` in each
  word with the target. The target is never split again. Without `%s` it is
  the last argument. The caller runs the program without a shell. A
  target that is a whole word (or the appended argument) can still look
  like an option (`-n`): the caller must open only targets that start
  with an allowed scheme (the open check of M5 feature 1), which a `-`
  cannot start.
- **Syntax trap:** the config syntax strips outer double quotes only when
  the value both starts and ends with one, so `"a b" %s` is an
  `UnclosedQuote` error; `docs/config.md` shows the single-quote form.
