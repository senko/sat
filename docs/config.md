# Config file

sat reads one config file at startup. There is no settings window.

- Location: `$XDG_CONFIG_HOME/sat/config`; if `XDG_CONFIG_HOME` is not set
  (or is empty or not an absolute path), `~/.config/sat/config`.
- A missing file is not an error: all defaults apply.
- sat reads the file once, at start. Changes apply the next time you start
  sat. Running terminals keep their settings.
- [config.example](config.example) lists every key with its default. Copy
  it to `~/.config/sat/config` and remove the `#` of the lines that you
  want to change. (A test keeps it in step with sat's defaults.)

## Syntax

The syntax is the one of Ghostty's config files, so a file that uses only
the keys below works in both.

```
# A comment line. A comment must be on its own line.
key = value
key = "value in quotes"
```

- One `key = value` per line. Blank lines are ignored.
- A line whose first non-blank character is `#` is a comment. A `#` after
  a value is part of the value (so `background = #000000 # black` is an
  error).
- Spaces and tabs around the key and the value are removed. A value may be
  in double quotes; the quotes are removed and the text between them is
  kept as it is (including spaces). There are no escape sequences.
- A key that is set again: the last line wins. `palette` is the exception:
  every `palette` line adds an entry (a later line for the same index wins).
- An empty value (`key =`) sets the key back to its default. For `palette`
  it removes all entries that earlier lines added.
- Keys are case-sensitive. Lines end with LF or CRLF. (A carriage return
  alone does not end a line; it counts as a control character.)

## Keys

| Key | Value | Default |
|-----|-------|---------|
| `font-family` | A font family name, for example `DejaVu Sans Mono`. A Pango family list (`A, B`) also works. | The family of GNOME's monospace font (`org.gnome.desktop.interface monospace-font-name`); `Monospace` without GNOME. |
| `font-size` | The start size of every terminal and what Ctrl+0 returns to (Ctrl+= and Ctrl+- change one terminal until it closes; not saved). Points: a number from 1 to 200, fractions allowed (`10.5`; Rust's number syntax, so `12.`, `+12` and `1.2e1` work too). | The size of GNOME's monospace font; 11 without GNOME. |
| `background` | Color `#rrggbb` or `rrggbb` (hex digits, either case). | `#282c34` |
| `foreground` | Color, as `background`. | `#ffffff` |
| `palette` | `N=#rrggbb`: sets entry N (0 to 255) of the 256-color palette. Entries 0 to 15 are the ANSI colors. | The palette of libghostty-vt: for 0 to 15 a Tomorrow Night set (for example 1 = `#cc6666`), for 16 to 255 the xterm color cube and gray ramp. |
| `cursor-style` | `block`, `bar` or `underline`. | `block` |
| `scrollback-lines` | Lines of scrollback: a whole number from 0 to 1000000. 0 turns scrollback off. | 10000 |
| `image-storage-limit` | Bytes of decoded images that each screen keeps (kitty graphics protocol): a whole number from 0 to 4294967296. 0 turns images off. | 32000000 |
| `link-command` | A program and its arguments that opens a link, for example `firefox --private-window %s`. `%s` is the link. | GNOME's default application for the link. |

Notes:

- `font-family` and `font-size` are independent. If you set only one, the
  other comes from GNOME's monospace font.
- Colors: only the hex forms. Color names (`red`) and the three-digit form
  (`#fff`) are not supported; Ghostty accepts them, sat reports an error.
- `cursor-style` is the shape at start and the shape that a program gets
  when it asks for the default cursor (`CSI 0 SP q`). A program can still
  set another shape.
- `palette` entries are the colors that programs get for SGR 30 to 37,
  90 to 97 and the 256-color codes. A program can still change the
  palette (OSC 4).
- `scrollback-lines` is a line count. (Ghostty's `scrollback-limit`
  counts bytes, so sat does not use that name.) At most 1000000 lines;
  a larger value is an error. Memory use grows with the lines that a
  terminal really holds: about 640 bytes per line at 80 columns, and sat
  allows at most 4 KiB per line, so the ceiling for one terminal is
  `scrollback-lines` × 4 KiB (40 MiB at the default, 4 GiB at 1000000).
- `image-storage-limit` counts decoded pixels (width × height × 4 for
  most images), not the size of the image file. A 2560×1440 image needs
  14.7 MB. When a screen is over the limit, the oldest images are
  deleted. The main and the alternate screen each have the limit. Memory
  is used only when a program sends images. sat takes image data only
  from the terminal stream; the file, temporary file and shared memory
  media get an error reply. (Ghostty's key has the same name and
  meaning; its default is 320000000.)
- `link-command`: sat runs the program directly, without a shell. `%s`
  in a word becomes the link, as one argument: spaces, quotes, `$` or `;`
  in the link have no effect. `--url=%s` works. Without `%s` sat adds the
  link as the last argument. At most 8 `%s` in total, and none in the
  first word (the program must not come from a link). The program is a
  name on `PATH` or an absolute path. A `%` that is not followed by `s`
  stays; there is no way to write a literal `%s` (`%%s` becomes `%` and
  the link). An empty value, or a bad one (an error in the log), gives
  the default. Whichever opener is used, sat opens only web, mail and
  local-file links.
- `link-command` quoting rules (like a POSIX shell, without expansion):
  space and tab separate words; single quotes keep everything up to the
  next single quote; in double quotes a backslash escapes only `"`, `\`,
  `$` and the backtick, other backslashes stay; outside quotes a backslash
  escapes the next character. `~`, `$VAR`, `*`, `|`, `;`, `&`, `>`, `<` and
  `#` are ordinary characters: `~/bin/b` does not work, write an absolute
  path or a program on `PATH`.
- `link-command` and the config syntax: sat removes a `"` at the start
  and the end of a value before it splits the words, and a value that
  starts with `"` must end with `"`. So `"firefox --private-window %s"`
  works, `"/opt/my browser/b" %s` is an error, and `"a b" "c"` silently
  becomes `a b" "c`. Quote words with single quotes:
  `link-command = '/opt/my browser/b' %s`.
- `link-command` with a shell: write `sh -c 'firefox "$1"' sh %s`. Never
  write `sh -c "firefox %s"`: that puts the link into shell code.

## Errors

The file is not trusted. sat never stops because of it. For each problem sat
writes one warning to its log (standard error) with the line number, for
example:

```
WARN sat::settings: /home/you/.config/sat/config: line 3: bad value `red` for `background`: expected #rrggbb or rrggbb; the default applies
```

The line has no effect, so the value from an earlier line for the same key
stays, or the default applies if there was none. The other lines still
apply. Problems that sat reports:

- an unknown key;
- a bad value (not a number, out of range, not a color, unknown style, a
  palette index above 255);
- a value that starts with `"` but does not end with one (for every key,
  `font-family` too);
- a line without `=`, or with `=` but no key;
- a line that is not valid UTF-8, or that has a control character (for
  example NUL, or a carriage return that is not followed by LF);
- a line longer than 4096 bytes;
- a file larger than 1 MiB (sat ignores the whole file);
- a path that is not a regular file (a directory, a FIFO, a device: sat
  does not open it), or a file that cannot be read.

Comment lines and blank lines are never an error, whatever they contain
(also when they are longer than 4096 bytes).
After 100 warnings, sat writes one more ("too many problems") and drops
the rest.

## Example

```
# ~/.config/sat/config
font-family = JetBrains Mono
font-size = 12

background = #1e1e2e
foreground = #cdd6f4
cursor-style = bar
scrollback-lines = 50000
link-command = firefox --private-window %s

# Pink for "red" and "bright red".
palette = 1=#f38ba8
palette = 9=#f38ba8
```

## Compatibility with Ghostty

The same lines mean the same in Ghostty for `font-family`, `font-size`,
`background`, `foreground`, `palette` and `cursor-style`, with these
exceptions: sat accepts fewer color forms (see above), and Ghostty has
more `cursor-style` values (`block_hollow`) and many more keys. sat treats
every key that it does not know as an error, so a Ghostty config with
other keys gives warnings, not a failure. `scrollback-lines` and
`link-command` are sat's own (Ghostty's `link-url` and `link-osc8` mean
other things).

## Failed commands in hidden shells (bash)

This is not part of the config file. A command that ends in a hidden
shell turns its sidebar dot green (done), whether it succeeded or failed:
only bash knows the exit code. To get a red dot (error) for a non-zero
exit code, add this line at the end of `~/.bashrc`:

```sh
PROMPT_COMMAND=('printf "\e]133;D;%s\a" "$?"' "${PROMPT_COMMAND[@]}")
```

At each prompt, bash then reports the exit code of the last command to the
terminal (OSC 133;D). bash gives each element of the `PROMPT_COMMAND`
array the command's `$?`, so the prompt hooks of other tools (starship,
powerline and similar) still see it (the GUI test checks this). Put the
line at the end of the file: the hooks that other tools add earlier in
the file then run after it, and the first prompt reports the code of this
line, which is 0. A later assignment to `PROMPT_COMMAND` by another tool
can remove the hook or run its own command before it. It needs bash 5.1
or later (older bash runs only the first element of the array, so the
other hooks would stop). Terminals that do not know the report ignore it.
Any non-zero code counts as failed, for example `grep` without a match.
