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

use std::{cell::Cell, io::Write, path::Path, rc::Rc, time::Duration};

use gtk::{
    gio::{self, prelude::*},
    glib,
    prelude::*,
};

use sat_core::model::{Half, Row, ShellId};

use crate::{
    app::App,
    clipboard, live,
    render::layer_name,
    sidebar::{self, RowInfo},
    terminal::Terminal,
    toast,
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
/// The error name for an ID that names no project.
const ERR_UNKNOWN_PROJECT: &str = "net.senko.Sat.Error.UnknownProject";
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

/// The most frames that one `WaitFrames` call waits for.
const MAX_WAIT_FRAMES: u32 = 1000;

/// The most bytes of text that one `SetWidgetText` call takes (64 KiB).
const MAX_WIDGET_TEXT: usize = 64 * 1024;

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
    <method name="Images">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="images" type="a(usiiiuub)"/>
      <arg direction="out" name="textures" type="u"/>
      <arg direction="out" name="animating" type="b"/>
    </method>
    <method name="FontSize">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="points" type="d"/>
    </method>
    <method name="PointerShape">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="name" type="s"/>
    </method>
    <method name="PointerPosition">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="known" type="b"/>
      <arg direction="out" name="x" type="d"/>
      <arg direction="out" name="y" type="d"/>
    </method>
    <method name="SelectionAutoscroll">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="running" type="b"/>
    </method>
    <method name="LinkHover">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="target" type="s"/>
      <arg direction="out" name="spans" type="a(qqq)"/>
      <arg direction="out" name="tooltip" type="s"/>
    </method>
    <method name="LinkMenu">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="open" type="b"/>
      <arg direction="out" name="target" type="s"/>
      <arg direction="out" name="items" type="a(sbdddd)"/>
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
    <method name="Notification">
      <arg direction="out" name="shown" type="s"/>
      <arg direction="out" name="visible" type="as"/>
    </method>
    <method name="Projects">
      <arg direction="out" name="projects" type="a(tssat)"/>
    </method>
    <method name="NewProject">
      <arg direction="out" name="project" type="t"/>
      <arg direction="out" name="shell" type="t"/>
    </method>
    <method name="NewShell">
      <arg direction="in" name="project" type="t"/>
      <arg direction="out" name="shell" type="t"/>
    </method>
    <method name="ShowShell">
      <arg direction="in" name="id" type="t"/>
    </method>
    <method name="VisibleShell">
      <arg direction="out" name="id" type="t"/>
      <arg direction="out" name="focused" type="b"/>
    </method>
    <method name="ShellActivity">
      <arg direction="in" name="id" type="t"/>
      <arg direction="out" name="state" type="s"/>
    </method>
    <method name="SidebarRows">
      <arg direction="out" name="rows" type="a(ssb)"/>
    </method>
    <method name="SidebarWidth">
      <arg direction="out" name="width" type="i"/>
    </method>
    <method name="SidebarScroll">
      <arg direction="out" name="value" type="d"/>
      <arg direction="out" name="upper" type="d"/>
      <arg direction="out" name="page_size" type="d"/>
      <arg direction="out" name="scrollbar_visible" type="b"/>
    </method>
    <method name="ActivateWidget">
      <arg direction="in" name="name" type="s"/>
    </method>
    <method name="SetWidgetText">
      <arg direction="in" name="name" type="s"/>
      <arg direction="in" name="text" type="s"/>
    </method>
    <method name="WidgetState">
      <arg direction="in" name="name" type="s"/>
      <arg direction="out" name="visible" type="b"/>
      <arg direction="out" name="sensitive" type="b"/>
      <arg direction="out" name="text" type="s"/>
    </method>
    <method name="WidgetBounds">
      <arg direction="in" name="name" type="s"/>
      <arg direction="out" name="x" type="d"/>
      <arg direction="out" name="y" type="d"/>
      <arg direction="out" name="width" type="d"/>
      <arg direction="out" name="height" type="d"/>
    </method>
    <method name="FocusedWidget">
      <arg direction="out" name="name" type="s"/>
    </method>
    <method name="DropRow">
      <arg direction="in" name="dragged" type="s"/>
      <arg direction="in" name="target" type="s"/>
      <arg direction="in" name="half" type="s"/>
      <arg direction="out" name="moved" type="b"/>
    </method>
    <method name="DragState">
      <arg direction="out" name="dragged" type="s"/>
      <arg direction="out" name="hover" type="s"/>
      <arg direction="out" name="line" type="s"/>
      <arg direction="out" name="half" type="s"/>
    </method>
    <method name="WaitFrames">
      <arg direction="in" name="count" type="u"/>
    </method>
    <method name="CloseShell">
      <arg direction="in" name="id" type="t"/>
    </method>
    <method name="Alert">
      <arg direction="out" name="heading" type="s"/>
      <arg direction="out" name="body" type="s"/>
      <arg direction="out" name="responses" type="as"/>
    </method>
    <method name="AlertRespond">
      <arg direction="in" name="response" type="s"/>
    </method>
    <method name="LiveObjects">
      <arg direction="out" name="terminals" type="t"/>
      <arg direction="out" name="views" type="t"/>
      <arg direction="out" name="sessions" type="t"/>
    </method>
    <method name="LiveDialogs">
      <arg direction="out" name="dialogs" type="t"/>
    </method>
    <method name="PaletteState">
      <arg direction="out" name="open" type="b"/>
      <arg direction="out" name="rows" type="a(ss)"/>
      <arg direction="out" name="selected" type="i"/>
      <arg direction="out" name="query" type="s"/>
    </method>
    <method name="Quit"/>
  </interface>
</node>
"#;

/// What the methods act on.
pub(crate) struct Target {
    /// The window, the projects and the shells.
    pub(crate) app: Rc<App>,
    /// The application, for `Quit`.
    pub(crate) application: gtk::Application,
}

/// Exports the interface on the session bus and prints [`READY_LINE`] when
/// clients can call it.
pub(crate) fn export(target: Target) -> Result<(), glib::Error> {
    let connection = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let node = gio::DBusNodeInfo::for_xml(INTROSPECTION_XML)?;
    let interface = node
        .lookup_interface(BUS_NAME)
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "interface not in XML"))?;
    let app = target.application.clone();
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
        "Shells" => shells(target, invocation),
        "Projects" | "NewProject" | "NewShell" | "ShowShell" | "VisibleShell" | "CloseShell"
        | "ShellActivity" | "Alert" | "AlertRespond" => {
            project_call(target, method, params, invocation);
        }
        "SidebarRows" | "SidebarWidth" | "SidebarScroll" | "ActivateWidget" => {
            sidebar_call(target, method, params, invocation);
        }
        "SetWidgetText" | "WidgetState" => named_widget_call(target, method, params, invocation),
        "LiveDialogs" => live_dialogs(target, invocation),
        "PaletteState" => palette_state(target, invocation),
        "WidgetBounds" | "FocusedWidget" | "WaitFrames" => {
            widget_call(target, method, params, invocation);
        }
        "DropRow" | "DragState" => drag_call(target, method, params, invocation),
        "ScreenText" | "SendText" | "WaitForText" | "FeedOutput" => {
            shell_call(target, method, params, invocation);
        }
        "Screenshot" => screenshot(target, params, invocation),
        "SendKeys" => send_keys(target, params, invocation),
        "SetFocus" => set_focus(target, params, invocation),
        "WindowTitle" => window_title(target, invocation),
        "WindowSize" => window_size(target, invocation),
        "Scroll" | "ScrollPosition" => scroll_call(target, method, params, invocation),
        "MouseClick" | "MouseDrag" | "SelectionText" => {
            pointer_call(target, method, params, invocation);
        }
        "LinkHover" | "LinkMenu" => link_call(target, method, params, invocation),
        "ClipboardText" | "SetClipboardText" => {
            clipboard_call(target, method, params, invocation);
        }
        "Notification" => {
            let shown = toast::shown().unwrap_or_default();
            let visible = target.app.toast_texts();
            invocation.return_value(Some(&(shown, visible).to_variant()));
        }
        "FrameStats" => frame_stats(target, params, invocation),
        "Images" => images(target, params, invocation),
        "GridSize"
        | "ViewGeometry"
        | "FontSize"
        | "PointerShape"
        | "PointerPosition"
        | "SelectionAutoscroll" => {
            view_info(target, method, params, invocation);
        }
        "SetSidebarWidth" => set_sidebar_width(target, params, invocation),
        "SetWindowSize" => set_window_size(target, params, invocation),
        "LiveObjects" => live_objects(invocation),
        "Quit" => {
            invocation.return_value(None);
            target.application.quit();
        }
        _ => unknown_method(invocation),
    }
}

