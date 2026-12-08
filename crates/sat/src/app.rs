//! The main window and the life of projects and shells
//! (docs/adr/0014-sidebar-and-shells.md).
//!
//! The window is a header bar over a `GtkPaned`: the [`Sidebar`] on the
//! left, a `GtkStack` on the right with one [`TerminalView`] per shell and
//! an `AdwStatusPage` for "no shell open". [`App`] owns the model
//! (`sat_core::model::Model`), the source of truth for projects, shells and
//! their order; the widgets follow it:
//!
//! - New project: "New Project" in `$HOME`, with one shell, shown.
//! - New shell: at the end of its project, in the project's directory
//!   ([`start_dir`]), shown and focused.
//! - Shell end: the row and the view go; the shell that
//!   `Model::shell_after_removal` names is shown, else the status page.
//!   The window stays.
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
    collections::HashMap,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
};

use adw::prelude::*;
use anyhow::{Context as _, anyhow};
use gtk::{gdk, glib};
use sat_core::{
    model::{Model, Project, ProjectId, Row, ShellId},
    state::{self, Origin, SavedProject},
    text::DEFAULT_PROJECT_NAME,
};

use crate::{
    clipboard,
    sidebar::{self, Actions, Sidebar},
    terminal::{Callbacks, DEFAULT_TITLE, Terminal},
    view::{self, TerminalView},
};

/// Initial width of the sidebar in pixels.
pub(crate) const SIDEBAR_WIDTH: i32 = 240;

/// The stack page name of the status page.
const EMPTY_PAGE: &str = "no-shell";

/// One open shell.
struct Shell {
    view: TerminalView,
    /// The program name (for example "bash"): the row label without a
    /// title.
    name: String,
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
    sidebar: Sidebar,
    model: RefCell<Model>,
    shells: RefCell<HashMap<ShellId, Shell>>,
    /// The shell in the pane; `None`: the status page.
    visible: Cell<Option<ShellId>>,
    /// The home directory: the directory of new projects, and the start
    /// directory when a project's own does not exist.
    home: PathBuf,
    saver: Saver,
}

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
            let (window, paned) = build_window(application, sidebar.widget(), &stack);
            Self {
                window,
                paned,
                stack,
                sidebar,
                model: RefCell::new(model),
                shells: RefCell::default(),
                visible: Cell::new(None),
                home,
                saver,
            }
        });
        app.sync_sidebar();
        app.set_default_size();
        app
    }

    /// The main window.
    pub(crate) fn window(&self) -> &adw::ApplicationWindow {
        &self.window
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

    /// Opens a shell at the end of `project`, in the project's directory,
    /// and shows it with the focus.
    pub(crate) fn new_shell(self: &Rc<Self>, project: ProjectId) -> anyhow::Result<ShellId> {
        let (id, dir) = {
            let mut model = self.model.borrow_mut();
            let dir = model
                .project(project)
                .map(|p| p.dir.clone())
                .ok_or_else(|| anyhow!("no project with ID {project}"))?;
            (model.add_shell(project)?, dir)
        };
        let cwd = start_dir(&dir, &self.home);
        // The shell starts at the size of the pane, so that it is not
        // resized (SIGWINCH) right after its start.
        let size = view::grid_for(&self.stack).unwrap_or_default();
        let terminal = match Terminal::start(id, cwd, size, self.callbacks(id)) {
            Ok(terminal) => terminal,
            Err(e) => {
                // Not synced yet: only the model knows the shell.
                let _ = self.model.borrow_mut().remove_shell(id);
                return Err(e).context("cannot start the shell");
            }
        };
        let view = TerminalView::new(&terminal);
        self.stack
            .add_named(&view, Some(&sidebar::row_name(Row::Shell(id))));
        let shell = Shell {
            view,
            name: terminal.program_name(),
            title: None,
        };
        self.shells.borrow_mut().insert(id, shell);
        self.sync_sidebar();
        self.save();
        self.show_shell(id, true);
        log::debug!("shell {id} started in project {project}");
        Ok(id)
    }

    /// Shows `shell` in the pane and selects its row; with `focus`, its
    /// terminal also gets the keyboard focus. False for an unknown shell.
    pub(crate) fn show_shell(&self, shell: ShellId, focus: bool) -> bool {
        let Some(view) = self.view(shell) else {
            return false;
        };
        if self.visible.get() != Some(shell) {
            self.visible.set(Some(shell));
            self.stack.set_visible_child(&view);
            self.sidebar.select_shell(Some(shell));
            self.update_title();
        }
        if focus {
            view.grab_focus();
        }
        true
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
        let exited = Box::new(move || {
            // Not inside the terminal's own callback: the removal drops the
            // terminal.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.shell_ended(id);
                }
            });
        });
        Callbacks {
            title_changed,
            exited,
            clipboard_write: Box::new(|target, text| {
                // OSC 52 write by the program (allowed; reads are denied in
                // `sat_term`, ADR 0011).
                if let Some(display) = gdk::Display::default() {
                    clipboard::set_text(&display, target.into(), text);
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

    /// The shell `id` ended: its row and view go, the next shell is shown.
    fn shell_ended(&self, id: ShellId) {
        let next = self.model.borrow().shell_after_removal(id);
        if self.model.borrow_mut().remove_shell(id).is_err() {
            return;
        }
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
            self.stack.remove(&shell.view);
        }
        self.sync_sidebar();
        self.save();
        log::debug!("shell {id} ended; showing {:?}", self.visible.get());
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
    Actions {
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
            if let Some(app) = new_project.upgrade()
                && let (_, Err(e)) = app.new_project()
            {
                log::error!("{e:#}");
            }
        }),
    }
}

/// The page that the pane shows when no shell is open.
fn status_page() -> adw::StatusPage {
    adw::StatusPage::builder()
        .icon_name("utilities-terminal-symbolic")
        .title("No shell open")
        .description("Open a shell with the + button of a project or with the New Project button.")
        .build()
}

/// Creates the main window (not yet shown) around the sidebar and the
/// stack. Returns it and the paned.
fn build_window(
    application: &adw::Application,
    sidebar: &gtk::Box,
    stack: &gtk::Stack,
) -> (adw::ApplicationWindow, gtk::Paned) {
    let paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(sidebar)
        .end_child(stack)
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

/// The start directory of a new shell: the project's directory if it is
/// an absolute path of an existing directory, else `home` (ADR 0007
/// addendum).
fn start_dir(project_dir: &str, home: &Path) -> PathBuf {
    let dir = Path::new(project_dir);
    if dir.is_absolute() && dir.is_dir() {
        return dir.to_owned();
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
