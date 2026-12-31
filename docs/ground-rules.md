# Ground rules

These are the project owner's requirements. They apply to all work in this
repository. Read them before you start work. The product requirements
(what sat must do) are in [product.md](product.md).

## Roles

- The owner does not read or write code. The owner chooses the targets,
  confirms what "works" means for each target (the works list), makes
  scope and license decisions, approves each commit, and checks the result
  at the end of each milestone.
- Claude (the AI agent) designs the architecture and writes and maintains
  all code, tests and docs. One orchestrator session plans, merges, writes
  docs and commits. Typed sub-agents do the larger work (CLAUDE.md,
  "Agents").
- Do not depend on manual checks by the owner between milestones. Check
  everything else automatically.

## Requirements

1. **Technology.** Rust, GTK 4 and libadwaita
   ([ADR 0002](adr/0002-language-and-toolkit.md)). Other libraries are
   allowed if they follow the dependency policy
   ([ADR 0004](adr/0004-dependency-policy.md)).
2. **Code quality.** The code must stay maintainable. Use tests, linters
   (warnings fail the build) and other automated tools. Refactor when
   necessary.
3. **Goal.** A terminal that the owner uses every day. The targets (real use
   cases) are the goal. Conformance suites (for example vttest) are tools,
   not goals.
4. **Scope boundary.** Terminal emulation (VT parsing, screen and scrollback
   state, key and mouse encoding) comes from libghostty-vt
   ([ADR 0003](adr/0003-terminal-engine.md)). Do not use other terminal
   emulation libraries (VTE, alacritty_terminal, wezterm-term, vt100 and
   similar); `deny.toml` bans them. General-purpose libraries (GTK, Pango,
   serde and similar) are allowed. This repository builds the rest: PTY and
   process handling, rendering, input handling, the UI, the config file and
   the saved state.
5. **License.** sat is MIT-licensed. Every dependency must be compatible
   ([ADR 0004](adr/0004-dependency-policy.md)). Each exception gets its own
   ADR and is a one-off, not a precedent.
6. **Inspiration.** You may read other code (for example Ghostty) for
   ideas. Do not copy it. Respect its license. Record every source of ideas
   in [credits.md](credits.md). No clean-room process.
7. **Documentation.** Keep a detailed record in the repository: ADRs,
   plans, devlog, detailed commit messages.
8. **Maintenance.** At the end of each milestone, review the codebase for
   duplication, dead code, unclear names and outdated docs, and clean up.
9. **Tests.** A reliable automated test suite is mandatory. It runs locally
   and needs no network and no third-party services.
10. **Fixtures.** Record real inputs (PTY byte streams of real programs)
    once and test against the local copies, never against live programs or
    services.
11. **Targets.** The owner keeps the list of targets in
    [targets.md](targets.md). Only the named use case must work, not
    everything around it.
12. **Reference.** There is no reference implementation to compare with
    automatically. Use golden outputs (screen text, screenshots) that the
    owner confirmed, and the owner's confirmed works lists. Ghostty (on the
    development machine) may serve as a visual reference in measurements.
13. **Automation API.** sat runs under a virtual display and can be driven
    remotely (D-Bus), so that tests can control it. What the tests cannot
    check becomes an owner check in the works list.
14. **Platform.** Linux, GNOME, Wayland only. Keep the crates that do not
    need GTK (terminal sessions, model, config) free of GTK, so that their
    tests run without a display.
15. **Review.** Before each commit, a sub-agent with a clean context
    reviews the diff.
16. **Decision log.** Later decisions of the owner go into this file as
    dated sections. The reasons go into ADRs.

## Decisions from the initial Q&A (2026-12-07)

- Name `sat`. Application ID `net.senko.Sat`. Binary `sat`. Config file
  `~/.config/sat/config`.
- Hosting: public GitHub repository `github.com/senko/sat`. The owner
  creates it and pushes. Agents do not create remote repositories and do
  not push.
- Commits: the owner approves each commit manually. Make coarse commits:
  one commit for a substantial body of work. At each commit, all checks
  pass and the binary is usable. Experiments that can fail go on a separate
  branch.
- Terminal engine: libghostty-vt 1.0.x, not the full libghostty, because
  upstream libghostty has no Linux embedding
  ([ADR 0003](adr/0003-terminal-engine.md)).
- Restore on start: projects come back in their saved order, without
  shells. Shells are not restored.
- When a shell exits, its tab closes. A project without shells stays in
  the sidebar.
- The project edit dialog can delete a project, after a confirmation, and
  only when the project has no open shells.
- A shell tab shows the terminal title that the shell or program sets.
- Scrolling by page: Shift+PgUp and Shift+PgDn. Plain PgUp and PgDn always
  go to the program.