/// Answers with the "unknown method" error. The functions that serve a
/// group of methods match each name and end with this, so that a method
/// that is in the list of `handle_call` but not in its function is an
/// error and does not run another method.
fn unknown_method(invocation: gio::DBusMethodInvocation) {
    invocation.return_dbus_error(ERR_UNKNOWN_METHOD, "unknown method");
}

/// Answers with the error `code` and the message of `error` (with its
/// causes, for an `anyhow` error): the one format of all error messages.
fn return_error(
    invocation: gio::DBusMethodInvocation,
    code: &str,
    error: &(impl std::fmt::Display + ?Sized),
) {
    invocation.return_dbus_error(code, &format!("{error:#}"));
}

/// `Shells`.
fn shells(target: &Target, invocation: gio::DBusMethodInvocation) {
    let ids: Vec<u64> = target.app.shell_ids();
    invocation.return_value(Some(&(ids,).to_variant()));
}

/// `LiveDialogs`.
fn live_dialogs(target: &Target, invocation: gio::DBusMethodInvocation) {
    let count = u64::try_from(target.app.live_dialogs()).unwrap_or(u64::MAX);
    invocation.return_value(Some(&(count,).to_variant()));
}

/// `PaletteState`: whether the project palette is open, its rows (name and
/// directory) in order, the index of the selected row (-1: none) and the
/// text of the search field. Closed: false, no rows, -1, empty.
fn palette_state(target: &Target, invocation: gio::DBusMethodInvocation) {
    let info = target.app.palette_info();
    let open = info.is_some();
    let info = info.unwrap_or_default();
    let selected = info
        .selected
        .and_then(|i| i32::try_from(i).ok())
        .unwrap_or(-1);
    invocation.return_value(Some(&(open, info.rows, selected, info.query).to_variant()));
}

