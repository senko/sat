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
- Later features used this room: the edit button of a project row (ADR
  0016) and the close button of a shell row (addendum below) are in the
  row's horizontal box; drag and drop adds controllers to the rows and the
  list (ADR 0015).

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

## Addendum: closing shells and the window (2026-12-08)

**Close a shell** (close button `close-shell-ID` on each shell row, or
Ctrl+Shift+W for the visible shell; ADR 0010 addendum). The button is flat
and small, always in the layout, and visible (opacity) on the hovered and
the selected row. At the prompt the shell closes at once. When a program
other than the shell runs in the foreground, sat asks first with an
`AdwAlertDialog`: heading "<program> is running", body "Close the shell?",
responses `cancel` (default and close response) and a destructive `close`.
Closing removes the row and the view at once, as for a shell that ended,
and the shell from `Model::shell_after_removal` is shown. The terminal goes
with the view, and its session closes the PTY master: the kernel hangs up
the shell (SIGHUP), which passes it on to its jobs. The child watch reaps
the process (addendum "Lifetimes" below).

**Foreground program** (`Session::foreground_job`): `tcgetpgrp` on the PTY
master gives the foreground process group of the slave; a group other than
the shell's PID is a running program, named from `/proc/<pgid>/comm`.
Limits: a shell replaced by `exec program` is the program, in the shell's
own group, so sat sees no job and closes at once. For a moment between the
fork and the `exec` of a command, the job is a forked copy of the shell,
and the dialog names the shell program (for example "bash"). A background
job does not count.

**No explicit SIGHUP.** A first version also sent SIGHUP to the shell's
PID (`Session::hangup`), because in tests the shell stayed alive after its
view was removed. The cause was a leak of the view (addendum "Lifetimes").
With the leak fixed, closing the PTY master hangs up the shell, and the
explicit signal is gone:

- Only sat holds the PTY master (opened close-on-exec), so no child can
  keep it open. A child that keeps the slave side open does not stop the
  hangup.
- The kernel sends SIGHUP (and SIGCONT) to the session leader, the shell,
  as the explicit signal did; the shell passes SIGHUP on to its jobs. The
  tests check that the shell and a `sleep 30` in the foreground end.
- A signal by PID needs care: the PID must not be reaped yet.
- With an explicit signal, a leak of the terminal does not show: the
  processes end, but the terminal state and the PTY stay. Without it, the
  no-zombie tests and the leak test catch a leak.

A program that ignores SIGHUP survives either way, without its terminal
(reads give end of file); the shell is gone from the window anyway. The
same holds for programs that left the shell's session or ignore the
signal on purpose: `nohup`, `setsid`, daemons, a shell with
`trap '' HUP`. They outlive their window; when such a direct child of sat
exits later, the GLib child watch reaps it.

A shell that ends while its "program is running" dialog is open closes
that dialog: the question has no subject any more, and the shell keys
work again (they do nothing while a dialog is open). The quit dialog
stays when a shell ends.

