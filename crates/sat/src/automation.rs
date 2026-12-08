//! The D-Bus automation interface `net.senko.Sat.Automation` (ADR 0005,
//! docs/adr/0009-automation-interface.md).
//!
//! It exists only when sat starts with `--automation`. The object is
//! exported with GIO's own D-Bus API on the session bus, at
//! `/net/senko/Sat/Automation`, under the bus name
//! `net.senko.Sat.Automation`. D-Bus specification:
//! <https://dbus.freedesktop.org/doc/dbus-specification.html>.
//!
//! After the name is owned and the object is exported, sat prints one line,
//! [`READY_LINE`], to stdout, so that a test harness knows it can call.

use std::{io::Write, path::Path, rc::Rc, time::Duration};

use gtk::{
    gio::{self, prelude::*},
    glib,
    prelude::*,
};

use crate::{
    clipboard,
    terminal::{ShellId, Terminal},
    view::TerminalView,
};

/// The bus name. The interface has the same name.
pub(crate) const BUS_NAME: &str = "net.senko.Sat.Automation";
/// The object path.
pub(crate) const OBJECT_PATH: &str = "/net/senko/Sat/Automation";

/// The line that sat prints once the interface is ready.
pub(crate) const READY_LINE: &str = "sat-automation-ready";

/// The error name for an ID that names no shell.
const ERR_UNKNOWN_SHELL: &str = "net.senko.Sat.Error.UnknownShell";
/// The error name for a failed operation on a shell.
const ERR_FAILED: &str = "net.senko.Sat.Error.Failed";
/// The D-Bus error for arguments of the wrong type or value.
const ERR_INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
/// The D-Bus error for an argument over a limit of sat.
const ERR_LIMITS: &str = "org.freedesktop.DBus.Error.LimitsExceeded";
/// The D-Bus error for a method that the interface does not have.
const ERR_UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
/// The message for arguments of the wrong type.
const MSG_WRONG_ARGS: &str = "wrong arguments for this method";

/// The longest `WaitForText` timeout that sat accepts (10 minutes).
const MAX_WAIT_MS: u32 = 600_000;

/// The most accelerators that one `SendKeys` call takes.
const MAX_KEYS: usize = 1000;

/// The most bytes that one `FeedOutput` call takes (16 MiB).
const MAX_FEED_BYTES: usize = 16 * 1024 * 1024;

/// The largest `dy` that `Scroll` takes, in wheel steps.
const MAX_SCROLL_STEPS: f64 = 10_000.0;

/// The largest width or height in pixels that `SetSidebarWidth` and
/// `SetWindowSize` take.
const MAX_PIXELS: i32 = 16_384;

