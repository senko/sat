//! sat: a GNOME terminal with tabs grouped in projects, built on
//! libghostty-vt.
//!
//! For now the window shows the layout (a resizable sidebar placeholder
//! and the terminal pane) and runs one shell session in a
//! [`view::TerminalView`] that takes keyboard input. With `--automation`, sat exports the D-Bus
//! automation interface. docs/architecture.md describes the planned
//! structure.

mod automation;
mod font;
mod input;
mod render;
mod terminal;
mod view;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::{gio, glib};

use terminal::{Callbacks, DEFAULT_TITLE, Terminal};
use view::TerminalView;

/// The application ID: D-Bus name, desktop file name and icon name.
const APP_ID: &str = "net.senko.Sat";

/// Initial width of the sidebar in pixels.
const SIDEBAR_WIDTH: i32 = 240;

/// Set when sat quits because of an error; the exit status is then 1.
static FAILED: AtomicBool = AtomicBool::new(false);

/// Marks the run as failed. Call it before `quit()` on an error.
pub(crate) fn fail() {
    FAILED.store(true, Ordering::Relaxed);
}

fn main() -> glib::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    log::info!(
        "sat {}, libghostty-vt {}",
        env!("CARGO_PKG_VERSION"),
        sat_term::engine_version()
    );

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

/// Shows the window with one shell; the second activation only presents it.
fn activate(app: &adw::Application, automation: bool) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let (window, paned) = build_window(app);
    let weak = window.downgrade();
    let title_window = window.downgrade();
    let callbacks = Callbacks {
        title_changed: Box::new(move |title| {
            if let Some(window) = title_window.upgrade() {
                window.set_title(Some(title));
            }
        }),
        exited: Box::new(move || {
            // M1: the window closes when the shell exits, and with it the
            // application (works item 11).
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        }),
    };
    let shell = match Terminal::start(1, callbacks) {
        Ok(shell) => shell,
        Err(e) => {
            // M1 has one shell; without it the window is useless.
            log::error!("cannot start the shell: {e}");
            fail();
            app.quit();
            return;
        }
    };
    let view = TerminalView::new(&shell);
    paned.set_end_child(Some(&view));
    view.grab_focus();
    if automation {
        let target = automation::Target {
            shells: vec![view.clone()],
            window: window.clone().upcast(),
            app: app.clone().upcast(),
        };
        if let Err(e) = automation::export(target) {
            log::error!("cannot export the automation interface: {e}");
            fail();
            app.quit();
            return;
        }
    }
    // The shell lives as long as the application.
    app.connect_shutdown(move |_| {
        let _ = &shell;
    });
}

/// Creates and shows the main window. Returns it and the paned whose end
/// child is the terminal pane.
fn build_window(app: &adw::Application) -> (adw::ApplicationWindow, gtk::Paned) {
    let sidebar = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&gtk::Label::new(Some("Projects")))
        .build();

    let paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(&sidebar)
        .position(SIDEBAR_WIDTH)
        .resize_start_child(false)
        .shrink_start_child(false)
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&paned));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(DEFAULT_TITLE)
        .default_width(1000)
        .default_height(700)
        .content(&content)
        .build();
    window.present();
    (window, paned)
}
