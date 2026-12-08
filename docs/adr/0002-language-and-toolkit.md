# ADR 0002: Rust with GTK 4 and libadwaita

Date: 2026-12-07. Status: accepted.

## Context

sat is a Linux-only terminal for GNOME. The owner prefers GTK and GNOME
technology and accepts C, Rust or Python. The terminal engine is a C
library (ADR 0003). The code must stay maintainable with tests and linters,
and the owner does not read code, so the compiler and the tools must catch
as many errors as possible.

The options:

- **C with GTK.** The native language of GTK, no binding layer. Manual
  memory management, weaker static checks and test tools.
- **Python with PyGObject.** Fast to write. The renderer draws every frame
  and must be fast; Python is too slow for that, and errors appear only at
  run time.
- **Rust with gtk4-rs and libadwaita-rs.** Mature bindings with GObject
  subclassing. Memory safety, strong types, clippy, cargo-deny and an
  integrated test runner. The C API of libghostty-vt has Rust bindings
  (ADR 0003).
- **Zig**, the language of Ghostty. Not in the owner's list.

## Decision

Rust (version pinned in `rust-toolchain.toml`), gtk4-rs for GTK 4.18 and
libadwaita-rs for libadwaita 1.7, the versions in Debian 13. One Cargo
workspace, with crates under `crates/`.

`unsafe` code is forbidden in sat's crates (`unsafe_code = "forbid"` in
the workspace lints). The unsafe code that a terminal needs (the C API of
libghostty-vt, the PTY, GTK) stays in the dependencies. If sat ever needs
its own `unsafe` code, write an ADR first.

## Consequences

- The system needs `libgtk-4-dev` and `libadwaita-1-dev` to build.
- Widgets that GTK does not have (the terminal widget) are GObject
  subclasses in Rust. A basic subclass (`glib::wrapper!` and
  `#[glib::object_subclass]`) compiles with `unsafe_code = "forbid"`
  (checked 2026-12-07). If a later gtk-rs macro conflicts with it, a new
  ADR decides how to handle it.
- The crates that do not need GTK stay free of it, so that their tests run
  without a display.
