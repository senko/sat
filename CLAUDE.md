# sat: instructions for agents

sat is a GNOME terminal written in Rust with GTK 4 and libadwaita. It uses
libghostty-vt for terminal emulation, and has a sidebar with shells grouped
in projects. The owner does not read or write code. Claude designs,
implements and maintains everything.

Before you start work, read:

1. [docs/ground-rules.md](docs/ground-rules.md): the owner's requirements
   and decisions.
2. [docs/product.md](docs/product.md): what sat must do.
3. [docs/architecture.md](docs/architecture.md): crates and data flow.
4. [docs/roadmap.md](docs/roadmap.md) and the latest entry in
   [docs/devlog.md](docs/devlog.md): current state, works lists, next
   steps.
5. [docs/targets.md](docs/targets.md): the use cases that must work.
6. [docs/testing.md](docs/testing.md): test layers and shared tools.
7. The ADRs in [docs/adr/](docs/adr/) that relate to your task.

## Commands

- `just check`: dependencies, format check, clippy (warnings are errors),
  cargo-deny, the desktop file check, all tests. Must pass before every
  commit. The tests run last
  and with `--no-fail-fast`.
- `just fmt`, `just lint`, `just test`, `just deny`: the individual steps.
- `just run`: build the release binary and run it directly (not through
  `cargo run`, whose environment and memory limit the shells would get).
- `just deps`: download (once) the pinned Zig and libghostty-vt sources
  into `~/.cache/sat/` and create `deps/` with links to them, and fetch
  the crates of `Cargo.lock` for all platforms (cargo-deny needs the
  Windows-only ones too). Every new checkout or git worktree needs it
  once; the recipes that build, and `deny`, run it automatically. After
  that, builds and checks need no network.
- Use the rustup toolchain in `~/.cargo/bin`. The justfile sets `PATH`.
- `/tmp` is in memory on the development machine. Temporary files go to
  `tmp/` in the checkout (git-ignored): cargo sets `TMPDIR` to it
  (`.cargo/config.toml`). Agents keep scratch files there or in `out/`,
  not in `/tmp`.
- CI (GitHub Actions, `.github/workflows/`, ADR 0020) runs `just check`
  in a Debian 13 container. It does not replace the local checks. Agents
  do not push and do not see CI results; the owner reports failures. A
  test that needs a new system program: add its package to `ci.yml`.
  CI skips the tests in the justfile's `ci_skip` (timing failures on the
  slow runners; each one is on the known-flaky list).
- Test binaries and `cargo run` run with a memory limit of 8 GB
  (`.cargo/run-capped`; `SAT_MEMORY_MAX` changes it).
- One command per Bash call. Do not chain commands with `&&`.

## Workflow

Work on one feature at a time:

1. Plan the milestone as an ordered list of features in `docs/roadmap.md`.
   For each feature, state its scope: the cases that the target needs. The
   owner confirms the milestone's works list before implementation starts.
2. Implement the feature on top of `main`, with tests. Run the checks
   (see "Checks").
3. Review: one sub-agent with a clean context (type `reviewer`) reviews the
   final diff with the checklist below. Fix what it finds. Review the fixes
   again only if they are large or concern security or performance, and
   then only the fix delta.
4. Commit (see "Commits and docs"). Then start the next feature.

Do not run implementation work in parallel. Parallel sub-agents are allowed
only for read-only work (measurements, research) or for changes in crates
that the plan names as separate.

Findings outside the feature's scope go to the backlog in
`docs/roadmap.md`. Do not fix them in the same task.

"Pause after X" means: finish X completely (review, fixes, checks,
commit), write the devlog entry, then stop.

### Checks

Each commit gets one green run of `just check` on the exact code that it
commits. Do not run the full checks more often than this:

- The implementer of a feature runs the full checks once, at hand-back.
- A fix round runs `just lint` and the tests of the crates that it changed
  (`cargo test -p <crate>`), not the full checks.
- The orchestrator runs the full checks once in `main` on the final code,
  before the commit. When that code is byte-identical to a tree in which
  the full checks passed (compare the patches with `cmp`) and only docs
  changed since, it does not run them again.
- A failed test: run it alone up to 3 times. If it passes and it is on the
  known-flaky list in `docs/testing.md`, the run counts as green. Any other
  failure is a real failure until shown otherwise.
- Do not `cargo clean` before a check: incremental builds are reliable.

### Agents

The main agent (the orchestrator) runs on Opus. It plans, writes small
changes, docs, merges and commits itself, and starts sub-agents only for
work that needs a clean context or much reading.

Sub-agent types (`.claude/agents/`). Always pass a type:

| Type               | Model, effort  | Use |
|--------------------|----------------|-----|
| `implementer-hard` | Opus, high     | Features that the plan marks as hard (for example the renderer). |
| `implementer`      | Sonnet, medium | Other features, fix rounds. |
| `reviewer`         | Sonnet, medium | The review of each feature. |
| `measurer`         | Haiku, low     | Throughput and frame-time runs, screenshots, fixture recordings. |