- Moving shells between projects is not required now. The data model must
  not make it hard to add later.

## Decisions from 2026-12-08

- The M1 works list is confirmed (docs/roadmap.md).
- Behaviour that needs the real Wayland and GPU path (GPU frame times,
  fractional scaling, input methods) is an owner check at the end of a
  milestone. No system changes for testing
  ([ADR 0008](adr/0008-gui-test-backend.md)).
- Throughput limits for the 100 MB corpus: at most 3.0 s and no frame gap
  over 150 ms under Xvfb (automated); at most 2.0 s and Ctrl+C within
  0.5 s on the owner's desktop (owner check).
- Font size keys change only the terminal that has focus; the font size
  in the config file stays the default for new terminals, and Ctrl+0
  returns to it.
- A selection is cleared when the user types (input to the program) and
  when output changes the selected cells. It stays after a copy and when
  output goes elsewhere.
- M1 is accepted (T1 done).

## Decisions for M2 (2026-12-08)

- Keys for shells (as GNOME Terminal): Ctrl+Shift+T opens a new shell in
  the current project, Ctrl+Shift+W closes the current shell,
  Ctrl+PgUp and Ctrl+PgDn go to the previous and next shell (across
  projects), Ctrl+Shift+PgUp and Ctrl+Shift+PgDn move the current shell
  up and down.
- Closing a shell: sat closes it at once when only the shell runs in it,
  and asks for confirmation when another program is in the foreground.
- Start: sat never opens a shell at start. On the first run (no saved
  state) the sidebar has one empty project "New Project".
- Closing the window (or Ctrl+Shift+Q, as GNOME Terminal; plain Ctrl+Q
  goes to the program): sat asks for confirmation whenever at least one
  shell is open.
- The M2 works list is confirmed (docs/roadmap.md).
- M2 is accepted (T2 done). The owner kept two choices of the
  implementation: the quit key is Ctrl+Shift+Q, and the edit dialog
  saves a project whose stored directory no longer exists when the
  directory field is unchanged (works item 5 asked for an existing
  directory; ADR 0016).

## Decisions for M3 (2026-12-08)

- Activity colours come from general terminal signals (bell, output,
  progress reports, notifications and similar), mapped to a few states.
  sat does not map one program's behaviour (Claude Code) one to one. The
  owner chooses the supported signals and states after the survey.
- After the survey ([m3-survey.md](m3-survey.md)), the owner chose:
  - Four states, in this priority order: needs you (bell, notification,
    a program that reports it is blocked), error, done, working. As in
    kitty and iTerm2.
  - Output means working: a shell that printed output in the last few
    seconds is working. No separate mark for unseen output.
  - A command that ends in a hidden shell (the shell is back in the
    foreground) is done, without shell setup (no OSC 133 injection).
  - sat never shows desktop notifications.
- The M3 works list is confirmed (docs/roadmap.md).
- An agent records the Claude Code fixture: it runs the owner's installed
  Claude Code once with the owner's login, in a scratch directory under
  `tmp/`, with a few short prompts.
- (2026-12-09) The owner's Claude Code runs in auto mode, so the runs
  showed no tool permission prompt. The fixture is the run with the
  folder-trust prompt (blocked, then working, then done, then the idle
  notification); tool permission prompts are part of the owner check.
- (2026-12-09) Recordings of other programs go into the public
  repository as control sequences and timing only: all printed text,
  titles, notification texts and messages are replaced with filler of the
  same length.
- (2026-12-09, owner check) The activity dot is in the indent of the shell
  rows: the title does not move when the dot appears, and a row with a
  dot looks like a bulleted list item under its project.
- (2026-12-09, owner check) Only output that arrives while the shell is
  hidden means working. Before, the echo of a command typed just before
  switching away showed working for a few seconds.
- (2026-12-09, owner check) A failed command shows error (red) when bash
  reports its exit code. sat still does not change the shell's setup: the
  owner adds one line to `~/.bashrc` (docs/config.md). Without the line, a
  failed command shows done.
- M3 is accepted (T3 done, 2026-12-09).

## Decisions for M4 (2026-12-09)

- vim, less and htop already work in sat. T4 now covers only the part
  that is missing: programs that ask for the mouse get it (targets.md).
- After the survey ([m4-survey.md](m4-survey.md)), the owner chose:
  - Claude Code gets the mouse like any other program. Shift gives sat's
    own selection; Claude Code's `CLAUDE_CODE_DISABLE_MOUSE=1` gives the
    old behaviour. No sat setting to ignore mouse requests.
  - The click that brings the focus to the terminal only focuses; the
    program does not get it.
  - When the program in the foreground ends and the shell is back at its
    prompt, sat switches mouse reporting off.
