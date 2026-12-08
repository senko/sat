//! sat: a GNOME terminal with tabs grouped in projects, built on
//! libghostty-vt.
//!
//! For now the window shows only the layout: a resizable sidebar and the
//! terminal pane. docs/architecture.md describes the planned structure.

use adw::prelude::*;
use gtk::glib;

/// The application ID: D-Bus name, desktop file name and icon name.
const APP_ID: &str = "net.senko.Sat";

/// Initial width of the sidebar in pixels.
const SIDEBAR_WIDTH: i32 = 240;

fn main() -> glib::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    log::info!(
        "sat {}, libghostty-vt {}",
        env!("CARGO_PKG_VERSION"),
        sat_term::engine_version()
    );

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_window);
    app.run()
}

/// Creates and shows the main window.
fn build_window(app: &adw::Application) {
    let sidebar = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&gtk::Label::new(Some("Projects")))
        .build();
    let terminal_pane = adw::StatusPage::builder()
        .title("No shell")
        .description("Terminals come with milestone 1.")
        .build();

    let paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(&sidebar)
        .end_child(&terminal_pane)
        .position(SIDEBAR_WIDTH)
        .resize_start_child(false)
        .shrink_start_child(false)
        .build();

    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&paned));

    adw::ApplicationWindow::builder()
        .application(app)
        .title("sat")
        .default_width(1000)
        .default_height(700)
        .content(&content)
        .build()
        .present();
}