**Close the window** (window close button, Ctrl+Shift+Q): the window's
`close-request` handler asks with an `AdwAlertDialog` ("Quit sat?" / "N
shells are open.", `cancel` and a destructive `quit`) when at least one
shell is open, and closes at once with none. Confirming sets a flag and
closes the window from an idle callback. The automation method `Quit`
quits without a dialog. While a dialog is open, a second request (key,
button, `CloseShell`) is refused.

Dialog answers come once: closing an `AdwAlertDialog` after a response
emits the close response again, and the handler ignores it.
Sources: libadwaita documentation of `AdwAlertDialog`; tcgetpgrp(3),
pty(7). The `Session::foreground_job` code is sat's own (survey spike).

## Addendum: lifetimes (2026-12-08)

A closed or ended shell must free its terminal state (up to about 20 MiB
with a full scrollback), its view, its GLib sources and its PTY. Before
this addendum, none of them was freed: every view kept itself alive.

**Who owns what.**

- `App.shells` owns the `TerminalView` of each shell; the `GtkStack` holds
  it as a child while it is in the stack.
- The view owns its `Terminal`: the only lasting strong reference to the
  terminal's shared state. Other clones (automation calls, key handlers)
  live only for one call.
- The terminal state owns the `sat_term::Session` (screen, scrollback,
  PTY master, child) and the IDs of its GLib sources. Its drop removes the
  read watch, the write watch and the timeouts of `WaitForText`; the child
  watch stays until the child exits (reaping, above).

**What a closure may hold.** A closure that GLib, GTK or the terminal
keeps (fd watches, the child watch, timeouts, idle callbacks, signal
handlers, controllers, dialog responses, the terminal's callbacks and its
redraw) holds a weak reference (`Rc::downgrade`, `ObjectExt::downgrade`)
to the application, a view or a terminal, and plain values such as the
shell ID. It never holds a strong one. The automation target holds the
application strongly; the application lives as long as the process.

**References that GTK holds.** The two causes of the leak were here, not
in sat's closures:

- The input method (`GtkIMMulticontext`) holds a reference to its client
  widget. The view set itself as client widget at construction, so each
  view kept itself alive. Now the view sets it in `realize` and clears it
  in `unrealize`, as GTK's own text widgets do.
- The window holds a reference to its focus widget until the focus moves.
  When the last shell goes, no next shell takes the focus, and the removed
  view stayed alive as the focus widget. `App::shell_ended` now unsets the
  window's focus first when the focus is in the view that goes.

**Order of a close or end.** `App::shell_ended` removes the shell from the
model and from `App.shells`, shows the next shell (which takes the focus)
or the status page (the focus is unset), and removes the view from the
stack. The last reference goes at the end of the call: the view drops the
terminal, the terminal's drop removes its sources, and the session closes
the PTY, which hangs up a shell that still runs.

**Check.** The automation method `LiveObjects` returns the number of
terminals, views and sessions that exist (counters in `crate::live` and
`sat_term::live_sessions`). The test
`closed_and_ended_shells_free_their_terminals` closes and ends shells in
every way and checks that these numbers and the open file descriptors of
sat go back to the values for the remaining shells. A shell has two file
descriptors in sat: the PTY master and the pidfd of the GLib child watch
(GLib 2.84). Before the fix, after 6 closed or ended shells of 7, then the
last two: (8, 8, 8) objects and 5 shell processes stayed without the
explicit SIGHUP; after it: (0, 0, 0) and 2 fewer file descriptors than
with one shell.

Sources: GTK 4 documentation of `gtk_im_context_set_client_widget` and
`gtk_window_set_focus`; the realize/unrealize use of the client widget in
GTK's `GtkTextView` (idea only). No code from other projects.

## Addendum: drag and drop (2026-12-08)

Drag and drop (M2 feature 4) follows the design above; details in
[ADR 0015](0015-drag-and-drop.md). Changes to the sidebar:

- Each row gets a `GtkDragSource`, the list one `GtkDropTarget`
  (`crate::sidebar::dnd`). The drop rules stay in the application:
  `Actions` has two more callbacks, `drop_line` (where the drop line goes,
  or none) and `drop` (`App::drop_on`). A move goes through
  `App::apply_move`, which the move keys (Ctrl+Shift+PgUp/PgDn) use too:
  the model changes, `Sidebar::sync` sorts again, and the state is saved.
- CSS classes `drop-above` and `drop-below` on a row draw the drop line.
- The scrolled window has the widget name `sidebar-list`.
- Keyboard: a click on a project row gives it the focus (it is not
  selected and not activated); from there the arrow keys move through
  the rows and Tab reaches the "+" button (tested with real key events).

## Addendum: the end of a command (2026-12-29)

A project can have a command (M10; ADR 0007 and 0013 addenda). A tab that
runs one is a shell in the model and the sidebar, with these differences:

- **Label:** the command (at most 200 characters) until the program sets a
  title.
- **Close:** always asks "<program> is running", also when the program is
  the session leader (`Terminal::running_program`). sat cannot see whether
  the program is idle (an `ssh` at a remote prompt).
- **End:** a command that ends in less than 5 s after its start most
  likely failed, and its message would go with the tab. sat then shows a
  notice (module `app/command_end.rs`): an `AdwAlertDialog` "Command
  ended" with "The process "..." ended in 0.31 s with exit code 255." and
  one button, Close. The command is on a line of its own. The owner chose
  this form, for every exit code (ground rules, "Decisions for M10"). The
  notice shows the tab, with its output, behind it, also when the user had
  another tab in the pane; that one comes back when the notice and its tab
  close. After 5 s or more the tab closes at once.
- **Input of the notice:** a notice ignores all input for its first second
  (`IGNORE_INPUT`), unless it comes at once over the tab in the pane. A
  Return that the user types for another tab, for a dialog or for the
  notice before it must not close it unread.
- **Start directory:** when the project's directory does not exist, a
  shell starts in `$HOME`, but a command does not start: it could change
  or serve the files there. A message over the pane says so (module
  `toast`, 5 s). A directory that the state file loader cannot use (a
  control character, more than 4096 characters; only possible after an
  edit by hand) is cleared, and an empty directory means `$HOME`, also
  for a command.
- **Foreground program** (ADR 0017 and 0018): bash runs each program of a
  list (`a && b`) as a job, and replaces itself with the last one. The
  end of `a` is not a return to a prompt: sat must not switch the mouse
  off for `b`, or show "done". So sat observes no program while the shell
  that it started for the command is still the child
  (`Session::child_replaced` looks at `/proc/<pid>/cmdline`; one read for
  each read of the PTY until the replacement). At the replacement the
  earlier programs have ended, so their mouse reporting and their working
  and blocked records go (`ssh host; bash` after a dropped connection).
  sat checks this before it reads the PTY: the output that follows can
  come from the last program, which keeps the mouse that it asks for.
  Without output there is no read: when the last program prints nothing
  and its tab is in the pane, the mouse reporting of an earlier program
  stays on until a tab switch.
  After it the usual rules hold, because the command can be a shell with a
  prompt of its own. A shell that never replaces itself (fish) shows no
  "done".

The notice uses the slot of the confirmation dialogs (`App.alert`), so the
window keys do nothing while it is open, and `Alert` and `AlertRespond`
see it (response `close`). Notices queue in `App.end_notices` while the
edit dialog, the palette or another confirmation is open;
`App::show_next_end_notice` runs whenever one of them has closed; for the
palette from an idle callback, because without animations the palette
closes at once, before its choice has opened the new tab. A tab that
closes in the meantime gets no notice. A close question about the tab
itself is replaced by the notice.

When sat closes a dialog itself (`App::close_alert_about`: its shell
ended), the dialog also sends its close response. `App::show_alert`
ignores the response of a dialog that is not the one in `App.alert`.
