//! The saved state: `$XDG_STATE_HOME/sat/state.json` (ADR 0013).
//!
//! Format (version 1), pretty-printed:
//!
//! ```json
//! {"version":1,"projects":[{"id":1,"name":"sat","dir":"/home/u/sat"}]}
//! ```
//!
//! A project with a command also has `"command":"ssh host"`; without the
//! field, the project runs the user's shell.
//!
//! Reading never panics (the file is untrusted input). A file that is too
//! large, not a regular file, not JSON, of another version or with a wrong
//! type is renamed to `state.json.bad` (replacing an older one), and the
//! result is the same as for the first run. Single entries are repaired or
//! dropped (duplicate IDs, too many projects, unusable names, directories
//! and commands), each with a warning; the rest loads.
//!
//! First run and recovery: [`load`] returns one project "New Project" with
//! the start directory that the caller passes (the model reads no
//! environment, and neither does the loader). A valid file with no projects
//! (the user deleted them all) stays empty.
//!
//! Writing is atomic: a temporary file in the same directory, `fsync`,
//! `rename` over the old file, `fsync` of the directory.
//!
//! Location: the XDG base directory specification,
//! <https://specifications.freedesktop.org/basedir-spec/latest/>.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use log::warn;
use serde::{Deserialize, Serialize};

use crate::{
    files::{ReadProblem, read_regular_capped, xdg_file},
    text::{self, DEFAULT_PROJECT_NAME},
};

/// The format version that this code writes and reads.
const VERSION: u32 = 1;

/// The largest state file that sat reads (1 MiB; 20 projects take ~2 KB).
pub const MAX_STATE_BYTES: u64 = 1024 * 1024;

/// The most projects that sat loads.
pub const MAX_PROJECTS: usize = 1000;

/// One saved project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedProject {
    /// Stable ID.
    pub id: u64,
    /// The name.
    pub name: String,
    /// The start directory, as a string (JSON strings are UTF-8).
    pub dir: String,
    /// The command that runs instead of the user's shell; empty for none.
    /// Files from before M10 do not have the field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
}

/// The file as a whole.
#[derive(Serialize, Deserialize)]
struct FileV1 {
    version: u32,
    projects: Vec<SavedProject>,
}

/// Only the version, to give another version a clear message.
#[derive(Deserialize)]
struct Header {
    version: u32,
}

/// Where the loaded projects came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// No state file: the first run.
    FirstRun,
    /// The file was read (entries may have been repaired or dropped).
    Loaded,
    /// The file could not be used. It was renamed to `backup`. With
    /// `None` every rename failed and the bad file is still at the state
    /// path: the caller must not [`save`] in this run, because that would
    /// replace the file.
    Recovered {
        /// Where the bad file is now.
        backup: Option<PathBuf>,
    },
}

/// What loading found.
#[derive(Debug, PartialEq, Eq)]
pub struct Loaded {
    /// The projects, in order. For [`Origin::FirstRun`] and
    /// [`Origin::Recovered`]: one project "New Project" in the caller's
    /// directory.
    pub projects: Vec<SavedProject>,
    /// The problems. [`load`] has logged each with `warn!`.
    pub warnings: Vec<String>,
    /// Where the projects came from.
    pub origin: Origin,
}

