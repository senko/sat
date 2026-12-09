# PTY fixtures

Recordings of program output (`NAME.bin`) with `NAME.bin.meta` (`key = value`
lines: cols, rows, term, command, date). Made by `sat-record`
(docs/testing.md, "Fixture recorder"). A scripted recording also has
`NAME.bin.timing` (`ms bytes` per read) and `NAME.bin.steps`.
`crates/sat-term/tests/replay.rs` reads `.timing` and `.meta` (not `.steps`).
`sat-record --scrub` leaves the text of `.steps` as written (the script's
own `expect` and `send` text) and only replaces absolute paths; the manual
search (below) covers it.

- `ls-color.bin`: `ls --color=always -lgo` in a directory with fixed files.
- `claude-code-trust.bin`: Claude Code 2.1.340 (model haiku, 100x30, TERM
  xterm-ghostty): the folder-trust prompt (OSC 7501 `blocked`,
  `kind=permission`), the answer, one turn (`working`, `done`) and the OSC
  777 idle notification. Used by `crates/sat-term/tests/replay.rs`.
  How it was made: the owner's Claude Code 2.1.340 (`--model haiku`) ran in
  a scratch directory under `sat-record --script`. The executed steps are
  in `claude-code-trust.bin.steps`. The next scripted step (wait for a tool
  permission prompt) timed out: the owner's Claude Code ran the read-only
  command without asking. `sat-record` then ended Claude Code, so the
  recording stops there; it runs to 75.5 s (the idle notification). The
  `.meta` was completed by hand (program, model, source). The recording
  was scrubbed with `sat-record --scrub` (all printed text, titles,
  notification texts and messages became filler of the same length; only
  control sequences and timing remain; the `.steps` file lost its absolute
  paths). Do not add a raw recording of a real session here: scrub it
  first, then search the result for the login name, the full name, the
  home directory, the host name, e-mail addresses and organisation names.