Rules for sub-agents:

- Use model aliases (`opus`, `sonnet`, `haiku`), never version numbers.
- A task must be small enough to finish in one session. If a sub-agent
  stops (for example at a usage limit) and its transcript is long, a new
  sub-agent continues from the patch and the notes file.
- Worktrees: an implementer starts from the exact base commit that the
  prompt names (`git reset --hard <commit>`), not from `origin/main`.
  Otherwise its patch deletes unpushed work.
- Hand-back patches: `git diff --cached --binary` (without `--binary`,
  binary files such as fixtures cannot be applied). The orchestrator
  applies the patch and checks it before it removes the worktree.
- Docs: implementers may change `docs/architecture.md`, ADRs,
  `docs/testing.md` and code comments when their task changes what these
  describe. They do not edit `docs/ground-rules.md`, `docs/product.md`,
  `docs/roadmap.md`, `docs/targets.md`, `docs/devlog.md` or
  `docs/credits.md`; they propose text for them in the report, and the
  orchestrator writes it.
- Report in at most 30 lines: what changed, results, open issues. Details
  go to a notes file in `tmp/`, which the orchestrator reads only when
  needed.
- Use the shared tools (docs/testing.md): the automation interface, the
  fixture recorder, the hostile-input set, the persistent review worktree.
  Add cases to them; do not write ad-hoc scripts per task.
- Never build a tree with another tree's target directory.
- Stop only the processes that you started, by their PID. Never use
  `pkill` or `killall` with a name pattern: the owner's terminals run on
  the same machine. No polling loops with `pgrep` and `sleep`. At
  hand-back, check for leftover processes.
- GUI programs run only on a virtual display (the test harness in
  `crates/sat/tests/support`, which clears the environment and gives sat
  private XDG directories; not a bare `xvfb-run`,
  whose private bus starts desktop services in the owner's runtime
  directory), never on the owner's
  desktop session.

Review checklist:

- Correctness on the cases of the feature's scope and its works-list
  items.
- Robustness: program output, config files and state files never cause a
  panic; the hostile-input set passes.
- Provenance: no code copied from other projects; sources of ideas are in
  `docs/credits.md`.
- Code quality, tests, docs.

No open-ended fuzzing, no timing hunts beyond the hostile-input set.

### Commits and docs

- The owner approves each commit manually. Make coarse commits: one commit
  for a substantial body of work.
- At every commit, all checks pass and the `sat` binary is usable.
- Experiments that can fail go on a separate branch.
- Run `git commit` in its own Bash call. Do not chain it with other
  commands.
- Commit message: a summary line, then a body that says what changed and
  why, notable decisions, and references to ADRs.
- The owner creates remote repositories and pushes. Agents never create a
  remote repository and never push.

Documentation, in the same commit as the code:

- `docs/architecture.md` when the structure changes.
- A new ADR for each significant decision (see ADR 0001).
- An entry in `docs/devlog.md`.
- `docs/roadmap.md` and `docs/targets.md` when status changes.
- `docs/credits.md` when ideas come from a document or another project.
- `THIRD_PARTY_NOTICES.md` when dependencies change.

Maintenance: at the end of each milestone, review the whole codebase for
duplication, dead code, unclear names and outdated docs, and clean up. Use
at most two `reviewer` sub-agents (read-only, each with a part of the
crates; they read code and do not build, see docs/testing.md "Review
worktree"), make the changes yourself or with one `implementer`, and show
with the tests that behaviour is unchanged.

## Code conventions

- Every crate has `[lints] workspace = true`. The workspace lints are in
  the root `Cargo.toml`.
- No `unsafe` code (the lint forbids it). If it is ever necessary, write an
  ADR first (ADR 0002).
- Program output, config files and the state file must never cause a
  panic. No `unwrap()` outside tests (the lint warns). `expect()` only for
  internal invariants, with a message that states the invariant. No
  unchecked indexing (the `indexing_slicing` lint warns): use `get()`, or
  `#[expect(clippy::indexing_slicing, reason = "...")]` where the index is
  known to be valid.
- Errors: `thiserror` enums in library crates, `anyhow` in the binary.
- Logging: `log` macros. `warn!` for bad input that changes the result
  (for example a config line that sat cannot use), `debug!`/`trace!` for
  details.
- Each module starts with a `//!` comment that states its purpose. When
  code implements a protocol or a spec (VT sequences, XDG directories,
  D-Bus), give the URL.
- Public items have doc comments. Use `pub` only for the crate API,
  otherwise `pub(crate)` (the `unreachable_pub` lint checks this).
- Prefer plain data structures and functions over deep trait hierarchies.
  Keep functions short.
- Unit tests go in the same file (`#[cfg(test)] mod tests`). Integration
  tests go in `crates/<name>/tests/`. Tests never access the network.
- Dependencies: declare versions only in the root
  `[workspace.dependencies]`; crates use `name.workspace = true`. Follow
  ADR 0004.

## Writing style

Docs, comments and commit messages: plain, direct, Simplified Technical
English. Active voice. No filler, no marketing language.
