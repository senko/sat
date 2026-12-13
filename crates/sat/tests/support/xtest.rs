//! Real pointer and key input for GUI tests: the X extension XTEST on the
//! test's own Xvfb (docs/adr/0015-drag-and-drop.md, docs/testing.md).
//!
//! [`Xtest::connect`] opens a connection to the display that the harness
//! started for this [`Sat`] (its Unix socket, without authorization and
//! without `DISPLAY` or `XAUTHORITY`, so that no other display can be
//! reached) and finds sat's window by `_NET_WM_PID` (EWMH). Positions are
//! window surface coordinates as `WidgetBounds` reports them; without a
//! window manager the window does not move, and the X focus follows the
//! pointer.
//!
//! Pacing: after each event, one round trip to the X server (the server
//! has handled the event and sent it on to sat), then `WaitFrames(1)`: a
//! frame of sat's window first delivers the input that GDK has read, so
//! sat has handled the event when the call returns. State that comes later
//! (a drop line, the order after a drop, the scroll position) is waited
//! for with [`Sat::wait_for`]. No fixed pauses.
//!
//! [`Xtest::popups`] lists GTK's popup windows (tooltips, menus) with
//! their input shape (SHAPE extension), so tests see whether a tooltip is
//! on the screen and whether it takes pointer input.
//!
//! XTEST: <https://www.x.org/releases/current/doc/xextproto/xtest.html>;
//! SHAPE: <https://www.x.org/releases/current/doc/xextproto/shape.html>;
//! EWMH `_NET_WM_PID`:
//! <https://specifications.freedesktop.org/wm-spec/latest/>.

use std::{cell::OnceCell, os::unix::net::UnixStream};

use x11rb::{
    connection::Connection as _,
    protocol::{
        shape::{self, ConnectionExt as _},
        xproto::{self, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::{DefaultStream, RustConnection},
};

use super::{Bounds, Sat};

/// Left mouse button.
pub(crate) const LEFT: u8 = 1;
/// Middle mouse button.
pub(crate) const MIDDLE: u8 = 2;
/// Right mouse button.
pub(crate) const RIGHT: u8 = 3;
/// Wheel up (X button 4).
pub(crate) const WHEEL_UP: u8 = 4;
/// Wheel down (X button 5).
pub(crate) const WHEEL_DOWN: u8 = 5;
/// Wheel left (X button 6; GDK makes it a horizontal scroll).
pub(crate) const WHEEL_LEFT: u8 = 6;
/// Wheel right (X button 7).
pub(crate) const WHEEL_RIGHT: u8 = 7;
/// The back button (X button 8).
pub(crate) const BACK: u8 = 8;
/// The forward button (X button 9).
pub(crate) const FORWARD: u8 = 9;

/// Keysyms (X11 `keysymdef.h`).
pub(crate) mod keysym {
    pub(crate) const BACKSPACE: u32 = 0xff08;
    pub(crate) const TAB: u32 = 0xff09;
    pub(crate) const RETURN: u32 = 0xff0d;
    pub(crate) const UP: u32 = 0xff52;
    pub(crate) const DOWN: u32 = 0xff54;
    pub(crate) const PAGE_UP: u32 = 0xff55;
    pub(crate) const PAGE_DOWN: u32 = 0xff56;
    pub(crate) const CONTROL_L: u32 = 0xffe3;
    pub(crate) const SPACE: u32 = 0x0020;
    pub(crate) const ESCAPE: u32 = 0xff1b;
    pub(crate) const SHIFT_L: u32 = 0xffe1;
    pub(crate) const ALT_L: u32 = 0xffe9;
    /// Lower-case letters are their ASCII codes: `b'a'`... as `u32`.
    pub(crate) const T: u32 = 0x74;
    pub(crate) const W: u32 = 0x77;
    pub(crate) const V: u32 = 0x76;
    pub(crate) const Q: u32 = 0x71;
    pub(crate) const A: u32 = 0x61;
    pub(crate) const X: u32 = 0x78;
    pub(crate) const Y: u32 = 0x79;
    pub(crate) const O: u32 = 0x6f;
    pub(crate) const P: u32 = 0x70;
}

/// A popup window of sat ([`Xtest::popups`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Popup {
    /// Its rectangle on the screen: x, y, width, height.
    pub(crate) screen: (i16, i16, u16, u16),
    /// The rectangles of its input shape (SHAPE extension): 0 when the
    /// window takes no pointer input, so that the pointer events go to the
    /// window under it.
    pub(crate) input_rects: usize,
}

/// The number of pointer motions of a drag from its start to its end.
const DRAG_STEPS: u32 = 12;

/// A connection to the test's Xvfb that sends input to sat's window.
pub(crate) struct Xtest<'a> {
    sat: &'a Sat,
    conn: RustConnection,
    root: xproto::Window,
    /// Sat's window.
    window: xproto::Window,
    /// The screen position of the window surface's origin.
    origin: (i32, i32),
    /// The window that [`Xtest::focus_other_window`] focuses, created at
    /// the first call and reused.
    other: OnceCell<xproto::Window>,
}

