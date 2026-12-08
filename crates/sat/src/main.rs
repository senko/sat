//! sat: a GNOME terminal with tabs grouped in projects, built on
//! libghostty-vt.
//!
//! For now the window shows the layout (a resizable sidebar placeholder
//! and the terminal pane) and runs one shell session in a
//! [`view::TerminalView`] that takes keyboard input. With `--automation`, sat exports the D-Bus
//! automation interface. docs/architecture.md describes the planned
//! structure.

mod automation;
mod clipboard;
mod font;
mod input;
mod render;
mod settings;
mod terminal;
mod view;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::{gdk, gio, glib};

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

/// Shows the window with one shell; the second activation only presents it.
fn activate(app: &adw::Application, automation: bool) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let (window, paned, sidebar) = build_window(app);
    let weak = window.downgrade();
    let title_window = window.downgrade();
    let callbacks = Callbacks {
        title_changed: Box::new(move |title| {
            if let Some(window) = title_window.upgrade() {
                window.set_title(Some(title));
            }
        }),
        clipboard_write: Box::new(|target, text| {
            // OSC 52 write by the program (allowed; reads are denied in
            // `sat_term`, ADR 0011).
            if let Some(display) = gdk::Display::default() {
                clipboard::set_text(&display, target.into(), text);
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
    set_default_size(&window, &paned, &sidebar, &view);
    window.present();
    view.grab_focus();
    if automation {
        let target = automation::Target {
            shells: vec![view.clone()],
            window: window.clone().upcast(),
            paned: paned.clone(),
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

/// Sets the default size of the window to what fits the sidebar (at its
/// initial width) and the terminal view at its natural size
/// ([`view::DEFAULT_GRID`]), plus the header bar and the window frame.
/// The user's resizing, and the saved size of a later milestone, replace
/// it.
fn set_default_size(
    window: &adw::ApplicationWindow,
    paned: &gtk::Paned,
    sidebar: &gtk::ScrolledWindow,
    view: &TerminalView,
) {
    let width_of = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).1;
    let height_of = |w: &gtk::Widget| w.measure(gtk::Orientation::Vertical, -1).1;
    // The paned asks for its children's natural widths plus the handle.
    let handle =
        width_of(paned.upcast_ref()) - width_of(sidebar.upcast_ref()) - width_of(view.upcast_ref());
    let width = SIDEBAR_WIDTH + handle.max(0) + width_of(view.upcast_ref());
    let bar = adw::HeaderBar::new();
    let height = height_of(view.upcast_ref()) + height_of(bar.upcast_ref());
    window.set_default_size(width, height);
}

/// Creates the main window (not yet shown). Returns it, the paned whose
/// end child is the terminal pane, and the sidebar.
fn build_window(
    app: &adw::Application,
) -> (adw::ApplicationWindow, gtk::Paned, gtk::ScrolledWindow) {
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
        .resize_end_child(true)
        .shrink_end_child(true)
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&paned));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(DEFAULT_TITLE)
        .content(&content)
        .build();
    (window, paned, sidebar)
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
