# Credits

Sources of ideas: documents and projects that sat's design learned from.
No code is copied from them (ground rules, requirement 6). Libraries that
sat uses are in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

| Source | What sat took from it |
|--------|----------------------|
| [libghostty-vt documentation](https://lib.ghostty.org/vt/) and `PACKAGING-LIBGHOSTTY.md` (libghostty-vt 1.0.2) | How to build the library offline from the release tarballs; the API and effect callbacks. |
| [libghostty-rs README](https://github.com/uzaaft/libghostty-rs) | The build-script variables for a local source and package directory. |
| [Mitchell Hashimoto, "Libghostty Is Coming"](https://mitchellh.com/writing/libghostty-is-coming) | The libghostty roadmap: libghostty-vt first, rendering and GTK widgets later. |
| [patrick91/cherry issue #9](https://github.com/patrick91/cherry/issues/9) | A survey of Linux projects that embed Ghostty (limux, cmux-gtk, forgetty) and of the forks they use. |
| Ghostty's config file syntax (`key = value`) and default keybindings | The format of sat's config file; keybinding conventions. |
| Ghostty's documentation and behaviour (1.2.3) | Drawing box-drawing characters in code when the font leaves gaps; grapheme clustering on by default (`grapheme-width-method`). No code read. The Ghostty binary served as the throughput comparison in the M1 survey. |
| [pty-process](https://crates.io/crates/pty-process) 0.5.4 source | Checked how it makes the child a session leader with a controlling terminal (ADR 0007). It is also a dependency. |
| Ghostty's documentation and defaults | Box-drawing and block characters drawn in code (the decision of ADR 0006 after the goldens showed gaps); default colors #ffffff on #282c34 and faint opacity 0.5. No code read. |
| [kitty: underline styles](https://sw.kovidgoyal.net/kitty/underlines/) | SGR 4:x underline styles and SGR 58 underline color. |
| Unicode charts U+2500 (Box Drawing) and U+2580 (Block Elements) | The shapes of the characters that sat draws in code. |
| fontconfig's `10-scale-bitmap-fonts.conf` | Included by reference in the test font configuration (bitmap emoji scaling). |
| Ghostty's GTK app (key handling) | The approach for keyboard input: the GDK keycode − 8 as evdev code, consumed modifiers from GDK, text that the input method commits sent as raw text (ADR 0010). Ideas only, no code copied. |
| [kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/), xterm control sequences, W3C UI Events `code` values, Linux `input-event-codes.h` | Expected encodings in the keyboard tests; the keycode table. |
| xterm control sequences: alternate scroll mode (1007) | The wheel sends arrow keys in the alternate screen. |
| libghostty-vt and Ghostty (selection and paste) | Selection gesture, paste encoding and clipboard effects (the library's API); default word boundaries; inverted selection as the default look (ADR 0011). No code copied. |
| [Ghostty config documentation](https://ghostty.org/docs/config) | Config syntax (`key = value`, comment lines, quoted values, last wins, `palette` accumulates, an empty value resets) and the key names `font-family`, `font-size`, `background`, `foreground`, `palette`, `cursor-style` (ADR 0012). No code read. |
| [XDG Base Directory Specification](https://specifications.freedesktop.org/basedir-spec/latest/) | Where the config file and the state file are; a relative `XDG_CONFIG_HOME` or `XDG_STATE_HOME` is ignored. |
| [fixterms](https://www.leonerd.org.uk/hacks/fixterms/) and xterm's legacy Ctrl key rules | Why libghostty-vt sends CSI u for Ctrl+[, Ctrl+i and Ctrl+m, and the C0 bytes that sat sends instead (ADR 0010 addendum). |
| GTK 4 and libadwaita API documentation (GtkListBox, GtkDragSource, GtkDropTarget, GtkScrolledWindow `GTK_POLICY_EXTERNAL`, GtkStack, GtkFileDialog, AdwDialog, AdwAlertDialog, AdwEntryRow) and the GNOME HIG pattern for destructive confirmations | The sidebar, drag and drop and dialog design of the M2 survey. |
| The X11 XTEST extension, the x11rb documentation and EWMH `_NET_WM_PID` | Real pointer input for the drag-and-drop tests under Xvfb (M2 survey). |
| POSIX `tcgetpgrp(3)` and job control | How sat tells that a program other than the shell runs in the foreground. |
| GNOME Terminal's behaviour | It asks before it closes a tab with a running program; its tab keys (Ctrl+Shift+T, Ctrl+Shift+W, Ctrl+PgUp/PgDn, Ctrl+Shift+PgUp/PgDn, Ctrl+Shift+Q). No code read. |
| GTK 4 documentation (GtkListBox sort function and selection, GtkStack, GtkPaned, GtkScrolledWindow `GTK_POLICY_EXTERNAL`), libadwaita `AdwStatusPage`, GLib `g_child_watch_add` | The sidebar and the shell lifecycle (ADR 0014). |
| [dbus-daemon(1)](https://dbus.freedesktop.org/doc/dbus-daemon.1.html) | The private test bus configuration without service directories. |
| libadwaita `AdwAlertDialog` documentation; POSIX `tcgetpgrp(3)`; Linux `pty(7)` | The confirmation dialogs for closing a shell and the window; the foreground-program check; hang-up of a closed shell. |
| GTK 4 `GtkTextView` (behaviour and documentation) | Set an input method's client widget in `realize` and clear it in `unrealize`, so that the input method does not keep the widget alive (ADR 0014, "Lifetimes"). No code copied. |
| GTK 4 documentation (GtkDragSource, GtkDropTarget, GtkWidgetPaintable, GtkListBox `row_at_y`, GtkNative `surface_transform`, GdkFrameClock, `gtk_widget_add_tick_callback`); the X11 XTEST extension, x11rb and EWMH `_NET_WM_PID` | Drag and drop, autoscroll and real input in the GUI tests (ADR 0015). |
| libadwaita documentation (AdwDialog, AdwEntryRow, AdwToolbarView) and GTK 4 GtkFileDialog | The project edit dialog (ADR 0016). |
| [Program Status Protocol, OSC 7501](https://www.superlogical.com/rex/docs/build/program-status) (Mitchell Hashimoto) and libghostty-vt's `program_status` documentation | The states of a program (idle, working, done, blocked, error), the record rules, and when working and blocked end (M3). |
| [ConEmu ANSI escape codes](https://conemu.github.io/en/AnsiEscapeCodes.html) (OSC 9;4); Ghostty and iTerm2 behaviour | The progress states; a progress report expires after 15 s without an update (M3). |
| kitty ([conf](https://sw.kovidgoyal.net/kitty/conf/), `tab.program_status`) and [iTerm2 Session Status](https://iterm2.com/documentation-session-status.html) | The priority order of tab states: needs attention, error, done, working (M3). No code read. |
| tmux (`monitor-activity`, `monitor-bell`, focus reports to hidden panes), Konsole (Monitor for Activity) | Output as activity; focus-out for hidden shells (M3). |
| GNOME Console behaviour ("Command completed" in an inactive tab) | A command that ends in a hidden shell, found from the foreground process (M3). No code read. |
| Claude Code docs ([terminal configuration](https://code.claude.com/docs/en/terminal-config), hooks, settings) and changelog | Which signals Claude Code sends and when (M3 survey). |
| [Semantic prompts proposal](https://gitlab.freedesktop.org/Per_Bothner/specifications/-/blob/master/proposals/semantic-prompts.md) (Per Bothner, OSC 133) and [kitty shell integration notes](https://sw.kovidgoyal.net/kitty/shell-integration/) | The prompt marks that end working and blocked records (M3), and which OSC 133 fields the fixture scrubber keeps. |
| [kitty graphics protocol](https://sw.kovidgoyal.net/kitty/graphics-protocol/) and [kitty desktop notifications](https://sw.kovidgoyal.net/kitty/desktop-notifications/) (OSC 99) | The structure of APC `G` and OSC 99 that the fixture scrubber keeps (M3). |
| [Howard Hinnant, chrono-compatible low-level date algorithms](https://howardhinnant.github.io/date_algorithms.html) (public domain) | The civil-from-days conversion in `sat-record`'s UTC date. |
| Ghostty source (`src/Surface.zig`, `src/input/mouse_encode.zig`, `src/apprt/gtk/class/surface.zig`) and [issue #12358](https://github.com/ghostty-org/ghostty/issues/12358) | Mouse behaviour while a program has the mouse: Shift for the terminal's own selection, the click that only moves the focus is not reported, a reported press clears the selection, an arrow pointer; stuck mouse tracking after a program dies (M4 survey). Read for behaviour, no code copied. |
| VTE (`src/vte.cc`), [kitty mouse actions](https://sw.kovidgoyal.net/kitty/conf/#mouse-actions) and [pointer shapes](https://sw.kovidgoyal.net/kitty/pointer-shapes/), foot (`foot.ini(5)`), [xterm control sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html) (mouse tracking), WezTerm (`bypass_mouse_reporting_modifiers`, `swallow_mouse_click_on_window_focus`), Alacritty (`alacritty/src/input/mod.rs`) | Mouse reporting conventions: Shift bypass, wheel as press-only buttons 64-67 with one step per notch, motion only on a cell change, clamped coordinates, no reports for scrolled-back rows, the release follows its press (M4 survey). |
| vim `src/term.c` and [patch 9.0.1168](https://github.com/vim/vim/commit/06cd14d0bf990d0002d61a721aa3d5b8a3c44028); neovim, tmux, Midnight Commander, btop, tcell, htop sources | Which mouse modes the programs ask for, and how Vim picks SGR from the terminfo entry `XM` (M4 survey). |
| [Claude Code fullscreen docs](https://code.claude.com/docs/en/fullscreen), changelog, issues [#103614](https://github.com/anthropics/claude-code/issues/103614), #79015, #72648 | Claude Code's mouse use, Shift for native selection, `CLAUDE_CODE_DISABLE_MOUSE`; one write per report; no paste on a reported middle click (M4 survey). |