impl<'a> Xtest<'a> {
    /// Connects to the display of `sat` and finds its window. Panics when
    /// the display has no XTEST or no mapped window of sat.
    pub(crate) fn connect(sat: &'a Sat) -> Self {
        let number = sat
            .display
            .strip_prefix(':')
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or_else(|| panic!("not a local display: {}", sat.display));
        let socket = format!("/tmp/.X11-unix/X{number}");
        let stream = UnixStream::connect(&socket)
            .unwrap_or_else(|e| panic!("connect to the test's Xvfb at {socket}: {e}"));
        let (stream, _) = DefaultStream::from_unix_stream(stream).expect("an X stream");
        let conn = RustConnection::connect_to_stream(stream, 0).expect("the X connection setup");
        let root = conn
            .setup()
            .roots
            .first()
            .expect("the display has a screen")
            .root;
        let version = conn
            .xtest_get_version(2, 2)
            .expect("XTEST request")
            .reply()
            .expect("the display has XTEST");
        assert!(version.major_version >= 2, "XTEST {version:?}");
        let window = find_window(&conn, root, sat.process.pid());
        let at = conn
            .translate_coordinates(window, root, 0, 0)
            .expect("translate request")
            .reply()
            .expect("the window position");
        Self {
            sat,
            conn,
            root,
            window,
            origin: (i32::from(at.dst_x), i32::from(at.dst_y)),
            other: OnceCell::new(),
        }
    }

    /// Sets the X input focus to sat's window (as a window manager does
    /// when it activates the window) and waits until sat handled it.
    pub(crate) fn focus_window(&self) {
        self.set_input_focus(self.window);
    }

    /// Sets the X input focus to a window of this connection (sat's window
    /// loses it, as when the user activates another window) and waits
    /// until sat handled it. The window is a 1x1 window that the first
    /// call creates and maps; later calls reuse it.
    pub(crate) fn focus_other_window(&self) {
        let other = *self.other.get_or_init(|| {
            let other = self.conn.generate_id().expect("a window ID");
            self.conn
                .create_window(
                    0,
                    other,
                    self.root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    xproto::WindowClass::INPUT_OUTPUT,
                    0,
                    &xproto::CreateWindowAux::new(),
                )
                .expect("create window request");
            self.conn.map_window(other).expect("map window request");
            other
        });
        self.set_input_focus(other);
    }

    fn set_input_focus(&self, window: xproto::Window) {
        self.conn
            .set_input_focus(xproto::InputFocus::NONE, window, x11rb::CURRENT_TIME)
            .expect("set focus request");
        self.conn
            .get_input_focus()
            .expect("round trip request")
            .reply()
            .expect("round trip");
        self.sat.wait_frames(1);
    }

    /// Activates sat's window with a press of `button`, as a window
    /// manager with click to focus does (mutter on X11): it sets the X
    /// input focus to the window and passes the press on right after it,
    /// with no wait in between. Waits until sat handled both.
    pub(crate) fn activate_with_press(&self, button: u8) {
        self.conn
            .set_input_focus(xproto::InputFocus::NONE, self.window, x11rb::CURRENT_TIME)
            .expect("set focus request");
        self.fake(xproto::BUTTON_PRESS_EVENT, button, 0, 0);
    }

    /// Clicks the row of project 1 in the sidebar, which takes the keyboard
    /// focus from the terminal view, and waits until it has the focus.
    pub(crate) fn focus_sidebar(&self) {
        self.click(self.sat.widget_bounds("project-1").at(0.33, 0.5));
        self.sat.wait_focus("project-1");
    }

