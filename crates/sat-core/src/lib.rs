//! Core data of sat that does not need GTK: the config file, the projects
//! model and the saved state (docs/architecture.md, ADR 0013).
//!
//! The crate depends on neither GTK nor GLib, so its tests run without a
//! display.

pub mod config;
pub mod model;
pub mod state;
pub mod text;

pub use config::{Config, CursorStyle, Diagnostic, DiagnosticKind, Rgb};
pub use model::{Direction, Half, Model, ModelError, Move, Project, ProjectId, Row, ShellId};
pub use state::{Loaded, Origin, SavedProject, StateError};