/// Errors of [`save`].
#[derive(Debug, thiserror::Error)]
pub enum StateError {
    /// A file operation failed.
    #[error("{what} {path}: {source}")]
    Io {
        /// The operation.
        what: &'static str,
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// The state could not be encoded.
    #[error("cannot encode the state: {0}")]
    Encode(#[from] serde_json::Error),
}

fn io(what: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> StateError {
    let path = path.to_owned();
    move |source| StateError::Io { what, path, source }
}

/// The state file path: `$XDG_STATE_HOME/sat/state.json`, else
/// `$HOME/.local/state/sat/state.json`. An empty or relative
/// `xdg_state_home` is ignored (the XDG specification says so). `None`
/// when neither variable gives an absolute directory.
pub fn state_path(xdg_state_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    xdg_file(xdg_state_home, home, ".local/state", "state.json")
}

/// The state file path from the environment (see [`state_path`]).
pub fn default_path() -> Option<PathBuf> {
    state_path(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME"))
}

/// One project "New Project" in `dir`: the state of a first run.
fn fresh(dir: &str) -> Vec<SavedProject> {
    vec![SavedProject {
        id: 1,
        name: DEFAULT_PROJECT_NAME.to_owned(),
        dir: dir.to_owned(),
        command: String::new(),
    }]
}

/// Reads the state file at `path`. `default_dir` is the start directory of
/// the project that a first run or a recovery creates (the caller passes
/// the home directory).
pub fn load(path: &Path, default_dir: &str) -> Loaded {
    let bytes = match read_capped(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return Loaded {
                projects: fresh(default_dir),
                warnings: Vec::new(),
                origin: Origin::FirstRun,
            };
        }
        Err(problem) => return reject(path, default_dir, &problem),
    };
    match parse(&bytes) {
        Ok((projects, warnings)) => {
            for w in &warnings {
                warn!("{}: {w}", path.display());
            }
            Loaded {
                projects,
                warnings,
                origin: Origin::Loaded,
            }
        }
        Err(problem) => reject(path, default_dir, &problem),
    }
}

/// Parses the file content. `Err` means that the file cannot be used.
fn parse(bytes: &[u8]) -> Result<(Vec<SavedProject>, Vec<String>), String> {
    // serde_json limits the nesting depth (128): deep input is an error.
    // Two passes: the header alone gives the "unknown version" message for
    // a file of another version, whose other fields may differ in shape.
    let header: Header =
        serde_json::from_slice(bytes).map_err(|e| format!("not a valid state file: {e}"))?;
    if header.version != VERSION {
        return Err(format!("unknown version {}", header.version));
    }
    let file: FileV1 =
        serde_json::from_slice(bytes).map_err(|e| format!("not a valid state file: {e}"))?;
    let mut warnings = Vec::new();
    let mut projects = Vec::new();
    let mut ids = HashSet::new();
    for p in file.projects {
        if projects.len() >= MAX_PROJECTS {
            warnings.push(format!(
                "more than {MAX_PROJECTS} projects; the rest are dropped"
            ));
            break;
        }
        if !ids.insert(p.id) {
            warnings.push(format!("duplicate project ID {}; entry dropped", p.id));
            continue;
        }
        let name = text::clean_name(&p.name).unwrap_or_else(|| {
            warnings.push(format!(
                "project {}: empty name; \"{DEFAULT_PROJECT_NAME}\" used",
                p.id
            ));
            DEFAULT_PROJECT_NAME.to_owned()
        });
        let dir = text::clean_dir(&p.dir).unwrap_or_else(|| {
            warnings.push(format!("project {}: unusable directory; cleared", p.id));
            String::new()
        });
        let command = text::clean_command(&p.command).unwrap_or_else(|| {
            warnings.push(format!("project {}: unusable command; cleared", p.id));
            String::new()
        });
        projects.push(SavedProject {
            id: p.id,
            name,
            dir,
            command,
        });
    }
    Ok((projects, warnings))
}

/// Reads at most [`MAX_STATE_BYTES`]; `Ok(None)` when the file does not
/// exist. Only a regular file is read (a FIFO would block the start).
fn read_capped(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let max = usize::try_from(MAX_STATE_BYTES).unwrap_or(usize::MAX);
    read_regular_capped(path, max).map_err(|problem| match problem {
        ReadProblem::NotAFile => "not a regular file".to_owned(),
        ReadProblem::TooLarge => format!("larger than {MAX_STATE_BYTES} bytes"),
        ReadProblem::Open(e) => format!("cannot open: {e}"),
        ReadProblem::Read(e) => format!("cannot read: {e}"),
    })
}

/// `path` with `suffix` appended to the file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path
        .file_name()
        .unwrap_or(OsStr::new("state.json"))
        .to_owned();
    name.push(suffix);
    path.with_file_name(name)
}

/// The backup names that [`reject`] tries, in order: `.bad`, then
/// `.bad.1` to `.bad.9` (when `.bad` is, for example, a directory).
fn backup_names(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    std::iter::once(with_suffix(path, ".bad"))
        .chain((1..=9).map(move |n| with_suffix(path, &format!(".bad.{n}"))))
}

/// Moves the bad file aside and returns the state of a first run.
fn reject(path: &Path, default_dir: &str, problem: &str) -> Loaded {
    let mut warnings = vec![format!("{}: {problem}", path.display())];
    let mut last_error = None;
    let moved = backup_names(path).find(|backup| match fs::rename(path, backup) {
        Ok(()) => true,
        Err(e) => {
            last_error = Some(e);
            false
        }
    });
    match (&moved, last_error) {
        (Some(backup), _) => {
            warnings.push(format!("kept as {}; starting fresh", backup.display()));
        }
        (None, e) => warnings.push(format!(
            "cannot keep a backup ({}); starting fresh, and the state is not saved in this run",
            e.map_or_else(|| "no name left".to_owned(), |e| e.to_string())
        )),
    }
    for w in &warnings {
        warn!("{w}");
    }
    Loaded {
        projects: fresh(default_dir),
        warnings,
        origin: Origin::Recovered { backup: moved },
    }
}

/// Writes the state atomically: `state.json.tmp` in the same directory,
/// fsync, rename, fsync of the directory. Creates the directory if needed.
/// A failed write removes the temporary file.
pub fn save(path: &Path, projects: &[SavedProject]) -> Result<(), StateError> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    // The XDG specification asks for 0700 on directories that the
    // application creates.
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(io("create", dir))?;
    let json = serde_json::to_vec_pretty(&FileV1 {
        version: VERSION,
        projects: projects.to_vec(),
    })?;
    let tmp = with_suffix(path, ".tmp");
    let written = write_synced(&tmp, &json)
        .and_then(|()| fs::rename(&tmp, path).map_err(io("rename to", path)));
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(io("fsync", dir))
}

fn write_synced(tmp: &Path, json: &[u8]) -> Result<(), StateError> {
    // A stale temporary file (from a crash, or another mode) goes first, so
    // that the new one is created with mode 0600.
    let _ = fs::remove_file(tmp);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(tmp)
        .map_err(io("create", tmp))?;
    f.write_all(json).map_err(io("write", tmp))?;
    f.sync_all().map_err(io("fsync", tmp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;
    use std::fmt::Write as _;

    fn project(id: u64, name: &str) -> SavedProject {
        SavedProject {
            id,
            name: name.into(),
            dir: "/home/u".into(),
            command: String::new(),
        }
    }

    fn fresh_projects() -> Vec<SavedProject> {
        vec![project(1, "New Project")]
    }

    #[test]
    fn path_follows_xdg() {
        let p = |x: Option<&str>, h: Option<&str>| state_path(x.map(Into::into), h.map(Into::into));
        let want = |s: &str| Some(PathBuf::from(s));
        assert_eq!(p(Some("/x"), Some("/h")), want("/x/sat/state.json"));
        assert_eq!(p(None, Some("/h")), want("/h/.local/state/sat/state.json"));
        assert_eq!(
            p(Some(""), Some("/h")),
            want("/h/.local/state/sat/state.json")
        );
        assert_eq!(
            p(Some("rel"), Some("/h")),
            want("/h/.local/state/sat/state.json")
        );
        assert_eq!(p(Some("rel"), Some("relhome")), None);
        assert_eq!(p(None, None), None);
    }

    #[test]
    fn round_trip_keeps_order() {
        let dir = Scratch::new("rt");
        let path = dir.path().join("sat/state.json");
        let projects = vec![project(3, "b \"quoted\" ✓"), project(1, "a\\b")];
        save(&path, &projects).expect("save");
        let loaded = load(&path, "/home/u");
        assert_eq!(loaded.projects, projects);
        assert_eq!(loaded.warnings, Vec::<String>::new());
        assert_eq!(loaded.origin, Origin::Loaded);
        assert!(!with_suffix(&path, ".tmp").exists());
    }

    #[test]
    fn a_command_is_saved_and_an_empty_one_leaves_no_field() {
        let dir = Scratch::new("command");
        let path = dir.path().join("state.json");
        let with = SavedProject {
            command: r#"ssh -t host 'echo "a\b" ✓'"#.into(),
            ..project(1, "remote")
        };
        let projects = vec![with, project(2, "local")];
        save(&path, &projects).expect("save");
        let text = fs::read_to_string(&path).expect("read");
        assert_eq!(text.matches("\"command\"").count(), 1, "{text}");
        let loaded = load(&path, "/home/u");
        assert_eq!(loaded.projects, projects);
        assert_eq!(loaded.warnings, Vec::<String>::new());
    }

    #[test]
    fn an_unusable_command_is_cleared_and_the_project_stays() {
        let long = "x".repeat(text::MAX_COMMAND_CHARS + 1);
        let json = format!(
            r#"{{"version":1,"projects":[
            {{"id":1,"name":"a","dir":"/","command":"echo a\nrm b"}},
            {{"id":2,"name":"b","dir":"/","command":"{long}"}},
            {{"id":3,"name":"c","dir":"/","command":"  htop  "}},
            {{"id":4,"name":"d","dir":"/","command":" "}}]}}"#
        );
        let (_dir, _, loaded) = load_bytes("badcommand", json.as_bytes());
        let commands: Vec<_> = loaded.projects.iter().map(|p| p.command.as_str()).collect();
        assert_eq!(commands, ["", "", "htop", ""]);
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
        assert_eq!(loaded.origin, Origin::Loaded);
    }

