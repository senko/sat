# Third-party notices

The sat binary contains or links the code below. Update this file in the
same commit as a dependency change (ADR 0004). To check what libghostty-vt
contains, list the symbol families of `libghostty-vt.a` with `nm` (in
1.0.2: Highway `hwy`, simdutf, Wuffs, besides Ghostty's own code).

## Linked statically

| Component | Version | License | Notes |
|-----------|---------|---------|-------|
| [libghostty-vt](https://ghostty.org) | 1.0.2 | MIT | Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors. Built from the release tarball (ADR 0003). |
| [Highway](https://github.com/google/highway) | as bundled in libghostty-vt 1.0.2 | Apache-2.0 OR BSD-3-Clause | SIMD library, compiled into libghostty-vt. |
| [Wuffs](https://github.com/google/wuffs) | as bundled in libghostty-vt 1.0.2 | Apache-2.0 OR MIT | Image decoding for kitty graphics, compiled into libghostty-vt. |
| [simdutf](https://github.com/simdutf/simdutf) | as bundled in libghostty-vt 1.0.2 (`pkg/simdutf/vendor`) | Apache-2.0 OR MIT | UTF-8 validation and conversion, compiled into libghostty-vt. |
| [uucode](https://github.com/jacobsandlund/uucode) | 0.2.0 | MIT | Unicode data and functions, compiled into libghostty-vt. Contains data from the Unicode Character Database (Unicode-3.0). |
| [libghostty-rs](https://github.com/uzaaft/libghostty-rs) | git `89a9fb1` | MIT OR Apache-2.0 | Rust bindings (`libghostty-vt`, `libghostty-vt-sys`). |
| [pty-process](https://crates.io/crates/pty-process) | 0.5.4 | MIT | PTY and child process (ADR 0007). |
| [rustix](https://crates.io/crates/rustix) | 1.1.x | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | System calls (non-blocking mode, poll). |
| [serde](https://crates.io/crates/serde), serde_core, serde_derive | 1.0.x | MIT OR Apache-2.0 | The saved state (ADR 0013). |
| [serde_json](https://crates.io/crates/serde_json), itoa, memchr, zmij | 1.0.x, 1.0.x, 2.x, 1.0.x | MIT OR Apache-2.0; itoa MIT OR Apache-2.0; memchr Unlicense OR MIT; zmij MIT | JSON for the saved state (ADR 0013); itoa, memchr and zmij are its dependencies. |
| [png](https://crates.io/crates/png), [flate2](https://crates.io/crates/flate2), [miniz_oxide](https://crates.io/crates/miniz_oxide) (0.8.9 and 0.9.1), [zlib-rs](https://crates.io/crates/zlib-rs), [crc32fast](https://crates.io/crates/crc32fast), [fdeflate](https://crates.io/crates/fdeflate), [adler2](https://crates.io/crates/adler2), [simd-adler32](https://crates.io/crates/simd-adler32), [cfg-if](https://crates.io/crates/cfg-if) | 0.18.1, 1.1.11, see left, 0.6.10, 1.5.6, 0.3.7, 2.0.1, 0.3.10, 1.0.5 | png, flate2, crc32fast, fdeflate, cfg-if MIT OR Apache-2.0; miniz_oxide MIT OR Zlib OR Apache-2.0; zlib-rs Zlib; adler2 0BSD OR MIT OR Apache-2.0; simd-adler32 MIT | PNG decoder for inline images (ADR 0021): the `png` feature of libghostty-vt's bindings. |
| Other Rust crates from crates.io | see `Cargo.lock` | see `deny.toml` (permissive licenses only) | `cargo deny check licenses` lists them. |

## Linked dynamically (system libraries)

| Component | License |
|-----------|---------|
| GTK 4, GDK, GSK | LGPL-2.1-or-later |
| GLib, GIO, GObject | LGPL-2.1-or-later |
| Pango, Cairo, HarfBuzz, Graphene | LGPL-2.1-or-later / MIT (HarfBuzz) |
| libadwaita | LGPL-2.1-or-later |

## Build tools (not in the binary)

| Component | Version | License |
|-----------|---------|---------|
| [Zig](https://ziglang.org) | 0.17.1 | MIT |
| arocc, translate-c (Zig packages used by the libghostty-vt build) | as pinned by libghostty-vt 1.0.2 | MIT |
