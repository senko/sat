//! Core data of sat that does not need GTK: the config file, the projects
//! model, the saved state and the text rules for names and directories
//! (docs/architecture.md, ADR 0013).
//!
//! The crate depends on neither GTK nor GLib, so its tests run without a
//! display.

pub mod config;
mod files;
pub mod model;
pub mod state;
pub mod text;

#[cfg(test)]
mod testutil;

pub use config::{Config, CursorStyle, Diagnostic, DiagnosticKind, Rgb};
pub use model::{Direction, Half, Model, ModelError, Move, Project, ProjectId, Row, ShellId};
pub use state::{Loaded, Origin, SavedProject, StateError};