/// `LiveObjects`: the counts of terminals, views and sessions that exist.
fn live_objects(invocation: gio::DBusMethodInvocation) {
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    let counts = (
        count(live::count(&live::TERMINALS)),
        count(live::count(&live::VIEWS)),
        count(sat_term::live_sessions()),
    );
    invocation.return_value(Some(&counts.to_variant()));
}

/// `Screenshot(id, path)`: the view of shell `id` as a PNG at the absolute
/// `path`.
fn screenshot(target: &Target, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    with_args(
        params,
        invocation,
        |(id, path): (u64, String), invocation| {
            if !Path::new(&path).is_absolute() {
                return invocation
                    .return_dbus_error(ERR_INVALID_ARGS, "the screenshot path must be absolute");
            }
            with_view(target, id, invocation, |view, invocation| {
                match view.screenshot(Path::new(&path)) {
                    Ok(()) => invocation.return_value(None),
                    Err(e) => return_error(invocation, ERR_FAILED, &e),
                }
            });
        },
    );
}

/// `WindowTitle`.
fn window_title(target: &Target, invocation: gio::DBusMethodInvocation) {
    let title = target
        .app
        .window()
        .title()
        .map(String::from)
        .unwrap_or_default();
    invocation.return_value(Some(&(title,).to_variant()));
}

