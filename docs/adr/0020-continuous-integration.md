# ADR 0020: Continuous integration on GitHub Actions

Date: 2026-12-11. Status: accepted.

## Context

The repository becomes public on GitHub (ground rules, "Decisions from the
initial Q&A"), and the owner asked for CI. Until now `just check` ran only
on the development machine, before each commit (CLAUDE.md, "Checks").

Facts that shape the setup:

- sat needs GTK 4.18 and libadwaita 1.7 (ADR 0002). The Ubuntu 24.04
  runners of GitHub have older versions. Debian 13, the development
  platform, has these versions.
- The GUI tests need Xvfb, dbus-daemon, the fixed test fonts
  (`crates/sat/tests/fonts/fonts.conf`), vim (`mouse_vim.rs`, skipped
  without it), `kill`, `tput`, `infocmp` and `desktop-file-validate`.
- The GUI tests wait for the `$` at the end of bash's prompt. For root,
  Debian's `/etc/bash.bashrc` ends the prompt with `#`.
- The link tests start a default handler that GIO double-forks. In a
  container whose PID 1 does not reap orphans, such processes stay as
  zombies.
- `.cargo/run-capped` runs test binaries directly when there is no systemd
  user manager, as in a container.
- `just audit` (security advisories) needs the network and is not part of
  `just check`.

## Decision

Two workflows in `.github/workflows/`:

- **`ci.yml`**: `just check`, for each push to `main`, each pull request,
  and by hand. The job runs on `ubuntu-24.04` in a `debian:trixie`
  container with `--init` (a PID 1 that reaps orphans). As root it
  installs the Debian packages for the build and the tests (with
  recommends, as on a desktop system), creates `/tmp/.X11-unix`, and
  creates the user `ci`. All build and test commands run as `ci`
  (`runuser`). Rust comes from rustup, with the toolchain of
  `rust-toolchain.toml`. Caches: the downloads of `tools/fetch-deps.sh`
  (key: the script's hash), and the cargo registry with the target
  directory without `target/tmp` (key: `rust-toolchain.toml` and
  `Cargo.lock`). `CARGO_INCREMENTAL=0` keeps the cached target directory
  smaller. A newer push to the same branch cancels the running job.
- **`audit.yml`**: `cargo deny check advisories` (the command of
  `just audit`) on the Ubuntu runner, without GTK: weekly, by hand, and
  for pushes and pull requests that change `Cargo.lock`, `deny.toml`,
  `rust-toolchain.toml` or the workflow. A new advisory makes this
  workflow fail, not `ci.yml`.

Pinning, as for the other downloads (ADR 0004):

- Actions are pinned to a commit SHA, with the version in a comment.
  Only GitHub's own actions are used (`actions/checkout`,
  `actions/cache`).
- `tools/install-cargo-deny.sh` installs the pinned cargo-deny release
  (0.20.2, the version on the development machine) after a SHA-256 check.
  Both workflows use it; developers can use it too.
- Workflows get read access to the repository contents only, and
  `actions/checkout` keeps no credentials.

## Consequences

- CI is a second check. It does not replace the local `just check` before
  each commit, and the tests still need no network (ground rules,
  requirement 9); only the setup steps download.
- The GitHub runners have 4 CPUs, the development machine has 20. A test
  that fails only in CI is handled as a failed test (docs/testing.md,
  "Flaky tests"): rerun it, and add it to the known-flaky list only with
  evidence.
- CI runs a subset of the tests (decision of the owner, 2026-12-11): with
  `CI=true`, `just test` skips the tests in the justfile's `ci_skip`. A
  test goes there only when it fails in CI because of timing that the
  test cannot control, with an entry in the known-flaky list and a
  backlog item for its cause. The first one:
  `the_button_opens_the_dialog_with_the_name_selected` (a key typed while
  the edit dialog opens is lost on a slow machine).
- Agents do not push, so they do not see CI results. The owner reports a
  failed CI run with its log.
- The throughput test (ignored) and the owner checks do not run in CI.
- A cache entry does not change after it is saved. When
  `rust-toolchain.toml` or `Cargo.lock` change, the next green run starts
  from the newest older entry and saves a new one; when
  `tools/fetch-deps.sh` changes, it downloads again. Old entries expire
  after 7 days without use.
- Updates: a new cargo-deny version changes `tools/install-cargo-deny.sh`
  (version and sum); a new action version changes the SHA and the comment.
