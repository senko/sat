//! The main window and the life of projects and shells
//! (docs/adr/0014-sidebar-and-shells.md).
//!
//! The window is a header bar over a `GtkPaned`: the [`Sidebar`] on the
//! left, a `GtkStack` on the right with one [`TerminalView`] per shell and
//! an `AdwStatusPage` for "no shell open". [`App`] owns the model
//! (`sat_core::model::Model`), the source of truth for projects, shells and
//! their order; the widgets follow it:
//!
//! - New project (the sidebar button): "New Project" in `$HOME`, added to
//!   the sidebar, and its edit dialog opens at once. The project's first
//!   shell opens when the dialog closes (Save, Cancel, Escape), in the
//!   directory that the dialog saved; Delete removes the project and no
//!   shell opens ([`App::new_project_with_dialog`]). The automation method
//!   `NewProject` and the new-shell key without a project use
//!   [`App::new_project`]: one shell at once, no dialog.
//! - New shell: at the end of its project, in the project's directory
//!   ([`start_dir`]), shown and focused. It runs the project's command, if
//!   the project has one, else the user's shell.
//! - Shell end: the row and the view go; the shell that
//!   `Model::shell_after_removal` names is shown, else the status page.
//!   The window stays. A command that ended soon after its start first
//!   shows a notice (module `command_end`).
//! - Close a shell (close button, Ctrl+Shift+W): at the prompt at once; with
//!   a program in the foreground, and always for a project's command, after
//!   a confirmation dialog. Its row and
//!   view go as for a shell that ended; the terminal goes with the view,
//!   and the closed PTY hangs up the shell.
//! - Close the window (window button, Ctrl+Shift+Q): with shells open after
//!   a confirmation dialog.
//! - Keys ([`AppShortcut`]): window actions `win.<name>`; a key controller
//!   of the window and the terminal views both run them.
//! - Drag and drop in the sidebar (docs/adr/0015-drag-and-drop.md):
//!   [`App::drop_on`] plans the move with `plan_drop`, applies it to the
//!   model and saves; the visible shell, the selection and the focus stay.
//! - Edit project (docs/adr/0016-project-edit-dialog.md, module
//!   [`dialog`]): the edit button of a project row opens a dialog; Save
//!   changes the name and the directory, Delete (only without shells, after
//!   a confirmation) removes the project. While the dialog is open, the
//!   window keys do nothing.
//! - Project palette (Ctrl+Shift+O, module [`palette`]): a dialog with a
//!   search field and the projects; choosing one opens a shell there
//!   ([`App::palette_chosen`]). While it is open, the other window keys do
//!   nothing.
//! - Window title: the title of the visible shell, else [`DEFAULT_TITLE`].
//!   A shell row shows the title, else the shell's program name.
//! - Saved state (ADR 0013): loaded at the start (no shell opens), saved
//!   after each model change that changes the saved projects.
//!
//! A hidden view gets no size allocation (`GtkStack` allocates only the
//! visible child): its terminal keeps its grid until it is shown, and then
//! gets the pane's size (the program gets SIGWINCH then).

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use adw::prelude::*;
use anyhow::{Context as _, anyhow};
use gtk::{gdk, gio, glib};
use sat_core::{
    model::{Direction, Half, Model, Move, Project, ProjectId, Row, ShellId, plan_drop},
    state::{self, Origin, SavedProject},
    text::DEFAULT_PROJECT_NAME,
};

mod command_end;
mod dialog;

use crate::{
    clipboard::{self, Kind},
    input::{self, AppShortcut, Input, Shortcut},
    palette::{self, Palette, PaletteInfo},
    sidebar::{self, Actions, Sidebar},
    terminal::{Callbacks, DEFAULT_TITLE, Terminal},
    toast,
    view::{self, TerminalView},
};

/// Initial width of the sidebar in pixels.
pub(crate) const SIDEBAR_WIDTH: i32 = 240;

/// How long the message about a command that did not start shows, in
/// seconds.
const NOT_STARTED_SECONDS: u32 = 5;

/// The stack page name of the status page.
const EMPTY_PAGE: &str = "no-shell";

/// One open shell.
struct Shell {
    view: TerminalView,
    /// The program name (for example "bash") or the command: the row label
    /// without a title.
    name: String,
    /// The project's command that it runs, if any.
    command: Option<String>,
    /// The title that the program set, if any.
    title: Option<String>,
}

impl Shell {
    fn label(&self) -> String {
        self.title.clone().unwrap_or_else(|| self.name.clone())
    }
}

/// Writes the state file after model changes.
struct Saver {
    /// `None`: projects are not saved in this run.
    path: Option<PathBuf>,
    /// The projects as last written (or loaded); a save that would write
    /// the same is skipped.
    last: RefCell<Vec<SavedProject>>,
}

impl Saver {
    fn save(&self, projects: Vec<SavedProject>) {
        let Some(path) = &self.path else { return };
        if *self.last.borrow() == projects {
            return;
        }
        match state::save(path, &projects) {
            Ok(()) => *self.last.borrow_mut() = projects,
            Err(e) => log::warn!("cannot save the projects: {e}"),
        }
    }
}

/// The window, the model and the open shells.
pub(crate) struct App {
    window: adw::ApplicationWindow,
    paned: gtk::Paned,
    stack: gtk::Stack,
    /// Around the stack: shows short messages ([`toast`]).
    toasts: adw::ToastOverlay,
    sidebar: Sidebar,
    model: RefCell<Model>,
    shells: RefCell<HashMap<ShellId, Shell>>,
    /// The shell in the pane; `None`: the status page.
    visible: Cell<Option<ShellId>>,
    /// The home directory: the directory of new projects, and the start
    /// directory when a project's own does not exist.
    home: PathBuf,
    saver: Saver,
    /// The confirmation dialog that is open, if any (at most one).
    alert: RefCell<Option<Alert>>,
    /// Set when the user confirmed the quit: the window then closes.
    quit_confirmed: Cell<bool>,
    /// Set when the window closes for good: a dialog that closes then must
    /// not start a shell.
    window_closing: Cell<bool>,
    /// The project edit dialog that is open, if any (at most one).
    edit: RefCell<Option<dialog::EditDialog>>,
    /// Every dialog that sat opened, weakly, for the leak test
    /// ([`App::live_dialogs`]).
    dialogs: RefCell<Vec<glib::WeakRef<adw::Dialog>>>,
    /// The project palette that is open, if any, with its serial number
    /// (see [`App::open_palette`]).
    palette: RefCell<Option<(u64, Palette)>>,
    /// The serial number of the last palette that opened.
    palette_serial: Cell<u64>,
    /// Notices about ended commands that wait for the open dialog to close.
    end_notices: RefCell<VecDeque<command_end::Notice>>,
}

