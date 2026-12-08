# ADR 0014: Sidebar and shells

Date: 2026-12-08. Status: accepted.

## Context

M2 shows many shells in one window, grouped in projects (product
requirements 2 to 4, 7 and 9; M2 works items 1 to 4, 7, 11, 12, 14 and
15). ADR 0013 made `sat_core::model::Model` the store of projects, shells
and their order, and the state file. The M2 survey
([m2-survey.md](../m2-survey.md), sections 1 and 4) compared the sidebar
widgets and measured hidden terminals. This ADR records how the GUI
follows the model.

## Decision

**Window.** A header bar over a `GtkPaned`. Start child: the sidebar.
End child: a `GtkStack` with one `TerminalView` per shell and an
`AdwStatusPage` "No shell open" (a short hint: the "+" button of a
project, the "New Project" button, Ctrl+Shift+T). The stack is not
homogeneous: it measures only the visible child. `crate::app::App` owns
the window, the model, the views and the saved-state writer; the sidebar
and the views do not own the model.

**Sidebar** (`crate::sidebar`). One flat `GtkListBox` (style
`navigation-sidebar`) in a `GtkScrolledWindow`, above a "New Project"
button:

- A header row per project (its name and a "+" button), then one row per
  shell. Rows are created once per project or shell and kept;
  `Sidebar::sync(&Model)` removes the rows of gone items, adds new ones and
  updates the names. A sort function orders the rows by their index in
  `Model::rows()`, so a reorder (feature 4) is `invalidate_sort()` and the
  row widgets, the focus and the selection stay. The survey measured at
  most 20 ms for a reorder of 300 rows.
- A shell row shows the terminal title; before a program sets one (or
  after it sets an empty one), the file name of the shell program (for
  example "bash"; `Session::program`).
- Widget names: `project-ID`, `shell-ID`, `new-shell-ID` (the "+"
  button) and `new-project`. The sort function reads the row from the name;
  the automation interface finds widgets by it.
- Selection: single. The selected row is the row of the visible shell;
  project rows cannot be selected or activated. Selecting a shell row (the
  arrow keys) shows its shell; activating it (a click, Enter) also gives
  its terminal the keyboard focus. When the selection would go away (for
  example Ctrl+click), the sidebar selects the visible shell's row again.
  While the application changes the selection, the sidebar calls no
  action.
- No scrollbar: `vscrollbar-policy` is `EXTERNAL`; the wheel and the
  touchpad still scroll (product requirement 7).
- Width: 240 px at the start, 150 to 600 px. `GtkPaned` has no settable
  limits: the minimum is the sidebar's width request (the start child does
  not shrink), the maximum a handler of the position that clamps it. The
  handler also clamps the minimum, for `SetSidebarWidth`.
- Room for later features: the edit button of a project row (feature 5)
  and the close button of a shell row (feature 3) go into the row's
  horizontal box; drag and drop (feature 4) adds controllers to the rows
  and the list.

**Lifecycle** (`crate::app`).

- New project: the model adds "New Project" with `$HOME` as its directory,
  then a new shell in it, shown. The project stays when the shell cannot
  start.
- New shell: the model adds the shell at the end of its project (the
  model's shell ID is the ID of the terminal and of the automation
  interface). It starts in the project's directory when that is an
  absolute path of an existing directory, else in `$HOME` (ADR 0007
  addendum). It is shown and gets the focus.
- Start size: a new terminal starts with the grid and the cell size that
  fit the pane now (the stack's size and the configured font), not 80x24.
  The view's first allocation then needs no resize, and the shell gets no
  SIGWINCH right after its start (which made bash redraw its prompt over
  content). Before the pane has a size, 80x24.
- Shell end: the terminal reports the end once (end of file or child
  exit). In an idle callback (not inside the terminal's own callback), the
  shell leaves the model; when it was visible, the shell that
  `Model::shell_after_removal` names is shown with the focus (the next in
  its project, else the previous, else the nearest one of another
  project), else the status page. Then its row and view go. The window
  stays (M2 replaces M1 works item 11).
- Reaping: the child watch of a terminal stays when the terminal is
  dropped, and `Session::leave_reaping_to_caller` stops the session's own
  reap on drop. GLib reaps the child when it exits, also when the PTY
  reported the end of file before the exit, and later when a closed shell
  (feature 3) exits after SIGHUP. No zombie stays, and no second reap
  races the child watch.
- Window title: the title of the visible shell; "sat" when no shell is
  visible or the visible one has no title.

**Start and saving** (ADR 0013).

- At the start sat loads the state file with `$HOME` as the default
  directory and opens no shell (ground rules, M2). The first run has one
  empty "New Project".
- After each model change, the application saves the projects when they
  differ from the last saved (or loaded) list. Changes of shells only do
  not write the file. A first run without changes writes no file.
- When the loader could not move a bad file away
  (`Recovered { backup: None }`), sat does not save in that run, so the
  bad file stays. Without a state path (no `HOME` and no
  `XDG_STATE_HOME`), sat starts with one "New Project" and does not save.

**Hidden shells.** A hidden view is not mapped: it does not draw, and its
terminal keeps reading and parsing output (survey: a hidden 100 MB flood
left the visible view's longest gap at 17.5 ms). `GtkStack` allocates only
the visible child, so a hidden terminal keeps its grid until it is shown;
then it gets the pane's size (programs in it get SIGWINCH and redraw). The
owner chose this (survey question 1). Each view keeps its own font size,
scroll position, selection and input method state (they live in the view
and its terminal since M1).

## Consequences

- The automation interface lists, creates and shows shells and projects
  (ADR 0009 addendum); tests drive the buttons and rows by widget name.
- A program in a hidden shell lays out for the old size after a window
  resize, until the shell is shown.
- Keyboard access to the "+" button inside a project row goes through
  the list's focus chain (Tab); shortcuts come with feature 3.
- Collapsible projects, if wanted later, hide shell rows with a filter
  function, not with nested lists.
- Sources: GTK 4 documentation of `GtkListBox` (sort function,
  selection), `GtkStack`, `GtkPaned`, `GtkScrolledWindow`
  (`GTK_POLICY_EXTERNAL`); libadwaita's `AdwStatusPage`; GLib's
  `g_child_watch_add` documentation (reaping). No code from other
  projects.
