# M3 survey: activity signals

Date: 2026-12-08. Question: which general terminal signals can colour the
sidebar row of a shell, and which few states they map to (ground rules,
"Decisions for M3").

Method: two read-only research agents (Claude Code; other terminals and
programs) and a read of the libghostty-vt 1.0.2 headers and source.
Nobody ran Claude Code. Claude Code facts come from its docs and
changelog (version 2.1.339), the string literals of the installed 2.1.339
binary, and the readable source of 2.1.112 (the last npm release with
JavaScript source). Facts from 2.1.112 only are marked "(2.1.112)".

## What reaches sat

libghostty-vt 1.0.2 calls the host for these signals. sat-term handled
four of them before M3.

| Signal | libghostty-vt callback | sat-term before M3 |
|--------|------------------------|--------------------|
| BEL | `bell` | `Event::Bell` |
| Title, OSC 0/2 | `title_changed` | `Event::TitleChanged` |
| Notification, OSC 9 and OSC 777 | `desktop_notification` | `Event::Notification` |
| Progress, OSC 9;4 | `progress_report` | `Event::ProgressReport` |
| Program status, OSC 7501 | `program_status` | not registered |
| Shell marks, OSC 133 | `semantic_prompt` | not registered |
| Kitty notification, OSC 99 | parsed, then dropped | not available |

Two more signals come from sat itself: output (bytes read from the PTY)
and the foreground process group of the PTY (`tcgetpgrp`, used since M2
for the close confirmation).

libghostty-vt answers the OSC 7501 support query (`OSC 7501 ; ?`) only
when the host registers the `program_status` callback; the reply goes out
through the host's PTY write callback, before the reply to a DA1 query
that follows it.

## The signals

1. **BEL** (0x07). Every terminal supports it. Ghostty, kitty, iTerm2,
   Windows Terminal and tmux mark the tab of a hidden shell that rang.
   Programs ring it as a notification (Claude Code with
   `preferredNotifChannel = terminal_bell`, Codex CLI as a fallback,
   Aider, Gemini CLI as options).
2. **Output.** tmux (`monitor-activity`, `#` flag), kitty
   (`tab_activity_symbol`, off by default), Konsole (Monitor for Activity,
   off by default) and WezTerm (`has_unseen_output`) mark a hidden tab
   that printed something since the user last looked. tmux and Konsole
   also mark silence: no output for N seconds.
3. **Foreground process.** GNOME Console sends "Command completed" when a
   child of the shell ends in an inactive tab. Ptyxis does the same with
   shell marks (below). No program cooperation is needed for this signal,
   but it carries no exit code.
4. **Notifications.** OSC 9 (iTerm2), OSC 777;notify (urxvt, VTE,
   Ghostty), OSC 99 (kitty; ids, urgency, "only when unfocused"). One-shot
   events with a title and a body; terminals show a desktop notification
   and often mark the tab.