const INTROSPECTION_XML: &str = r#"
<node>
  <interface name="net.senko.Sat.Automation">
    <method name="Shells">
      <arg direction="out" name="ids" type="at"/>
    </method>
    <method name="ScreenText">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="text" type="s"/>
    </method>
    <method name="SendText">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="text" type="s"/>
    </method>
    <method name="SendKeys">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="accelerators" type="as"/>
    </method>
    <method name="SetFocus">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="focused" type="b"/>
    </method>
    <method name="WaitForText">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="needle" type="s"/>
      <arg direction="in" name="timeout_ms" type="u"/>
      <arg direction="out" name="found" type="b"/>
    </method>
    <method name="Screenshot">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="path" type="s"/>
    </method>
    <method name="FeedOutput">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="data" type="ay"/>
    </method>
    <method name="WindowTitle">
      <arg direction="out" name="title" type="s"/>
    </method>
    <method name="GridSize">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="cols" type="q"/>
      <arg direction="out" name="rows" type="q"/>
    </method>
    <method name="ViewGeometry">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="cell_width" type="u"/>
      <arg direction="out" name="cell_height" type="u"/>
      <arg direction="out" name="width" type="u"/>
      <arg direction="out" name="height" type="u"/>
    </method>
    <method name="FrameStats">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="reset" type="b"/>
      <arg direction="out" name="frames" type="t"/>
      <arg direction="out" name="longest_gap_us" type="t"/>
    </method>
    <method name="FontSize">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="points" type="d"/>
    </method>
    <method name="WindowSize">
      <arg direction="out" name="width" type="i"/>
      <arg direction="out" name="height" type="i"/>
    </method>
    <method name="SetSidebarWidth">
      <arg direction="in" name="width" type="i"/>
    </method>
    <method name="SetWindowSize">
      <arg direction="in" name="width" type="i"/>
      <arg direction="in" name="height" type="i"/>
    </method>
    <method name="Scroll">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="dy" type="d"/>
    </method>
    <method name="ScrollPosition">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="offset" type="t"/>
      <arg direction="out" name="total" type="t"/>
      <arg direction="out" name="visible" type="t"/>
    </method>
    <method name="MouseClick">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="col" type="u"/>
      <arg direction="in" name="row" type="u"/>
      <arg direction="in" name="button" type="u"/>
      <arg direction="in" name="count" type="u"/>
    </method>
    <method name="MouseDrag">
      <arg direction="in" name="id" type="t"/>
      <arg direction="in" name="col0" type="u"/>
      <arg direction="in" name="row0" type="u"/>
      <arg direction="in" name="col1" type="u"/>
      <arg direction="in" name="row1" type="u"/>
    </method>
    <method name="SelectionText">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="text" type="s"/>
    </method>
    <method name="ClipboardText">
      <arg direction="in" name="which" type="s"/>
      <arg direction="out" name="text" type="s"/>
    </method>
    <method name="SetClipboardText">
      <arg direction="in" name="which" type="s"/>
      <arg direction="in" name="text" type="s"/>
    </method>
    <method name="Quit"/>
  </interface>
</node>
"#;

/// What the methods act on.
pub(crate) struct Target {
    /// The views of the shells, in order of creation.
    pub(crate) shells: Vec<TerminalView>,
    /// The main window.
    pub(crate) window: gtk::Window,
    /// The paned between the sidebar and the terminal pane.
    pub(crate) paned: gtk::Paned,
    /// The application, for `Quit`.
    pub(crate) app: gtk::Application,
}

/// Exports the interface on the session bus and prints [`READY_LINE`] when
/// clients can call it.
pub(crate) fn export(target: Target) -> Result<(), glib::Error> {
    let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let node = gio::DBusNodeInfo::for_xml(INTROSPECTION_XML)?;
    let interface = node
        .lookup_interface(BUS_NAME)
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "interface not in XML"))?;
    let app = target.app.clone();
    let target = Rc::new(target);
    connection
        .register_object(OBJECT_PATH, &interface)
        .method_call(move |_, _, _, _, method, params, invocation| {
            handle_call(&target, method, &params, invocation);
        })
        .build()?;
    // The ownership lives as long as the process; the ID is not needed.
    let _owner = gio::bus_own_name_on_connection(
        &connection,
        BUS_NAME,
        gio::BusNameOwnerFlags::DO_NOT_QUEUE,
        |_, name| {
            log::info!("automation interface ready on {name}");
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{READY_LINE}")
                .and_then(|()| out.flush())
                .is_err()
            {
                log::warn!("cannot write the ready line to stdout");
            }
        },
        move |_, name| {
            // Another automation instance owns the name (or the bus went
            // away): clients would talk to the other instance, so stop.
            log::error!("cannot own the bus name {name}; quitting");
            crate::fail();
            app.quit();
        },
    );
    Ok(())
}

