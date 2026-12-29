# ADR 0016: The project edit dialog

Date: 2026-12-08. Status: accepted.

## Context

M2 works items 5 and 6: a project's name and start directory can be
changed, and a project can be deleted. Ground rules (2026-12-07): delete
only after a confirmation and only without open shells. The M2 survey
(section 5) built a spike dialog; this ADR records the decisions of the
real one. Builds on ADR 0013 (model, saved state), ADR 0014 (sidebar,
`ask`, lifetimes) and ADR 0009 (automation).

## Decision

**Opening.** Each project row has an edit button (`edit-project-ID`, icon
`document-edit-symbolic`) before the "+" button. It calls
`App::edit_project`, which opens an `AdwDialog` "Edit Project" over the
main window (module `app/dialog.rs`). At most one edit dialog or
confirmation is open: the button does nothing while another one is open.

**Widgets** (all have widget names; tests and the automation interface use
them):

| Name | Widget |
|---|---|
| `project-dialog` | the `AdwDialog` |
| `project-name` | `AdwEntryRow` "Name" |
| `project-dir` | `AdwEntryRow` "Start directory" |
| `choose-folder` | folder button in the directory row; `GtkFileDialog::select_folder`, modal to the window |
| `dialog-cancel`, `dialog-save` | Cancel and Save in the header bar |
| `delete-project` | destructive "Delete Project" button |
| `dialog-message` | a label under the entries for the refusal of a folder |

The name entry has the focus when the dialog is mapped (the dialog itself
focuses its first button; the handler of `map` moves the focus). Save is
the default widget and both entries activate it, so Return saves when
Save is sensitive. Escape closes the dialog and discards.

**Validation** (`validate`, `resolve_dir` in `dialog.rs`). Save is
sensitive only when both hold:

- `sat_core::text::clean_name` of the name entry is not `None` (control
  and bidi characters removed, trimmed, not empty, at most 200
  characters);
- the directory entry names an existing directory. A leading `~` or `~/`
  means `$HOME` (the home directory that `App` uses); `~user` is an
  ordinary relative name and so is refused. The path must be absolute
  (`start_dir` starts shells only in absolute directories) and pass
  `text::clean_dir` (no NUL, at most 4096 characters). Save stores the
  expanded absolute path, never `~`. Exception: the directory as stored
  when the dialog opened, left unchanged, never blocks Save, also when it
  no longer exists (a moved or deleted directory must not stop a rename);
  Save then keeps it, the entry gets the `warning` style, and new shells
  start in `$HOME` (ADR 0007). This relaxes works item 5 ("Save only with
  a directory that exists") for that case; found in the review.

The check runs on every change of an entry (one synchronous `stat` on the
main thread: a directory on a hung network mount would block the UI;
backlog), and again when Save runs. An invalid entry gets the `error`
style.

**Save** calls `App::update_project`: the model changes (`rename_project`,
`set_project_dir`), the sidebar syncs (the row shows the name at once), the
state file is saved, the dialog closes. New shells start in the new
directory; open shells keep theirs. **Cancel**, Escape and any other
close discard the entries. If the project is gone when Save runs, nothing
is saved and the dialog closes.

**Folder chooser.** The chooser's result goes into the directory entry; it
is not saved before Save. A folder that is not UTF-8 (`folder_text`; the
model and the state are JSON strings, ADR 0013) or not a local file is
refused: the entry stays and the dialog shows a message and the log has a
warning. A dismissed chooser changes nothing.

**Delete.** `delete-project` is sensitive only while the project has no
shells. `App::sync_sidebar` (which every shell start and end calls)
updates it, so it follows shells that open or end while the dialog is open.
It asks with `App::ask` (the confirmation mechanism of ADR 0014; readable
with `Alert`, answered with `AlertRespond`): heading "Delete project?",
body with the project name, responses `cancel` (default) and `delete`
(destructive). `cancel` keeps the project and leaves the edit dialog open.
`delete` calls `App::delete_project` (which checks again that the project
has no shells), then syncs the sidebar, saves, and closes the edit
dialog. Deleting the last project leaves an empty sidebar and a state with
no projects; the next start keeps it empty (ADR 0013). The window keys
still work then (a new shell opens a new project).

**Window keys.** While the edit dialog is open, `App::run_shortcut` does
nothing (as for a confirmation). The window's key controller runs in the
capture phase and sees the keys of the dialog, because an `AdwDialog` is
in the window's widget tree; it consumes the window keys without effect.
Other keys reach the entries: typing, Ctrl+A, Ctrl+V, Return, Escape. GTK
4.18's entry does not bind Ctrl+Shift+V, so that key does nothing in the
dialog (Ctrl+V pastes).

**Lifetimes.** `App.edit` owns the open dialog's `EditDialog` (an
`Rc<Form>` with clones of the widgets) until the dialog's `closed` signal,
or until `App::close_edit` (after a delete). Every closure on a widget of
the dialog holds a weak reference to the `Form` and to the `App`, because
the widgets own their closures (a strong reference is a cycle; ADR 0014
addendum "Lifetimes"). The dialog and every confirmation are also
registered weakly (`App::track_dialog`); the automation method
`LiveDialogs` counts those that still exist, and the leak tests check that
none is left after the dialog closed (edited, cancelled, deleted).

