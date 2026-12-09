# ADR 0017: Activity states

Date: 2026-12-08. Status: accepted.

## Context

M3 colours the row of a hidden shell by what happens in it. The owner chose
the signals and four states (ground rules, "Decisions for M3"; works list
in `docs/roadmap.md`). The survey (`docs/m3-survey.md`) lists the signals
and how kitty and iTerm2 order them. This ADR records the rules of the
state machine in `sat-term` (`activity`, no GTK). For the GUI wiring, see the
addendum.

## Decision

`Activity` is a pure state machine, one per shell. Every input carries an
`Instant` from the caller, and no function reads a clock, so tests use a
fake clock. Inputs: `on_event` (each `sat_term::Event`), `on_output(bytes,
now)` (O(1), no allocation: it stores one `Instant`), `observe_program(
running, now)` (from `Session::program_running()`) and
`set_visible(visible)`. Outputs: `state(now) -> Option<State>` and
`next_deadline(now) -> Option<Instant>`. The GUI sets one timer from the
deadline, and at a due "done" check it observes the program again. The
caller also observes the program after output (visible or not) and just
before it hides a shell, so that a program that ended while the shell was
visible does not count as ended while hidden.

**States**, in priority order; the first that applies is the state:

1. `NeedsYou`: a bell or a notification (OSC 9, OSC 777) that arrived
   while hidden (mark); a program status record in state blocked (live).
2. `Error`: a program status record in state error that is not seen; OSC
   9;4 state 2 that arrived while hidden (mark). An active progress report
   (states 1, 3, 4) replaces that mark. State 0 does not. A command end
   with a non-zero exit code (OSC 133;D) that arrived while hidden (mark;
   see "Exit codes" below).
3. `Done`: a program status record in state done that is not seen; a
   foreground program that ended while hidden (mark).
4. `Working`: a program status record in state working; active progress
   (OSC 9;4 states 1, 3, 4) for up to 15 s after the last report, until
   state 0; output that arrived while hidden, within the last 5 s.

**Marks** (bell, notification, progress error, failed command, command
done) are set only while the shell is hidden. Becoming visible clears them
and the output time, and marks all done and error records as seen. Live
states are tracked while visible too, so a shell that works when hidden
shows working at once. The GUI shows states only for hidden shells.

**Output** counts only while the shell is hidden (owner check, 2026-12-09).
Before, output while visible counted too: the echo of a command that the
user typed just before switching away (`sleep 10`, Enter, switch) showed
working for up to 5 s, though the command printed nothing.

**Exit codes** (owner decision, 2026-12-09). sat does not change the
shell's setup. The owner can add one line to `~/.bashrc` (docs/config.md,
"Failed commands in hidden shells") that sends `OSC 133 ; D ; <exit code>`
at each prompt. A non-zero code that arrives while hidden sets the failed
command mark; code 0 and a report without a code set nothing. A program
that starts later does not clear the mark (unlike command done): prompt
hooks of other tools can start programs after the report, so the mark
stays until the shell is shown. Without the line, a failed command shows
done.

**Command done.** The observation goes from running to not running while
hidden. It must stay not running for 1 s (`DONE_DEBOUNCE`); the caller
observes again at the deadline, and only an observation at least 1 s after
the end sets the mark. An observation of a running program cancels it and
clears the mark: done means "back at the prompt", so a program that starts
again in the hidden shell replaces it (as a newer program status report
replaces a done record). So a loop of short commands gives no mark. No
shell setup is needed (no OSC 133 injection; exit codes need the optional
line above).

**Program status records** follow the spec
(<https://www.superlogical.com/rex/docs/build/program-status>, the header
of libghostty-vt):

- A report replaces its record. An idle report removes it (idle shows
  nothing).
- A clear removes the record and every record beneath it (`a` removes `a`
  and `a/b`, not `ab`); an empty id removes all.
- At most 256 records (`MAX_RECORDS`; the spec requires at least 64). A new
  record at the limit evicts the one that was updated longest ago, records
  without a live state (working, blocked) first, so that a flood of done
  reports does not push out a blocked one.
- Working and blocked records are removed when the foreground program ends
  (the observation goes from running to not running, at once, without the
  debounce) and at a semantic prompt start (OSC 133 A). A full reset (RIS)
  removes all records and the progress report; libghostty-vt sends a clear
  report before the reset event, and `Activity` also clears on the reset.