/// `WindowSize`.
fn window_size(target: &Target, invocation: gio::DBusMethodInvocation) {
    let window = target.app.window();
    let size = (window.width(), window.height());
    invocation.return_value(Some(&size.to_variant()));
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
                    Err(e) => return_error(invocation, ERR_FAILED, &e),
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
                        Err(e) => return_error(invocation, ERR_FAILED, &e),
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
        "FeedOutput" => with_args(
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
        _ => unknown_method(invocation),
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
            if id == 0 {
                // The window: only sat's own window keys.
                return match target.app.send_window_keys(&keys) {
                    Ok(()) => invocation.return_value(None),
                    Err(e) => return_error(invocation, ERR_INVALID_ARGS, &e),
                };
            }
            with_view(target, id, invocation, |view, invocation| {
                match view.send_accelerators(&keys) {
                    Ok(()) => invocation.return_value(None),
                    Err(e) => return_error(invocation, ERR_INVALID_ARGS, &e),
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
    match method {
        "Scroll" => with_args(params, invocation, |(id, dy): (u64, f64), invocation| {
            if !dy.is_finite() || dy.abs() > MAX_SCROLL_STEPS {
                return invocation
                    .return_dbus_error(ERR_INVALID_ARGS, "dy must be finite, at most 10000 steps");
            }
            with_view(target, id, invocation, |view, invocation| {
                view.on_scroll(
                    crate::view::ScrollAmount::Steps { dx: 0.0, dy },
                    None,
                    sat_term::Mods::empty(),
                );
                invocation.return_value(None);
            });
        }),
        "ScrollPosition" => with_args(params, invocation, |(id,): (u64,), invocation| {
            with_view(target, id, invocation, |view, invocation| {
                match view.scroll_position() {
                    Some(p) => {
                        invocation.return_value(Some(&(p.offset, p.total, p.visible).to_variant()));
                    }
                    None => {
                        invocation.return_dbus_error(ERR_FAILED, "the scroll position is unknown");
                    }
                }
            });
        }),
        _ => unknown_method(invocation),
    }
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
        Err(e) => return_error(invocation, ERR_INVALID_ARGS, &e),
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
        "SelectionText" => with_args(params, invocation, |(id,): (u64,), invocation| {
            with_view(target, id, invocation, |view, invocation| {
                match view.selection_text() {
                    Ok(text) => {
                        invocation.return_value(Some(&(text.unwrap_or_default(),).to_variant()));
                    }
                    Err(e) => return_error(invocation, ERR_FAILED, &e),
                }
            });
        }),
        _ => unknown_method(invocation),
    }
}

/// `LinkHover(id)` and `LinkMenu(id)`: read-only state of the links of a
/// view (ADR 0019, addendum "GUI (M5 feature 3b)").
///
/// `LinkHover` gives the link that the view shows under the pointer while
/// the link modifiers are held: its target, its spans (row, first column,
/// last column) and the tooltip text; an empty target, no spans and an
/// empty tooltip when it shows none. `LinkMenu` tells whether the link
/// menu is open, the target that it acts on, and each item: label,
/// enabled, and the bounds of its label in the window's surface (as
/// `WidgetBounds`, for a click with real input); closed: `false`, an empty
/// target, no items.
fn link_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    with_args(params, invocation, |(id,): (u64,), invocation| {
        with_view(target, id, invocation, |view, invocation| {
            let reply = match method {
                "LinkHover" => {
                    let (link, tooltip) = view.hovered_link().unzip();
                    let spans: Vec<(u16, u16, u16)> = link
                        .as_ref()
                        .map(|l| {
                            l.spans
                                .iter()
                                .map(|s| (s.row, s.first_col, s.last_col))
                                .collect()
                        })
                        .unwrap_or_default();
                    let target = link.map(|l| l.target).unwrap_or_default();
                    (target, spans, tooltip.unwrap_or_default()).to_variant()
                }
                "LinkMenu" => {
                    let (open, (target, items)) = match view.link_menu_state() {
                        Some(state) => (true, state),
                        None => (false, (String::new(), Vec::new())),
                    };
                    let items: Vec<(String, bool, f64, f64, f64, f64)> = items
                        .into_iter()
                        .map(|i| {
                            let (x, y, w, h) = i.bounds;
                            (i.label, i.enabled, x, y, w, h)
                        })
                        .collect();
                    (open, target, items).to_variant()
                }
                _ => return unknown_method(invocation),
            };
            invocation.return_value(Some(&reply));
        });
    });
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
    let display = WidgetExt::display(target.app.window());
    match method {
        "SetClipboardText" => with_args(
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
        ),
        "ClipboardText" => with_args(params, invocation, |(which,): (String,), invocation| {
            match clipboard::Kind::parse(&which) {
                Some(kind) => clipboard::read_text(&display, kind, move |result| match result {
                    Ok(text) => {
                        invocation.return_value(Some(&(text.unwrap_or_default(),).to_variant()));
                    }
                    Err(e) => return_error(invocation, ERR_FAILED, &e),
                }),
                None => invocation.return_dbus_error(ERR_INVALID_ARGS, BAD_WHICH),
            }
        }),
        _ => unknown_method(invocation),
    }
}

/// `GridSize(id)`, `ViewGeometry(id)`, `FontSize(id)`,
/// `PointerShape(id)`, `PointerPosition(id)` (the position that the view
/// stored from its last pointer event, in view coordinates; `false, 0, 0`
/// when it has none; leaving the view does not clear it) and
/// `SelectionAutoscroll(id)` (whether the timer of the selection
/// autoscroll runs).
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
                "PointerShape" => Some((view.pointer_shape(),).to_variant()),
                "PointerPosition" => {
                    let (known, (x, y)) = view
                        .pointer_position()
                        .map_or((false, (0.0, 0.0)), |p| (true, p));
                    Some((known, x, y).to_variant())
                }
                "SelectionAutoscroll" => Some((view.autoscroll_running(),).to_variant()),
                "ViewGeometry" => view.geometry().map(|g| g.to_variant()),
                _ => return unknown_method(invocation),
            };
            match reply {
                Some(reply) => invocation.return_value(Some(&reply)),
                None => invocation.return_dbus_error(ERR_FAILED, "the view has no size yet"),
            }
        });
    });
}