fn handle_call(
    target: &Rc<Target>,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    match method {
        "Shells" => {
            let ids: Vec<u64> = target
                .shells
                .iter()
                .filter_map(TerminalView::terminal)
                .map(Terminal::id)
                .collect();
            invocation.return_value(Some(&(ids,).to_variant()));
        }
        "ScreenText" | "SendText" | "WaitForText" | "FeedOutput" => {
            shell_call(target, method, params, invocation);
        }
        "Screenshot" => with_args(
            params,
            invocation,
            |(id, path): (u64, String), invocation| {
                if !Path::new(&path).is_absolute() {
                    return invocation.return_dbus_error(
                        ERR_INVALID_ARGS,
                        "the screenshot path must be absolute",
                    );
                }
                with_view(target, id, invocation, |view, invocation| {
                    match view.screenshot(Path::new(&path)) {
                        Ok(()) => invocation.return_value(None),
                        Err(e) => invocation.return_dbus_error(ERR_FAILED, &format!("{e:#}")),
                    }
                });
            },
        ),
        "SendKeys" => send_keys(target, params, invocation),
        "SetFocus" => set_focus(target, params, invocation),
        "WindowTitle" => {
            let title = target.window.title().map(String::from).unwrap_or_default();
            invocation.return_value(Some(&(title,).to_variant()));
        }
        "WindowSize" => {
            let size = (target.window.width(), target.window.height());
            invocation.return_value(Some(&size.to_variant()));
        }
        "Scroll" | "ScrollPosition" => scroll_call(target, method, params, invocation),
        "MouseClick" | "MouseDrag" | "SelectionText" => {
            pointer_call(target, method, params, invocation);
        }
        "ClipboardText" | "SetClipboardText" => {
            clipboard_call(target, method, params, invocation);
        }
        "FrameStats" => frame_stats(target, params, invocation),
        "GridSize" | "ViewGeometry" | "FontSize" => view_info(target, method, params, invocation),
        "SetSidebarWidth" | "SetWindowSize" => set_size(target, method, params, invocation),
        "Quit" => {
            invocation.return_value(None);
            target.app.quit();
        }
        _ => invocation.return_dbus_error(ERR_UNKNOWN_METHOD, "unknown method"),
    }
}

/// Answers with the "wrong arguments" error.
fn wrong_args(invocation: gio::DBusMethodInvocation) {
    invocation.return_dbus_error(ERR_INVALID_ARGS, MSG_WRONG_ARGS);
}

/// Parses `params` as `T` and calls `f`, or answers with the "wrong
/// arguments" error.
fn with_args<T: FromVariant>(
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
    f: impl FnOnce(T, gio::DBusMethodInvocation),
) {
    match params.get::<T>() {
        Some(args) => f(args, invocation),
        None => wrong_args(invocation),
    }
}

/// `ScreenText`, `SendText`, `WaitForText` and `FeedOutput`: methods on the
/// terminal of a shell.
fn shell_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    match method {
        "ScreenText" => with_args(params, invocation, |(id,): (u64,), invocation| {
            with_shell(target, id, invocation, |shell, invocation| {
                match shell.screen_text() {
                    Ok(text) => invocation.return_value(Some(&(text,).to_variant())),
                    Err(e) => invocation.return_dbus_error(ERR_FAILED, &e.to_string()),
                }
            });
        }),
        "SendText" => with_args(
            params,
            invocation,
            |(id, text): (u64, String), invocation| {
                with_shell(target, id, invocation, |shell, invocation| {
                    match shell.send_text(&text) {
                        Ok(()) => invocation.return_value(None),
                        Err(e) => invocation.return_dbus_error(ERR_FAILED, &e.to_string()),
                    }
                });
            },
        ),
        "WaitForText" => with_args(
            params,
            invocation,
            |(id, needle, timeout_ms): (u64, String, u32), invocation| {
                with_shell(target, id, invocation, |shell, invocation| {
                    let timeout = Duration::from_millis(u64::from(timeout_ms.min(MAX_WAIT_MS)));
                    shell.wait_for_text(needle, timeout, move |found| {
                        invocation.return_value(Some(&(found,).to_variant()));
                    });
                });
            },
        ),
        _ => with_args(
            params,
            invocation,
            |(id, data): (u64, Vec<u8>), invocation| {
                if data.len() > MAX_FEED_BYTES {
                    return invocation
                        .return_dbus_error(ERR_LIMITS, "FeedOutput takes at most 16 MiB per call");
                }
                with_shell(target, id, invocation, |shell, invocation| {
                    shell.feed_output(&data);
                    invocation.return_value(None);
                });
            },
        ),
    }
}

