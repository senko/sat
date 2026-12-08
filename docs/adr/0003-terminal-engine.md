# ADR 0003: libghostty-vt as the terminal engine

Date: 2026-12-07. Status: accepted.

## Context

The owner wants sat to use libghostty for terminal emulation. In December
2026 "libghostty" means two different things:

1. **The full libghostty embedding API** (`include/ghostty.h`), which the
   Ghostty macOS app uses: a complete terminal surface with renderer,
   fonts, config and keybindings. Upstream supports only the platforms
   macOS and iOS (checked in Ghostty v1.4.0). The GTK version of Ghostty
   does not use this API. Linux embedding exists only in third-party
   forks. The most used one, manaflow-ai/ghostty, adds an OpenGL platform,
   but it is about 790 commits ahead of upstream and 2,450 behind, with
   large changes to `Surface.zig` and `embedded.zig`. Projects built on
   it (limux, cmux-gtk) track that fork.
2. **libghostty-vt**, the upstream library for terminal emulation:
   VT parser, screen and scrollback state with reflow, render state,
   key and mouse encoders, kitty graphics, selection and search. It has
   callbacks ("effects") for bell, title change, working directory,
   desktop notifications (OSC 9 and OSC 777), progress reports (OSC 9;4),
   clipboard and replies to the PTY. Version 1.0.0 (November 2026) made
   its C ABI stable. It is MIT-licensed. It does not do rendering, fonts
   or PTY handling.

Other options: fork Ghostty's GTK app (Zig, a large code base to keep in
sync with upstream, and Zig is not in the owner's list), or VTE (not
libghostty).

## Decision

Use **libghostty-vt 1.0.2** through the Rust crate `libghostty-vt` from
[libghostty-rs](https://github.com/uzaaft/libghostty-rs) (MIT OR
Apache-2.0, maintained by a Ghostty contributor). Pin the crate to a git
revision whose checked-in bindings match libghostty-vt 1.0.2; the crates.io
release (0.2.2) predates 1.0.

Build libghostty-vt from the official release tarballs, not from a git
checkout: `libghostty-vt-1.0.2.tar.gz` and
`libghostty-vt-1.0.2-deps.tar.gz` from `release.files.ghostty.org`, with
Zig 0.17.1 (the release requires Zig 0.17.x exactly).
`tools/fetch-deps.sh` downloads them once, checks their SHA-256 sums and
unpacks them into `~/.cache/sat/`; `.cargo/config.toml` points the build
script of `libghostty-vt-sys` there (`ZIG`, `GHOSTTY_SOURCE_DIR`,
`GHOSTTY_ZIG_SYSTEM_DIR`). The library is built in ReleaseFast mode, also
for debug builds of sat, and linked statically.

sat builds the parts that libghostty-vt does not have: PTY and process
handling, the renderer, the glue between GTK input events and the
encoders, selection UI, clipboard, config file and the rest of the UI.

## Consequences

- Emulation correctness and features come from upstream Ghostty code, and
  upgrades within 1.x do not break the ABI.
- The renderer is sat's own work and its largest risk: fonts, glyphs,
  box drawing, emoji, performance. M1 starts with spikes to measure it.
- Features that Ghostty's renderer has (shaders, ligature tuning and
  others) do not come for free.
- To upgrade: change the versions and SHA-256 sums in
  `tools/fetch-deps.sh`, and the git revision in `Cargo.toml` to a
  libghostty-rs revision whose `GHOSTTY_COMMIT` (in
  `crates/libghostty-vt-sys/build.rs`) is the same release. Record the
  upgrade in the devlog.
- If upstream adds Linux support to the full embedding API, or a GTK
  widget library, a new ADR can reconsider this decision.
