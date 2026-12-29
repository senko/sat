# ADR 0013: Projects model and saved state

Date: 2026-12-08. Status: accepted.

## Context

M2 adds projects and many shells (product requirements 2 to 5 and 9). The
sidebar needs a model that the GTK code and the automation interface share,
and the projects must survive a restart. Requirement 5 says that moving
shells between projects must be easy to add later. The survey
([m2-survey.md](../m2-survey.md), sections 2 and 6) built a spike of both;
this ADR records the decisions. The code is in `sat-core` (ADR 0012): the
model and the state file need no GTK, so their tests run without a display.

## Decision

**Model** (`sat_core::model`).

- A project has a stable `u64` ID (saved), a name, a start directory (a
  `String`) and its shells as an ordered `Vec` of shell IDs. Projects are
  an ordered `Vec`. A shell has a runtime `u64` ID (not saved; unique in
  one run). A shell belongs to exactly one project.
- IDs come from counters in the model. They are not reused in a run. After
  loading, the project counter starts above the highest loaded ID; if that
  ID is `u64::MAX`, the model uses the lowest free ID.
- The model reads no environment. The caller passes the defaults for a new
  project (the name "New Project", the home directory). A name that is
  empty after cleaning becomes "New Project".
- Operations: add, rename, set the directory and remove a project (remove
  is refused while the project has shells); add a shell at the end of a
  project, remove a shell. Rename and set-directory check their input with
  `sat_core::text` and refuse an empty name, or an empty, too long or
  NUL-containing directory. Whether a directory exists is the caller's
  question.
- **Move.** One operation for shells, `move_shell(shell, project, index)`,
  and one for projects, `move_project(project, index)`. The index counts
  after the removal of the item. A move to another project needs no model
  change; only `plan_drop` refuses it now. `Move` is a plain value that
  the GTK drop handler and the automation interface apply.
- Pure functions for the GUI: `rows()` (each project header, then its
  shells), `plan_drop(dragged, target row, half)` (a shell stays in its
  project; a shell dropped on its project's header goes first; a project
  goes before the target project for the upper half of the header, after
  it everywhere else; a drop that changes nothing or is not allowed gives
  `None`), `shell_after_removal` (next shell in the project, else the
  previous one, else the nearest shell of another project: the first one
  below, else the last one above, else none), `adjacent_shell` (previous
  or next in sidebar order across projects, with wrap-around) and
  `plan_shift` (one place up or down within the project).
- The model has no GTK types and no widgets. The GUI keeps a map from IDs
  to widgets.

**Text rules** (`sat_core::text`). One character filter for terminal
titles, input method text and project names: it removes control
characters, bidi controls, other invisible format characters and line and
paragraph separators (the filter that `sat` had in `terminal.rs`). Names:
filtered, trimmed, at most 200 characters.

**Saved state** (`sat_core::state`).

- File: `$XDG_STATE_HOME/sat/state.json`, else
  `~/.local/state/sat/state.json` (a relative or empty `XDG_STATE_HOME` is
  ignored). Format:
  `{"version":1,"projects":[{"id":1,"name":"sat","dir":"/home/u/sat"}]}`,
  pretty-printed. The projects are in sidebar order. Shells are not saved.
- Read: at most 1 MiB, a regular file only (a FIFO would block the start).
  The parser (serde_json) limits the nesting depth. The version must be 1.
  At most 1000 projects (more are dropped). A duplicate ID drops the later
  entry. Unknown fields are ignored, so a later version can add fields.
  Names are cleaned with the text rules; an empty name becomes "New
  Project". A directory that is empty, too long (4096 characters) or has a
  NUL becomes the empty string (the GUI uses `$HOME` for a directory that
  does not exist). Each repair or drop is a `warn!`.
- A file that cannot be used (too large, not a regular file, not JSON, a
  wrong type, a missing field, another version, an ID that is not a `u64`)
  is renamed to `state.json.bad`, replacing an older one, with a `warn!`.
  When that name cannot be used (for example it is a directory), the
  loader tries `state.json.bad.1` to `.bad.9`. The result is then the same
  as for the first run. If no rename works, the bad file stays where it
  is (`Recovered { backup: None }`), and the caller does not save in that
  run, so that the file is not replaced.
- **First run and recovery.** The loader (not the model) creates the one
  project "New Project" with ID 1 and the directory that the caller
  passes; the model stays a plain container. The loader reports where the
  projects came from (`Origin::{FirstRun, Loaded, Recovered}`) so that the
  caller can log it. A valid file with an empty project list stays empty:
  the user may have deleted all projects.
- Write: temporary file `state.json.tmp` in the same directory (a stale
  one is removed first, so the new one gets mode 0600), write, fsync,
  rename over `state.json`, fsync of the directory. The directory is
  created with mode 0700, as the XDG specification asks. A failed write removes the temporary file. The
  caller saves after each change (about 100 bytes per project).
- The directory is a `String`. serde refuses a `PathBuf` that is not
  UTF-8, so one such path would make the whole save fail. The edit dialog
  must refuse a path that is not UTF-8.

**Dependencies:** `serde` (with `derive`) and `serde_json`, declared in the
root `[workspace.dependencies]`, used by `sat-core` only. Reasons from the
survey: a hand-written format needs its own escaping for names and paths
(tabs, newlines, quotes), its own parser and its own hostile-input surface
(about 150 lines); JSON is readable for the owner; serde_json limits the
nesting depth and reports every error as a value. `cargo deny` passes.
New crates: serde, serde_core, serde_derive, serde_json, itoa, memchr,
zmij (all permissive licenses; proc-macro2, quote and syn were already in
the tree). `THIRD_PARTY_NOTICES.md` lists them (ADR 0004).

## Consequences

- Moving shells between projects (requirement 5, later) changes `plan_drop`
  only.
- Saved shells (a later feature) would add a field; old files stay valid
  because unknown fields are ignored and missing optional ones can default.
  A change that old code cannot read raises the version.
- A newer sat's file read by an older sat is renamed to `.bad`: the owner
  keeps one version.
- Directories that are not UTF-8 cannot be saved as a project directory.
- The hostile state files are in `fixtures/hostile/state/` (see
  [testing.md](../testing.md)).

## Addendum (2026-12-29): project command (M10)

- `Project` and `SavedProject` have a `command` (a `String`, empty for
  none). In the file it is the optional field `"command"`; it is not
  written when it is empty, so a file without commands is the same as
  before. The version stays 1. An older sat ignores the field and drops
  it at its next save.
- `text::clean_command` trims the command and refuses control characters,
  bidi controls and other invisible characters, and more than 4096
  characters. It does not remove them silently, as for names: the text
  that runs must be the text that the user sees. The loader clears an
  unusable command with a warning; the project stays and runs the shell.
  A `command` that is not a string makes the file unusable, as for the
  other fields.