/// `SendKeys(id, accelerators)`.
fn send_keys(target: &Target, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    with_args(
        params,
        invocation,
        |(id, keys): (u64, Vec<String>), invocation| {
            if keys.len() > MAX_KEYS {
                return invocation
                    .return_dbus_error(ERR_LIMITS, "SendKeys takes at most 1000 keys per call");
            }
            with_view(target, id, invocation, |view, invocation| {
                match view.send_accelerators(&keys) {
                    Ok(()) => invocation.return_value(None),
                    Err(e) => invocation.return_dbus_error(ERR_INVALID_ARGS, &format!("{e:#}")),
                }
            });
        },
    );
}

/// `Scroll(id, dy)` and `ScrollPosition(id)`. `Scroll` is a scroll as the
/// scroll controller of the view gets it: `dy` in wheel steps, positive
/// down, through the same code.
fn scroll_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    if method == "Scroll" {
        return with_args(params, invocation, |(id, dy): (u64, f64), invocation| {
            if !dy.is_finite() || dy.abs() > MAX_SCROLL_STEPS {
                return invocation
                    .return_dbus_error(ERR_INVALID_ARGS, "dy must be finite, at most 10000 steps");
            }
            with_view(target, id, invocation, |view, invocation| {
                view.on_scroll(dy);
                invocation.return_value(None);
            });
        });
    }
    with_args(params, invocation, |(id,): (u64,), invocation| {
        with_view(target, id, invocation, |view, invocation| {
            match view.scroll_position() {
                Some(p) => {
                    invocation.return_value(Some(&(p.offset, p.total, p.visible).to_variant()));
                }
                None => invocation.return_dbus_error(ERR_FAILED, "the scroll position is unknown"),
            }
        });
    });
}

/// `MouseClick`, `MouseDrag` and `SelectionText`: pointer input and its
/// result, through the code of the real pointer events.
fn pointer_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let answer = |invocation: gio::DBusMethodInvocation, result: anyhow::Result<()>| match result {
        Ok(()) => invocation.return_value(None),
        Err(e) => invocation.return_dbus_error(ERR_INVALID_ARGS, &format!("{e:#}")),
    };
    match method {
        "MouseClick" => with_args(
            params,
            invocation,
            |(id, col, row, button, count): (u64, u32, u32, u32, u32), invocation| {
                with_view(target, id, invocation, |view, invocation| {
                    answer(invocation, view.click_cell(col, row, button, count));
                });
            },
        ),
        "MouseDrag" => with_args(
            params,
            invocation,
            |(id, col0, row0, col1, row1): (u64, u32, u32, u32, u32), invocation| {
                with_view(target, id, invocation, |view, invocation| {
                    answer(invocation, view.drag_cells((col0, row0), (col1, row1)));
                });
            },
        ),
        _ => with_args(params, invocation, |(id,): (u64,), invocation| {
            with_view(target, id, invocation, |view, invocation| {
                match view.selection_text() {
                    Ok(text) => {
                        invocation.return_value(Some(&(text.unwrap_or_default(),).to_variant()));
                    }
                    Err(e) => invocation.return_dbus_error(ERR_FAILED, &format!("{e:#}")),
                }
            });
        }),
    }
}

/// `ClipboardText(which)` and `SetClipboardText(which, text)`; `which` is
/// `clipboard` or `primary`. The read is asynchronous (GDK); a clipboard
/// without text gives an empty string.
fn clipboard_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    const BAD_WHICH: &str = "which must be clipboard or primary";
    let display = WidgetExt::display(&target.window);
    if method == "SetClipboardText" {
        return with_args(
            params,
            invocation,
            |(which, text): (String, String), invocation| match clipboard::Kind::parse(&which) {
                Some(_) if text.len() > clipboard::MAX_CLIPBOARD_BYTES => invocation
                    .return_dbus_error(ERR_LIMITS, "SetClipboardText takes at most 64 MiB"),
                Some(kind) => {
                    clipboard::set_text(&display, kind, &text);
                    invocation.return_value(None);
                }
                None => invocation.return_dbus_error(ERR_INVALID_ARGS, BAD_WHICH),
            },
        );
    }
    with_args(
        params,
        invocation,
        |(which,): (String,), invocation| match clipboard::Kind::parse(&which) {
            Some(kind) => clipboard::read_text(&display, kind, move |result| match result {
                Ok(text) => {
                    invocation.return_value(Some(&(text.unwrap_or_default(),).to_variant()));
                }
                Err(e) => invocation.return_dbus_error(ERR_FAILED, &e.to_string()),
            }),
            None => invocation.return_dbus_error(ERR_INVALID_ARGS, BAD_WHICH),
        },
    );
}

