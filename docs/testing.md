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
  windows on the owner's session, from any terminal. (The display backend,
  Xvfb or a headless Wayland compositor, is decided in the M1 survey.)
- GUI tests use a fixed set of fonts (their own fontconfig file) and an
  explicit sat config, so that screenshots do not depend on the fonts and
  settings of the machine.
- The owner confirms each new golden screenshot once. After that, a change
  in the image fails the test.

## Hostile inputs

Program output, config files and the saved state file are untrusted input:
they must never cause a panic. The hostile-input set (from M1,
`fixtures/hostile/`) holds malformed byte streams, config files and state
files. Each feature that reads such input adds cases to it.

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
