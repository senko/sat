# ADR 0004: Dependency policy

Date: 2026-12-07. Status: accepted.

## Context

sat is MIT-licensed (ground rules, requirement 5). The owner does not
review dependencies by hand. Builds and tests must work without network
access (requirement 9), and the terminal engine is fixed (requirement 4,
ADR 0003).

## Decision

- **Licenses.** Rust dependencies must have one of the licenses in
  `deny.toml` (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, CC0, Unlicense,
  BSL-1.0). System libraries that sat links dynamically may be LGPL (GTK,
  GLib, Pango, libadwaita). `cargo deny` checks the Rust dependencies in
  `just check`. Every exception needs its own ADR and is a one-off.
- **Banned crates.** Other terminal emulation libraries (alacritty_terminal,
  vte, vt100, wezterm-term, termwiz) are banned in `deny.toml`.
- **Sources.** crates.io, and git only for listed repositories, pinned to a
  revision: libghostty-rs (ADR 0003).
- **Versions.** Declared only in the root `[workspace.dependencies]`.
  Crates use `name.workspace = true`.
- **Downloads.** Inputs that are not crates (Zig, the libghostty-vt
  tarballs) are downloaded once by `tools/fetch-deps.sh`, with pinned
  SHA-256 sums, into a cache outside the checkout. After that, builds
  need no network.
- **Scope.** Before adding a dependency, check that it is maintained, that
  its license is in the list, and that it does not duplicate a dependency
  sat already has. Prefer small crates with few dependencies.
- **Notices.** `THIRD_PARTY_NOTICES.md` lists the code that sat's binary
  contains or links: update it in the same commit as the dependency.

## Consequences

- `just check` fails on a dependency with a license not in the list, on a
  banned crate, and on an unknown git source.
- cargo-deny sees only declared licenses. For code that the build script
  of a dependency compiles (libghostty-vt and its bundled libraries),
  check the licenses by hand and list them in `THIRD_PARTY_NOTICES.md`.