    /// Moves the pointer to `(x, y)` in window surface coordinates.
    pub(crate) fn move_to(&self, (x, y): (f64, f64)) {
        let screen = |origin: i32, v: f64| {
            let v = f64::from(origin) + v.round();
            v.clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
        };
        let (x, y) = (screen(self.origin.0, x), screen(self.origin.1, y));
        self.fake(xproto::MOTION_NOTIFY_EVENT, 0, x, y);
    }

    /// Moves the pointer to `point` (window surface coordinates) inside
    /// the view of shell `id` (bounds `view`) and waits until the view has
    /// stored that position. Use it before an automation call that reads
    /// the stored position (`Scroll`); the frame wait of [`Xtest::move_to`]
    /// does not guarantee that the view has the motion yet. The wait cannot
    /// tell a new position from an old one within its tolerance (1.5
    /// pixels): use it for the first move into the view, or for a target
    /// farther than that from the previous one.
    pub(crate) fn move_into_view(&self, id: u64, view: Bounds, point: (f64, f64)) {
        self.move_to(point);
        self.sat
            .wait_pointer_at(id, (point.0 - view.x, point.1 - view.y));
    }

    /// Presses a mouse button.
    pub(crate) fn press(&self, button: u8) {
        self.fake(xproto::BUTTON_PRESS_EVENT, button, 0, 0);
    }

    /// Releases a mouse button.
    pub(crate) fn release(&self, button: u8) {
        self.fake(xproto::BUTTON_RELEASE_EVENT, button, 0, 0);
    }

    /// A click with the left button at `point`.
    pub(crate) fn click(&self, point: (f64, f64)) {
        self.move_to(point);
        self.press(LEFT);
        self.release(LEFT);
    }

    /// Presses and releases `button` at the pointer's position.
    pub(crate) fn click_button(&self, button: u8) {
        self.press(button);
        self.release(button);
    }

    /// `steps` wheel steps (button [`WHEEL_UP`], [`WHEEL_DOWN`],
    /// [`WHEEL_LEFT`] or [`WHEEL_RIGHT`]) at the pointer's position.
    pub(crate) fn wheel(&self, button: u8, steps: u32) {
        for _ in 0..steps {
            self.press(button);
            self.release(button);
        }
    }

    /// Presses and releases the key of `keysym` while the keys of
    /// `modifiers` (keysyms, for example [`keysym::CONTROL_L`]) are down.
    /// The pointer must be over the window (the X focus follows it).
    pub(crate) fn key(&self, modifiers: &[u32], keysym: u32) {
        let codes: Vec<u8> = modifiers.iter().map(|&m| self.keycode(m)).collect();
        for &code in &codes {
            self.fake(xproto::KEY_PRESS_EVENT, code, 0, 0);
        }
        let code = self.keycode(keysym);
        self.fake(xproto::KEY_PRESS_EVENT, code, 0, 0);
        self.fake(xproto::KEY_RELEASE_EVENT, code, 0, 0);
        for &code in codes.iter().rev() {
            self.fake(xproto::KEY_RELEASE_EVENT, code, 0, 0);
        }
    }

    /// Presses the key of `keysym` and keeps it down (a modifier for the
    /// pointer events that follow). The pointer must be over the window.
    pub(crate) fn key_down(&self, keysym: u32) {
        self.fake(xproto::KEY_PRESS_EVENT, self.keycode(keysym), 0, 0);
    }

    /// Releases the key of `keysym`.
    pub(crate) fn key_up(&self, keysym: u32) {
        self.fake(xproto::KEY_RELEASE_EVENT, self.keycode(keysym), 0, 0);
    }

    /// Runs `f` while the keys of `modifiers` (keysyms) are down: presses
    /// them in order before, releases them in reverse order after.
    pub(crate) fn with_keys(&self, modifiers: &[u32], f: impl FnOnce()) {
        for &m in modifiers {
            self.key_down(m);
        }
        f();
        for &m in modifiers.iter().rev() {
            self.key_up(m);
        }
    }

    /// Starts a drag with the left button: press at `from`, then move to
    /// `to` in steps. The button stays down: the caller checks the state
    /// over the target and then calls [`Xtest::release`].
    pub(crate) fn drag(&self, from: (f64, f64), to: (f64, f64)) {
        self.drag_with(LEFT, from, to);
    }

