# Product requirements

What sat must do, from the owner's initial description (2026-12-07). The
owner's later decisions are in [ground-rules.md](ground-rules.md). The
works lists in [roadmap.md](roadmap.md) turn these requirements into
acceptance criteria, one milestone at a time.

sat is a terminal for the owner's own use. It uses libghostty for terminal
emulation and has a different UI from other terminals.

1. **Platform.** Linux only, GNOME. Use GTK and GNOME technology, so that
   sat integrates with the rest of the system later.
2. **Sidebar with tabs.** A sidebar on the left lists the tabs (shells)
   vertically, as Firefox's vertical tabs do. The tabs are grouped under
   projects.
3. **New project.** The user can create a project. A new project opens a
   new shell in it automatically. The user can edit a project: its name and
   the starting directory of its shells. Defaults: name "New Project",
   directory `$HOME`. (Changed in M6: the project's edit dialog opens
   first, and the shell opens when the dialog closes; ground rules,
   "Decisions for M6".) A project can also have a command that its new
   shells run instead of the default shell (M10; ground rules, "Decisions
   for M10").
4. **New shell.** The user can open a new shell in an existing project.
5. **Order.** The user can reorder shells within a project, and reorder
   projects, with drag and drop. Moving shells between projects is not
   needed now, but the design must not make it hard to add.
6. **Configuration.** Keybindings follow the usual Linux terminal
   conventions. Font, colors and other settings come from a config file
   similar to Ghostty's. No settings GUI.
7. **Minimal UI.** Only the sidebar and one terminal pane (no splits). The
   sidebar scrolls vertically when the tabs do not fit, and shows no
   scrollbar otherwise. Window resizing works correctly. The user can
   change the width of the sidebar.
8. **Activity.** When a shell that is not visible has activity, its tab
   changes color. The main use: show when Claude Code (running in the
   shell) is busy or needs the user's attention.
9. **Saved state.** Projects and their order are saved. After a restart,
   all projects come back in the same order. Shells do not come back.
10. **Keybindings.** Page up and page down in the scrollback; Ctrl++,
    Ctrl+- and Ctrl+0 to increase, decrease and reset the font size. More
    keybindings come later (new shell, move between tabs, and others).
