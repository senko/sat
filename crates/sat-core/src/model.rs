//! The projects model and the drop and navigation logic of the sidebar,
//! without GTK (ADR 0013).
//!
//! Projects have stable IDs (saved in the state file), a name, a start
//! directory and an optional command. Each project keeps its shells as an ordered list of shell IDs
//! (runtime IDs, not saved). Moving a shell is one operation for both cases:
//! within its project, and (later) into another project. The sidebar shows
//! the model as a flat list of rows ([`Model::rows`]); a drop on that list
//! becomes a model operation through [`plan_drop`], which both the GTK drop
//! handler and the automation interface call.
//!
//! The model reads no environment: the caller passes the defaults (the name
//! [`DEFAULT_PROJECT_NAME`] and the home directory).

use crate::{
    state::SavedProject,
    text::{self, DEFAULT_PROJECT_NAME},
};

/// The ID of a project. Stable across restarts (saved in the state file).
pub type ProjectId = u64;
/// The ID of a shell. Not saved; unique within one run.
pub type ShellId = u64;

/// One project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Stable ID.
    pub id: ProjectId,
    /// The name in the sidebar.
    pub name: String,
    /// The start directory of new shells. A string, not a path: the saved
    /// state is JSON. It may name a directory that does not exist.
    pub dir: String,
    /// The command line that new shells run instead of the user's shell
    /// (see [`text::clean_command`]); empty for none.
    pub command: String,
    /// The shells, in sidebar order.
    pub shells: Vec<ShellId>,
}

/// One row of the sidebar's flat list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Row {
    /// The header row of a project.
    Project(ProjectId),
    /// A shell row, under its project's header.
    Shell(ShellId),
}

/// Where a drop lands relative to the row under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    /// The upper half: before the row.
    Above,
    /// The lower half: after the row.
    Below,
}

/// A direction in the sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Towards the top.
    Previous,
    /// Towards the bottom.
    Next,
}

/// A change of order. The indexes count after the removal of the item that
/// moves; an index past the end means "at the end".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// Put `shell` at `index` in the shells of `project`.
    Shell {
        /// The shell that moves.
        shell: ShellId,
        /// The project that gets it (the drop rules allow only its own).
        project: ProjectId,
        /// The index in the project's shell list.
        index: usize,
    },
    /// Put `project` at `index` in the project list.
    Project {
        /// The project that moves (with its shells).
        project: ProjectId,
        /// The index in the project list.
        index: usize,
    },
}

/// Why a model operation was refused. The model is unchanged then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    /// No project has this ID.
    #[error("unknown project")]
    UnknownProject,
    /// No project holds this shell.
    #[error("unknown shell")]
    UnknownShell,
    /// The name is empty after cleaning.
    #[error("the name is empty")]
    EmptyName,
    /// The directory is empty, has a NUL or is too long.
    #[error("the directory is not usable")]
    BadDir,
    /// The command has control characters or is too long.
    #[error("the command is not usable")]
    BadCommand,
    /// A project with shells cannot be removed.
    #[error("the project has open shells")]
    HasShells,
}

/// The projects, in order, and the counters for new IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    projects: Vec<Project>,
    next_project: ProjectId,
    next_shell: ShellId,
}

impl Default for Model {
    fn default() -> Self {
        Model {
            projects: Vec::new(),
            next_project: 1,
            next_shell: 1,
        }
    }
}

impl Model {
    /// A model with no projects.
    pub fn new() -> Self {
        Self::default()
    }

    /// A model from loaded projects, without shells. The loader
    /// ([`crate::state::load`]) has made the IDs unique and the texts
    /// clean. New project IDs start above the highest loaded one.
    pub fn from_saved(saved: &[SavedProject]) -> Self {
        let projects: Vec<Project> = saved
            .iter()
            .map(|s| Project {
                id: s.id,
                name: s.name.clone(),
                dir: s.dir.clone(),
                command: s.command.clone(),
                shells: Vec::new(),
            })
            .collect();
        let next_project = projects
            .iter()
            .map(|p| p.id)
            .max()
            .map_or(1, |m| m.saturating_add(1));
        Model {
            projects,
            next_project,
            next_shell: 1,
        }
    }

