//! Core data of sat that does not need GTK: the config file now, the
//! projects model and the saved state in M2 (docs/architecture.md).
//!
//! The crate depends on neither GTK nor GLib, so its tests run without a
//! display.

pub mod config;

pub use config::{Config, CursorStyle, Diagnostic, DiagnosticKind, Rgb};