/// `GridSize(id)`, `ViewGeometry(id)` and `FontSize(id)`.
fn view_info(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    with_args(params, invocation, |(id,): (u64,), invocation| {
        with_view(target, id, invocation, |view, invocation| {
            let reply = match method {
                "GridSize" => view.grid_size().map(|g| g.to_variant()),
                "FontSize" => Some((view.font_size(),).to_variant()),
                _ => view.geometry().map(|g| g.to_variant()),
            };
            match reply {
                Some(reply) => invocation.return_value(Some(&reply)),
                None => invocation.return_dbus_error(ERR_FAILED, "the view has no size yet"),
            }
        });
    });
}

/// `SetSidebarWidth(width)` and `SetWindowSize(width, height)`: the sizes
/// that tests use to resize the view without a window manager.
fn set_size(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let valid = 0..=MAX_PIXELS;
    if method == "SetSidebarWidth"
        && let Some((width,)) = params.get::<(i32,)>()
        && valid.contains(&width)
    {
        target.paned.set_position(width);
        return invocation.return_value(None);
    }
    if method == "SetWindowSize"
        && let Some((w, h)) = params.get::<(i32, i32)>()
        && (1..=MAX_PIXELS).contains(&w)
        && (1..=MAX_PIXELS).contains(&h)
    {
        target.window.set_default_size(w, h);
        return invocation.return_value(None);
    }
    wrong_args(invocation);
}

/// `FrameStats(id, reset)`.
fn frame_stats(target: &Target, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    with_args(
        params,
        invocation,
        |(id, reset): (u64, bool), invocation| {
            with_view(target, id, invocation, |view, invocation| {
                invocation.return_value(Some(&view.frame_stats(reset).to_variant()));
            });
        },
    );
}

/// `SetFocus(id, focused)`.
fn set_focus(target: &Target, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    with_args(
        params,
        invocation,
        |(id, focused): (u64, bool), invocation| {
            with_view(target, id, invocation, |view, invocation| {
                match view.set_focused(focused) {
                    Ok(()) => invocation.return_value(None),
                    Err(e) => invocation.return_dbus_error(ERR_FAILED, &format!("{e:#}")),
                }
            });
        },
    );
}

/// Runs `f` with the view of shell `id`, or answers with an error.
fn with_view(
    target: &Target,
    id: ShellId,
    invocation: gio::DBusMethodInvocation,
    f: impl FnOnce(&TerminalView, gio::DBusMethodInvocation),
) {
    let view = target
        .shells
        .iter()
        .find(|v| v.terminal().is_some_and(|t| t.id() == id));
    match view {
        Some(view) => f(view, invocation),
        None => invocation.return_dbus_error(ERR_UNKNOWN_SHELL, &format!("no shell with ID {id}")),
    }
}

/// Runs `f` with the shell `id`, or answers with an error.
fn with_shell(
    target: &Target,
    id: ShellId,
    invocation: gio::DBusMethodInvocation,
    f: impl FnOnce(&Terminal, gio::DBusMethodInvocation),
) {
    with_view(target, id, invocation, |view, invocation| {
        match view.terminal() {
            Some(shell) => f(shell, invocation),
            None => {
                invocation.return_dbus_error(ERR_UNKNOWN_SHELL, &format!("no shell with ID {id}"));
            }
        }
    });
}