/// `SetSidebarWidth(width)`: the sizes that tests use to resize the view
/// without a window manager.
fn set_sidebar_width(
    target: &Target,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    match params.get::<(i32,)>() {
        Some((width,)) if (0..=MAX_PIXELS).contains(&width) => {
            // The sidebar keeps the position within its limits.
            target.app.paned().set_position(width);
            invocation.return_value(None);
        }
        _ => wrong_args(invocation),
    }
}

/// `SetWindowSize(width, height)` (see [`set_sidebar_width`]).
fn set_window_size(target: &Target, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    match params.get::<(i32, i32)>() {
        Some((w, h)) if (1..=MAX_PIXELS).contains(&w) && (1..=MAX_PIXELS).contains(&h) => {
            target.app.window().set_default_size(w, h);
            invocation.return_value(None);
        }
        _ => wrong_args(invocation),
    }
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

/// One image of `Images`: ID, layer, z, x, y, width, height, textured.
type ImageRow = (u32, String, i32, i32, i32, u32, u32, bool);

/// `Images(id)`: the images of the last frame that the view of shell `id`
/// drew, in drawing order, each as (image ID, layer, z-index, x, y, width,
/// height, textured): the destination after the cut at the grid in device
/// pixels from the top left of the grid (zero size when nothing of it is
/// on the grid) and whether a texture was drawn; then the number of image
/// textures that the view keeps and whether its animation timer runs
/// (ADR 0009, addendum "Images").
fn images(target: &Target, params: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    with_args(params, invocation, |(id,): (u64,), invocation| {
        with_view(target, id, invocation, |view, invocation| {
            let Some((drawn, textures, animating)) = view.image_info() else {
                return invocation.return_dbus_error(ERR_FAILED, "the view is drawing");
            };
            let clamp =
                |v: i64| i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX });
            let size = |v: i64| u32::try_from(v.max(0)).unwrap_or(u32::MAX);
            let images: Vec<ImageRow> = drawn
                .iter()
                .map(|d| {
                    (
                        d.id,
                        layer_name(d.layer).to_owned(),
                        d.z,
                        clamp(d.rect.x),
                        clamp(d.rect.y),
                        size(d.rect.width),
                        size(d.rect.height),
                        d.textured,
                    )
                })
                .collect();
            let textures = u32::try_from(textures).unwrap_or(u32::MAX);
            invocation.return_value(Some(&(images, textures, animating).to_variant()));
        });
    });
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
                    Err(e) => return_error(invocation, ERR_FAILED, &e),
                }
            });
        },
    );
}

/// `Projects`, `NewProject`, `NewShell(project)`, `ShowShell(id)` and
/// `VisibleShell`: the projects and the shell lifecycle, through the same
/// code as the sidebar's buttons and rows.
fn project_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let app = &target.app;
    match method {
        "Projects" => {
            let projects: Vec<(u64, String, String, Vec<u64>)> = app
                .projects()
                .into_iter()
                .map(|p| (p.id, p.name, p.dir, p.shells))
                .collect();
            invocation.return_value(Some(&(projects,).to_variant()));
        }
        "NewProject" => match app.new_project() {
            (project, Ok(shell)) => invocation.return_value(Some(&(project, shell).to_variant())),
            (project, Err(e)) => invocation.return_dbus_error(
                ERR_FAILED,
                &format!("project {project} was added, but {e:#}"),
            ),
        },
        "NewShell" => with_args(params, invocation, |(project,): (u64,), invocation| {
            if !app.has_project(project) {
                return invocation.return_dbus_error(
                    ERR_UNKNOWN_PROJECT,
                    &format!("no project with ID {project}"),
                );
            }
            match app.new_shell(project) {
                Ok(shell) => invocation.return_value(Some(&(shell,).to_variant())),
                Err(e) => return_error(invocation, ERR_FAILED, &e),
            }
        }),
        "ShowShell" => with_args(params, invocation, |(id,): (u64,), invocation| {
            if app.show_shell(id, true) {
                invocation.return_value(None);
            } else {
                unknown_shell(invocation, id);
            }
        }),
        "CloseShell" => with_args(params, invocation, |(id,): (u64,), invocation| {
            if app.view(id).is_none() {
                return unknown_shell(invocation, id);
            }
            match app.close_shell(id) {
                Ok(()) => invocation.return_value(None),
                Err(e) => return_error(invocation, ERR_FAILED, &e),
            }
        }),
        "Alert" => {
            let alert = app.alert().unwrap_or_default();
            invocation.return_value(Some(
                &(alert.heading, alert.body, alert.responses).to_variant(),
            ));
        }
        "AlertRespond" => {
            with_args(
                params,
                invocation,
                |(response,): (String,), invocation| match app.respond_to_alert(&response) {
                    Ok(()) => invocation.return_value(None),
                    Err(e) => return_error(invocation, ERR_INVALID_ARGS, &e),
                },
            );
        }
        "ShellActivity" => with_args(params, invocation, |(id,): (u64,), invocation| {
            if app.view(id).is_none() {
                return unknown_shell(invocation, id);
            }
            let name = app
                .sidebar()
                .activity(id)
                .map_or("", sidebar::activity_name);
            invocation.return_value(Some(&(name,).to_variant()));
        }),
        "VisibleShell" => {
            let visible = app.visible_shell();
            let focused = visible
                .and_then(|id| app.view(id))
                .is_some_and(|view| view.has_focus());
            invocation.return_value(Some(&(visible.unwrap_or(0), focused).to_variant()));
        }
        _ => unknown_method(invocation),
    }
}