    /// The projects (without shells) in the form of the state file.
    pub fn to_saved(&self) -> Vec<SavedProject> {
        self.projects
            .iter()
            .map(|p| SavedProject {
                id: p.id,
                name: p.name.clone(),
                dir: p.dir.clone(),
                command: p.command.clone(),
            })
            .collect()
    }

    /// The projects in sidebar order.
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// The project with `id`.
    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    fn project_mut(&mut self, id: ProjectId) -> Option<&mut Project> {
        self.projects.iter_mut().find(|p| p.id == id)
    }

    /// The project that holds `shell`.
    pub fn project_of(&self, shell: ShellId) -> Option<ProjectId> {
        self.projects
            .iter()
            .find(|p| p.shells.contains(&shell))
            .map(|p| p.id)
    }

    /// All shells in sidebar order, across projects.
    pub fn shells(&self) -> impl Iterator<Item = ShellId> + '_ {
        self.projects.iter().flat_map(|p| p.shells.iter().copied())
    }

    /// The flat list of rows: each project's header, then its shells.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for p in &self.projects {
            rows.push(Row::Project(p.id));
            rows.extend(p.shells.iter().map(|&s| Row::Shell(s)));
        }
        rows
    }

    /// An unused project ID. The counter only grows; after an overflow
    /// (a state file with the ID `u64::MAX`) the lowest free ID is used.
    fn new_project_id(&mut self) -> ProjectId {
        let free = |id: ProjectId| self.projects.iter().all(|p| p.id != id);
        let id = if free(self.next_project) {
            self.next_project
        } else {
            (1..=ProjectId::MAX).find(|&i| free(i)).unwrap_or(1)
        };
        self.next_project = id.saturating_add(1);
        id
    }

    /// Adds a project at the end, without a command, and returns its ID. The
    /// caller passes the
    /// defaults (`DEFAULT_PROJECT_NAME` and the home directory) and the
    /// model keeps them as given, except that a name that is empty after
    /// cleaning becomes [`DEFAULT_PROJECT_NAME`].
    pub fn add_project(&mut self, name: &str, dir: &str) -> ProjectId {
        let id = self.new_project_id();
        self.projects.push(Project {
            id,
            name: text::clean_name(name).unwrap_or_else(|| DEFAULT_PROJECT_NAME.to_owned()),
            // As the loader does: an unusable directory is cleared (the
            // GUI then starts shells in $HOME).
            dir: text::clean_dir(dir).unwrap_or_default(),
            command: String::new(),
            shells: Vec::new(),
        });
        id
    }

    /// Renames a project. The name is cleaned like a title (see
    /// [`text::clean_name`]).
    pub fn rename_project(&mut self, id: ProjectId, name: &str) -> Result<(), ModelError> {
        let name = text::clean_name(name).ok_or(ModelError::EmptyName)?;
        self.project_mut(id).ok_or(ModelError::UnknownProject)?.name = name;
        Ok(())
    }

    /// Sets the start directory of a project (see [`text::clean_dir`]).
    pub fn set_project_dir(&mut self, id: ProjectId, dir: &str) -> Result<(), ModelError> {
        let dir = text::clean_dir(dir).ok_or(ModelError::BadDir)?;
        self.project_mut(id).ok_or(ModelError::UnknownProject)?.dir = dir;
        Ok(())
    }

    /// Sets the command of a project (see [`text::clean_command`]); an
    /// empty one means the user's shell.
    pub fn set_project_command(&mut self, id: ProjectId, command: &str) -> Result<(), ModelError> {
        let command = text::clean_command(command).ok_or(ModelError::BadCommand)?;
        self.project_mut(id)
            .ok_or(ModelError::UnknownProject)?
            .command = command;
        Ok(())
    }

    /// Removes a project. Refused while it has shells.
    pub fn remove_project(&mut self, id: ProjectId) -> Result<(), ModelError> {
        let at = self
            .projects
            .iter()
            .position(|p| p.id == id)
            .ok_or(ModelError::UnknownProject)?;
        if self.projects.get(at).is_some_and(|p| !p.shells.is_empty()) {
            return Err(ModelError::HasShells);
        }
        self.projects.remove(at);
        Ok(())
    }

    /// Adds a shell at the end of a project and returns its new ID.
    pub fn add_shell(&mut self, project: ProjectId) -> Result<ShellId, ModelError> {
        let id = self.next_shell;
        self.project_mut(project)
            .ok_or(ModelError::UnknownProject)?
            .shells
            .push(id);
        self.next_shell += 1;
        Ok(id)
    }

    /// Removes a shell from its project.
    pub fn remove_shell(&mut self, shell: ShellId) -> Result<(), ModelError> {
        for p in &mut self.projects {
            if let Some(i) = p.shells.iter().position(|&s| s == shell) {
                p.shells.remove(i);
                return Ok(());
            }
        }
        Err(ModelError::UnknownShell)
    }

    /// Puts `shell` at `index` of `project`'s shells (`index` counts after
    /// the removal; past the end means the end). Works within a project
    /// and between projects. Changes nothing when an ID is unknown.
    pub fn move_shell(
        &mut self,
        shell: ShellId,
        project: ProjectId,
        index: usize,
    ) -> Result<(), ModelError> {
        if self.project(project).is_none() {
            return Err(ModelError::UnknownProject);
        }
        self.remove_shell(shell)?;
        let target = self
            .project_mut(project)
            .ok_or(ModelError::UnknownProject)?;
        let index = index.min(target.shells.len());
        target.shells.insert(index, shell);
        Ok(())
    }

    /// Puts `project` (with its shells) at `index` of the project list
    /// (`index` counts after the removal; past the end means the end).
    pub fn move_project(&mut self, project: ProjectId, index: usize) -> Result<(), ModelError> {
        let from = self
            .projects
            .iter()
            .position(|p| p.id == project)
            .ok_or(ModelError::UnknownProject)?;
        let p = self.projects.remove(from);
        let index = index.min(self.projects.len());
        self.projects.insert(index, p);
        Ok(())
    }

    /// Applies a [`Move`].
    pub fn apply(&mut self, m: Move) -> Result<(), ModelError> {
        match m {
            Move::Shell {
                shell,
                project,
                index,
            } => self.move_shell(shell, project, index),
            Move::Project { project, index } => self.move_project(project, index),
        }
    }

    /// The shell to show when `shell` exits or closes (call it before
    /// [`Model::remove_shell`]): the next shell in the same project, else
    /// the previous one, else the nearest shell of another project (the
    /// first one below, else the last one above), else `None`.
    pub fn shell_after_removal(&self, shell: ShellId) -> Option<ShellId> {
        let at = self
            .projects
            .iter()
            .position(|p| p.shells.contains(&shell))?;
        let own = &self.projects.get(at)?.shells;
        let i = own.iter().position(|&s| s == shell)?;
        let near = own
            .get(i + 1)
            .or_else(|| i.checked_sub(1).and_then(|j| own.get(j)));
        if let Some(&s) = near {
            return Some(s);
        }
        let below = self
            .projects
            .iter()
            .skip(at + 1)
            .find_map(|p| p.shells.first());
        let above = self
            .projects
            .iter()
            .take(at)
            .rev()
            .find_map(|p| p.shells.last());
        below.or(above).copied()
    }

    /// The previous or next shell in sidebar order across projects, with
    /// wrap-around. With no `current` shell (none visible, or an unknown
    /// ID): the first shell for `Next`, the last for `Previous`. `None`
    /// when there is no shell. With one shell, that shell.
    pub fn adjacent_shell(&self, current: Option<ShellId>, dir: Direction) -> Option<ShellId> {
        let all: Vec<ShellId> = self.shells().collect();
        let n = all.len();
        let pos = current.and_then(|c| all.iter().position(|&s| s == c));
        let target = match (pos, dir) {
            (Some(i), Direction::Next) => (i + 1) % n,
            (Some(i), Direction::Previous) => (i + n - 1) % n,
            (None, Direction::Next) => 0,
            (None, Direction::Previous) => n.checked_sub(1)?,
        };
        all.get(target).copied()
    }

    /// Where the sidebar draws the drop line for the move `m`: an edge of
    /// a row in the order before the move. The line is where the moved row
    /// lands: above the row that will follow it, else below the row that
    /// will precede it. `None` for an unknown project.
    ///
    /// This is not always the row under the pointer: a project dropped on
    /// a shell of another project lands after that project's last shell.
    pub fn drop_line(&self, m: Move) -> Option<(Row, Half)> {
        match m {
            Move::Shell {
                shell,
                project,
                index,
            } => {
                let others: Vec<ShellId> = self
                    .project(project)?
                    .shells
                    .iter()
                    .copied()
                    .filter(|&s| s != shell)
                    .collect();
                Some(match (others.get(index), others.last()) {
                    (Some(&next), _) => (Row::Shell(next), Half::Above),
                    (None, Some(&last)) => (Row::Shell(last), Half::Below),
                    (None, None) => (Row::Project(project), Half::Below),
                })
            }
            Move::Project { project, index } => {
                let others: Vec<&Project> =
                    self.projects.iter().filter(|p| p.id != project).collect();
                if let Some(next) = others.get(index) {
                    return Some((Row::Project(next.id), Half::Above));
                }
                let last = others.last()?;
                let row = last
                    .shells
                    .last()
                    .map_or(Row::Project(last.id), |&s| Row::Shell(s));
                Some((row, Half::Below))
            }
        }
    }

    /// The move that shifts `shell` one place up or down within its
    /// project, or `None` at the end of the list or for an unknown shell.
    pub fn plan_shift(&self, shell: ShellId, dir: Direction) -> Option<Move> {
        let project = self.project(self.project_of(shell)?)?;
        let i = project.shells.iter().position(|&s| s == shell)?;
        let index = match dir {
            Direction::Previous => i.checked_sub(1)?,
            Direction::Next => i + 1,
        };
        (index < project.shells.len()).then_some(Move::Shell {
            shell,
            project: project.id,
            index,
        })
    }
}