- Done and error records are seen when they arrive while visible, or when
  the shell becomes visible. A seen record stays (it counts for the limit)
  but shows nothing.

**Constants:** `OUTPUT_WINDOW` 5 s, `PROGRESS_TIMEOUT` 15 s (Ghostty and
iTerm2 use 15 s), `DONE_DEBOUNCE` 1 s, `MAX_RECORDS` 256.

**Deadline.** The earliest of: output time plus 5 s, progress time plus
15 s (each only while it is still active), and the pending done check
(`now` when it is already due).

**Screen.** `Screen` registers the program status, semantic prompt and
reset callbacks. Registering the program status callback makes
libghostty-vt answer `OSC 7501 ; ?`; its reply goes into the reply queue
before the reply to a DA1 query that follows in the same input (tested
with real bytes and with a real child). The event copies state, kind,
percentage and id; app, title and message are copied capped at 256 bytes
(the id too) and are not shown in M3. libghostty-vt already limits them
(id 128, app 32 bytes) and checks base64, UTF-8 and control characters.

## Consequences

- The rules are testable without GTK or a clock.
- A program that stops without a clear leaves a done or error record until
  the user shows the shell; this is the spec's rule.
- Output in a hidden shell keeps it working for 5 s, also when a program
  only redraws. The owner chose this ("output means working").
- `Activity` uses two OSC 133 marks: the prompt start and the command end
  with its exit code. A failed command gives the error state only with the
  `~/.bashrc` line.
- `Screen` keeps at most 1024 events between two `take_events` calls;
  later events are dropped (one debug log line per drain). A flood of
  events (for example thousands of status reports in one read) can lose
  the last ones; see the roadmap backlog.

## Addendum: GUI (M3 feature 2)

**Wiring** (`crates/sat/src/terminal.rs`). Each `Terminal` owns an
`Activity`. It feeds it: each event in `after_output`; `on_output(bytes,
Instant::now())` for each read with bytes (not for `FeedOutput` of the
automation interface, which feeds the screen only); an observation after
each read and just before every visibility change. The observation is
`Session::program_running()`: one `tcgetpgrp` compared with the shell's PID,
no `/proc` read, so it is cheap in a flood (`foreground_job` shares the
check). After each of these inputs the terminal computes the displayed
state (none while the shell is visible) and the deadline. One glib timeout
per shell serves the deadline: none without a deadline and none while the
shell is visible; an existing earlier timer is kept (it observes and
re-arms when it fires), so a flood does not create a source per read. The
callback holds a weak reference (ADR 0014); the timer goes when the shell
ends and when the terminal drops. `Callbacks::activity_changed` runs only
when the displayed state changed.

**Visibility.** `App::show_shell` calls `Terminal::set_visible(false)` on
the shell that leaves and `set_visible(true)` on the new one, before the
stack switches; `Terminal::set_visible` observes the program before every
change, in both directions. A new
terminal starts hidden for `Activity`; `show_shell` shows it at once.

**Display.** A shell row has a dot before the title, one CSS class
(`activity-needs-you`, `activity-error`, `activity-done`,
`activity-working`) and a tooltip and accessible
description with "Needs you", "Error", "Done" or "Working". Colors, from
libadwaita 1.7 CSS variables: error `--error-color`, done `--success-color`
(both derived from the style, so they follow light and dark), needs you
`--orange-3` and working `--blue-3` (palette colors, the same in both
styles; libadwaita has no orange state color, `--warning-color` is amber
and turns brown in the light style, and `--accent-color` follows the
user's accent). The automation method `ShellActivity(id)` returns what the
row shows (ADR 0009). The dot (8 px) and the space after it (4 px) are
the indent of the title under its project; without a state the dot is
transparent, so the title does not move when the dot appears and a row
with a dot looks like a bulleted list item (owner check, 2026-12-09).

**Focus reports.** Tests show that they hold without a change: a hidden
shell that enabled mode 1004 gets `CSI O` when another shell is shown and
`CSI I` when it is shown and focused again, and the visible shell gets
them when the window loses and gains the X focus. A switch with the
keyboard focus in the sidebar reports nothing to a shell that did not have
the focus.

**No desktop notifications.** Notifications only feed the state.

**Known risk.** A program that redraws on a focus-out report makes a
just-hidden shell show working for 5 s (its output). Any program that
echoes the report does so (`cat -vT` in the tests); bash at the prompt does
not.