/// `SidebarRows`, `SidebarWidth`, `SidebarScroll` and
/// `ActivateWidget(name)`.
fn sidebar_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let sidebar = target.app.sidebar();
    match method {
        "SidebarRows" => {
            let rows: Vec<(String, String, bool)> = sidebar
                .shown_rows()
                .into_iter()
                .map(
                    |RowInfo {
                         name,
                         label,
                         selected,
                     }| (name, label, selected),
                )
                .collect();
            invocation.return_value(Some(&(rows,).to_variant()));
        }
        "SidebarWidth" => {
            invocation.return_value(Some(&(sidebar.widget().width(),).to_variant()));
        }
        "SidebarScroll" => {
            invocation.return_value(Some(&sidebar.scroll_state().to_variant()));
        }
        "ActivateWidget" => with_args(params, invocation, |(name,): (String,), invocation| {
            match find_widget_anywhere(target.app.window(), &name) {
                None => invocation
                    .return_dbus_error(ERR_INVALID_ARGS, &format!("no widget named {name:?}")),
                Some(widget) if !widget.is_sensitive() || !widget.is_visible() => invocation
                    .return_dbus_error(ERR_FAILED, &format!("the widget {name:?} is not usable")),
                Some(widget) => match activate_widget(&widget) {
                    Ok(()) => invocation.return_value(None),
                    Err(why) => invocation
                        .return_dbus_error(ERR_FAILED, &format!("the widget {name:?} {why}")),
                },
            }
        }),
        _ => unknown_method(invocation),
    }
}

/// `SetWidgetText(name, text)` and `WidgetState(name)`: the entries and
/// buttons of the dialogs (ADR 0016). The same strict rules as
/// `ActivateWidget` (ADR 0009): only a widget that sat named counts.
/// `SetWidgetText` sets the text of an editable as typing would (its
/// `changed` signal runs) and needs it shown and sensitive; `WidgetState`
/// reads whether the widget is shown and sensitive, and the text of an
/// editable, or the title and description of a status page (else empty).
/// A widget counts as shown when it is visible and its parent shows it (the
/// page of a stack that is not the visible one does not).
fn named_widget_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let window = target.app.window();
    let find = |name: &str| match find_widget_anywhere(window, name) {
        None => Err((ERR_INVALID_ARGS, format!("no widget named {name:?}"))),
        Some(w) if !has_own_name(&w) => Err((
            ERR_FAILED,
            format!("the widget {name:?} has no name that sat set"),
        )),
        Some(w) => Ok(w),
    };
    match method {
        "WidgetState" => with_args(params, invocation, |(name,): (String,), invocation| {
            let widget = match find(&name) {
                Ok(widget) => widget,
                Err((code, message)) => return invocation.return_dbus_error(code, &message),
            };
            let text = if let Some(editable) = widget.dynamic_cast_ref::<gtk::Editable>() {
                editable.text().to_string()
            } else if let Some(page) = widget.downcast_ref::<adw::StatusPage>() {
                format!(
                    "{}\n{}",
                    page.title(),
                    page.description().unwrap_or_default()
                )
            } else {
                String::new()
            };
            // A page of a stack that is not the visible one is a visible
            // widget with a hidden child state.
            let shown = widget.is_visible() && widget.is_child_visible();
            let state = (shown, widget.is_sensitive(), text);
            invocation.return_value(Some(&state.to_variant()));
        }),
        "SetWidgetText" => with_args(
            params,
            invocation,
            |(name, text): (String, String), invocation| {
                if text.len() > MAX_WIDGET_TEXT {
                    return invocation.return_dbus_error(
                        ERR_LIMITS,
                        "SetWidgetText takes at most 64 KiB of text",
                    );
                }
                let widget = match find(&name) {
                    Ok(widget) => widget,
                    Err((code, message)) => return invocation.return_dbus_error(code, &message),
                };
                let editable = widget
                    .dynamic_cast_ref::<gtk::Editable>()
                    .filter(|e| e.is_editable());
                match editable {
                    Some(_) if !widget.is_sensitive() || !widget.is_visible() => invocation
                        .return_dbus_error(
                            ERR_FAILED,
                            &format!("the widget {name:?} is not usable"),
                        ),
                    Some(editable) => {
                        editable.set_text(&text);
                        invocation.return_value(None);
                    }
                    None => invocation.return_dbus_error(
                        ERR_FAILED,
                        &format!("the widget {name:?} is not an editable text"),
                    ),
                }
            },
        ),
        _ => unknown_method(invocation),
    }
}

