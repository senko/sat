# M4 survey: mouse in full-screen programs

Date: 2026-12-09. Question: what sat needs so that programs that ask for
the mouse get clicks, drags and the wheel, while sat's own text selection
stays available (T4, redefined by the owner on 2026-12-09).

Method: two read-only research agents. One read the libghostty-vt 1.0.2
source, the Rust bindings (rev 89a9fb1) and sat's code. The other read the
source and documentation of Ghostty, GNOME Terminal (VTE), kitty, foot,
xterm, WezTerm and Alacritty, and of the programs; it ran vim 9.1, less 668
and htop 3.4.1 in a pseudo-terminal with a scripted fake terminal and
logged what they sent (no GUI). neovim, tmux, Midnight Commander, btop and
lazygit are not installed; their facts come from source. Claude Code's
modes come from the M3 recording of the owner's Claude Code 2.1.340.

## What already works (M1)

The alternate screen, cursor shapes (DECSCUSR), the keyboard (with the
kitty protocol) and the wheel as Up/Down keys in the alternate screen (mode
1007) work since M1. sat never reports the mouse to a program: every click
and drag is sat's own selection (`crates/sat/src/view/pointer.rs`).

## Engine

- libghostty-vt has a mouse encoder with a safe Rust API
  (`libghostty_vt::mouse::Encoder`). It covers tracking modes 9, 1000,
  1002 and 1003 and the formats X10, UTF-8 (1005), SGR (1006), urxvt
  (1015) and SGR-pixels (1016). It reads the modes only when sat asks
  (`set_options_from_terminal`), so sat must do that before each event.
- sat supplies the pixel position, the screen and cell size, the
  modifiers (Shift, Alt, Ctrl) and whether any button is held. With
  `set_track_last_cell` the encoder drops motion within the same cell.
  Positions outside the grid are clamped; a release is always reported;
  a press or motion outside is dropped unless a button is held in 1002 or
  1003. The X10 format gives nothing beyond column 222.
- The wheel is a press of buttons 4-7 with no release. Buttons 8 and 9
  encode as 128 and 129.
- The encoder numbers buttons left 1, right 2, middle 3; GDK numbers them
  left 1, middle 2, right 3. sat needs an explicit map.
- Mode getters exist for 9, 1000, 1002, 1003, 1005, 1006, 1007, 1015 and
  1016. `Terminal::mouse_shape()` returns the OSC 22 pointer shape (a
  polled getter, no callback). A full reset (RIS) clears the mouse modes.
- libghostty-vt answers DECRQM queries for the mouse modes (lazygit asks).

## Other terminals

| Topic | Convention |
|-------|------------|
| Bypass for the terminal's own selection | Shift in all seven terminals (fixed in VTE and Alacritty, configurable in the others). Shift+middle pastes the primary selection. |
| Shift+wheel | Reported with the Shift bit (Ghostty, VTE, kitty, Alacritty); foot scrolls itself. |
| Wheel while a program has the mouse | Buttons 64-67 (up, down, left, right), press only, in both screens. Mode 1007 applies only when no program has the mouse. One report per notch (VTE, kitty, foot, Alacritty); Ghostty sends 3. Touchpads: deltas add up to whole steps, the remainder is kept. |
| Click that focuses the terminal | Ghostty does not report it; VTE and WezTerm (Linux) do. |
| Plain middle click | Reported, not pasted. |
| Pointer | Arrow while a program has the mouse (Ghostty, VTE, kitty, foot, Alacritty); I-beam while Shift is held (Ghostty, foot, Alacritty). OSC 22 in Ghostty, kitty, foot, xterm. |
| Drag past the edge | Coordinates clamped to the grid; the release is always reported. VTE and Alacritty report nothing for scrolled-back rows. |
| Motion | Only when the cell changes. |
| Selection | Ghostty clears it on a reported press or wheel step. |
| Buttons 8-11 | xterm, Ghostty and VTE report them (128-131); Alacritty drops them. Claude Code 2.1.328 fixed side buttons acting as clicks. |