/// A confirmation dialog that is open.
struct Alert {
    dialog: adw::AlertDialog,
    /// The response IDs, Cancel first.
    responses: Vec<&'static str>,
    /// The shell that the dialog is about (closing it, or the end of its
    /// command), if any. When
    /// that shell ends, the dialog closes.
    shell: Option<ShellId>,
}

/// What the automation interface reads of the open dialog.
#[derive(Default)]
pub(crate) struct AlertInfo {
    pub(crate) heading: String,
    pub(crate) body: String,
    pub(crate) responses: Vec<String>,
}

/// The response ID of the Cancel button of every dialog.
const CANCEL: &str = "cancel";

impl App {
    /// Builds the window (not shown yet) with the saved projects and no
    /// shell.
    pub(crate) fn new(application: &adw::Application) -> Rc<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|h| h.is_absolute())
            .unwrap_or_else(|| PathBuf::from("/"));
        let (model, saver) = load_model(state::default_path(), &home);
        let app = Rc::new_cyclic(|weak: &Weak<Self>| {
            let sidebar = Sidebar::new(sidebar_actions(weak));
            let stack = gtk::Stack::builder()
                .hhomogeneous(false)
                .vhomogeneous(false)
                .build();
            stack.add_named(&status_page(), Some(EMPTY_PAGE));
            let toasts = adw::ToastOverlay::new();
            toasts.set_child(Some(&stack));
            let (window, paned) = build_window(application, sidebar.widget(), &toasts);
            Self {
                window,
                paned,
                stack,
                toasts,
                sidebar,
                model: RefCell::new(model),
                shells: RefCell::default(),
                visible: Cell::new(None),
                home,
                saver,
                alert: RefCell::new(None),
                quit_confirmed: Cell::new(false),
                window_closing: Cell::new(false),
                edit: RefCell::new(None),
                dialogs: RefCell::default(),
                palette: RefCell::new(None),
                palette_serial: Cell::new(0),
                end_notices: RefCell::default(),
            }
        });
        app.connect_window();
        app.sync_sidebar();
        app.set_default_size();
        app
    }

    /// The main window.
    pub(crate) fn window(&self) -> &adw::ApplicationWindow {
        &self.window
    }

    /// The texts of the labels under the children of the toast overlay
    /// other than the stack: the short messages that the user sees
    /// ([`toast`]). For the automation interface.
    pub(crate) fn toast_texts(&self) -> Vec<String> {
        let mut texts = Vec::new();
        let mut child = self.toasts.first_child();
        while let Some(widget) = child {
            if widget != *self.stack.upcast_ref::<gtk::Widget>() {
                collect_labels(&widget, &mut texts);
            }
            child = widget.next_sibling();
        }
        texts
    }

    /// The paned between the sidebar and the terminal pane.
    pub(crate) fn paned(&self) -> &gtk::Paned {
        &self.paned
    }

    /// The sidebar.
    pub(crate) fn sidebar(&self) -> &Sidebar {
        &self.sidebar
    }

    /// The projects in order, with their shells.
    pub(crate) fn projects(&self) -> Vec<Project> {
        self.model.borrow().projects().to_vec()
    }

    /// Whether a project with this ID exists.
    pub(crate) fn has_project(&self, project: ProjectId) -> bool {
        self.model.borrow().project(project).is_some()
    }

    /// Whether the sidebar has this row (a project or a shell that exists).
    pub(crate) fn has_row(&self, row: Row) -> bool {
        let model = self.model.borrow();
        match row {
            Row::Project(id) => model.project(id).is_some(),
            Row::Shell(id) => model.project_of(id).is_some(),
        }
    }

    /// The open shells in sidebar order.
    pub(crate) fn shell_ids(&self) -> Vec<ShellId> {
        self.model.borrow().shells().collect()
    }

    /// The view of a shell.
    pub(crate) fn view(&self, shell: ShellId) -> Option<TerminalView> {
        self.shells.borrow().get(&shell).map(|s| s.view.clone())
    }

    /// The shell in the pane, if any.
    pub(crate) fn visible_shell(&self) -> Option<ShellId> {
        self.visible.get()
    }

    /// Adds a project ("New Project", the home directory) with one shell,
    /// and shows the shell. The project stays when the shell cannot start.
    pub(crate) fn new_project(self: &Rc<Self>) -> (ProjectId, anyhow::Result<ShellId>) {
        let home = self.home.to_string_lossy();
        let project = self
            .model
            .borrow_mut()
            .add_project(DEFAULT_PROJECT_NAME, &home);
        self.sync_sidebar();
        self.save();
        (project, self.new_shell(project))
    }

    /// The new-project button: adds the project "New Project" (the home
    /// directory) and opens its edit dialog. The first shell opens when the
    /// dialog closes ([`App::first_shell_after_dialog`]). Ignored while a
    /// dialog is open.
    pub(crate) fn new_project_with_dialog(self: &Rc<Self>) {
        if self.dialog_open() {
            log::debug!("new project: a dialog is already open");
            return;
        }
        let home = self.home.to_string_lossy();
        let project = self
            .model
            .borrow_mut()
            .add_project(DEFAULT_PROJECT_NAME, &home);
        self.sync_sidebar();
        self.save();
        self.open_edit(project, true);
    }

    /// Called when the dialog of a new project closed by Save, Cancel or
    /// Escape: opens the project's first shell, unless the window is
    /// closing or the project is gone. A shell that cannot start is logged
    /// and the project stays.
    fn first_shell_after_dialog(self: &Rc<Self>, project: ProjectId) {
        if self.window_closing.get() || !self.has_project(project) {
            log::debug!("no first shell for project {project}: the window or the project is gone");
            return;
        }
        if let Err(e) = self.new_shell(project) {
            log::error!("{e:#}");
        }
    }

    /// Opens a shell at the end of `project`, in the project's directory and
    /// with the project's command, if any, and shows it with the focus. A
    /// command does not start when the directory does not exist
    /// ([`App::check_command_dir`]).
    pub(crate) fn new_shell(self: &Rc<Self>, project: ProjectId) -> anyhow::Result<ShellId> {
        let (dir, command) = self
            .model
            .borrow()
            .project(project)
            .map(|p| (p.dir.clone(), p.command.clone()))
            .ok_or_else(|| anyhow!("no project with ID {project}"))?;
        let command = (!command.is_empty()).then_some(command);
        if command.is_some() {
            self.check_command_dir(&dir)?;
        }
        let id = self.model.borrow_mut().add_shell(project)?;
        let cwd = start_dir(&dir, &self.home);
        // The shell starts at the size of the pane, so that it is not
        // resized (SIGWINCH) right after its start.
        let size = view::grid_for(&self.stack).unwrap_or_default();
        let callbacks = self.callbacks(id);
        let terminal = match Terminal::start(id, cwd, command.as_deref(), size, callbacks) {
            Ok(terminal) => terminal,
            Err(e) => {
                // Not synced yet: only the model knows the shell.
                let _ = self.model.borrow_mut().remove_shell(id);
                return Err(e).context("cannot start the shell");
            }
        };
        let view = TerminalView::new(&terminal);
        // For the automation interface (`WidgetBounds`); not `shell-ID`,
        // which is the name of the shell's sidebar row.
        view.set_widget_name(&format!("view-{id}"));
        self.stack
            .add_named(&view, Some(&sidebar::row_name(Row::Shell(id))));
        let shell = Shell {
            view,
            name: match &command {
                Some(command) => command_end::shorten(command),
                None => terminal.program_name(),
            },
            command,
            title: None,
        };
        self.shells.borrow_mut().insert(id, shell);
        self.sync_sidebar();
        self.save();
        self.show_shell(id, true);
        log::debug!("shell {id} started in project {project}");
        Ok(id)
    }

    /// An error, and a message in the window, when the project's directory
    /// `dir` is set but does not exist. A command then does not start: not
    /// in the home directory, as a shell, because it can change or serve
    /// the files of the directory it is in.
    fn check_command_dir(&self, dir: &str) -> anyhow::Result<()> {
        if dir.is_empty() || is_start_dir(dir) {
            return Ok(());
        }
        // The reason comes first: the message has one line, and a long
        // directory is cut at its end.
        let text = format!(
            "Command not started, no such directory: {}",
            command_end::shorten(dir)
        );
        toast::show(&self.toasts, &text, NOT_STARTED_SECONDS);
        Err(anyhow!(text))
    }

    /// Shows `shell` in the pane and selects its row; with `focus`, its
    /// terminal also gets the keyboard focus. False for an unknown shell.
    pub(crate) fn show_shell(&self, shell: ShellId, focus: bool) -> bool {
        let Some(view) = self.view(shell) else {
            return false;
        };
        if self.visible.get() != Some(shell) {
            // The old shell observes its program before it is hidden.
            if let Some(old) = self.visible.get().and_then(|id| self.view(id))
                && let Some(terminal) = old.terminal()
            {
                terminal.set_visible(false);
            }
            self.visible.set(Some(shell));
            if let Some(terminal) = view.terminal() {
                terminal.set_visible(true);
            }
            self.stack.set_visible_child(&view);
            self.sidebar.select_shell(Some(shell));
            self.update_title();
        }
        if focus {
            view.grab_focus();
        }
        true
    }

    /// Registers the window actions of the keys ([`AppShortcut`]), the key
    /// controller that runs them wherever the focus is, and the
    /// confirmation of the window's close button.
    fn connect_window(self: &Rc<Self>) {
        for shortcut in AppShortcut::ALL {
            let action = gio::SimpleAction::new(shortcut.action_name(), None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    app.run_shortcut(shortcut);
                }
            });
            self.window.add_action(&action);
        }
        // Capture phase: the keys work with the focus in the sidebar too.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, keyval, _, state| {
            if let (Some(app), Some(Shortcut::App(shortcut))) =
                (weak.upgrade(), input::intercept(keyval, state))
            {
                app.run_shortcut(shortcut);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(keys);
        let weak = Rc::downgrade(self);
        self.window
            .connect_close_request(move |_| match weak.upgrade() {
                Some(app) if !app.may_close_window() => glib::Propagation::Stop,
                Some(app) => {
                    app.window_closing.set(true);
                    glib::Propagation::Proceed
                }
                None => glib::Propagation::Proceed,
            });
    }

    /// True while the edit dialog, a confirmation or the palette is open.
    fn dialog_open(&self) -> bool {
        self.alert.borrow().is_some()
            || self.edit.borrow().is_some()
            || self.palette.borrow().is_some()
    }

    /// Runs a window key. Nothing happens while a dialog is open; the
    /// palette key also closes the palette.
    fn run_shortcut(self: &Rc<Self>, shortcut: AppShortcut) {
        if shortcut == AppShortcut::Palette && self.palette.borrow().is_some() {
            self.close_palette();
            return;
        }
        if self.dialog_open() {
            return;
        }
        let visible = self.visible.get();
        match shortcut {
            AppShortcut::NewShell => {
                if let Err(e) = self.new_shell_here() {
                    log::error!("{e:#}");
                }
            }
            AppShortcut::CloseShell => {
                if let Some(id) = visible
                    && let Err(e) = self.close_shell(id)
                {
                    log::warn!("{e:#}");
                }
            }
            AppShortcut::PreviousShell | AppShortcut::NextShell => {
                let target = self
                    .model
                    .borrow()
                    .adjacent_shell(visible, direction_of(shortcut));
                if let Some(id) = target {
                    self.show_shell(id, true);
                }
            }
            AppShortcut::MoveShellUp | AppShortcut::MoveShellDown => {
                self.shift_shell(visible, direction_of(shortcut));
            }
            AppShortcut::Quit => self.window.close(),
            AppShortcut::Palette => self.open_palette(),
        }
    }

    /// Opens the project palette over the window. Ignored while it or
    /// another dialog is open.
    fn open_palette(self: &Rc<Self>) {
        if self.dialog_open() {
            return;
        }
        let entries = self
            .model
            .borrow()
            .projects()
            .iter()
            .map(|p| palette::Entry {
                id: p.id,
                name: p.name.clone(),
                dir: p.dir.clone(),
            })
            .collect();
        let serial = self.palette_serial.get().wrapping_add(1);
        self.palette_serial.set(serial);
        let (chosen, closed) = (Rc::downgrade(self), Rc::downgrade(self));
        let palette = Palette::open(
            &self.window,
            entries,
            move |project| {
                if let Some(app) = chosen.upgrade() {
                    app.palette_chosen(project);
                }
            },
            move || {
                if let Some(app) = closed.upgrade() {
                    app.palette_closed(serial);
                    // Later: without animations the dialog reports its end
                    // inside `close_palette`, before `palette_chosen` has
                    // opened the new tab.
                    let app = Rc::downgrade(&app);
                    glib::idle_add_local_once(move || {
                        if let Some(app) = app.upgrade() {
                            app.show_next_end_notice();
                        }
                    });
                }
            },
        );
        self.track_dialog(palette.dialog());
        *self.palette.borrow_mut() = Some((serial, palette));
    }

    /// Closes the palette, if one is open, and gives the focus back to the
    /// visible shell.
    fn close_palette(&self) {
        // Out of the cell first: the dialog's `closed` handler looks at it.
        let palette = self.palette.borrow_mut().take();
        if let Some((_, palette)) = palette {
            palette.close();
        }
        self.focus_visible_shell();
    }

    /// The user chose `project` in the palette: the palette closes and a
    /// shell opens in the project, with the focus.
    fn palette_chosen(self: &Rc<Self>, project: ProjectId) {
        self.close_palette();
        if let Err(e) = self.new_shell(project) {
            log::error!("{e:#}");
        }
    }

    /// The dialog of palette `serial` closed (Escape, the toggle key or a
    /// click outside, or [`App::close_palette`]). The focus goes back to the
    /// visible shell only when the dialog closed itself: `close_palette` has
    /// taken the palette out of the cell and set the focus already, and
    /// after a choice the new shell has it. (`closed` comes after the close
    /// animation, so it must not move the focus again.)
    fn palette_closed(&self, serial: u64) {
        let current = self.palette.borrow().as_ref().map(|(s, _)| *s);
        if current != Some(serial) {
            return;
        }
        self.palette.borrow_mut().take();
        if !self.window_closing.get() {
            self.focus_visible_shell();
        }
    }

    /// Gives the keyboard focus to the visible shell, if there is one.
    fn focus_visible_shell(&self) {
        if let Some(view) = self.visible.get().and_then(|id| self.view(id)) {
            view.grab_focus();
        }
    }

    /// The open palette, for the automation interface.
    pub(crate) fn palette_info(&self) -> Option<PaletteInfo> {
        self.palette.borrow().as_ref().map(|(_, p)| p.info())
    }

    /// Opens a shell at the end of the project of the visible shell; with
    /// none visible, in the first project; with no project, in a new one.
    fn new_shell_here(self: &Rc<Self>) -> anyhow::Result<ShellId> {
        let project = {
            let model = self.model.borrow();
            self.visible
                .get()
                .and_then(|shell| model.project_of(shell))
                .or_else(|| model.projects().first().map(|p| p.id))
        };
        match project {
            Some(project) => self.new_shell(project),
            None => self.new_project().1,
        }
    }

    /// Moves `shell` one place up or down in its project (keeps the view,
    /// the row and the focus).
    fn shift_shell(&self, shell: Option<ShellId>, dir: Direction) {
        let Some(shell) = shell else { return };
        let plan = self.model.borrow().plan_shift(shell, dir);
        if let Some(plan) = plan {
            self.apply_move(plan);
        }
    }

    /// Drops the row `dragged` on the upper or lower half of the row
    /// `target`: the sidebar's drop handler and the automation method
    /// `DropRow` call this. `plan_drop` decides the move (or refuses it);
    /// the model changes, the rows follow, and a project move is saved.
    /// The visible shell, the selection and the focus stay. True when the
    /// order changed.
    pub(crate) fn drop_on(&self, dragged: Row, target: Row, half: Half) -> bool {
        let plan = plan_drop(&self.model.borrow(), dragged, target, half);
        plan.is_some_and(|m| self.apply_move(m))
    }

    /// Where the sidebar draws the drop line for a drop of `dragged` on
    /// `target` (`half`); `None` when the drop changes nothing or is
    /// refused.
    pub(crate) fn drop_line(&self, dragged: Row, target: Row, half: Half) -> Option<(Row, Half)> {
        let model = self.model.borrow();
        plan_drop(&model, dragged, target, half).and_then(|m| model.drop_line(m))
    }

    /// Applies a move to the model, then syncs the rows and saves. The row
    /// widgets, the selection and the focus stay (the sidebar only sorts
    /// again). True when the model changed.
    fn apply_move(&self, m: Move) -> bool {
        if let Err(e) = self.model.borrow_mut().apply(m) {
            log::debug!("move {m:?} refused: {e}");
            return false;
        }
        self.sync_sidebar();
        self.save();
        true
    }

    /// Closes shell `id` as its close button does: at once at the prompt,
    /// after a question when a program runs in the foreground or the shell
    /// runs a project's command. Its row and
    /// view go as for a shell that ended ([`App::shell_ended`]), which
    /// hangs up the shell, and the shell from `Model::shell_after_removal`
    /// is shown.
    pub(crate) fn close_shell(self: &Rc<Self>, id: ShellId) -> anyhow::Result<()> {
        let running = self
            .view(id)
            .ok_or_else(|| anyhow!("no shell with ID {id}"))?
            .terminal()
            .and_then(Terminal::running_program);
        if self.alert.borrow().is_some() {
            return Err(anyhow!("a dialog is already open"));
        }
        match running {
            None => self.shell_ended(id),
            Some(program) => self.ask(
                Some(id),
                &format!("{program} is running"),
                "Close the shell?",
                ("close", "Close"),
                move |app| app.shell_ended(id),
            ),
        }
        Ok(())
    }

    /// Whether the window may close now. With shells open it asks first
    /// (and returns false), unless the user already confirmed.
    fn may_close_window(self: &Rc<Self>) -> bool {
        if self.quit_confirmed.get() {
            return true;
        }
        let count = self.model.borrow().shells().count();
        if count == 0 {
            return true;
        }
        if self.alert.borrow().is_none() {
            let body = if count == 1 {
                "1 shell is open.".to_owned()
            } else {
                format!("{count} shells are open.")
            };
            self.ask(None, "Quit sat?", &body, ("quit", "Quit"), |app| {
                app.quit_confirmed.set(true);
                // After the dialog is gone.
                let window = app.window.clone();
                glib::idle_add_local_once(move || window.close());
            });
        }
        false
    }

    /// Shows a dialog with Cancel (the default and the close response) and
    /// a destructive `confirm` response, which runs `on_confirm`. `shell` is
    /// the shell that the dialog is about: the dialog closes when it ends.
    fn ask(
        self: &Rc<Self>,
        shell: Option<ShellId>,
        heading: &str,
        body: &str,
        confirm: (&'static str, &str),
        on_confirm: impl Fn(&Rc<Self>) + 'static,
    ) {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_response(CANCEL, "Cancel");
        dialog.add_response(confirm.0, confirm.1);
        dialog.set_response_appearance(confirm.0, adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some(CANCEL));
        dialog.set_close_response(CANCEL);
        self.show_alert(&dialog, vec![CANCEL, confirm.0], shell, move |app, r| {
            if r == confirm.0 {
                on_confirm(app);
            }
        });
    }

    /// Shows `dialog`, which has the responses `responses` and is about
    /// `shell`, as the open confirmation or notice. `on_response` runs once,
    /// with the response; the dialog is no longer the open one then.
    fn show_alert(
        self: &Rc<Self>,
        dialog: &adw::AlertDialog,
        responses: Vec<&'static str>,
        shell: Option<ShellId>,
        on_response: impl Fn(&Rc<Self>, &str) + 'static,
    ) {
        let weak = Rc::downgrade(self);
        // A dialog answers once: closing it after a response (as the
        // automation method does) emits the close response again.
        let answered = Cell::new(false);
        dialog.connect_response(None, move |dialog, response| {
            let Some(app) = weak.upgrade() else { return };
            if answered.replace(true) {
                return;
            }
            // Not the open one: `close_alert_about` took it out, and its
            // close response must do nothing.
            let is_open = |a: &Alert| a.dialog == *dialog;
            if !app.alert.borrow().as_ref().is_some_and(is_open) {
                return;
            }
            app.alert.borrow_mut().take();
            on_response(&app, response);
            app.show_next_end_notice();
        });
        *self.alert.borrow_mut() = Some(Alert {
            dialog: dialog.clone(),
            responses,
            shell,
        });
        self.track_dialog(dialog.upcast_ref());
        dialog.present(Some(&self.window));
    }

    /// Remembers `dialog` weakly, so that [`App::live_dialogs`] can tell
    /// whether it is still alive after it closed.
    fn track_dialog(&self, dialog: &adw::Dialog) {
        let mut dialogs = self.dialogs.borrow_mut();
        dialogs.retain(|d| d.upgrade().is_some());
        dialogs.push(dialog.downgrade());
    }

    /// The number of dialogs that sat opened and that still exist (open,
    /// or closed and kept alive by a reference that should be gone). For
    /// the automation interface.
    pub(crate) fn live_dialogs(&self) -> usize {
        self.dialogs
            .borrow()
            .iter()
            .filter(|d| d.upgrade().is_some())
            .count()
    }

    /// Opens the edit dialog of `project`. Ignored for an unknown project
    /// and while an edit dialog or a confirmation is open.
    pub(crate) fn edit_project(self: &Rc<Self>, project: ProjectId) {
        self.open_edit(project, false);
    }

    /// Opens the edit dialog; with `first_shell` the project's first shell
    /// opens when the dialog closes (see [`App::new_project_with_dialog`]).
    fn open_edit(self: &Rc<Self>, project: ProjectId, first_shell: bool) {
        if self.dialog_open() {
            log::debug!("edit project {project}: a dialog is already open");
            return;
        }
        let Some(data) = self.model.borrow().project(project).cloned() else {
            return;
        };
        let edit = dialog::open(self, &data, first_shell);
        self.track_dialog(edit.dialog());
        *self.edit.borrow_mut() = Some(edit);
    }

    /// Closes the edit dialog, if one is open.
    fn close_edit(&self) {
        // Out of the cell first: the dialog's `closed` handler takes it.
        let edit = self.edit.borrow_mut().take();
        if let Some(edit) = edit {
            edit.dialog().force_close();
        }
    }

    /// Applies the entries of the edit dialog of `project` (already
    /// checked). Open shells keep their directory and command. False when
    /// the project is gone.
    fn update_project(&self, project: ProjectId, edits: &dialog::Edits) -> bool {
        {
            let mut model = self.model.borrow_mut();
            let dir = edits.dir.as_deref();
            if model.rename_project(project, &edits.name).is_err()
                || dir.is_some_and(|dir| model.set_project_dir(project, dir).is_err())
                || model.set_project_command(project, &edits.command).is_err()
            {
                return false;
            }
        }
        self.sync_sidebar();
        self.save();
        true
    }

    /// Asks whether to delete `project`; on confirmation removes it (see
    /// [`App::delete_project`]) and closes the edit dialog.
    fn confirm_delete_project(self: &Rc<Self>, project: ProjectId) {
        let name = {
            let model = self.model.borrow();
            match model.project(project) {
                Some(p) if p.shells.is_empty() => p.name.clone(),
                _ => return,
            }
        };
        if self.alert.borrow().is_some() {
            return;
        }
        self.ask(
            None,
            "Delete project?",
            &format!("The project \"{name}\" is removed from the sidebar."),
            ("delete", "Delete"),
            move |app| {
                if app.delete_project(project) {
                    app.close_edit();
                }
            },
        );
    }

    /// Removes a project from the model, the sidebar and the saved state.
    /// Refused (false) while it has shells, and for an unknown project.
    fn delete_project(&self, project: ProjectId) -> bool {
        if let Err(e) = self.model.borrow_mut().remove_project(project) {
            log::debug!("delete project {project} refused: {e}");
            return false;
        }
        self.sync_sidebar();
        self.save();
        true
    }

    /// The open dialog, for the automation interface.
    pub(crate) fn alert(&self) -> Option<AlertInfo> {
        let alert = self.alert.borrow();
        let alert = alert.as_ref()?;
        Some(AlertInfo {
            heading: alert.dialog.heading().map(String::from).unwrap_or_default(),
            body: alert.dialog.body().to_string(),
            responses: alert.responses.iter().map(|&r| r.to_owned()).collect(),
        })
    }

    /// Answers the open dialog as a click on the button `response` does.
    pub(crate) fn respond_to_alert(&self, response: &str) -> anyhow::Result<()> {
        let dialog = {
            let alert = self.alert.borrow();
            let alert = alert.as_ref().ok_or_else(|| anyhow!("no dialog is open"))?;
            if !alert.responses.contains(&response) {
                return Err(anyhow!("the dialog has no response {response:?}"));
            }
            alert.dialog.clone()
        };
        // The handler has no detail, so it gets every response.
        dialog.emit_by_name::<()>("response", &[&response]);
        dialog.force_close();
        Ok(())
    }

    /// `SendKeys` for the window (shell ID 0): only the window keys are
    /// valid. Nothing runs when one of the accelerators is not.
    pub(crate) fn send_window_keys(self: &Rc<Self>, accelerators: &[String]) -> anyhow::Result<()> {
        let display = WidgetExt::display(&self.window);
        let mut shortcuts = Vec::new();
        for accelerator in accelerators {
            for input in input::from_accelerator(&display, accelerator)? {
                match input {
                    Input::Shortcut {
                        shortcut: Shortcut::App(shortcut),
                        ..
                    } => shortcuts.push(shortcut),
                    Input::Shortcut { .. } | Input::Key(_) | Input::Text(_) => {
                        return Err(anyhow!(
                            "{accelerator:?} is not a window key (shell ID 0 takes only those)"
                        ));
                    }
                }
            }
        }
        for shortcut in shortcuts {
            self.run_shortcut(shortcut);
        }
        Ok(())
    }

    /// The callbacks of the terminal of shell `id`.
    fn callbacks(self: &Rc<Self>, id: ShellId) -> Callbacks {
        let weak = Rc::downgrade(self);
        let title_changed = Box::new(move |title: Option<&str>| {
            if let Some(app) = weak.upgrade() {
                app.title_changed(id, title);
            }
        });
        let weak = Rc::downgrade(self);
        let exited = Box::new(move |ended| {
            // Not inside the terminal's own callback: the removal drops the
            // terminal.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.terminal_ended(id, ended);
                }
            });
        });
        let weak = Rc::downgrade(self);
        let activity_changed = Box::new(move |state| {
            if let Some(app) = weak.upgrade() {
                app.sidebar.set_activity(id, state);
            }
        });
        let weak = Rc::downgrade(self);
        Callbacks {
            title_changed,
            exited,
            activity_changed,
            clipboard_write: Box::new(move |target, text| {
                // OSC 52 write by the program (allowed; reads are denied in
                // `sat_term`, ADR 0011). The CLIPBOARD shows the copy
                // notification, the PRIMARY selection does not.
                let Some(display) = gdk::Display::default() else {
                    return;
                };
                match Kind::from(target) {
                    Kind::Clipboard => {
                        let overlay = weak.upgrade().map(|app| app.toasts.clone());
                        clipboard::copy_with_notice(&display, overlay.as_ref(), text);
                    }
                    Kind::Primary => clipboard::set_text(&display, Kind::Primary, text),
                }
            }),
        }
    }

    /// A program set the title of shell `id`.
    fn title_changed(&self, id: ShellId, title: Option<&str>) {
        let label = {
            let mut shells = self.shells.borrow_mut();
            let Some(shell) = shells.get_mut(&id) else {
                return;
            };
            shell.title = title.map(str::to_owned);
            shell.label()
        };
        self.sidebar.set_label(Row::Shell(id), &label);
        if self.visible.get() == Some(id) {
            self.update_title();
        }
    }

    /// The shell `id` ended or is closed: its row and view go, the next
    /// shell is shown. The view holds the only reference to the terminal:
    /// the terminal goes with it, and its session closes the PTY. When the
    /// shell still runs, the kernel then hangs it up (SIGHUP, which the
    /// shell passes on to its jobs). The child watch reaps the process
    /// when it exits (ADR 0014 addendum "Lifetimes").
    fn shell_ended(self: &Rc<Self>, id: ShellId) {
        let next = self.model.borrow().shell_after_removal(id);
        if self.model.borrow_mut().remove_shell(id).is_err() {
            return;
        }
        self.close_alert_about(id);
        let removed = self.shells.borrow_mut().remove(&id);
        if self.visible.get() == Some(id) {
            match next {
                Some(next) => {
                    self.show_shell(next, true);
                }
                None => self.show_status_page(),
            }
        }
        if let Some(shell) = removed {
            self.release_focus(&shell.view);
            self.stack.remove(&shell.view);
        }
        self.sync_sidebar();
        self.save();
        log::debug!("shell {id} ended; showing {:?}", self.visible.get());
        self.show_next_end_notice();
    }

    /// Closes the open confirmation or notice when it is about shell `id`,
    /// which has ended: a question about it has no subject any more. (Its
    /// response handler then finds that it is not the open dialog and does
    /// nothing.)
    fn close_alert_about(&self, id: ShellId) {
        let stale = {
            let mut alert = self.alert.borrow_mut();
            if alert.as_ref().is_some_and(|a| a.shell == Some(id)) {
                alert.take()
            } else {
                None
            }
        };
        if let Some(stale) = stale {
            stale.dialog.force_close();
        }
    }

    /// Takes the keyboard focus away from `view` before the view goes. The
    /// window keeps a reference to its focus widget until the focus moves:
    /// a removed view that kept the focus (the last shell, with nothing to
    /// show next) would stay alive with its terminal and PTY (ADR 0014
    /// addendum "Lifetimes").
    fn release_focus(&self, view: &TerminalView) {
        let view: &gtk::Widget = view.upcast_ref();
        let focus = GtkWindowExt::focus(&self.window);
        if focus.is_some_and(|f| &f == view || f.is_ancestor(view)) {
            GtkWindowExt::set_focus(&self.window, gtk::Widget::NONE);
        }
    }

    /// Shows the "No shell open" page.
    fn show_status_page(&self) {
        self.visible.set(None);
        self.stack.set_visible_child_name(EMPTY_PAGE);
        self.sidebar.select_shell(None);
        self.update_title();
    }

    /// Sets the window title from the visible shell.
    fn update_title(&self) {
        let title = self
            .visible
            .get()
            .and_then(|id| self.shells.borrow().get(&id).and_then(|s| s.title.clone()))
            .unwrap_or_else(|| DEFAULT_TITLE.to_owned());
        if self.window.title().as_deref() != Some(title.as_str()) {
            self.window.set_title(Some(&title));
        }
    }

    /// Makes the sidebar rows match the model.
    fn sync_sidebar(&self) {
        // The sidebar calls no action while it syncs, so the borrows hold.
        let model = self.model.borrow();
        let shells = self.shells.borrow();
        self.sidebar.sync(&model, |id| {
            shells.get(&id).map(Shell::label).unwrap_or_default()
        });
        // The edit dialog follows shells that open or end.
        if let Some(edit) = self.edit.borrow().as_ref() {
            let has_shells = model
                .project(edit.project())
                .is_some_and(|p| !p.shells.is_empty());
            edit.set_has_shells(has_shells);
        }
    }

    /// Saves the projects if they changed since the last save.
    fn save(&self) {
        let projects = self.model.borrow().to_saved();
        self.saver.save(projects);
    }

    /// Sets the default size of the window to what fits the sidebar (at
    /// its initial width) and a terminal view at its natural size
    /// ([`view::DEFAULT_GRID`]), plus the header bar and the window frame.
    /// The user's resizing replaces it.
    fn set_default_size(&self) {
        let width_of = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).1;
        let paned: &gtk::Widget = self.paned.upcast_ref();
        // The paned asks for its children's natural widths plus the handle.
        let handle = width_of(paned)
            - width_of(self.sidebar.widget().upcast_ref())
            - width_of(self.stack.upcast_ref());
        let (view_width, view_height) = view::natural_size(&self.stack);
        let width = SIDEBAR_WIDTH + handle.max(0) + view_width;
        let bar = adw::HeaderBar::new();
        let bar_height = bar.measure(gtk::Orientation::Vertical, -1).1;
        self.window
            .set_default_size(width, view_height + bar_height);
    }
}