/// The window's widget tree first, then the other toplevels (a file
/// chooser, a dialog that is a window of its own). An `AdwDialog` is in
/// the window's tree.
fn find_widget_anywhere(window: &adw::ApplicationWindow, name: &str) -> Option<gtk::Widget> {
    let main: &gtk::Widget = window.upcast_ref();
    if let Some(found) = find_widget(main, name) {
        return Some(found);
    }
    gtk::Window::list_toplevels()
        .iter()
        .filter(|top| *top != main)
        .find_map(|top| find_widget(top, name))
}

/// `WidgetBounds(name)`, `FocusedWidget()` and `WaitFrames(count)`: what
/// tests with real input (`XTest`, ADR 0015) need to aim and to pace.
fn widget_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let window = target.app.window();
    match method {
        "WidgetBounds" => with_args(params, invocation, |(name,): (String,), invocation| {
            let root: &gtk::Widget = window.upcast_ref();
            let widget = match find_widget(root, &name) {
                None => {
                    return invocation
                        .return_dbus_error(ERR_INVALID_ARGS, &format!("no widget named {name:?}"));
                }
                Some(widget) if !has_own_name(&widget) => {
                    return invocation.return_dbus_error(
                        ERR_FAILED,
                        &format!("the widget {name:?} has no name that sat set"),
                    );
                }
                Some(widget) => widget,
            };
            match widget_bounds(window, &widget) {
                Some(bounds) => invocation.return_value(Some(&bounds.to_variant())),
                None => invocation
                    .return_dbus_error(ERR_FAILED, &format!("the widget {name:?} is not shown")),
            }
        }),
        "FocusedWidget" => {
            let name = GtkWindowExt::focus(window)
                .map(|w| w.widget_name().to_string())
                .unwrap_or_default();
            invocation.return_value(Some(&(name,).to_variant()));
        }
        "WaitFrames" => with_args(params, invocation, |(count,): (u32,), invocation| {
            if !(1..=MAX_WAIT_FRAMES).contains(&count) {
                return invocation.return_dbus_error(
                    ERR_INVALID_ARGS,
                    "WaitFrames takes a count from 1 to 1000",
                );
            }
            wait_frames(window, count, invocation);
        }),
        _ => unknown_method(invocation),
    }
}

/// The bounds of `widget` in the coordinates of the window's surface (the
/// X window under Xvfb), in logical pixels: its bounds in the window plus
/// the offset of the window in its surface (the shadow of the client-side
/// decoration). `None` for a widget that is not shown.
fn widget_bounds(
    window: &adw::ApplicationWindow,
    widget: &gtk::Widget,
) -> Option<(f64, f64, f64, f64)> {
    if !widget.is_mapped() {
        return None;
    }
    let bounds = widget.compute_bounds(window)?;
    let (dx, dy) = window.surface_transform();
    Some((
        f64::from(bounds.x()) + dx,
        f64::from(bounds.y()) + dy,
        f64::from(bounds.width()),
        f64::from(bounds.height()),
    ))
}

