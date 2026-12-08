# Development log

Newest entries first. One entry per commit or working session: what
changed, why, and what is next.

## 2026-12-07: M0, project setup

The owner described the product (now in `docs/product.md`) and the
workflow from an earlier project. Q&A results are in
`docs/ground-rules.md` ("Decisions from the initial Q&A").

Research on libghostty:

- The full libghostty embedding API (`ghostty.h`) supports only macOS and
  iOS upstream (checked in v1.4.0). Linux embedding exists only in forks;
  the most used one (manaflow-ai/ghostty) has diverged far from upstream
  (about 790 commits ahead, 2,450 behind).
- libghostty-vt reached 1.0 in November 2026 (stable C ABI); 1.0.2 is
  current. It has effect callbacks for bell, title, working directory,
  desktop notifications, progress reports and clipboard. These cover the
  activity indicators of product requirement 8.
- libghostty-rs (Rust bindings) at revision `89a9fb1` pins exactly the
  `vt-1.0.2` tag.

Decisions: Rust, GTK 4, libadwaita (ADR 0002); libghostty-vt 1.0.2 as the
engine, with sat's own renderer (ADR 0003); dependency policy (ADR 0004);
testing strategy with Xvfb and a D-Bus automation interface (ADR 0005).

Set up:

- Cargo workspace with `sat-term` (libghostty-vt wrapper, no GTK) and
  `sat` (libadwaita window with a resizable sidebar and an empty terminal
  pane).
- `tools/fetch-deps.sh`: downloads Zig 0.17.1 and the libghostty-vt 1.0.2
  source and deps tarballs once, checks SHA-256, unpacks into
  `~/.cache/sat/`, and creates `deps/` in the checkout with links to the
  pinned versions. The build of libghostty-vt then needs no network (the
  first build of the workspace took about 2 minutes).
- `just check`: format, clippy with warnings as errors, cargo-deny
  (licenses, banned terminal engines, sources), tests.
- Agent definitions in `.claude/agents/`; workflow in `CLAUDE.md`.

Checks: 3 unit tests in `sat-term` (plain text out of the terminal,
malformed bytes, engine version). `sat` starts under Xvfb with a private
D-Bus session.

Review (one reviewer, clean context) found no bugs in the code. Fixed:

- `fetch-deps.sh` was not safe when two worktrees ran it at once (the
  reviewer reproduced false checksum errors and half-unpacked directories
  that later runs accepted), and its shared links let one checkout switch
  the pinned versions of all others. Now: a lock on the cache, unique
  temporary names, a stamp with the archive's sum for each unpacked
  directory, and `deps/` as a directory per checkout. Two concurrent runs
  on a cold cache now give complete trees.
- The review worktree command failed (`main` is checked out already): now
  `--detach`, inside `.claude/worktrees/` (git-ignored).
- M1 works list: libghostty-vt's default scrollback is a byte limit, so
  the item now asks for at least 10,000 lines and the config key is
  `scrollback-lines` (Ghostty's `scrollback-limit` counts bytes). Items
  that the virtual display cannot test are marked as owner checks; the
  survey compares Xvfb with a headless Wayland compositor. New items for
  `TERM`, a clean child environment and `just install`. The plan now
  builds the test harness before the renderer.
- `just run` starts the release binary directly, so that shells do not
  inherit cargo's environment and the test memory limit.
- `vte4` banned in `deny.toml`; simdutf added to the notices (it is
  compiled into libghostty-vt); `indexing_slicing` lint on; agent
  definitions state which docs implementers may edit.
- The owner creates the GitHub repository and pushes; agents do neither.

Next: the M1 survey spikes (renderer throughput, PTY crate, main-thread
I/O), and the owner's confirmation of the M1 works list.