/// The actions of the sidebar, which call the application through `weak`.
fn sidebar_actions(weak: &Weak<App>) -> Actions {
    let show = weak.clone();
    let new_shell = weak.clone();
    let new_project = weak.clone();
    let close_shell = weak.clone();
    let drop_line = weak.clone();
    let drop = weak.clone();
    let edit_project = weak.clone();
    Actions {
        edit_project: Box::new(move |project| {
            if let Some(app) = edit_project.upgrade() {
                app.edit_project(project);
            }
        }),
        drop_line: Box::new(move |dragged, target, half| {
            drop_line
                .upgrade()
                .and_then(|app| app.drop_line(dragged, target, half))
        }),
        drop: Box::new(move |dragged, target, half| {
            drop.upgrade()
                .is_some_and(|app| app.drop_on(dragged, target, half))
        }),
        close_shell: Box::new(move |id| {
            if let Some(app) = close_shell.upgrade()
                && let Err(e) = app.close_shell(id)
            {
                log::warn!("{e:#}");
            }
        }),
        show_shell: Box::new(move |id, focus| {
            if let Some(app) = show.upgrade() {
                app.show_shell(id, focus);
            }
        }),
        new_shell: Box::new(move |project| {
            if let Some(app) = new_shell.upgrade()
                && let Err(e) = app.new_shell(project)
            {
                log::error!("{e:#}");
            }
        }),
        new_project: Box::new(move || {
            if let Some(app) = new_project.upgrade() {
                app.new_project_with_dialog();
            }
        }),
    }
}

