//! sat: a GNOME terminal with tabs grouped in projects, built on
//! libghostty-vt.
//!
//! The window ([`app::App`]) has the sidebar with the projects and their
//! shells, and the terminal pane, which shows one shell at a time in a
//! [`view::TerminalView`]. With `--automation`, sat exports the D-Bus
//! automation interface. docs/architecture.md describes the structure.

mod app;
mod automation;
mod clipboard;
mod font;
mod input;
mod live;
mod opener;
mod palette;
mod render;
mod settings;
mod sidebar;
mod terminal;
mod toast;
mod view;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::{gio, glib};

/// The application ID: D-Bus name, desktop file name and icon name.
const APP_ID: &str = "net.senko.Sat";

/// Set when sat quits because of an error; the exit status is then 1.
static FAILED: AtomicBool = AtomicBool::new(false);

/// Marks the run as failed. Call it before `quit()` on an error.
pub(crate) fn fail() {
    FAILED.store(true, Ordering::Relaxed);
}

fn main() -> glib::ExitCode {
    // Before any call into libghostty-vt: it takes the PNG decoder only
    // then (ADR 0021).
    sat_term::init();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    log::info!(
        "sat {}, libghostty-vt {}",
        env!("CARGO_PKG_VERSION"),
        sat_term::engine_version()
    );
    // The config file is read once; changes apply at the next start.
    settings::init();

    // With the flag, the application never attaches to another sat
    // instance (ADR 0005). The flags must be set before GApplication
    // parses the command line, so the flag is looked up here too.
    let automation = std::env::args_os().skip(1).any(|a| a == "--automation");
    let mut flags = gio::ApplicationFlags::empty();
    if automation {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();
    app.add_main_option(
        "automation",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Export the D-Bus automation interface (for tests)",
        None,
    );
    app.connect_activate(move |app| activate(app, automation));
    let status = app.run();
    if FAILED.load(Ordering::Relaxed) {
        glib::ExitCode::FAILURE
    } else {
        status
    }
}

/// Shows the window with the saved projects and no shell (ground rules,
/// ADR 0014); the second activation only presents it.
fn activate(application: &adw::Application, automation: bool) {
    if let Some(window) = application.active_window() {
        window.present();
        return;
    }
    let app = app::App::new(application);
    app.window().present();
    if automation {
        let target = automation::Target {
            app: app.clone(),
            application: application.clone().upcast(),
        };
        if let Err(e) = automation::export(target) {
            log::error!("cannot export the automation interface: {e}");
            fail();
            application.quit();
            return;
        }
    }
    // The projects and shells live as long as the application.
    application.connect_shutdown(move |_| {
        let _ = &app;
    });
}

#[cfg(test)]
mod tests {
    use super::APP_ID;

    /// GNOME on Wayland matches a window to its launcher by the application
    /// ID, X11 by the window class: both must equal `APP_ID`, and the
    /// installed file must be named `APP_ID.desktop`.
    #[test]
    fn the_launcher_matches_the_application_id() {
        let template = include_str!("../../../data/net.senko.Sat.desktop.in");
        let class = template
            .lines()
            .find_map(|l| l.strip_prefix("StartupWMClass="));
        assert_eq!(class, Some(APP_ID));
        let justfile = include_str!("../../../justfile");
        assert!(
            justfile.contains(&format!("\"$apps_dir/{APP_ID}.desktop\"")),
            "the justfile does not install {APP_ID}.desktop"
        );
    }
}