5. **Progress, OSC 9;4** (ConEmu, https://conemu.github.io/en/AnsiEscapeCodes.html).
   States: 0 remove, 1 percent, 2 error, 3 indeterminate, 4 paused. Shown
   as a bar (Ghostty, kitty), a ring or pie in the tab (Windows Terminal,
   Ptyxis, GNOME Terminal), a percentage in the tab title (kitty).
   Ghostty and iTerm2 remove a progress report after 15 s without an
   update. Emitters: cargo (detects `TERM=xterm-ghostty`, so it would send
   it in sat), systemd 257 tools, dnf5, Crush; Claude Code only for
   Ghostty >= 1.2.0, iTerm2 >= 3.6.6 and ConEmu (checks `TERM_PROGRAM`),
   so not in sat.
6. **Program status, OSC 7501**
   (https://www.superlogical.com/rex/docs/build/program-status, proposal
   by Mitchell Hashimoto, 2026-10). States: idle, working, done, blocked
   (kind: permission, question, auth), error; an optional percentage, an
   app name, a message; records per id. Rules: working and blocked end at
   the next shell prompt or when the program exits; done and error stay
   until the user has seen them. Shown by kitty 0.50+ and iTerm2; the
   Ghostty GUI ignores it. Emitters: Claude Code (since 2.1.295, automatic
   after the terminal answers the support query), Codex CLI, OpenCode,
   Crush, GitHub Copilot CLI.
7. **Shell marks, OSC 133** (FinalTerm,
   https://gitlab.freedesktop.org/Per_Bothner/specifications/-/blob/master/proposals/semantic-prompts.md).
   Prompt start, command start, command end with exit code. Terminals
   build "command finished" notifications on it (Ghostty
   `notify-on-command-finish`, kitty `notify_on_cmd_finish`, Ptyxis,
   iTerm2 "Alert on next mark"). Bash sends it only with an integration
   script: Ghostty and kitty inject theirs automatically, VTE terminals
   use `vte.sh` from the system profile.
8. **Title.** Claude Code sets the session title (OSC 0); 2.1.112 also
   animated a busy glyph in it, which 2.1.339 drops when the terminal
   supports OSC 7501. Not a reliable state signal.
9. **Focus reporting, DEC mode 1004.** Codex CLI, Gemini CLI, OpenCode
   and Crush notify only when their terminal reports focus out. Claude
   Code enables mode 1004 but decides by "no keystroke for 6 s" instead.
   tmux sends focus out to hidden panes. sat must do the same for hidden
   shells, or these programs never notify.

iTerm2 has its own tab status sequence (OSC 21337: indicator colour and
status text). Claude Code has code for it behind a feature flag; it is
not a general signal.

## Claude Code in sat

- Today (`TERM=xterm-ghostty`, `TERM_PROGRAM=sat`): no progress, no
  program status. Notifications only if `auto` takes `TERM` as Ghostty
  (2.1.112 did: OSC 777) or the user sets `preferredNotifChannel`. They
  come late: a permission request after about 6 s without a keystroke,
  the end of a turn after about 60 s.
- Output while it works: a spinner frame every 120 ms and a status line
  every 50 ms (2.1.112). While it waits for an answer or for the next
  prompt: no periodic output (2.1.112). So recent output means busy
  during a turn, but a permission prompt looks idle.
- With OSC 7501 answered: working during a turn (including background
  agents and tools), blocked with kind and message while it waits for a
  permission or an answer, done at the end of a turn (the docs say
  "working, waiting on you, or done"; the exact moments are not
  documented and need a capture).
- Hooks: a hook (for example `Stop`, at the end of a turn) cannot write
  to the terminal device; it returns `{"terminalSequence": "..."}` and
  Claude Code writes it. Allowed: BEL, OSC 0/1/2, OSC 9 (with 9;4), OSC 99,
  OSC 777. Not allowed: OSC 7501, OSC 133.

## Recording (Claude Code 2.1.340, `sat-record`, TERM=xterm-ghostty, TERM_PROGRAM=sat)

Two scripted runs so far (model haiku, 100x30). Times are ms since start.
The permission prompt is not recorded yet: the owner's Claude Code ran
`ls -1 | wc -l` without asking, in auto mode and also in default mode
(read-only commands need no permission). Owner check: a tool permission
prompt (a command that is not read-only, in default mode) is still
unrecorded; whether Claude Code reports `blocked` for it is not known.

The fixture `fixtures/pty/claude-code-trust.bin` is run 1: it is the only
run that has the trust prompt (`blocked`, `kind=permission`, `clear`),
and it also holds a full turn and the idle notification (75.4 s). Run 2
(turn and idle only) adds nothing. The raw recording showed the owner's
screen, so `sat-record --scrub` replaced the text with filler (docs/testing.md); the replay test is
`crates/sat-term/tests/replay.rs`. Replay result (hidden shell, Claude Code
running): working from the first output (75), needs you from the blocked
report (81) to the answer (2089), working while output lasts (to 8438),
none, working at the request (10100), done at the done report (12651), needs
you at the 777 notification (75464).

- Claude Code sends `ESC ] 7501 ; ? BEL` at startup (about 250 ms) and
  enables mode 1004 (focus reports) and the kitty keyboard protocol. It
  ends every OSC with BEL.
- OSC 7501 order, run 2: `state=idle:app=claude-code` at 300 (input prompt);
  `state=working:app=claude-code` at 24067 (the request was sent at
  24023); a second `working` with `msg` (base64 "Counting entries in
  current directory") at 24867; `state=done:app=claude-code` at 25574
  (the turn lasted 1.5 s). There is no `id` and no `kind` in these.
- A folder-trust prompt (run 1) gave
  `state=blocked:app=claude-code:kind=permission:msg=<"trust this folder">`
  at 81, then `state=clear` when it was answered (2089) and `state=idle`.
  So the blocked state is sent for the trust prompt; whether the tool
  permission prompt does the same is open.
- The title (OSC 0) changes: `Claude Code`, a spinner glyph form
  (`✳ Claude Code`), and a topic from the request ("Counting files in
  directory") during the turn. No OSC 9, no OSC 9;4. No separate BEL.
- OSC 777 `notify;Claude Code;Claude is waiting for your input` arrives
  62.8 s after `done` (both runs), as the only output in the idle time.
  So a hidden shell shows needs you after about 60 s although the state
  is done (the notification wins).
- Whether output follows a focus-out report: not recorded yet.

## Other agent CLIs

| Program | Signals | Default in sat |
|---------|---------|----------------|
| Codex CLI | BEL, OSC 9 or OSC 777 when unfocused; OSC 7501 | BEL fallback; OSC 7501 if answered |
| Gemini CLI | OSC 9, OSC 777 or BEL, off by default | OSC 777 when on |
| Aider | BEL, off by default | |
| OpenCode | OSC 777, OSC 9, OSC 99; OSC 7501 | |
| Crush | OSC 99, OSC 777, BEL; OSC 9;4; OSC 7501 | |
| GitHub Copilot CLI | OSC 7501 (since 1.0.107) | |

## What the terminals converge on

kitty and iTerm2, the two terminals that show OSC 7501, use the same
priority order for a tab:

1. Needs attention (iTerm2: blue): OSC 7501 blocked, BEL, notification.
2. Error (red): OSC 7501 error, OSC 9;4 error, a failed command (OSC 133).
3. Done (green): OSC 7501 done, a finished command.
4. Working (orange): OSC 7501 working, OSC 9;4 active, a running command.
5. Unseen output: optional, off by default in kitty and Konsole.

Needs attention, error and done stay until the user shows the tab.
Working is live: it ends when the program reports another state, at the
next prompt, when the program exits, or (progress) after 15 s without an
update.

## Sources

Notes of the research agents (not in git): `tmp/m3-survey-claude-code.md`,
`tmp/m3-survey-terminals.md`. Main sources:

- Claude Code: https://code.claude.com/docs/en/terminal-config, hooks,
  settings; changelog
  https://raw.githubusercontent.com/anthropics/claude-code/main/CHANGELOG.md.
- OSC 7501: https://www.superlogical.com/rex/docs/build/program-status,
  https://mitchellh.com/writing/program-status-osc7501,
  https://control-codes.page/proposals/osc-7501/.
- Ghostty: https://ghostty.org/docs/config/reference, release notes 1.3.0
  and 1.4.0.
- kitty: https://sw.kovidgoyal.net/kitty/conf/,
  https://sw.kovidgoyal.net/kitty/desktop-notifications/,
  https://sw.kovidgoyal.net/kitty/shell-integration/.
- iTerm2: https://iterm2.com/documentation-session-status.html,
  https://iterm2.com/documentation-escape-codes.html.
- WezTerm: https://wezterm.org/escape-sequences.html.
- Windows Terminal:
  https://learn.microsoft.com/en-us/windows/terminal/tutorials/shell-integration.
- tmux: https://github.com/tmux/tmux (alerts.c, options-table.c).
- GNOME: https://gitlab.gnome.org/GNOME/console,
  https://gitlab.gnome.org/chergert/ptyxis, https://gitlab.gnome.org/GNOME/vte.
- Konsole: https://invent.kde.org/utilities/konsole.
- Programs: https://github.com/openai/codex, https://github.com/google-gemini/gemini-cli,
  https://aider.chat/docs/usage/notifications.html,
  https://github.com/anomalyco/opencode, https://github.com/charmbracelet/crush,
  https://doc.rust-lang.org/cargo/reference/config.html,
  https://github.com/systemd/systemd/blob/main/NEWS.

## Owner decisions

2026-12-08, recorded in the ground rules ("Decisions for M3"):

| Question | Options | Answer |
|----------|---------|--------|
| Which states? | 4 colours (needs you, error, done, working); 3 (done in needs you); 2 | 4 colours |
| Plain output | unseen-output mark; output means working; both; ignore | Output means working |
| A command that ends in a hidden shell | done from the foreground process, no shell setup; done and error with OSC 133 injected into bash; no | Done from the foreground process |
| Desktop notifications | later (backlog); in M3 | Never: "I don't like that" |