/// The direction of a shortcut that goes to the next or previous shell, or
/// moves the shell down or up: down and next are `Next`.
fn direction_of(shortcut: AppShortcut) -> Direction {
    match shortcut {
        AppShortcut::NextShell | AppShortcut::MoveShellDown => Direction::Next,
        _ => Direction::Previous,
    }
}

/// Appends the text of every label under `widget` to `out`.
fn collect_labels(widget: &gtk::Widget, out: &mut Vec<String>) {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        out.push(label.label().to_string());
    }
    let mut child = widget.first_child();
    while let Some(c) = child {
        collect_labels(&c, out);
        child = c.next_sibling();
    }
}

/// The page that the pane shows when no shell is open.
fn status_page() -> adw::StatusPage {
    adw::StatusPage::builder()
        .name("status-page")
        .icon_name("utilities-terminal-symbolic")
        .title("No shell open")
        .description(
            "Open a shell with Ctrl+Shift+T, the + button of a project or the New Project button.",
        )
        .build()
}

/// Creates the main window (not yet shown) around the sidebar and the
/// stack. Returns it and the paned.
fn build_window(
    application: &adw::Application,
    sidebar: &gtk::Box,
    pane: &adw::ToastOverlay,
) -> (adw::ApplicationWindow, gtk::Paned) {
    let paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(sidebar)
        .end_child(pane)
        .position(SIDEBAR_WIDTH)
        .resize_start_child(false)
        .shrink_start_child(false)
        .resize_end_child(true)
        .shrink_end_child(true)
        .build();
    sidebar::limit_width(&paned);

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&paned));

    let window = adw::ApplicationWindow::builder()
        .application(application)
        .title(DEFAULT_TITLE)
        .content(&content)
        .build();
    (window, paned)
}

