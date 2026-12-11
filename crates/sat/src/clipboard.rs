//! The GDK clipboards that sat uses: the CLIPBOARD (Ctrl+Shift+C and
//! Ctrl+Shift+V, OSC 52 writes with the target `c`) and the PRIMARY
//! selection (set when a selection ends, pasted by the middle button, OSC
//! 52 with the target `p` or `s`).
//!
//! The copy notification ("N characters copied", ADR 0011 addendum):
//! [`copy_with_notice`] writes the CLIPBOARD and calls `show_notice`,
//! which shows an `AdwToast` in a toast overlay and keeps it in the
//! thread-local `SHOWN`; [`shown_notice`] reads that record for the
//! automation interface. `TerminalView::copy_to_clipboard` finds the
//! overlay of a view.
//!
//! Clipboard content is untrusted input from other applications: only text
//! is read, and what the terminal does with it is limited by
//! [`sat_term::Screen::encode_paste`] (sanitizing, 64 MiB at most).

use std::cell::RefCell;

use gtk::{gdk, gio, glib, prelude::*};
use sat_term::ClipboardTarget;

/// Which clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The system clipboard.
    Clipboard,
    /// The primary selection.
    Primary,
}

impl Kind {
    /// Parses the name that the automation interface uses.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "clipboard" => Some(Self::Clipboard),
            "primary" => Some(Self::Primary),
            _ => None,
        }
    }

    /// The GDK clipboard of this kind on `display`.
    pub(crate) fn on(self, display: &gdk::Display) -> gdk::Clipboard {
        match self {
            Self::Clipboard => display.clipboard(),
            Self::Primary => display.primary_clipboard(),
        }
    }
}

impl From<ClipboardTarget> for Kind {
    fn from(target: ClipboardTarget) -> Self {
        match target {
            ClipboardTarget::Clipboard => Self::Clipboard,
            ClipboardTarget::Primary => Self::Primary,
        }
    }
}

/// Puts `text` into the clipboard `kind`.
pub(crate) fn set_text(display: &gdk::Display, kind: Kind, text: &str) {
    kind.on(display).set_text(text);
}

/// How long the copy notification shows, in seconds (the timeout of
/// `AdwToast` is in whole seconds).
const NOTICE_SECONDS: u32 = 2;

thread_local! {
    /// The copy notification that shows now, if any. GTK objects stay on
    /// the main thread, so a thread-local is the one place for it. Cleared
    /// when the toast is dismissed.
    static SHOWN: RefCell<Option<adw::Toast>> = const { RefCell::new(None) };
}

/// The text of the copy notification for `count` characters.
fn notice_text(count: usize) -> String {
    if count == 1 {
        "1 character copied".to_owned()
    } else {
        format!("{count} characters copied")
    }
}

/// Copies `text` to the CLIPBOARD and shows "N characters copied" in
/// `overlay` (ADR 0011 addendum). All CLIPBOARD writes of sat itself (not
/// the automation method) go through here. Nothing shows without an
/// overlay or for an empty text.
pub(crate) fn copy_with_notice(
    display: &gdk::Display,
    overlay: Option<&adw::ToastOverlay>,
    text: &str,
) {
    set_text(display, Kind::Clipboard, text);
    if let Some(overlay) = overlay
        && !text.is_empty()
    {
        show_notice(overlay, &notice_text(text.chars().count()));
    }
}

/// Shows `title` as the only toast: the toast that shows now is dismissed
/// first. A flood of writes then keeps at most two toasts (one leaving,
/// one new) and a queue never builds up.
fn show_notice(overlay: &adw::ToastOverlay, title: &str) {
    if let Some(old) = SHOWN.with_borrow_mut(Option::take) {
        old.dismiss();
    }
    let toast = adw::Toast::builder()
        .title(title)
        .timeout(NOTICE_SECONDS)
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

/// The title of the copy notification that shows now, `None` without one.
pub(crate) fn shown_notice() -> Option<String> {
    SHOWN.with_borrow(|shown| {
        shown
            .as_ref()
            .map(|t| t.title().map(String::from).unwrap_or_default())
    })
}

/// The most bytes that sat reads from a clipboard or sets with
/// `SetClipboardText`: the limit of the paste encoder (64 MiB). More is
/// refused before it is in memory (another application can offer any
/// amount).
pub(crate) const MAX_CLIPBOARD_BYTES: usize = sat_term::MAX_PASTE_BYTES;

/// Bytes per read from the clipboard stream.
const READ_CHUNK: usize = 64 * 1024;

/// Text formats that sat asks for, in order; GDK picks one that the owner
/// of the clipboard offers.
const TEXT_MIME_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "TEXT",
];

/// Reads the text of the clipboard `kind` and calls `done` with it: `None`
/// when the clipboard holds no text (empty, or another content type), `Err`
/// when the read failed or the text is larger than
/// [`MAX_CLIPBOARD_BYTES`]. `done` runs later, from the main loop. Invalid
/// UTF-8 becomes U+FFFD.
pub(crate) fn read_text(
    display: &gdk::Display,
    kind: Kind,
    done: impl FnOnce(Result<Option<String>, glib::Error>) + 'static,
) {
    let clipboard = kind.on(display);
    glib::MainContext::default().spawn_local(async move {
        done(read_bounded(&clipboard).await);
    });
}

/// Reads the clipboard's text as a stream, at most [`MAX_CLIPBOARD_BYTES`].
async fn read_bounded(clipboard: &gdk::Clipboard) -> Result<Option<String>, glib::Error> {
    let stream = match clipboard
        .read_future(&TEXT_MIME_TYPES, glib::Priority::DEFAULT)
        .await
    {
        Ok((stream, _mime)) => stream,
        // GDK reports "Format ... not supported" (NOT_FOUND) when no format
        // of the content is text, also when the clipboard is empty.
        Err(e)
            if e.matches(gio::IOErrorEnum::NotFound)
                || e.matches(gio::IOErrorEnum::NotSupported) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    loop {
        let chunk = stream
            .read_bytes_future(READ_CHUNK, glib::Priority::DEFAULT)
            .await?;
        if chunk.is_empty() {
            break;
        }
        if bytes.len().saturating_add(chunk.len()) > MAX_CLIPBOARD_BYTES {
            let _ = stream.close_future(glib::Priority::DEFAULT).await;
            return Err(glib::Error::new(
                gio::IOErrorEnum::MessageTooLarge,
                "the clipboard text is larger than 64 MiB",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_the_clipboards() {
        assert_eq!(Kind::parse("clipboard"), Some(Kind::Clipboard));
        assert_eq!(Kind::parse("primary"), Some(Kind::Primary));
        assert_eq!(Kind::parse("Clipboard"), None);
        assert_eq!(Kind::parse(""), None);
        assert_eq!(Kind::from(ClipboardTarget::Primary), Kind::Primary);
    }
}
