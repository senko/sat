# ADR 0017: Activity states

Date: 2026-12-08. Status: accepted.

## Context

M3 colours the row of a hidden shell by what happens in it. The owner chose
the signals and four states (ground rules, "Decisions for M3"; works list
in `docs/roadmap.md`). The survey (`docs/m3-survey.md`) lists the signals
and how kitty and iTerm2 order them. This ADR records the rules of the
state machine in `sat-term` (`activity`, no GTK). The GUI wiring is a
separate feature.

## Decision

`Activity` is a pure state machine, one per shell. Every input carries an
`Instant` from the caller, and no function reads a clock, so tests use a
fake clock. Inputs: `on_event` (each `sat_term::Event`), `on_output(bytes,
now)` (O(1), no allocation: it stores one `Instant`), `observe_program(
running, now)` (from `Session::foreground_job().is_some()`) and
`set_visible(visible, now)`. Outputs: `state(now) -> Option<State>` and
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
   (states 1, 3, 4) replaces that mark. State 0 does not.
3. `Done`: a program status record in state done that is not seen; a
   foreground program that ended while hidden (mark).
4. `Working`: a program status record in state working; active progress
   (OSC 9;4 states 1, 3, 4) for up to 15 s after the last report, until
   state 0; output within the last 5 s.

**Marks** (bell, notification, progress error, command done) are set only
while the shell is hidden. Becoming visible clears them and marks all done
and error records as seen. Live states are tracked while visible too, so a
shell that works when hidden shows working at once. The GUI shows states
only for hidden shells.

**Command done.** The observation goes from running to not running while
hidden. It must stay not running for 1 s (`DONE_DEBOUNCE`); the caller
observes again at the deadline, and only an observation at least 1 s after
the end sets the mark. An observation of a running program cancels it and
clears the mark: done means "back at the prompt", so a program that starts
again in the hidden shell replaces it (as a newer program status report
replaces a done record). So a loop of short commands gives no mark. No shell setup
is needed (no OSC 133 injection).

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
- Output keeps a shell working for 5 s, also when a program only redraws.
  The owner chose this ("output means working").
- `Activity` ignores OSC 133 command marks except the prompt start. A
  failed command (exit code) gives no error state in M3.
