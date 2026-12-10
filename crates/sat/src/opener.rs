//! Opening a link target that the user clicked (ADR 0019, addendum "GUI (M5
//! feature 3a)"): GNOME's default application for the target, or the
//! program of the config key `link-command` (docs/config.md).
//!
//! Every target goes through [`sat_term::check_open`] first, for both ways.
//! A refused target starts nothing; a log message says why, with the target
//! in the form of [`sat_term::display_target`] (invisible characters
//! escaped). Nothing here returns an error: failures go to the log.
//!
//! - Default: `gtk::UriLauncher` with the window as the parent. Outside a
//!   sandbox GTK calls GIO's default handler with the display's launch
//!   context (startup notification, Wayland activation token); with the
//!   `OpenURI` portal, the portal does it.
//! - `link-command`: the argument vector of [`LinkCommand::args`], started
//!   without a shell by `gio::SubprocessLauncher`: stdin from `/dev/null`,
//!   stdout and stderr silenced, no file descriptors other than 0 to 2,
//!   and the child is reaped by GIO when it exits. The child gets sat's own
//!   environment (not the environment of the shells, `sat_term::env`), plus
//!   an activation token from the display's launch context in
//!   `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID`, as GIO sets them for
//!   the applications that it starts
//!   (<https://wayland.app/protocols/xdg-activation-v1>,
//!   <https://specifications.freedesktop.org/startup-notification-spec/latest/>).

use std::ffi::OsStr;

use gtk::{gdk, gio, glib, prelude::*};
use sat_core::config::LinkCommand;
use sat_term::{check_open, display_target, local_host_name};

use crate::settings;

/// The environment variables that carry the activation token (Wayland's
/// xdg-activation and X11 startup notification).
const TOKEN_VARIABLES: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

/// Opens `target`, a link that the user clicked in `widget`, with the
/// configured opener. A refused target or a failure goes to the log.
pub(crate) fn open(widget: &impl IsA<gtk::Widget>, target: &str) {
    let shown = display_target(target);
    if let Err(reason) = check_open(target, local_host_name().as_deref()) {
        log::warn!("not opening the link {shown}: {reason}");
        return;
    }
    let widget = widget.as_ref();
    match &settings::get().link_command {
        Some(command) => run_command(widget, command, target),
        None => launch_default(widget, target, shown),
    }
}

/// Opens `target` with GNOME's default application. The result comes
/// later; an error goes to the log.
fn launch_default(widget: &gtk::Widget, target: &str, shown: String) {
    log::debug!("opening the link {shown} with the default application");
    let parent = widget.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(target).launch(parent.as_ref(), gio::Cancellable::NONE, move |result| {
        if let Err(e) = result {
            log::warn!("cannot open the link {shown}: {e}");
        }
    });
}

/// Starts `command` for `target`, without a shell.
fn run_command(widget: &gtk::Widget, command: &LinkCommand, target: &str) {
    let program = command.program();
    let args = command.args(target);
    let argv: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    let context = widget.display().app_launch_context();
    let token = activation_token(&context, program);
    for variable in TOKEN_VARIABLES {
        match &token {
            Some(token) => launcher.setenv(variable, token.as_str(), true),
            None => launcher.unsetenv(variable),
        }
    }
    match launcher.spawn(&argv) {
        Ok(child) => log::debug!(
            "started the link command {program:?} (pid {})",
            child.identifier().as_deref().unwrap_or("?")
        ),
        Err(e) => {
            log::warn!("cannot start the link command {program:?}: {e}");
            if let Some(token) = &token {
                context.launch_failed(token);
            }
        }
    }
}

/// An activation token for a program that sat starts, from the launch
/// context of the display (Wayland: an xdg-activation token for the
/// latest input of sat's window; X11: a startup notification ID). `None`
/// when the display gives none.
fn activation_token(context: &gdk::AppLaunchContext, program: &str) -> Option<glib::GString> {
    // The X11 backend takes the name of the program from an `AppInfo`; the
    // Wayland backend does not use it. Creating one starts nothing.
    let info = gio::AppInfo::create_from_commandline(
        glib::shell_quote(program),
        None,
        gio::AppInfoCreateFlags::SUPPORTS_STARTUP_NOTIFICATION,
    )
    .map_err(|e| log::debug!("no app info for {program:?}: {e}"))
    .ok()?;
    context.startup_notify_id(Some(&info), &[])
}
