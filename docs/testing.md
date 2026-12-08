# Testing

How sat is tested, and the shared tools that agents use. The strategy is
in [ADR 0005](adr/0005-testing-strategy.md).

## Commands

- `just check`: dependencies, format check, clippy (warnings are errors),
  cargo-deny, all tests. Must pass before each commit.
- `just test`: all tests (`cargo test --workspace --no-fail-fast`).
- `cargo test -p <crate>`: the tests of one crate (fix rounds).
- `just deps`: download (once) and link the pinned build inputs. The
  recipes that build (`lint`, `test`, `build`, `run`, `check`) run it
  first.

Test binaries run with a memory limit of 8 GB (`.cargo/run-capped`, a
systemd scope; `SAT_MEMORY_MAX` changes it). Temporary files go to `tmp/`
in the checkout (cargo sets `TMPDIR`), because `/tmp` is in memory on the
development machine.

## Test layers

| Layer | Where | Needs a display |
|-------|-------|-----------------|
| Unit tests | `#[cfg(test)] mod tests` in each module | no |
| Terminal tests: recorded PTY streams fed into `sat-term`, checked by screen text and events | `crates/sat-term/tests/` | no |
| Session tests: a real `bash --norc --noprofile` on a PTY, with a fixed environment | `crates/sat-term/tests/` | no |
| GUI tests: sat under a virtual display with a private D-Bus session, driven through the automation interface | `crates/sat/tests/` (from M1) | virtual |
| Golden screenshots: rendered with GTK's software renderer, compared with tolerance | `crates/sat/tests/` (from M1) | virtual |

Rules:

- No network in tests. No live programs or services that need the network
  (for example Claude Code): record their output once as a fixture
  (`fixtures/pty/`), then replay it.
- Shells in tests run with a fixed environment (`HOME` in `tmp/`,
  `bash --norc --noprofile`, fixed `PS1`), so that the output does not
  depend on the owner's configuration.
- The GUI test harness starts its own virtual display server and D-Bus
  session, and clears `DISPLAY`, `WAYLAND_DISPLAY` and
  `DBUS_SESSION_BUS_ADDRESS` for sat. `cargo test` therefore never opens
  windows on the owner's session, from any terminal. The display server
  is Xvfb; behaviour that needs Wayland or the GPU is an owner check
  ([ADR 0008](adr/0008-gui-test-backend.md)).
- GUI tests use a fixed set of fonts (their own fontconfig file) and an
  explicit sat config, so that screenshots do not depend on the fonts and
  settings of the machine.
- The owner confirms each new golden screenshot once. After that, a change
  in the image fails the test.

## Fixture recorder

`sat-record` runs a non-interactive command on a PTY with sat's child
environment and records every output byte:

```sh
cargo run -p sat-term --bin sat-record -- --cols 80 --rows 24 \
    --out fixtures/pty/NAME.bin [--term T] [--cwd DIR] [--timeout S] -- CMD ARGS
```

It writes `NAME.bin` (raw bytes) and `NAME.bin.meta` (cols, rows, term,
command, exit status, date). A failing command still gives both files,
and `sat-record` then exits with status 1. On timeout it removes
`NAME.bin`. For deterministic output, unset `LS_COLORS` and similar
variables, and use files with fixed times. Interactive recording (Claude
Code) comes in M3.

## Hostile inputs

Program output, config files and the saved state file are untrusted input:
they must never cause a panic. The hostile-input set (`fixtures/hostile/`)
holds malformed inputs; each feature that reads such input adds cases.

- `fixtures/hostile/pty/*.bin` (see its README):
  `crates/sat-term/tests/terminal.rs` feeds each file to a fresh `Screen`,
  whole and in small chunks, then checks text, events and a resize.
- Seeded random streams in the same test: `SAT_RANDOM_STREAMS` streams
  (default 20) of `SAT_RANDOM_STREAM_BYTES` bytes (default 262144). The M1
  exit test runs 1000 × 1048576.

## GUI tests

`crates/sat/tests/gui.rs`, with the harness in
`crates/sat/tests/support/mod.rs`. Each test starts its own `Xvfb`
(`-displayfd`), its own `dbus-daemon --session`, and sat with
`--automation` and a cleared environment (private `HOME` and XDG
directories, `GDK_BACKEND=x11`, `GSK_RENDERER=cairo`,
`GSETTINGS_BACKEND=memory`, `SHELL=/bin/bash`). A guard stops the three
processes by PID when the test ends, also on a panic. Waits use the
server-side `WaitForText`, pipes with a deadline, and a pidfd for process
exit; no sleeps. The tests need `Xvfb` and `dbus-daemon`.

Debian's `/etc/bash.bashrc` sets its own `PS1`, so tests do not depend on
the prompt text beyond `$`.

## Session tests

`crates/sat-term/tests/session.rs` runs `bash --norc --noprofile` with an
explicit environment. The tests need `bash`, `sh` and `tput` (ncurses) on
`PATH`. Each test waits with `poll` and a 30 s deadline (no
sleeps), ends with exit, EOF and reap, and checks that the process is
gone.

## Flaky tests

A test that fails: run it alone up to 3 times. If it passes and it is in
the list below, the run counts as green. Any other failure is a real
failure until shown otherwise.

Known flaky tests: none yet.

## Review worktree

The `reviewer` agent builds and runs in a persistent git worktree at
`.claude/worktrees/review` (git-ignored), with its own target directory.
Create it once from the main checkout:

```sh
git worktree add --detach .claude/worktrees/review
```

(`--detach`, because `main` is checked out in the main checkout already.)
Before each review: `git -C .claude/worktrees/review checkout --detach
<base commit>`, then `git reset --hard` and `git clean -fd` there (this
keeps the ignored `target/`), then `just deps` and apply the diff. After
the review, restore the clean state the same way.

Only one review runs in this worktree at a time. The reviewers of the
maintenance pass read code only and do not build.

## Processes

Agents stop only the processes that they started, by PID. Never use
`pkill` or `killall` with a name pattern: the owner's terminals (including
Ghostty and other sat instances) run on the same machine. No polling loops
with `pgrep` and `sleep`. At hand-back, check for leftover processes.