    /// Like [`Xtest::drag`], with any button.
    pub(crate) fn drag_with(&self, button: u8, from: (f64, f64), to: (f64, f64)) {
        self.move_to(from);
        self.press(button);
        for i in 1..=DRAG_STEPS {
            let t = f64::from(i) / f64::from(DRAG_STEPS);
            self.move_to((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        }
    }

    /// The screen position of the origin of sat's window surface: subtract
    /// it from a screen position to get the coordinates of
    /// [`Xtest::move_to`].
    pub(crate) fn origin(&self) -> (i32, i32) {
        self.origin
    }

    /// Waits until `count` popup windows (a tooltip, a menu) are shown, and
    /// returns them.
    pub(crate) fn wait_popups(&self, count: usize) -> Vec<Popup> {
        self.sat.wait_for(
            &format!("{count} popups"),
            |_| self.popups(),
            |p| p.len() == count,
        )
    }

    /// The mapped override-redirect windows on the display: GTK's popups
    /// (a tooltip, a menu).
    pub(crate) fn popups(&self) -> Vec<Popup> {
        let children = self
            .conn
            .query_tree(self.root)
            .expect("tree request")
            .reply()
            .expect("the window tree")
            .children;
        children
            .into_iter()
            .filter(|&window| {
                self.conn
                    .get_window_attributes(window)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .is_some_and(|a| {
                        a.override_redirect && a.map_state == xproto::MapState::VIEWABLE
                    })
            })
            .filter_map(|window| {
                let g = self.conn.get_geometry(window).ok()?.reply().ok()?;
                let input = self
                    .conn
                    .shape_get_rectangles(window, shape::SK::INPUT)
                    .ok()?
                    .reply()
                    .ok()?
                    .rectangles
                    .len();
                Some(Popup {
                    screen: (g.x, g.y, g.width, g.height),
                    input_rects: input,
                })
            })
            .collect()
    }

    /// The keycode that produces `keysym` in the server's keyboard map.
    fn keycode(&self, keysym: u32) -> u8 {
        let setup = self.conn.setup();
        let (min, max) = (setup.min_keycode, setup.max_keycode);
        let map = self
            .conn
            .get_keyboard_mapping(min, max - min + 1)
            .expect("keyboard mapping request")
            .reply()
            .expect("the keyboard mapping");
        let per = usize::from(map.keysyms_per_keycode).max(1);
        let index = map
            .keysyms
            .chunks(per)
            .position(|syms| syms.contains(&keysym))
            .unwrap_or_else(|| panic!("no keycode for the keysym {keysym:#x}"));
        u8::try_from(index)
            .ok()
            .and_then(|i| min.checked_add(i))
            .expect("a keycode in range")
    }

    /// Sends one fake event and waits until sat has handled it (see the
    /// module comment).
    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.conn
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
            .expect("XTEST fake input");
        // A request with a reply: the server has handled the event before.
        self.conn
            .get_input_focus()
            .expect("round trip request")
            .reply()
            .expect("round trip");
        self.sat.wait_frames(1);
    }
}

/// The largest mapped top-level window of the process `pid`. (A drag adds
/// a small window for the drag icon.)
fn find_window(conn: &RustConnection, root: xproto::Window, pid: u32) -> xproto::Window {
    let atom = conn
        .intern_atom(false, b"_NET_WM_PID")
        .expect("intern request")
        .reply()
        .expect("the _NET_WM_PID atom")
        .atom;
    let children = conn
        .query_tree(root)
        .expect("tree request")
        .reply()
        .expect("the window tree")
        .children;
    let mut best: Option<(xproto::Window, u32)> = None;
    for window in children {
        let owner = conn
            .get_property(false, window, atom, xproto::AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().and_then(|mut v| v.next()));
        let viewable = conn
            .get_window_attributes(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|a| a.map_state == xproto::MapState::VIEWABLE);
        if owner != Some(pid) || !viewable {
            continue;
        }
        let Some(geometry) = conn
            .get_geometry(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
        else {
            continue;
        };
        let area = u32::from(geometry.width) * u32::from(geometry.height);
        if best.is_none_or(|(_, a)| area > a) {
            best = Some((window, area));
        }
    }
    let Some((window, _)) = best else {
        panic!("no mapped window of sat (pid {pid}) on the display");
    };
    window
}
