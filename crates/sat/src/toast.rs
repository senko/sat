//! Short messages over the terminal pane (`AdwToast`): the copy
//! notification (`clipboard`) and a project's command that sat did not
//! start (`app`).
//!
//! At most one message shows. The thread-local [`SHOWN`] keeps it, also for
//! the automation interface ([`shown`]).

use std::cell::RefCell;

thread_local! {
    /// The message that shows now, if any. GTK objects stay on the main
    /// thread, so a thread-local is the one place for it. Cleared when the
    /// toast is dismissed.
    static SHOWN: RefCell<Option<adw::Toast>> = const { RefCell::new(None) };
}

/// Shows `title` (plain text, no markup) in `overlay` for `seconds`, as the
/// only toast: the toast that shows now is dismissed first. A flood of
/// calls then keeps at most two toasts (one leaving, one new) and a queue
/// never builds up.
pub(crate) fn show(overlay: &adw::ToastOverlay, title: &str, seconds: u32) {
    if let Some(old) = SHOWN.with_borrow_mut(Option::take) {
        old.dismiss();
    }
    let toast = adw::Toast::builder()
        .use_markup(false)
        .title(title)
        .timeout(seconds)
        .build();
    toast.connect_dismissed(|toast| {
        SHOWN.with_borrow_mut(|shown| {
            if shown.as_ref() == Some(toast) {
                *shown = None;
            }
        });
    });
    SHOWN.with_borrow_mut(|shown| *shown = Some(toast.clone()));
    overlay.add_toast(toast);
}

/// The text of the message that shows now, `None` without one.
pub(crate) fn shown() -> Option<String> {
    SHOWN.with_borrow(|shown| {
        shown
            .as_ref()
            .map(|t| t.title().map(String::from).unwrap_or_default())
    })
}