/// Turns a drop of `dragged` on the row `target` (upper or lower half)
/// into a move, or `None` when the drop changes nothing or is not
/// allowed. Rules:
///
/// - A shell moves within its own project. A drop on another project's
///   rows is refused now; allowing it later is a change here only
///   ([`Move::Shell`] already names the project).
/// - A shell dropped on its project's header goes first.
/// - A project dropped on another project's header (upper half) goes
///   before that project; anywhere else on that project (header lower
///   half, its shells), after it.
pub fn plan_drop(model: &Model, dragged: Row, target: Row, half: Half) -> Option<Move> {
    match dragged {
        Row::Shell(shell) => plan_shell_drop(model, shell, target, half),
        Row::Project(project) => plan_project_drop(model, project, target, half),
    }
}

fn plan_shell_drop(model: &Model, shell: ShellId, target: Row, half: Half) -> Option<Move> {
    let own = model.project(model.project_of(shell)?)?;
    let now = own.shells.iter().position(|&s| s == shell)?;
    let index = match target {
        Row::Project(p) if p == own.id => 0,
        Row::Project(_) => return None,
        Row::Shell(t) => {
            if model.project_of(t)? != own.id {
                return None;
            }
            let at = own.shells.iter().position(|&s| s == t)?;
            let index = if half == Half::Below { at + 1 } else { at };
            // The index counts after the removal of the dragged shell.
            if now < index { index - 1 } else { index }
        }
    };
    (now != index).then_some(Move::Shell {
        shell,
        project: own.id,
        index,
    })
}