/// Loads the projects from the state file at `path` (ADR 0013). Returns
/// the model and the saver: saving is off when there is no state path, and
/// when a bad state file could not be moved away (it must stay).
fn load_model(path: Option<PathBuf>, home: &Path) -> (Model, Saver) {
    let home = home.to_string_lossy();
    let Some(path) = path else {
        log::warn!(
            "no state directory (HOME and XDG_STATE_HOME are not set); projects are not saved"
        );
        let mut model = Model::new();
        model.add_project(DEFAULT_PROJECT_NAME, &home);
        let last = RefCell::new(model.to_saved());
        return (model, Saver { path: None, last });
    };
    let loaded = state::load(&path, &home);
    let keep_bad_file = matches!(loaded.origin, Origin::Recovered { backup: None });
    match &loaded.origin {
        Origin::FirstRun => log::info!("first run: no state file at {}", path.display()),
        Origin::Loaded => log::debug!("projects loaded from {}", path.display()),
        Origin::Recovered {
            backup: Some(backup),
        } => {
            log::warn!(
                "the state file was not usable; kept as {}",
                backup.display()
            );
        }
        Origin::Recovered { backup: None } => log::warn!(
            "the state file {} is not usable and cannot be moved; projects are not saved in this run",
            path.display()
        ),
    }
    let model = Model::from_saved(&loaded.projects);
    let saver = Saver {
        path: (!keep_bad_file).then_some(path),
        last: RefCell::new(loaded.projects),
    };
    (model, saver)
}

