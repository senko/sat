//! The end of a project's command (ADR 0014 addendum "The end of a
//! command").
//!
//! A shell tab closes when its shell ends. A command that ends soon after
//! its start most likely failed (a host that refuses the connection, a
//! program that does not exist), and its message would go with the tab. So
//! when a command ends within [`SOON`], whatever its exit code is, sat
//! shows a notice with the command, the time and the exit code. The notice
//! shows the tab, with its output, behind it; the tab closes with it, and
//! the pane goes back to the tab that the user had there.
//!
//! At most one dialog is open: a notice waits in `App.end_notices` until
//! the edit dialog, the palette or another confirmation has closed.

use std::{os::unix::process::ExitStatusExt as _, rc::Rc, time::Duration};

use adw::prelude::*;
use gtk::glib;
use sat_core::{model::ShellId, text};

use super::App;
use crate::terminal::Ended;

/// A command that ends in less than this time gets a notice.
const SOON: Duration = Duration::from_secs(5);

/// How long a notice ignores all keys and clicks, unless it comes at once
/// over the tab that the user has in the pane: they can be meant for the
/// tab or the dialog that the user was in, and would close the notice
/// unread.
const IGNORE_INPUT: Duration = Duration::from_secs(1);

/// The most characters of a command or a directory in a notice, a message
/// or a row label.
const MAX_SHOWN_CHARS: usize = 200;

/// The response ID of the notice's only button.
const CLOSE: &str = "close";

/// A notice that waits to be shown.
pub(super) struct Notice {
    /// The shell whose command ended.
    shell: ShellId,
    /// The text ([`notice_text`]).
    text: String,
    /// The command ended in the tab in the pane, with no dialog open: the
    /// notice takes input at once ([`IGNORE_INPUT`]).
    in_view: bool,
}

/// `text`, a command or a directory, for display: at most
/// [`MAX_SHOWN_CHARS`] characters, with "…" when it is cut.
pub(super) fn shorten(text: &str) -> String {
    let mut shown = text::strip_hidden(text, MAX_SHOWN_CHARS);
    if text.chars().count() > MAX_SHOWN_CHARS {
        shown.push('…');
    }
    shown
}

/// The text of a notice. The command has its own line, so that it is easy
/// to read:
///
/// ```text
/// The process
/// "ssh host"
/// ended in 0.31 s with exit code 255.
/// ```
fn notice_text(command: &str, ended: Ended) -> String {
    let how = match ended.status {
        Some(status) => match (status.code(), status.signal()) {
            (Some(code), _) => format!("with exit code {code}"),
            (None, Some(signal)) => format!("by signal {signal}"),
            (None, None) => "with an unknown exit code".to_owned(),
        },
        None => "with an unknown exit code".to_owned(),
    };
    format!(
        "The process\n\"{}\"\nended in {:.2} s {how}.",
        shorten(command),
        ended.after.as_secs_f64()
    )
}

/// Lets nobody close `dialog` for [`IGNORE_INPUT`].
fn ignore_input_at_first(dialog: &adw::AlertDialog) {
    dialog.set_response_enabled(CLOSE, false);
    dialog.set_can_close(false);
    let weak = dialog.downgrade();
    glib::timeout_add_local_once(IGNORE_INPUT, move || {
        if let Some(dialog) = weak.upgrade() {
            dialog.set_response_enabled(CLOSE, true);
            dialog.set_can_close(true);
            // The button could not take the focus before.
            if let Some(button) = dialog.default_widget() {
                button.grab_focus();
            }
        }
    });
}

impl App {
    /// The shell or command of the terminal `id` ended by itself: its tab
    /// closes, for a command that ended within [`SOON`] after the notice.
    pub(super) fn terminal_ended(self: &Rc<Self>, id: ShellId, ended: Ended) {
        let command = self
            .shells
            .borrow()
            .get(&id)
            .and_then(|shell| shell.command.clone());
        let Some(command) = command else {
            self.shell_ended(id);
            return;
        };
        let text = notice_text(&command, ended);
        log::debug!("shell {id}: {text:?}");
        if ended.after >= SOON {
            self.shell_ended(id);
            return;
        }
        let in_view = self.visible_shell() == Some(id) && !self.dialog_open();
        // The notice replaces the question whether to close this tab.
        self.close_alert_about(id);
        self.end_notices.borrow_mut().push_back(Notice {
            shell: id,
            text,
            in_view,
        });
        self.show_next_end_notice();
    }

    /// Shows the next waiting notice, unless a dialog is open or the window
    /// closes. Called whenever a dialog has closed.
    pub(super) fn show_next_end_notice(self: &Rc<Self>) {
        if self.dialog_open() || self.quit_confirmed.get() || self.window_closing.get() {
            return;
        }
        let next = {
            let shells = self.shells.borrow();
            let mut notices = self.end_notices.borrow_mut();
            // A tab that closed in the meantime needs no notice.
            notices.retain(|notice| shells.contains_key(&notice.shell));
            notices.pop_front()
        };
        let Some(Notice {
            shell,
            text,
            in_view,
        }) = next
        else {
            return;
        };
        let dialog = adw::AlertDialog::new(Some("Command ended"), Some(&text));
        dialog.add_response(CLOSE, "Close");
        dialog.set_default_response(Some(CLOSE));
        dialog.set_close_response(CLOSE);
        if !in_view {
            ignore_input_at_first(&dialog);
        }
        let before = self.visible_shell().filter(|&visible| visible != shell);
        self.show_shell(shell, false);
        self.show_alert(&dialog, vec![CLOSE], Some(shell), move |app, _| {
            // First, because `shell_ended` shows the next notice.
            if let Some(before) = before {
                app.show_shell(before, true);
            }
            app.shell_ended(shell);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::ExitStatus;

    fn ended(raw_status: Option<i32>, ms: u64) -> Ended {
        Ended {
            status: raw_status.map(ExitStatus::from_raw),
            after: Duration::from_millis(ms),
        }
    }

    #[test]
    fn the_notice_names_the_command_the_time_and_the_exit_code() {
        // The wait status has the exit code in the second byte and a signal
        // in the low bits (wait(2)).
        assert_eq!(
            notice_text("ssh host", ended(Some(255 << 8), 312)),
            "The process\n\"ssh host\"\nended in 0.31 s with exit code 255."
        );
        assert_eq!(
            notice_text("true", ended(Some(0), 4)),
            "The process\n\"true\"\nended in 0.00 s with exit code 0."
        );
        assert_eq!(
            notice_text("sleep 9", ended(Some(15), 4_000)),
            "The process\n\"sleep 9\"\nended in 4.00 s by signal 15."
        );
        assert_eq!(
            notice_text("x", ended(None, 1_000)),
            "The process\n\"x\"\nended in 1.00 s with an unknown exit code."
        );
    }

    #[test]
    fn long_commands_are_shortened() {
        assert_eq!(shorten("htop"), "htop");
        let exact = "é".repeat(MAX_SHOWN_CHARS);
        assert_eq!(shorten(&exact), exact);
        assert_eq!(shorten(&format!("{exact}x")), format!("{exact}…"));
    }
}