- The M4 works list is confirmed (docs/roadmap.md).
- M4 is accepted (T4 done, 2026-12-09).

## Decisions for M5 (2026-12-09)

- T5, clickable links (targets.md). The default opener is the GNOME
  default application; a command in the config file with `%s` for the
  link (the owner's example: `firefox --private-window %s`) replaces it.
  The owner also wants to copy a link instead of opening it, to open it
  in a specific browser window or profile by hand.
- After the survey ([m5-survey.md](m5-survey.md)), the owner chose:
  - Copy: a right-click menu on a link with "Open Link" and "Copy Link".
  - While a program has the mouse, Ctrl+click goes to the program (as
    other terminals; Claude Code opens links itself); Shift+Ctrl+click
    and Shift+right-click are sat's.
  - sat opens web, mail and local-file links only; other schemes and
    `file://` links to other hosts can be copied, not opened.
  - Links are underlined, with a hand pointer and the target as a
    tooltip, only while Ctrl is held.
- (2026-12-10) The M5 works list is confirmed (docs/roadmap.md).
- M5 is accepted (T5 done, 2026-12-10).

## Decisions for M6 (2026-12-10)

- T6, small improvements (targets.md), as the owner asked:
  - A new project opens its edit dialog at once. Its first shell opens
    when the dialog closes, in the directory that the dialog saved;
    Cancel keeps "New Project" in the home directory, Delete removes the
    new project.
  - After a copy to the clipboard, a notification at the bottom center
    of the terminal pane says "N characters copied" for about 2 seconds.
    It also shows for OSC 52 writes of programs, also from a hidden
    shell, but not for the PRIMARY selection.
  - An example config file, `docs/config.example`, lists every key and
    its default; every key line is a comment.
- The M6 works list is confirmed (docs/roadmap.md).
- M6 is accepted (T6 done, 2026-12-11).

## Decisions for M7 (2026-12-12)

- T7, selection autoscroll (targets.md): a selection drag at or past the
  top or bottom edge of the terminal scrolls the view, as in other
  terminals.
- Speed: fixed, one row every 15 ms (about 65 rows per second), as in
  Ghostty. The speed does not depend on the distance past the edge.
- The M7 works list is confirmed (docs/roadmap.md).
- M7 is accepted (T7 done, 2026-12-13).

## Decisions for M8 (2026-12-13)

- T8, project palette (targets.md): a key opens a palette to open a new
  shell in any project. The owner chose a palette over number keys per
  project (Alt+1…9 or Ctrl+Shift+1…9 with hints).
- Ctrl+Shift+O opens the palette. Ctrl+Shift+P stays free for a command
  palette later (as in Ghostty).
- The palette lists all projects (no limit; the list scrolls), in sidebar
  order. The first row is selected; Enter opens a new shell in the
  selected project.
- Search: the typed text matches the start of the project name. Prefix
  search is enough (no fuzzy search).
- No "New Project" entry in the palette; the sidebar button stays the way
  to create a project.
- The new shell gets the keyboard focus at once.
- The M8 works list is confirmed (docs/roadmap.md).
- M8 is accepted (T8 done, 2026-12-13).

## Decisions for M9 (2026-12-20)

- T9, inline images (targets.md): the kitty graphics protocol, so that
  pi and other clients show images in the window.
- After the survey ([m9-survey.md](m9-survey.md)), the owner chose:
  - Storage limit: 32 MB of decoded images per screen by default, with
    the config key `image-storage-limit` (Ghostty's name).
  - Media: only data in the stream. The owner first chose the stream and
    temporary files, as Ghostty; the survey then found that a temporary
    file that is a FIFO freezes the whole window, and the owner chose the
    stream only. Temporary files are in the backlog.
  - Animation is part of M9.
  - Tests use byte streams made with pi's own image encoder; no recording
    of a real pi session. Real pi is an owner check.
- The M9 works list is confirmed (docs/roadmap.md).
- M9 is accepted (T9 done, 2026-12-21).

## Decisions for M10 (2026-12-29)

- T10, project command (targets.md): a project can have a command that
  runs instead of the default shell. Empty (the default) means the
  behaviour of today. The command can be any program, not only `ssh`. sat
  may run it through the user's shell.
- When a command ends in less than 5 seconds, a dialog says "The process
  ... ended in ... with exit code ...", with the command on a line of its
  own. (The owner chose this over a tab that stays open after a failure.)
- Closing a tab while its command runs always asks first.
- No way to open a plain shell in a project that has a command.
- The M10 works list is confirmed (docs/roadmap.md).
- M10 is accepted (T10 done, 2026-12-31).