/// Whether a shell can start in `project_dir`: an absolute path of an
/// existing directory.
fn is_start_dir(project_dir: &str) -> bool {
    let dir = Path::new(project_dir);
    dir.is_absolute() && dir.is_dir()
}

/// The start directory of a new shell: the project's directory if it is
/// an absolute path of an existing directory, else `home` (ADR 0007
/// addendum).
fn start_dir(project_dir: &str, home: &Path) -> PathBuf {
    if is_start_dir(project_dir) {
        return project_dir.into();
    }
    if !project_dir.is_empty() {
        log::warn!(
            "the project directory {project_dir:?} does not exist; starting in the home directory"
        );
    }
    home.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh scratch directory in the temporary directory (`tmp/` of
    /// the checkout, `.cargo/config.toml`); each test has its own name.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sat-app-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        dir
    }

    #[test]
    fn start_dir_uses_an_existing_project_directory() {
        let dir = scratch("start-dir");
        let home = Path::new("/home/nobody");
        let text = dir.to_str().expect("UTF-8 path");
        assert_eq!(start_dir(text, home), dir);
    }

    #[test]
    fn start_dir_falls_back_to_home() {
        let home = Path::new("/home/nobody");
        let file = scratch("start-file").join("file");
        std::fs::write(&file, b"x").expect("write a file");
        for bad in [
            "",
            "relative/dir",
            "/nonexistent/sat-test-dir",
            file.to_str().expect("UTF-8 path"),
            "\u{202e}",
        ] {
            assert_eq!(start_dir(bad, home), home, "{bad:?}");
        }
    }

    #[test]
    fn first_run_has_one_new_project_and_saves_later() {
        let dir = scratch("first-run");
        let path = dir.join("sat/state.json");
        let (model, saver) = load_model(Some(path.clone()), Path::new("/home/u"));
        let projects = model.projects();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, DEFAULT_PROJECT_NAME);
        assert_eq!(projects[0].dir, "/home/u");
        assert_eq!(projects[0].shells, [] as [u64; 0]);
        // Nothing changed: nothing is written.
        saver.save(model.to_saved());
        assert!(!path.exists());
        let mut model = model;
        model.add_project("Second", "/tmp");
        saver.save(model.to_saved());
        let text = std::fs::read_to_string(&path).expect("the state file");
        assert!(text.contains("Second"), "{text}");
    }

    #[test]
    fn a_bad_file_that_cannot_move_is_never_replaced() {
        let dir = scratch("bad-stays");
        let path = dir.join("state.json");
        std::fs::write(&path, b"{ not json").expect("write the bad file");
        // Every backup name is taken by a directory, so no rename works.
        std::fs::create_dir_all(dir.join("state.json.bad")).expect("block the backup");
        for n in 1..=9 {
            std::fs::create_dir_all(dir.join(format!("state.json.bad.{n}")))
                .expect("block the backup");
        }
        let (mut model, saver) = load_model(Some(path.clone()), Path::new("/home/u"));
        assert_eq!(model.projects().len(), 1);
        model.add_project("Changed", "/tmp");
        saver.save(model.to_saved());
        assert_eq!(
            std::fs::read(&path).expect("the bad file"),
            b"{ not json",
            "the bad file was replaced"
        );
    }

    #[test]
    fn no_state_path_gives_one_project_and_no_saving() {
        let (mut model, saver) = load_model(None, Path::new("/home/u"));
        assert_eq!(model.projects().len(), 1);
        model.add_project("Other", "/tmp");
        // No path: nothing to write, and no panic.
        saver.save(model.to_saved());
        assert!(saver.path.is_none());
    }
}