    #[test]
    fn empty_list_stays_empty() {
        let dir = Scratch::new("empty-list");
        let path = dir.path().join("state.json");
        save(&path, &[]).expect("save");
        let loaded = load(&path, "/home/u");
        assert_eq!(loaded.projects, Vec::<SavedProject>::new());
        assert_eq!(loaded.origin, Origin::Loaded);
    }

    #[test]
    fn missing_file_is_the_first_run() {
        let dir = Scratch::new("missing");
        let loaded = load(&dir.path().join("state.json"), "/home/u");
        assert_eq!(loaded.projects, fresh_projects());
        assert_eq!(loaded.warnings, Vec::<String>::new());
        assert_eq!(loaded.origin, Origin::FirstRun);
    }

    fn load_bytes(name: &str, bytes: &[u8]) -> (Scratch, PathBuf, Loaded) {
        let dir = Scratch::new(name);
        let path = dir.path().join("state.json");
        fs::write(&path, bytes).expect("write");
        let loaded = load(&path, "/home/u");
        (dir, path, loaded)
    }

    #[test]
    fn bad_files_are_kept_and_start_fresh() {
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        let cases: Vec<(&str, Vec<u8>)> =
            vec![
            ("empty", Vec::new()),
            ("garbage", b"\xff\xfe\x00not json".to_vec()),
            ("truncated", br#"{"version":1,"projects":[{"id":1,"na"#.to_vec()),
            ("wrongtype", br#"{"version":1,"projects":{"id":1}}"#.to_vec()),
            (
                "negid",
                br#"{"version":1,"projects":[{"id":-1,"name":"x","dir":"/"}]}"#.to_vec(),
            ),
            (
                "bigid",
                br#"{"version":1,"projects":[{"id":1e400,"name":"x","dir":"/"}]}"#.to_vec(),
            ),
            ("version", br#"{"version":2,"projects":[]}"#.to_vec()),
            ("noversion", br#"{"projects":[]}"#.to_vec()),
            ("deep", deep.into_bytes()),
            (
                "badutf8",
                b"{\"version\":1,\"projects\":[{\"id\":1,\"name\":\"\xc3\x28\",\"dir\":\"/\"}]}"
                    .to_vec(),
            ),
            ("huge", vec![b' '; 2 * 1024 * 1024]),
        ];
        for (name, bytes) in cases {
            let (_dir, path, loaded) = load_bytes(name, &bytes);
            assert_eq!(loaded.projects, fresh_projects(), "{name}");
            assert!(!loaded.warnings.is_empty(), "{name}");
            let Origin::Recovered {
                backup: Some(backup),
            } = loaded.origin
            else {
                panic!("{name}: no backup: {:?}", loaded.origin);
            };
            assert_eq!(backup, with_suffix(&path, ".bad"), "{name}");
            assert_eq!(fs::read(&backup).expect("backup"), bytes, "{name}");
            assert!(!path.exists(), "{name}");
        }
    }

    #[test]
    fn a_newer_bad_file_replaces_an_older_backup() {
        let dir = Scratch::new("bad-twice");
        let path = dir.path().join("state.json");
        fs::write(&path, b"one").expect("write");
        load(&path, "/");
        fs::write(&path, b"two").expect("write");
        load(&path, "/");
        assert_eq!(
            fs::read(with_suffix(&path, ".bad")).expect("backup"),
            b"two"
        );
    }

    #[test]
    fn a_directory_is_not_read() {
        let dir = Scratch::new("not-a-file");
        let d = dir.path();
        let path = d.join("state.json");
        fs::create_dir(&path).expect("mkdir");
        let loaded = load(&path, "/home/u");
        assert_eq!(loaded.projects, fresh_projects());
        assert!(matches!(loaded.origin, Origin::Recovered { .. }));
    }

    #[test]
    fn entries_are_repaired_or_dropped() {
        let (_dir, _, loaded) = load_bytes(
            "dup",
            "{\"version\":1,\"unknown\":true,\"projects\":[\
             {\"id\":1,\"name\":\"a\\u0000b\\u001b[31m\\u202e\",\"dir\":\"/x\"},\
             {\"id\":1,\"name\":\"again\",\"dir\":\"/y\"},\
             {\"id\":2,\"name\":\"c\",\"dir\":\"/z\",\"extra\":[1,2]},\
             {\"id\":3,\"name\":\"\\u202e \",\"dir\":\"\"},\
             {\"id\":4,\"name\":\"d\",\"dir\":\"/a\\u0000b\"}]}"
                .as_bytes(),
        );
        let names: Vec<_> = loaded.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["ab[31m", "c", "New Project", "d"]);
        let dirs: Vec<_> = loaded.projects.iter().map(|p| p.dir.as_str()).collect();
        assert_eq!(dirs, ["/x", "/z", "", ""]);
        assert_eq!(loaded.warnings.len(), 4);
        assert_eq!(loaded.origin, Origin::Loaded);
    }

    #[test]
    fn names_are_capped() {
        let json = format!(
            r#"{{"version":1,"projects":[{{"id":1,"name":"{}","dir":"/"}}]}}"#,
            "é".repeat(5000)
        );
        let (_dir, _, loaded) = load_bytes("longname", json.as_bytes());
        assert_eq!(
            loaded.projects.first().map(|p| p.name.chars().count()),
            Some(200)
        );
    }

    #[test]
    fn too_many_projects_are_cut() {
        let mut json = String::from(r#"{"version":1,"projects":["#);
        for i in 0..1500 {
            write!(json, r#"{{"id":{i},"name":"p","dir":"/"}},"#).expect("write to a String");
        }
        json.pop();
        json.push_str("]}");
        let (_dir, _, loaded) = load_bytes("many", json.as_bytes());
        assert_eq!(loaded.projects.len(), MAX_PROJECTS);
        assert_eq!(loaded.warnings.len(), 1);
    }

    #[test]
    fn save_replaces_and_a_stale_temp_file_does_not_matter() {
        let dir = Scratch::new("replace");
        let path = dir.path().join("state.json");
        fs::write(with_suffix(&path, ".tmp"), b"junk").expect("write");
        save(&path, &[project(1, "a")]).expect("save");
        save(&path, &[project(2, "b")]).expect("save again");
        assert_eq!(load(&path, "/").projects, [project(2, "b")]);
    }

    #[test]
    fn files_and_directory_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = Scratch::new("modes");
        let d = dir.path();
        let path = d.join("new").join("state.json");
        // A stale temporary file with a wider mode must not pass it on.
        fs::create_dir_all(d.join("new")).expect("mkdir");
        fs::set_permissions(d.join("new"), fs::Permissions::from_mode(0o755)).expect("chmod");
        let tmp = with_suffix(&path, ".tmp");
        fs::write(&tmp, b"junk").expect("write");
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644)).expect("chmod");
        save(&path, &[project(1, "a")]).expect("save");
        let mode = |p: &Path| fs::metadata(p).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        // A directory that save creates gets 0700.
        let fresh = d.join("created").join("sat").join("state.json");
        save(&fresh, &[project(1, "a")]).expect("save");
        assert_eq!(mode(fresh.parent().expect("parent")), 0o700);
    }

    #[test]
    fn a_bad_file_gets_a_numbered_backup_when_bad_is_taken() {
        let dir = Scratch::new("bad-taken");
        let d = dir.path();
        let path = d.join("state.json");
        fs::write(&path, b"not json").expect("write");
        fs::create_dir_all(with_suffix(&path, ".bad")).expect("a directory named .bad");
        let loaded = load(&path, "/home");
        assert_eq!(
            loaded.origin,
            Origin::Recovered {
                backup: Some(with_suffix(&path, ".bad.1"))
            }
        );
        assert_eq!(
            fs::read(with_suffix(&path, ".bad.1")).expect("backup"),
            b"not json"
        );
        assert!(!path.exists());
    }

    #[test]
    fn save_error_leaves_no_temp_file() {
        let dir = Scratch::new("save-error");
        let d = dir.path();
        // The target is a directory: the rename fails.
        let path = d.join("state.json");
        fs::create_dir(&path).expect("mkdir");
        fs::write(path.join("x"), b"x").expect("write");
        assert!(save(&path, &[project(1, "a")]).is_err());
        assert!(!with_suffix(&path, ".tmp").exists());
    }
}
