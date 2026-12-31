# Targets

The use cases that must work. The owner keeps this list. Only the named use
case must work, not everything around it. Each milestone works on one
target. Its works list (acceptance criteria) is in
[roadmap.md](roadmap.md).

| ID | Target | Status |
|----|--------|--------|
| T1 | **Daily shell.** One terminal runs the owner's login shell (bash) and the everyday command-line tools (git, ls, cat, grep) correctly: text, colors, keyboard, scrollback, copy and paste, resizing, font size, config file. | Done (M1, accepted 2026-12-08) |
| T2 | **Projects sidebar.** Projects with shells in the sidebar: create, edit, delete, reorder with drag and drop, saved and restored on restart, resizable sidebar. | Done (M2, accepted 2026-12-08) |
| T3 | **Activity states.** The row of a hidden shell shows as a colour whether its program works, needs the user, is done or failed, from general terminal signals. The main use is Claude Code. | Done (M3, accepted 2026-12-09) |
| T4 | **Mouse in full-screen programs.** Programs that ask for the mouse (htop, vim and neovim with the mouse on, Midnight Commander, tmux in mouse mode) get clicks, drags and the wheel; sat's own text selection stays available. The rest of full-screen use (alternate screen, cursor shapes, the wheel as arrow keys, the keyboard) already works since M1. | Done (M4, accepted 2026-12-09) |
| T5 | **Clickable links.** URLs in the output and OSC 8 hyperlinks can be opened with the mouse. By default sat opens them with the GNOME default application; a command in the config file (with `%s` for the URL, for example `firefox --private-window %s`) replaces it. The user can also copy a link instead of opening it, to open it in a specific browser window or profile by hand. | Done (M5, accepted 2026-12-10) |
| T6 | **Small improvements.** A new project opens its edit dialog at once, to set its name and start directory. After a copy, a short notification says how many characters were copied (as in Ghostty). An example config file shows every key and its default. | Done (M6, accepted 2026-12-11) |
| T7 | **Selection autoscroll.** A mouse selection can reach beyond the visible screen: dragging to the top or bottom edge of the terminal scrolls the view, and the selection grows with it. | Done (M7, accepted 2026-12-13) |
| T8 | **Project palette.** Ctrl+Shift+O opens a palette with the projects in sidebar order. Typing the start of a name filters the list; Enter opens a new shell in the selected project. | Done (M8, accepted 2026-12-13) |
| T9 | **Inline images.** Programs show images in the terminal with the kitty graphics protocol. The main client is pi (the coding agent); other kitty clients (chafa, timg, yazi, `kitten icat`) also work. | Done (M9, accepted 2026-12-21) |
| T10 | **Project command.** A project can have a command that runs in its new tabs instead of the default shell: any program, for example `ssh` to another machine. Without a command, tabs run the shell as before. | Done (M10, accepted 2026-12-31) |