Pitfalls that authors report:

- Mouse tracking stays on after a program crashes or an SSH connection
  drops; reports then appear as text at the shell prompt (Ghostty issue
  #12358, Claude Code issues #79015 and #72648).
- A report split across two writes reaches the program as an Escape key
  and text (Claude Code issue #103614). Each report must be one write.
- A terminal that pastes on a middle click that it also reports makes
  Claude Code paste twice (Claude Code pastes the primary selection
  itself; changelog 2.1.287, 2.1.339).
- The release must go where its press went: decide at the press, not at
  each event.

## Programs

| Program | Modes | Mouse use |
|---------|-------|-----------|
| htop 3.4.1 (probed) | 1000 + 1006 | Click on rows, column headers, F-key labels (acts on release); wheel. |
| vim 9.1, `mouse=a` (probed) | 1000 + 1002 + 1006 | Click, drag (visual selection, window borders), wheel (3 lines per report). |
| neovim (default `mouse=nvi`; source) | 1002 + 1006 (+1003) | As vim; switches tracking off in command-line mode. |
| less 668 `--mouse` (probed) | 1000 + 1006 | Wheel, marks. Without `--mouse`: mode 1007 keys. |
| Midnight Commander (source) | 1002 + 1006 | Panels, buttons, menus. Only when TERM starts with `xterm` and similar. |
| tmux, `mouse on` (source) | 1000 + 1002 (+1003) + 1006 | Panes, borders, status line, wheel. Needs `kmous` in terminfo (xterm-ghostty has it). |
| btop (source) | 1002 + 1015 + 1006 | Menus, process list. Ignores events with Ctrl or Alt bits. |
| lazygit (tcell v3, source) | 1000 + 1002 + 1003 + 1006 | Panels, lists. Asks DECRQM first. |
| Claude Code 2.1.340 (M3 recording) | 1000 + 1002 + 1003 + 1006, alternate screen | Full-screen mode: clicks in the prompt and menus, drag selection, wheel scroll of the transcript, hover, Ctrl+click links. `CLAUDE_CODE_DISABLE_MOUSE=1` turns this off. |

Vim with `TERM=xterm-ghostty` uses SGR (`ttymouse=sgr`): since patch
9.0.1168 it reads the terminfo entry `XM`, which starts with 1006, and does
not depend on the reply to its version request. sat needs no special
device attributes reply. Vim before 9.0.1168 would fall back to the
legacy encoding (no drags, 223 columns); the owner's Vim is 9.1.

## Owner decisions

See the ground rules, "Decisions for M4": Claude Code is treated like any
program; the click that focuses the terminal is not reported; sat
switches mouse reporting off when bash is back at its prompt.

## Sources

Details and URLs were in the agents' notes; the main sources:
Ghostty source (`src/Surface.zig`, `src/input/mouse_encode.zig`,
`src/apprt/gtk/class/surface.zig`) and issue #12358; VTE `src/vte.cc`;
[kitty mouse actions](https://sw.kovidgoyal.net/kitty/conf/#mouse-actions)
and [pointer shapes](https://sw.kovidgoyal.net/kitty/pointer-shapes/);
foot `doc/foot.ini.5.scd`;
[xterm control sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)
(mouse tracking); WezTerm `bypass_mouse_reporting_modifiers` and
`swallow_mouse_click_on_window_focus`; Alacritty `alacritty/src/input/mod.rs`;
vim `src/term.c` and patch 9.0.1168; neovim `src/nvim/tui/tui.c`; tmux
`tty.c`; Midnight Commander `lib/tty/mouse.c`; btop `src/btop_tools.cpp`;
tcell `tscreen.go`; [Claude Code fullscreen docs](https://code.claude.com/docs/en/fullscreen),
changelog and issues #103614, #79015, #72648.
