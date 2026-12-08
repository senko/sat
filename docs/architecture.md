# Architecture

This file describes the structure of sat: crates, threads and data flow.
Update it in the same commit as each structural change. "Planned" parts are
the current design intent; the ADR of each feature confirms or changes them.

## Overview

sat is a GTK 4 / libadwaita application in Rust. Each shell is a child
process on a PTY. Its output goes into a libghostty-vt terminal, which keeps
the screen and scrollback state. sat draws that state in a GTK widget and
encodes keyboard and mouse input with libghostty-vt's encoders.

```
 keyboard, mouse ──► terminal widget ──► key/mouse encoder ──► PTY ──► shell
                          ▲                                          │
                          │ render state                             │ output
                          └──────────── libghostty-vt terminal ◄─────┘
                                              │
                          effects (title, bell, notification, progress, pwd)
                                              ▼
                                     sidebar tab state
```

## Crates

| Crate | Depends on GTK | Purpose | Status |
|-------|----------------|---------|--------|
| `sat-term` | no | Terminal sessions: libghostty-vt terminal state, the PTY and child process, terminal effects as events. | Terminal state only (`Screen`). |
| `sat` | yes | The binary: application, window, sidebar, terminal widget (renderer and input), D-Bus automation interface. | Window layout only. |
| `sat-core` | no | Planned (M1/M2): config file, projects and shells model, saved state. | Not created yet. |

Crates that do not need GTK stay free of it, so that their tests run
without a display (ground rules, requirement 14).

## External components

- **libghostty-vt 1.0.2** (ADR 0003): built from the pinned source tarball
  with Zig 0.17.1 by the build script of `libghostty-vt-sys`, and linked
  statically. `tools/fetch-deps.sh` downloads the inputs once into
  `~/.cache/sat/` and creates `deps/` in the checkout, with links to the
  pinned versions; `.cargo/config.toml` points
  the build script there, so builds need no network.
- **libghostty-rs** (`libghostty-vt` crate, git revision pinned in
  `Cargo.toml`): the safe Rust API over the C API.
- **GTK 4.18, libadwaita 1.7** (system libraries, Debian 13) through
  gtk4-rs and libadwaita-rs.

## Planned design

These parts follow from the product requirements. Each one gets an ADR when
it is implemented.

- **Threads.** libghostty-vt handles are not `Send`. Each terminal lives on
  the GTK main thread. The main loop watches the PTY file descriptor
  (non-blocking), reads a bounded amount per wakeup, feeds the terminal and
  queues a redraw; the frame clock limits redraws to the display rate.
  M1 measures throughput; if the main thread is too slow, reading moves to
  a thread that hands byte chunks to the main thread.
- **Renderer.** A `GtkWidget` subclass draws in `snapshot()`: background
  rectangles, text as Pango glyph runs (GTK's GPU renderer caches glyphs),
  cursor and selection. It reads libghostty-vt's render state and redraws
  only dirty rows, with a cache per row ID. M1 starts with this design and
  measures it; a custom OpenGL renderer is the fallback.
- **Model.** Projects and shells have stable IDs. A shell refers to its
  project by ID, and order is a position within the parent. Moving a shell
  to another project is then a change of two fields, not a new structure
  (product requirement 5).
- **Saved state.** `$XDG_STATE_HOME/sat/state.json`
  (`~/.local/state/sat/state.json`): projects (ID, name, directory) in
  order. Written atomically (temporary file, then rename) after each
  change. A file that cannot be read is kept as a backup, and sat starts
  with no projects; it never panics.
- **Config.** `$XDG_CONFIG_HOME/sat/config` (`~/.config/sat/config`), in
  Ghostty's syntax: `key = value` lines, `#` comments. Unknown keys and
  bad values give a warning and use the default.
- **Automation.** With `--automation`, sat exports the D-Bus interface
  `net.senko.Sat.Automation` on its application bus name. Tests use it to
  create projects and shells, send input, read screen text and tab states,
  and take screenshots. Without the flag, the interface does not exist.