**Not in scope.** The folder chooser is not tested automatically (the test
display has no file chooser; the owner checks it on the desktop). The edit
button has no keyboard shortcut; it is reachable with Tab in the row, as the
"+" button is.

Sources: libadwaita documentation (`AdwDialog`, `AdwEntryRow`,
`AdwAlertDialog`, `AdwToolbarView`, the HIG pattern for destructive
confirmations), GTK 4 documentation (`GtkFileDialog`). Ideas only; no code
from other projects. The dialog code is sat's own (survey spike, ported).

## Addendum (M6): the new-project flow

The M2 works list said that a new project opens with one shell at once.
The owner changed this for M6 (ground rules, "Decisions for M6"): a click
on "New Project" adds the project "New Project" (home directory) to the
sidebar and opens its edit dialog at once. The name entry has the focus and
its text is selected (GTK selects the text of an entry that takes the focus
with `grab_focus`), so typing replaces it and Return saves.

The project's first shell waits for the dialog, because the shell's start
directory is the project's directory, and the dialog is where the user sets
it. A shell that started first would have to be closed and reopened after
a directory change.

- `App::new_project_with_dialog` (the button) adds the project and calls
  `open_edit(project, first_shell = true)`. The flag lives in the dialog's
  `Form`.
- The shell opens in the `closed` handler of the dialog, in
  `App::first_shell_after_dialog`, and only when the handler itself takes
  the `EditDialog` out of `App.edit`. Save, Cancel and Escape close the
  dialog that way. `App::close_edit` (after a confirmed Delete) takes the
  `EditDialog` out first, so the handler finds it gone: no shell opens, and
  the project is removed.
- No shell opens when the window closes (`App.window_closing`, set when
  `close-request` is not vetoed), or when the project no longer exists. An
  application quit ends the main loop without a `closed` signal.
- A shell that cannot start is logged (`error!`), as before; the project
  stays. The new shell is shown and gets the keyboard focus, as every new
  shell does.
- The button is ignored while another dialog is open. The edit button of an
  existing project opens no shell when its dialog closes.
- The automation method `NewProject` and the new-shell key without a
  project keep `App::new_project`: a project with one shell, no dialog.
- Lifetimes as above: the flag adds no reference; the `closed` handler
  holds the form and the application weakly, and drops the `EditDialog`
  before it starts the shell.

## Addendum (2026-12-29): the command (M10)

A third `AdwEntryRow`, `project-command`, edits the project's command (ADR
0013 addendum). Its title, "Command (default: shell)", is also the
placeholder of the empty entry. Save is insensitive for a command that
`text::clean_command` refuses (the entry gets the `error` style); an
empty one is valid. Save does not check that the program exists: the
command is a shell command line. `App::update_project` takes the checked
entries as one value (`dialog::Edits`). A change applies to new tabs.