fn plan_project_drop(model: &Model, project: ProjectId, target: Row, half: Half) -> Option<Move> {
    let over = match target {
        Row::Project(p) => p,
        Row::Shell(s) => model.project_of(s)?,
    };
    let at = model.projects.iter().position(|p| p.id == over)?;
    let now = model.projects.iter().position(|p| p.id == project)?;
    let before = matches!(target, Row::Project(_)) && half == Half::Above;
    let mut index = if before { at } else { at + 1 };
    if now < index {
        index -= 1;
    }
    (now != index).then_some(Move::Project { project, index })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Row::{Project as P, Shell as S};

    /// Projects 1, 2, 3 with shells 1..=3, 4, none. (Shell IDs are 1-based
    /// from the model.)
    fn model() -> Model {
        let mut m = Model::new();
        for name in ["a", "b", "c"] {
            m.add_project(name, "/");
        }
        for p in [1, 1, 1, 2] {
            m.add_shell(p).expect("project exists");
        }
        m
    }

    fn after(mv: Move) -> Vec<Row> {
        let mut m = model();
        m.apply(mv).expect("a valid move");
        m.rows()
    }

    #[test]
    fn rows_list_headers_and_shells() {
        assert_eq!(model().rows(), [P(1), S(1), S(2), S(3), P(2), S(4), P(3)]);
        assert_eq!(model().shells().collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    #[test]
    fn project_operations() {
        let mut model = Model::new();
        let first = model.add_project("  \u{202e}Work\x07 ", "/home/u");
        let second = model.add_project("\x07", "/home/u");
        assert_eq!(
            model.project(first).map(|pr| pr.name.as_str()),
            Some("Work")
        );
        assert_eq!(
            model.project(second).map(|pr| pr.name.as_str()),
            Some("New Project")
        );
        assert_ne!(first, second);
        // An unusable directory is cleared, as the loader does.
        let third = model.add_project("x", "/a\0b");
        assert_eq!(model.project(third).map(|pr| pr.dir.as_str()), Some(""));
        assert_eq!(model.remove_project(third), Ok(()));
        assert_eq!(
            model.rename_project(first, "  "),
            Err(ModelError::EmptyName)
        );
        assert_eq!(
            model.rename_project(9, "x"),
            Err(ModelError::UnknownProject)
        );
        assert_eq!(model.rename_project(first, "Play"), Ok(()));
        assert_eq!(model.set_project_dir(first, ""), Err(ModelError::BadDir));
        assert_eq!(
            model.set_project_dir(first, "/a\0b"),
            Err(ModelError::BadDir)
        );
        assert_eq!(
            model.set_project_dir(9, "/x"),
            Err(ModelError::UnknownProject)
        );
        assert_eq!(model.set_project_dir(first, "/srv"), Ok(()));
        let proj = model.project(first).expect("project");
        assert_eq!((proj.name.as_str(), proj.dir.as_str()), ("Play", "/srv"));
        assert_eq!(proj.command, "");
        assert_eq!(model.set_project_command(first, " htop -d 5 "), Ok(()));
        assert_eq!(
            model.set_project_command(first, "a\nb"),
            Err(ModelError::BadCommand)
        );
        assert_eq!(
            model.set_project_command(9, "htop"),
            Err(ModelError::UnknownProject)
        );
        let command = |m: &Model| m.project(first).map(|p| p.command.clone());
        assert_eq!(command(&model).as_deref(), Some("htop -d 5"));
        let reloaded = Model::from_saved(&model.to_saved());
        assert_eq!(command(&reloaded).as_deref(), Some("htop -d 5"));
        assert_eq!(model.set_project_command(first, " "), Ok(()));
        assert_eq!(command(&model).as_deref(), Some(""));
        let shell = model.add_shell(first).expect("shell");
        assert_eq!(model.remove_project(first), Err(ModelError::HasShells));
        model.remove_shell(shell).expect("remove");
        assert_eq!(model.remove_shell(shell), Err(ModelError::UnknownShell));
        assert_eq!(model.remove_project(first), Ok(()));
        assert_eq!(model.remove_project(first), Err(ModelError::UnknownProject));
        assert_eq!(model.add_shell(first), Err(ModelError::UnknownProject));
    }

    #[test]
    fn ids_are_not_reused_in_a_run() {
        let mut m = Model::new();
        let a = m.add_project("a", "/");
        m.remove_project(a).expect("remove");
        assert_ne!(m.add_project("b", "/"), a);
        let s = m.add_shell(m.projects()[0].id).expect("shell");
        m.remove_shell(s).expect("remove");
        assert_ne!(m.add_shell(m.projects()[0].id), Ok(s));
    }

    #[test]
    fn saved_projects_set_the_id_counter() {
        let saved = |id| SavedProject {
            id,
            name: "x".into(),
            dir: "/".into(),
            command: String::new(),
        };
        let mut m = Model::from_saved(&[saved(7), saved(3)]);
        assert_eq!(m.add_project("n", "/"), 8);
        assert_eq!(
            m.to_saved().iter().map(|s| s.id).collect::<Vec<_>>(),
            [7, 3, 8]
        );
        // The highest ID: the counter cannot grow, a free ID is found.
        let mut m = Model::from_saved(&[saved(u64::MAX)]);
        let a = m.add_project("a", "/");
        let b = m.add_project("b", "/");
        assert!(a != u64::MAX && b != u64::MAX && a != b);
    }

    #[test]
    fn shell_moves_down_and_up_within_its_project() {
        let m = model();
        let mv = plan_drop(&m, S(1), S(3), Half::Below).expect("a move");
        assert_eq!(after(mv), [P(1), S(2), S(3), S(1), P(2), S(4), P(3)]);
        let mv = plan_drop(&m, S(3), S(1), Half::Above).expect("a move");
        assert_eq!(after(mv), [P(1), S(3), S(1), S(2), P(2), S(4), P(3)]);
        let mv = plan_drop(&m, S(3), P(1), Half::Below).expect("a move");
        assert_eq!(after(mv), [P(1), S(3), S(1), S(2), P(2), S(4), P(3)]);
    }

    #[test]
    fn drops_that_change_nothing_give_none() {
        let m = model();
        assert_eq!(plan_drop(&m, S(1), S(1), Half::Above), None);
        assert_eq!(plan_drop(&m, S(1), S(2), Half::Above), None);
        assert_eq!(plan_drop(&m, S(2), S(1), Half::Below), None);
        assert_eq!(plan_drop(&m, S(1), P(1), Half::Above), None);
        assert_eq!(plan_drop(&m, P(1), P(1), Half::Above), None);
        assert_eq!(plan_drop(&m, P(1), S(2), Half::Below), None);
        assert_eq!(plan_drop(&m, P(2), S(3), Half::Below), None);
    }

    #[test]
    fn shell_does_not_move_to_another_project_in_the_rules() {
        let m = model();
        assert_eq!(plan_drop(&m, S(1), S(4), Half::Above), None);
        assert_eq!(plan_drop(&m, S(1), P(3), Half::Below), None);
        // The model itself can do it (product requirement 5, later).
        let mut m = model();
        m.apply(Move::Shell {
            shell: 1,
            project: 3,
            index: 0,
        })
        .expect("move");
        assert_eq!(m.rows(), [P(1), S(2), S(3), P(2), S(4), P(3), S(1)]);
    }

    #[test]
    fn project_moves_with_its_shells() {
        let m = model();
        let mv = plan_drop(&m, P(1), P(3), Half::Below).expect("a move");
        assert_eq!(after(mv), [P(2), S(4), P(3), P(1), S(1), S(2), S(3)]);
        let mv = plan_drop(&m, P(3), P(1), Half::Above).expect("a move");
        assert_eq!(after(mv), [P(3), P(1), S(1), S(2), S(3), P(2), S(4)]);
        let mv = plan_drop(&m, P(1), S(4), Half::Above).expect("a move");
        assert_eq!(after(mv), [P(2), S(4), P(1), S(1), S(2), S(3), P(3)]);
    }

    #[test]
    fn unknown_ids_give_none_or_an_error() {
        let m = model();
        assert_eq!(plan_drop(&m, S(99), S(1), Half::Above), None);
        assert_eq!(plan_drop(&m, S(1), S(99), Half::Above), None);
        assert_eq!(plan_drop(&m, P(9), P(1), Half::Above), None);
        assert_eq!(plan_drop(&m, P(1), P(9), Half::Above), None);
        let mut m = model();
        let before = m.clone();
        let mv = Move::Project {
            project: 9,
            index: 0,
        };
        assert_eq!(m.apply(mv), Err(ModelError::UnknownProject));
        let mv = Move::Shell {
            shell: 99,
            project: 1,
            index: 0,
        };
        assert_eq!(m.apply(mv), Err(ModelError::UnknownShell));
        let mv = Move::Shell {
            shell: 1,
            project: 9,
            index: 0,
        };
        assert_eq!(m.apply(mv), Err(ModelError::UnknownProject));
        assert_eq!(m, before);
    }

    #[test]
    fn index_past_the_end_means_the_end() {
        let mut m = model();
        m.move_shell(1, 1, usize::MAX).expect("move");
        m.move_project(1, usize::MAX).expect("move");
        assert_eq!(m.rows(), [P(2), S(4), P(3), P(1), S(2), S(3), S(1)]);
    }

    #[test]
    fn shell_after_removal() {
        let m = model();
        // The next one in the same project, else the previous one.
        assert_eq!(m.shell_after_removal(1), Some(2));
        assert_eq!(m.shell_after_removal(2), Some(3));
        assert_eq!(m.shell_after_removal(3), Some(2));
        // The only shell of its project: another project.
        assert_eq!(m.shell_after_removal(4), Some(3));
        assert_eq!(m.shell_after_removal(99), None);
        // Another project: the first one below, else the last one above.
        let mut m = Model::new();
        let (a, b, c) = (
            m.add_project("a", "/"),
            m.add_project("b", "/"),
            m.add_project("c", "/"),
        );
        let (s1, s2) = (m.add_shell(a).expect("a"), m.add_shell(a).expect("a"));
        let s3 = m.add_shell(b).expect("b");
        let s4 = m.add_shell(c).expect("c");
        assert_eq!(m.shell_after_removal(s3), Some(s4));
        assert_eq!(m.shell_after_removal(s4), Some(s3));
        m.remove_shell(s3).expect("remove");
        assert_eq!(m.shell_after_removal(s4), Some(s2));
        m.remove_shell(s4).expect("remove");
        m.remove_shell(s2).expect("remove");
        assert_eq!(m.shell_after_removal(s1), None);
    }

    #[test]
    fn adjacent_shell_wraps_around() {
        let m = model();
        let next = |c| m.adjacent_shell(c, Direction::Next);
        let prev = |c| m.adjacent_shell(c, Direction::Previous);
        assert_eq!(next(Some(1)), Some(2));
        assert_eq!(next(Some(3)), Some(4));
        assert_eq!(next(Some(4)), Some(1));
        assert_eq!(prev(Some(1)), Some(4));
        assert_eq!(prev(Some(4)), Some(3));
        assert_eq!(next(None), Some(1));
        assert_eq!(prev(None), Some(4));
        assert_eq!(next(Some(99)), Some(1));
        let mut one = Model::new();
        let p = one.add_project("a", "/");
        assert_eq!(one.adjacent_shell(None, Direction::Next), None);
        assert_eq!(one.adjacent_shell(None, Direction::Previous), None);
        let s = one.add_shell(p).expect("shell");
        assert_eq!(one.adjacent_shell(Some(s), Direction::Next), Some(s));
        assert_eq!(one.adjacent_shell(Some(s), Direction::Previous), Some(s));
    }

    /// The drop line of the drop `dragged` on `target` (`half`).
    fn line(m: &Model, dragged: Row, target: Row, half: Half) -> Option<(Row, Half)> {
        plan_drop(m, dragged, target, half).and_then(|mv| m.drop_line(mv))
    }

    #[test]
    fn drop_line_shows_where_a_shell_lands() {
        let m = model();
        // Rows: P1 S1 S2 S3 P2 S4 P3.
        assert_eq!(line(&m, S(3), S(1), Half::Above), Some((S(1), Half::Above)));
        assert_eq!(line(&m, S(3), P(1), Half::Above), Some((S(1), Half::Above)));
        assert_eq!(line(&m, S(1), S(3), Half::Below), Some((S(3), Half::Below)));
        // The lower half of S2 is the upper edge of S3.
        assert_eq!(line(&m, S(1), S(2), Half::Below), Some((S(3), Half::Above)));
        // Refused and no-op drops have no line.
        assert_eq!(line(&m, S(1), S(4), Half::Above), None);
        assert_eq!(line(&m, S(1), S(1), Half::Below), None);
        // A shell into an empty project (not allowed by the rules yet).
        let mv = Move::Shell {
            shell: 4,
            project: 3,
            index: 0,
        };
        assert_eq!(m.drop_line(mv), Some((P(3), Half::Below)));
    }

    #[test]
    fn drop_line_shows_where_a_project_lands() {
        let m = model();
        assert_eq!(line(&m, P(3), P(1), Half::Above), Some((P(1), Half::Above)));
        // A project dropped on a shell of another project lands after that
        // project: above the next header, not at the shell.
        assert_eq!(line(&m, P(3), S(2), Half::Above), Some((P(2), Half::Above)));
        // At the end: below the last row of the last other project.
        assert_eq!(line(&m, P(1), P(3), Half::Below), Some((P(3), Half::Below)));
        assert_eq!(line(&m, P(2), P(3), Half::Below), Some((P(3), Half::Below)));
        let mv = Move::Project {
            project: 3,
            index: 9,
        };
        assert_eq!(m.drop_line(mv), Some((S(4), Half::Below)));
        assert_eq!(line(&m, P(1), S(3), Half::Below), None);
        // Unknown projects and a model with one project.
        let mv = Move::Shell {
            shell: 1,
            project: 9,
            index: 0,
        };
        assert_eq!(m.drop_line(mv), None);
        let mut one = Model::new();
        let p = one.add_project("a", "/");
        let mv = Move::Project {
            project: p,
            index: 0,
        };
        assert_eq!(one.drop_line(mv), None);
    }

    #[test]
    fn shift_stays_in_the_project() {
        let m = model();
        let down = m.plan_shift(1, Direction::Next).expect("a move");
        assert_eq!(after(down), [P(1), S(2), S(1), S(3), P(2), S(4), P(3)]);
        let up = m.plan_shift(3, Direction::Previous).expect("a move");
        assert_eq!(after(up), [P(1), S(1), S(3), S(2), P(2), S(4), P(3)]);
        assert_eq!(m.plan_shift(1, Direction::Previous), None);
        assert_eq!(m.plan_shift(3, Direction::Next), None);
        assert_eq!(m.plan_shift(4, Direction::Next), None);
        assert_eq!(m.plan_shift(4, Direction::Previous), None);
        assert_eq!(m.plan_shift(99, Direction::Next), None);
    }
}