/// Answers `invocation` after `count` frames of the window's frame clock.
/// A frame first delivers the input events that GDK has queued (the
/// frame clock's flush-events phase), then runs the tick callbacks: after
/// the reply, input that reached sat before the call is handled.
fn wait_frames(window: &adw::ApplicationWindow, count: u32, invocation: gio::DBusMethodInvocation) {
    let left = Cell::new(count);
    let invocation = Cell::new(Some(invocation));
    window.add_tick_callback(move |_, _| {
        left.set(left.get().saturating_sub(1));
        if left.get() > 0 {
            return glib::ControlFlow::Continue;
        }
        if let Some(invocation) = invocation.take() {
            invocation.return_value(None);
        }
        glib::ControlFlow::Break
    });
}

/// `DropRow(dragged, target, half)` and `DragState()`: drag and drop in the
/// sidebar (ADR 0015). `DropRow` calls the same code as the drop handler
/// after its hit test (`App::drop_on`); row names are as `SidebarRows`
/// gives them, the half is `above` or `below`.
fn drag_call(
    target: &Target,
    method: &str,
    params: &glib::Variant,
    invocation: gio::DBusMethodInvocation,
) {
    let app = &target.app;
    match method {
        "DragState" => {
            let info = app.sidebar().drag_info();
            let name = |row: Option<Row>| row.map(sidebar::row_name).unwrap_or_default();
            let (line, half) = match info.line {
                Some((row, half)) => (sidebar::row_name(row), half_name(half).to_owned()),
                None => (String::new(), String::new()),
            };
            let reply = (name(info.dragged), name(info.hover), line, half);
            invocation.return_value(Some(&reply.to_variant()));
        }
        "DropRow" => with_args(
            params,
            invocation,
            |(dragged, row, half): (String, String, String), invocation| {
                let parsed = (
                    sidebar::parse_row_name(&dragged).filter(|&r| app.has_row(r)),
                    sidebar::parse_row_name(&row).filter(|&r| app.has_row(r)),
                    parse_half(&half),
                );
                let (Some(dragged), Some(row), Some(half)) = parsed else {
                    return invocation.return_dbus_error(
                    ERR_INVALID_ARGS,
                    "DropRow takes two rows of the sidebar (project-ID, shell-ID) and above or below",
                );
                };
                let moved = app.drop_on(dragged, row, half);
                invocation.return_value(Some(&(moved,).to_variant()));
            },
        ),
        _ => unknown_method(invocation),
    }
}

/// The name of a half in `DropRow` and `DragState`.
fn half_name(half: Half) -> &'static str {
    match half {
        Half::Above => "above",
        Half::Below => "below",
    }
}

/// Parses [`half_name`].
fn parse_half(text: &str) -> Option<Half> {
    match text {
        "above" => Some(Half::Above),
        "below" => Some(Half::Below),
        _ => None,
    }
}

/// Whether sat set the name of `widget`: GTK's default name is the class
/// name (for example `GtkPaned`).
fn has_own_name(widget: &gtk::Widget) -> bool {
    widget.widget_name() != widget.type_().name()
}

/// Acts on a widget as a click does: a button is clicked at once (GTK's
/// own `activate` of a realized button clicks after a delay), an
/// activatable list row is activated. Only widgets that sat named count: a
/// widget whose name is still its class name (GTK's default, for example
/// `GtkPaned`) is refused, so that a typo in a test cannot act on some
/// other widget. A widget that does not react to activation is an error.
fn activate_widget(widget: &gtk::Widget) -> Result<(), &'static str> {
    if !has_own_name(widget) {
        return Err("has no name that sat set");
    }
    if let Some(button) = widget.downcast_ref::<gtk::Button>() {
        button.emit_clicked();
        return Ok(());
    }
    if let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>()
        && !row.is_activatable()
    {
        return Err("is a row that cannot be activated");
    }
    if widget.activate() {
        Ok(())
    } else {
        Err("cannot be activated")
    }
}

/// Finds the widget named `name` in the tree under `root` (depth first).
/// An empty name matches nothing.
fn find_widget(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if name.is_empty() {
        return None;
    }
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find_widget(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

/// Runs `f` with the view of shell `id`, or answers with an error.
fn with_view(
    target: &Target,
    id: ShellId,
    invocation: gio::DBusMethodInvocation,
    f: impl FnOnce(&TerminalView, gio::DBusMethodInvocation),
) {
    match target.app.view(id) {
        Some(view) => f(&view, invocation),
        None => unknown_shell(invocation, id),
    }
}

/// Answers with the "no shell with this ID" error.
fn unknown_shell(invocation: gio::DBusMethodInvocation, id: ShellId) {
    invocation.return_dbus_error(ERR_UNKNOWN_SHELL, &format!("no shell with ID {id}"));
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
            None => unknown_shell(invocation, id),
        }
    });
}
