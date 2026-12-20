//! `TerminalView`: the GTK widget that shows the screen of one
//! [`Terminal`] (ADR 0006).
//!
//! The widget draws the grid at the top left and fills the rest with the
//! background color. It redraws when the terminal reports a changed screen,
//! when the focus changes (hollow cursor without focus), and when the scale
//! changes. Drawing is in [`crate::render`].
//!
//! Resize: the grid follows the widget. Each size allocation computes the
//! columns and rows that fit ([`crate::render::CellMetrics::cells_in`]) and
//! calls [`Terminal::resize`] when they differ from the terminal's size.
//! GTK allocates a widget at most once per frame, so a drag resizes at most
//! once per frame. An allocation of zero size (before the first layout) is
//! ignored; the minimum size of the widget is one cell, so a 1 x 1 grid
//! happens only when the user makes the pane that small. The widget asks
//! for [`DEFAULT_GRID`] as its natural size and for one cell as its
//! minimum.
//!
//! Keyboard input: the view is focusable and takes the focus on a click. A
//! key controller with an input method (`IMMulticontext`) sees each key
//! press first; text that the input method commits (compose, dead keys,
//! IME) goes to the shell as text, other keys go through [`crate::input`]
//! to the key encoder of the terminal. Key releases reach the encoder only
//! for keys whose press it saw; the encoder writes them only when the kitty
//! protocol asks. Focus changes go to the input method, to the shell (mode
//! 1004) and to the cursor shape. The preedit text of the input method is
//! drawn at the cursor.
//!
//! Scrolling: a scroll controller takes the wheel (steps, 3 rows each) and
//! the touchpad (fractions; the remainder carries over to the next event).
//! [`scroll_target`] decides where a scroll goes: wheel reports to a
//! program that has the mouse (one per notch or per cell height of
//! touchpad movement, both axes; ADR 0018), else the scrollback in the
//! primary screen, Up and Down arrow keys in the alternate screen
//! (alternate scroll, mode 1007); sat's own scrolling is vertical only.
//! Shift+PageUp and
//! Shift+PageDown ([`input::intercept`]) scroll one page in the primary
//! screen. Input to the shell scrolls to the bottom (in `sat_term::Session`).
//!
//! Font size: Ctrl+= and the other keys of [`input::intercept`] change the
//! size of this view's font ([`font::next_size`]); other terminals keep
//! theirs. The change queues a resize, which measures the new cells and
//! fits the grid.
//!
//! Images (ADR 0021, addendum "GUI"): each draw advances the screen's
//! image animations to the time of the draw; when one plays, the view
//! keeps one GLib timeout that queues the redraw of its next frame (at
//! least [`MIN_ANIMATION_DELAY`] later). An unmap removes the timeout and
//! drops the renderer's image textures, so a hidden view neither redraws
//! for an animation nor keeps copies of images (ADR 0014: hidden views do
//! not draw). The next draw after the map builds what it needs.
//!
//! Pointer input (mouse reports, the focus click, the pointer shape,
//! selection, copy and paste, middle-click paste, Ctrl+click on a link):
//! see [`pointer`] and [`route`]. Links under the pointer while Ctrl is
//! held, and the link menu of a right click: see [`link`].
//!
//! Lifetime: the view owns its [`Terminal`] (the only strong reference),
//! so the terminal and its PTY go when the view goes. Nothing that the
//! view connects may keep the view alive: the closures of controllers,
//! signals and the terminal's redraw hold a weak reference to it, and the
//! input method has the view as its client widget (a strong reference)
//! only while the view is realized (ADR 0014 addendum "Lifetimes").

mod link;
mod pointer;
mod route;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context as _, anyhow};
use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};

use crate::{
    clipboard::Kind,
    font,
    input::{self, FontSizeChange, Input, Shortcut},
    render::{CellMetrics, DrawnImage},
    terminal::{StartSize, Terminal},
};
use sat_term::{Action, Key, KeyEvent, Mods, MouseAction, ScrollPosition};

pub(crate) use route::ScrollAmount;

/// The Shift and Ctrl state that a view has seen (no other modifier); a
/// newtype because [`Mods`] has no `Default`, which the view's state needs.
#[derive(Clone, Copy)]
struct SeenMods(Mods);

impl Default for SeenMods {
    fn default() -> Self {
        Self(Mods::empty())
    }
}

/// Rows that one notch of a mouse wheel scrolls (the same count as the
/// arrow keys that it sends in the alternate screen).
const ROWS_PER_WHEEL_STEP: f64 = 3.0;

/// The most arrow keys that one scroll event sends in the alternate
/// screen, and the most wheel reports per axis. A huge delta (the
/// automation interface takes any) must not flood the program.
const MAX_WHEEL_KEYS: usize = 100;

/// Where a scroll of the wheel or the touchpad goes. [`scroll_target`] is
/// the one place that decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollTarget {
    /// Wheel reports for the program, which has the mouse (ADR 0018).
    Report,
    /// The scrollback of the primary screen.
    Scrollback,
    /// Up and Down arrow keys for the program (alternate scroll, mode
    /// 1007, in the alternate screen).
    ArrowKeys,
    /// Nobody: the alternate screen without alternate scroll.
    Nothing,
}

/// Chooses the target from the state of the terminal. `program_has_mouse`
/// is [`Terminal::program_has_mouse`]; Shift does not matter (Shift+wheel
/// goes to the program with the Shift bit).
fn scroll_target(
    program_has_mouse: bool,
    alternate_screen: bool,
    alternate_scroll: bool,
) -> ScrollTarget {
    match (program_has_mouse, alternate_screen, alternate_scroll) {
        (true, _, _) => ScrollTarget::Report,
        (false, false, _) => ScrollTarget::Scrollback,
        (false, true, true) => ScrollTarget::ArrowKeys,
        (false, true, false) => ScrollTarget::Nothing,
    }
}

/// Takes the whole rows out of `pending` (fractional rows that earlier
/// scroll events left) after adding `delta`. A change of direction drops
/// the old remainder, so that a reversal reacts at once.
fn take_rows(pending: &mut f64, delta: f64) -> isize {
    if !delta.is_finite() {
        return 0;
    }
    if delta != 0.0 && (*pending * delta) < 0.0 {
        *pending = 0.0;
    }
    *pending += delta;
    let whole = pending.trunc();
    *pending -= whole;
    // Saturating float to integer conversion.
    whole as isize
}

mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        collections::HashSet,
        time::Instant,
    };

    use gtk::{gio, glib, pango, prelude::*, subclass::prelude::*};

    use crate::{
        font,
        render::{DrawParams, Renderer},
        terminal::Terminal,
        view::DEFAULT_GRID,
    };

    #[derive(Default)]
    pub(crate) struct TerminalView {
        pub(super) terminal: OnceCell<Terminal>,
        pub(super) renderer: RefCell<Renderer>,
        /// The configured font (the base for the font size shortcuts).
        pub(super) font: OnceCell<pango::FontDescription>,
        /// The size in points after a font size shortcut; `None`: the
        /// configured size.
        pub(super) size_pt: Cell<Option<f32>>,
        /// The input method of the keyboard.
        pub(super) im: gtk::IMMulticontext,
        /// The text that the input method is composing.
        pub(super) preedit: RefCell<String>,
        /// Hardware keycodes whose press was sent and not yet released
        /// (a second press of one of them is an auto-repeat).
        pub(super) down: RefCell<HashSet<u32>>,
        /// Fractional rows of scrolling that no whole row has used yet.
        pub(super) wheel_rows: Cell<f64>,
        /// Fractional wheel steps for the program (horizontal, vertical)
        /// that no whole step has used yet.
        pub(super) wheel_steps: Cell<(f64, f64)>,
        /// True when the last scroll went to the program as wheel reports
        /// (a change resets the remainders above).
        pub(super) wheel_reporting: Cell<bool>,
        /// The mouse buttons that are down, with the side that got each
        /// at its press (ADR 0018, addendum "GUI").
        pub(super) held: Cell<super::route::Held>,
        /// The Ctrl+click on a link whose left button is down (ADR 0019,
        /// addendum "GUI (M5 feature 3a)").
        pub(super) link_click: RefCell<Option<super::route::LinkClick>>,
        /// Pairs the activations of the window with the presses that
        /// caused them (the focus click).
        pub(super) focus_click: Cell<super::route::FocusClick>,
        /// The handler of the window's `is-active` changes, while realized.
        pub(super) window_active: RefCell<Option<glib::SignalHandlerId>>,
        /// Shift and Ctrl (no other modifier) as the last pointer or key
        /// event of the view said: Shift for the pointer shape, both for
        /// links. Empty after the view lost the keyboard focus (Ctrl) and
        /// until the first event.
        pub(super) mods: Cell<super::SeenMods>,
        /// The pointer is over the view (between the enter and the leave
        /// of the pointer).
        pub(super) inside: Cell<bool>,
        /// The link shown under the pointer while the link modifiers are
        /// held (ADR 0019, addendum "GUI (M5 feature 3b)").
        pub(super) hover: RefCell<Option<super::link::Hover>>,
        /// The link modifiers are held and the pointer is over the view:
        /// output schedules a new hit test.
        pub(super) hover_active: Cell<bool>,
        /// The cell of the last hit test of the hover.
        pub(super) hover_cell: Cell<Option<(i64, i64)>>,
        /// The tick callback that runs the next hit test after output.
        pub(super) hover_tick: RefCell<Option<gtk::TickCallbackId>>,
        /// A query of the tooltip waits for the main loop.
        pub(super) tooltip_query: Cell<bool>,
        /// The link menu, created at the first right click on a link.
        pub(super) menu: RefCell<Option<gtk::PopoverMenu>>,
        /// The target of the press that opened the link menu.
        pub(super) menu_target: RefCell<Option<String>>,
        /// The actions of the link menu.
        pub(super) actions: OnceCell<gio::SimpleActionGroup>,
        /// The pointer shape that the view has set (a CSS cursor name;
        /// empty before the first update).
        pub(super) shape: Cell<&'static str>,
        /// The last pointer position in view coordinates (for the wheel
        /// reports of the automation interface, the release of
        /// [`super::TerminalView::cancel_buttons`], and the ticks of the
        /// selection autoscroll).
        pub(super) pointer: Cell<Option<(f64, f64)>>,
        /// The handler of the scale changes of the surface.
        pub(super) surface_scale: RefCell<Option<glib::SignalHandlerId>>,
        /// The start of the clock that times the clicks of the selection
        /// gesture (set at the first press).
        pub(super) epoch: OnceCell<Instant>,
        /// The timer of the selection autoscroll, while it runs.
        pub(super) autoscroll: RefCell<Option<glib::SourceId>>,
        /// Draw times for the automation interface's `FrameStats`.
        pub(super) frames: Cell<super::FrameStats>,
        /// The timeout that redraws for the next frame of an image
        /// animation, and its time; only while the view is mapped.
        pub(super) animation: RefCell<Option<(glib::SourceId, Instant)>>,
        /// Counts this view in `live::VIEWS` (set at construction).
        pub(super) live: OnceCell<crate::live::Token>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TerminalView {
        const NAME: &'static str = "SatTerminalView";
        type Type = super::TerminalView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TerminalView {
        fn constructed(&self) {
            self.parent_constructed();
            let _ = self.live.set(crate::live::Token::new(&crate::live::VIEWS));
            let obj = self.obj();
            obj.set_focusable(true);
            obj.set_hexpand(true);
            obj.set_vexpand(true);
            obj.set_overflow(gtk::Overflow::Hidden);
            obj.setup_input();
            obj.connect_scale_factor_notify(|view| {
                view.queue_resize();
                view.queue_draw();
            });
        }

        fn dispose(&self) {
            // The link menu is a child of the view.
            if let Some(menu) = self.menu.take() {
                menu.unparent();
            }
            // The animation timeout goes with the view (ADR 0014,
            // "Lifetimes").
            self.obj().stop_animation();
        }
    }

    impl WidgetImpl for TerminalView {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let obj = self.obj();
            if self.terminal.get().is_none() {
                return (0, 0, -1, -1);
            }
            let Ok(mut renderer) = self.renderer.try_borrow_mut() else {
                return (0, 0, -1, -1);
            };
            let metrics = renderer.metrics(&obj.pango_context(), &self.font(), obj.scale());
            let (w, h) = metrics.grid_size(DEFAULT_GRID.0, DEFAULT_GRID.1);
            let (one_w, one_h) = metrics.grid_size(1, 1);
            match orientation {
                gtk::Orientation::Horizontal => (one_w, w.max(one_w), -1, -1),
                _ => (one_h, h.max(one_h), -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            self.obj().fit_grid(width, height);
            // A widget with a popover child presents it at each allocation.
            if let Some(menu) = self.menu.borrow().as_ref() {
                menu.present();
            }
        }

        fn realize(&self) {
            self.parent_realize();
            let obj = self.obj();
            // The input method holds a reference to its client widget:
            // set while realized only, so that a removed view is not kept
            // alive by its own input method (ADR 0014 addendum
            // "Lifetimes").
            self.im.set_client_widget(Some(&*obj));
            // A fractional scale can change without a scale factor change.
            if let Some(surface) = obj.native().and_then(|n| n.surface()) {
                let weak = obj.downgrade();
                let id = surface.connect_scale_notify(move |_| {
                    if let Some(view) = weak.upgrade() {
                        view.queue_resize();
                        view.queue_draw();
                    }
                });
                self.surface_scale.replace(Some(id));
            }
            obj.watch_window_active();
        }

        fn unmap(&self) {
            let obj = self.obj();
            // GTK's grab ends: a reported button gets its release now.
            obj.cancel_buttons();
            // The pointer is not over a hidden view: no link shows.
            self.inside.set(false);
            obj.refresh_hover(false);
            // A hidden view keeps no image textures and plays no
            // animation (works items 7 and 8); the next draw after the
            // map builds what it needs.
            obj.stop_animation();
            if let Ok(mut renderer) = self.renderer.try_borrow_mut() {
                renderer.release_images();
            }
            self.parent_unmap();
        }

        fn unrealize(&self) {
            self.im.set_client_widget(gtk::Widget::NONE);
            if let Some(id) = self.window_active.take()
                && let Some(window) = self.obj().root().and_downcast::<gtk::Window>()
            {
                window.disconnect(id);
            }
            if let Some(id) = self.surface_scale.take()
                && let Some(surface) = self.obj().native().and_then(|n| n.surface())
            {
                surface.disconnect(id);
            }
            self.parent_unrealize();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let start = Instant::now();
            let obj = self.obj();
            let (width, height) = (obj.width() as f32, obj.height() as f32);
            let Some(terminal) = self.terminal.get() else {
                return;
            };
            self.frames.set(self.frames.get().record(start));
            let Ok(mut renderer) = self.renderer.try_borrow_mut() else {
                return;
            };
            let pango = obj.pango_context();
            let preedit = self.preedit.borrow();
            let font = self.font();
            let hover = self.hover.borrow();
            let params = DrawParams {
                pango: &pango,
                font: &font,
                scale: obj.scale(),
                focused: obj.has_focus(),
                width,
                height,
                preedit: &preedit,
                link: hover.as_ref().map_or(&[], |h| h.link.spans.as_slice()),
                now: start,
            };
            let drawn = terminal.with_screen(|screen| renderer.draw(screen, snapshot, &params));
            let Some(next_animation) = drawn else {
                log::debug!("terminal busy; frame skipped");
                // Try again shortly: the skipped draw may have been the
                // one that the animation timer asked for, and that timer
                // is gone now. A draw with nothing playing arms no timer.
                if obj.is_mapped() {
                    obj.schedule_animation(Some(start), start);
                }
                return;
            };
            if obj.is_mapped() {
                obj.schedule_animation(next_animation, start);
            } else {
                // A screenshot of a hidden view: it keeps nothing.
                renderer.release_images();
            }
            let stats = renderer.stats();
            log::trace!(
                "snapshot: {} rows built, {} reused, {:.0} us",
                stats.built,
                stats.reused,
                start.elapsed().as_secs_f64() * 1e6
            );
        }
    }

    impl TerminalView {
        /// The configured size in points.
        pub(super) fn base_size_pt(&self) -> f32 {
            let base = self.font.get_or_init(font::terminal_font);
            base.size() as f32 / pango::SCALE as f32
        }

        /// The size in points that the view uses now.
        pub(super) fn size_pt(&self) -> f32 {
            self.size_pt.get().unwrap_or_else(|| self.base_size_pt())
        }

        /// The font at the current size.
        pub(super) fn font(&self) -> pango::FontDescription {
            let mut font = self.font.get_or_init(font::terminal_font).clone();
            if let Some(size) = self.size_pt.get() {
                font.set_size((size * pango::SCALE as f32).round() as i32);
            }
            font
        }
    }
}

/// Counts the draws of a view and the longest gap between two of them
/// (the automation interface's `FrameStats`). One timestamp per draw; no
/// frame is requested for it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FrameStats {
    /// The draws since the reset.
    frames: u64,
    /// The time of the last draw, or of the reset.
    last: Instant,
    /// The longest gap so far; the first gap starts at the reset.
    longest: Duration,
}

impl FrameStats {
    /// Stats that count from `now`.
    pub(crate) fn reset(now: Instant) -> Self {
        Self {
            frames: 0,
            last: now,
            longest: Duration::ZERO,
        }
    }

    /// The stats after a draw at `now`.
    fn record(self, now: Instant) -> Self {
        Self {
            frames: self.frames.saturating_add(1),
            last: now,
            longest: self.longest.max(now.saturating_duration_since(self.last)),
        }
    }
}

impl Default for FrameStats {
    fn default() -> Self {
        Self::reset(Instant::now())
    }
}

/// The shortest delay of the redraw for the next animation frame (ADR
/// 0021, addendum "GUI"): a program cannot make sat redraw more often than
/// about 120 times a second (the frame clock limits it further).
const MIN_ANIMATION_DELAY: Duration = Duration::from_millis(8);

/// The natural size of the view in columns and rows: what the window asks
/// for at first, before the user resizes it.
pub(crate) const DEFAULT_GRID: (u16, u16) = (100, 30);

/// The cell metrics of the configured font, measured with the Pango
/// context and the scale of `widget`: what a new view in its place uses.
fn configured_metrics(widget: &gtk::Widget) -> CellMetrics {
    crate::render::Renderer::default().metrics(
        &widget.pango_context(),
        &font::terminal_font(),
        widget_scale(widget),
    )
}

/// The natural size of a view in logical pixels ([`DEFAULT_GRID`] cells
/// of the configured font), measured in `widget`. The window's default
/// size uses it before any view exists.
pub(crate) fn natural_size(widget: &impl IsA<gtk::Widget>) -> (i32, i32) {
    configured_metrics(widget.as_ref()).grid_size(DEFAULT_GRID.0, DEFAULT_GRID.1)
}

/// The size of a new terminal that will fill `pane` (the pane has its
/// size already): the grid that fits and the cell size in device pixels,
/// as the view will compute them at its first allocation. With it the
/// shell starts at its final size and gets no SIGWINCH right after the
/// start. `None` before the pane has a size.
pub(crate) fn grid_for(pane: &impl IsA<gtk::Widget>) -> Option<StartSize> {
    let pane = pane.as_ref();
    let (width, height) = (pane.width(), pane.height());
    if width <= 0 || height <= 0 {
        return None;
    }
    let metrics = configured_metrics(pane);
    let (cols, rows) = metrics.cells_in(width, height);
    Some(StartSize {
        cols,
        rows,
        cell_px: (metrics.width, metrics.height),
    })
}

/// Device pixels per logical pixel of `widget`: its surface's (possibly
/// fractional) scale, else the integer scale factor.
fn widget_scale(widget: &gtk::Widget) -> f64 {
    widget
        .native()
        .and_then(|n| n.surface())
        .map(|s| s.scale())
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or_else(|| f64::from(widget.scale_factor().max(1)))
}

glib::wrapper! {
    /// The widget that shows one terminal.
    pub(crate) struct TerminalView(ObjectSubclass<imp::TerminalView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TerminalView {
    /// Creates the view of `terminal` and connects its redraw.
    pub(crate) fn new(terminal: &Terminal) -> Self {
        let view: Self = glib::Object::new();
        let _ = view.imp().terminal.set(terminal.clone());
        let weak = view.downgrade();
        terminal.set_redraw(move || {
            if let Some(view) = weak.upgrade() {
                view.screen_changed();
            }
        });
        let weak = view.downgrade();
        terminal.set_mouse_changed(move || {
            if let Some(view) = weak.upgrade() {
                // Whether links show depends on it too; this also updates
                // the pointer shape.
                view.refresh_hover(false);
            }
        });
        view.update_pointer_shape();
        view
    }

    /// The terminal that the view shows.
    pub(crate) fn terminal(&self) -> Option<&Terminal> {
        self.imp().terminal.get()
    }

    /// Sizes the terminal to the grid that fits into `width` x `height`
    /// logical pixels. Does nothing when the size is zero or the grid is
    /// already right.
    fn fit_grid(&self, width: i32, height: i32) {
        let imp = self.imp();
        let Some(terminal) = imp.terminal.get() else {
            return;
        };
        if width <= 0 || height <= 0 {
            return;
        }
        let Some(metrics) = self.metrics() else {
            return;
        };
        let grid = metrics.cells_in(width, height);
        if grid == terminal.size() && terminal.cell_px() == (metrics.width, metrics.height) {
            return;
        }
        log::debug!(
            "resize to {}x{} cells ({width}x{height} px at scale {})",
            grid.0,
            grid.1,
            metrics.scale
        );
        if let Err(e) = terminal.resize(grid.0, grid.1, (metrics.width, metrics.height)) {
            log::warn!("cannot resize the terminal: {e}");
        }
        self.screen_changed();
    }

    /// The cell metrics for the current font and scale, `None` while the
    /// renderer is in use.
    fn metrics(&self) -> Option<CellMetrics> {
        let imp = self.imp();
        let mut renderer = imp.renderer.try_borrow_mut().ok()?;
        Some(renderer.metrics(&self.pango_context(), &imp.font(), self.scale()))
    }

    /// The grid size in columns and rows. For the automation interface.
    pub(crate) fn grid_size(&self) -> Option<(u16, u16)> {
        self.terminal().map(Terminal::size)
    }

    /// The cell size and the widget size, all in device pixels: `(cell
    /// width, cell height, widget width, widget height)`. For the
    /// automation interface.
    pub(crate) fn geometry(&self) -> Option<(u32, u32, u32, u32)> {
        let m = self.metrics()?;
        // Rounded down, as in `CellMetrics::cells_in`.
        let px = |logical: i32| (f64::from(logical.max(0)) * m.scale).floor() as u32;
        Some((m.width, m.height, px(self.width()), px(self.height())))
    }

    /// Connects the focus, pointer, scroll and key controllers and the input
    /// method.
    fn setup_input(&self) {
        self.imp().im.set_input_purpose(gtk::InputPurpose::Terminal);
        self.setup_focus();
        self.setup_pointer();
        self.setup_links();
        self.setup_scroll();
        self.setup_keys();
    }

    /// Connects the focus controller.
    fn setup_focus(&self) {
        let focus = gtk::EventControllerFocus::new();
        let weak = self.downgrade();
        focus.connect_enter(move |_| {
            if let Some(view) = weak.upgrade() {
                view.focus_changed(true);
            }
        });
        let weak = self.downgrade();
        focus.connect_leave(move |_| {
            if let Some(view) = weak.upgrade() {
                view.focus_changed(false);
            }
        });
        self.add_controller(focus);
    }

    /// Connects the scroll controller.
    fn setup_scroll(&self) {
        // Both axes: horizontal scrolling goes to programs that have the
        // mouse (sat's own scrolling uses only the vertical one).
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let weak = self.downgrade();
        scroll.connect_scroll(move |controller, dx, dy| {
            let Some(view) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // A wheel reports steps; a touchpad reports its own unit, in
            // pixels of the surface, when GDK knows it.
            // Without a program that has the mouse, only the vertical axis
            // is sat's: a horizontal scroll goes on, as it did before
            // mouse reporting.
            let has_mouse = view.terminal().is_some_and(Terminal::program_has_mouse);
            if !has_mouse && dy == 0.0 {
                return glib::Propagation::Proceed;
            }
            let amount = match controller.unit() {
                gdk::ScrollUnit::Surface => view.pixels_to_rows(dx, dy),
                _ => ScrollAmount::Steps { dx, dy },
            };
            let point = controller
                .current_event()
                .and_then(|event| view.event_point(&event));
            let mods = input::mods_from_gdk(controller.current_event_state());
            view.on_scroll(amount, point, mods);
            glib::Propagation::Stop
        });
        self.add_controller(scroll);
    }

    /// Connects the key controller and the input method.
    fn setup_keys(&self) {
        let im = &self.imp().im;
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(im));
        let weak = self.downgrade();
        keys.connect_key_pressed(move |controller, keyval, keycode, state| {
            let Some(view) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            view.on_key(keyval, keycode, state, key_group(controller), false)
        });
        let weak = self.downgrade();
        keys.connect_key_released(move |controller, keyval, keycode, state| {
            if let Some(view) = weak.upgrade() {
                view.on_key(keyval, keycode, state, key_group(controller), true);
            }
        });
        self.add_controller(keys);

        let weak = self.downgrade();
        im.connect_commit(move |_, text| {
            if let Some(view) = weak.upgrade()
                && let Err(e) = view.send_input(&Input::Text(text.to_owned()))
            {
                log::warn!("cannot send input: {e}");
            }
        });
        let weak = self.downgrade();
        im.connect_preedit_changed(move |im| {
            if let Some(view) = weak.upgrade() {
                let (text, _, _) = im.preedit_string();
                view.imp().preedit.replace(text.to_string());
                view.queue_draw();
            }
        });
    }

    /// The keyboard focus entered or left the view.
    fn focus_changed(&self, gained: bool) {
        let imp = self.imp();
        if gained {
            imp.im.focus_in();
        } else {
            imp.im.focus_out();
            imp.down.borrow_mut().clear();
            if !imp.preedit.borrow().is_empty() {
                imp.im.reset();
                imp.preedit.borrow_mut().clear();
            }
            // The release of Ctrl goes elsewhere now; the next pointer
            // event says whether it is still held.
            imp.mods.set(SeenMods(imp.mods.get().0 - Mods::CTRL));
            self.refresh_hover(false);
        }
        if let Some(terminal) = self.terminal()
            && let Err(e) = terminal.send_focus(gained)
        {
            log::warn!("cannot report the focus change: {e}");
        }
        self.queue_draw();
    }

    /// Handles a key press or release that the input method did not take.
    /// Every key is for the terminal, so the event stops here, unless a
    /// reserved shortcut ([`input::intercept`]) took it.
    fn on_key(
        &self,
        keyval: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
        group: i32,
        released: bool,
    ) -> glib::Propagation {
        if !released
            && let Some(shortcut) = input::intercept(keyval, state)
            && self.run_shortcut(shortcut)
        {
            return glib::Propagation::Stop;
        }
        let action = {
            let mut down = self.imp().down.borrow_mut();
            if released {
                if !down.remove(&keycode) {
                    // The press went to the input method, or to a shortcut.
                    return glib::Propagation::Stop;
                }
                Action::Release
            } else if down.insert(keycode) {
                Action::Press
            } else {
                Action::Repeat
            }
        };
        let event = input::key_event(&self.display(), keyval, keycode, state, group, action);
        if let Err(e) = self.send_input(&Input::Key(event)) {
            log::warn!("cannot send input: {e}");
        }
        glib::Propagation::Stop
    }

    /// Sends input to the shell; logs a failure.
    fn send_input(&self, input: &Input) -> anyhow::Result<()> {
        let terminal = self
            .terminal()
            .ok_or_else(|| anyhow!("the view has no terminal"))?;
        if terminal.has_ended() {
            return Err(anyhow!("the shell has ended"));
        }
        match input {
            Input::Key(event) => terminal.send_key(event)?,
            Input::Text(text) => terminal.send_text(text)?,
            Input::Shortcut { shortcut, fallback } => {
                if !self.run_shortcut(*shortcut) {
                    for input in fallback {
                        self.send_input(input)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Runs a shortcut that sat takes. Returns false when it does not
    /// apply, so that the key goes to the program.
    fn run_shortcut(&self, shortcut: Shortcut) -> bool {
        let Some(terminal) = self.terminal() else {
            return false;
        };
        match shortcut {
            Shortcut::ScrollPages(pages) => {
                let (alternate, _) = terminal.wheel_modes();
                if alternate {
                    return false;
                }
                terminal.scroll_pages(pages);
                true
            }
            Shortcut::Copy => {
                self.copy_selection();
                true
            }
            Shortcut::Paste => {
                self.paste_from(Kind::Clipboard);
                true
            }
            Shortcut::FontSize(change) => {
                self.change_font_size(change);
                true
            }
            Shortcut::App(app) => {
                // The window runs it (`App` registers the actions). The
                // key is taken even if no window has the action.
                let name = format!("win.{}", app.action_name());
                if self.activate_action(&name, None).is_err() {
                    log::warn!("no window action {name}");
                }
                true
            }
        }
    }

    /// Applies a font size shortcut to this view. The next layout pass
    /// measures the new cells ([`CellMetrics`]), empties the row cache and
    /// resizes the grid to the view's size; the window size stays.
    fn change_font_size(&self, change: FontSizeChange) {
        let imp = self.imp();
        let size = font::next_size(imp.size_pt(), change, imp.base_size_pt());
        if (size - imp.size_pt()).abs() < f32::EPSILON {
            return;
        }
        log::debug!("font size {size} pt");
        imp.size_pt.set(Some(size));
        self.queue_resize();
        self.queue_draw();
    }

    /// The number of draws and the longest gap between two draws (in
    /// microseconds) since the last reset or the start; with `reset`, the
    /// counting starts again. For the automation interface.
    pub(crate) fn frame_stats(&self, reset: bool) -> (u64, u64) {
        let imp = self.imp();
        let stats = imp.frames.get();
        if reset {
            imp.frames.set(FrameStats::reset(Instant::now()));
        }
        let micros = u64::try_from(stats.longest.as_micros()).unwrap_or(u64::MAX);
        (stats.frames, micros)
    }

    /// Keeps one timeout that redraws at `next` (the next frame of an image
    /// animation, from the draw at `now`), not sooner than
    /// [`MIN_ANIMATION_DELAY`]; `None` removes it. An earlier timeout
    /// stays: its redraw arms the next one.
    fn schedule_animation(&self, next: Option<Instant>, now: Instant) {
        let Some(next) = next else {
            self.stop_animation();
            return;
        };
        let at = next.max(now + MIN_ANIMATION_DELAY);
        let slot = &self.imp().animation;
        if slot
            .borrow()
            .as_ref()
            .is_some_and(|(_, armed)| *armed <= at)
        {
            return;
        }
        self.stop_animation();
        let weak = self.downgrade();
        let id = glib::timeout_add_local_once(at.saturating_duration_since(now), move || {
            if let Some(view) = weak.upgrade() {
                // GLib removes a once-source itself after the callback.
                view.imp().animation.replace(None);
                view.queue_draw();
            }
        });
        slot.replace(Some((id, at)));
    }

    /// Removes the animation timeout, if there is one.
    fn stop_animation(&self) {
        if let Some((id, _)) = self.imp().animation.take() {
            id.remove();
        }
    }

    /// The images of the last drawn frame, the number of image textures
    /// that the view keeps, and whether the animation timeout runs. For
    /// the automation interface.
    pub(crate) fn image_info(&self) -> Option<(Vec<DrawnImage>, usize, bool)> {
        let imp = self.imp();
        let renderer = imp.renderer.try_borrow().ok()?;
        Some((
            renderer.drawn_images().to_vec(),
            renderer.texture_count(),
            imp.animation.borrow().is_some(),
        ))
    }

    /// The font size in points. For the automation interface.
    pub(crate) fn font_size(&self) -> f64 {
        f64::from(self.imp().size_pt())
    }

    /// Converts a scroll delta in surface pixels to rows (cell heights,
    /// on both axes).
    fn pixels_to_rows(&self, dx: f64, dy: f64) -> ScrollAmount {
        let Some(metrics) = self.metrics() else {
            return ScrollAmount::Rows { dx: 0.0, dy: 0.0 };
        };
        // The cell height is in device pixels, the delta in logical ones.
        let row_px = f64::from(metrics.height.max(1)) / metrics.scale.max(1.0);
        ScrollAmount::Rows {
            dx: dx / row_px,
            dy: dy / row_px,
        }
    }

    /// Handles a scroll at `point` (view coordinates; `None`: the last
    /// known pointer position) with the modifiers `mods`. The controller
    /// and the automation method `Scroll` both call this.
    ///
    /// A program that has the mouse gets wheel reports: one per notch, one
    /// per cell height of touchpad movement (the remainder carries over),
    /// both axes, and the selection is cleared. Otherwise the vertical
    /// axis scrolls the scrollback or sends arrow keys ([`scroll_target`]),
    /// [`ROWS_PER_WHEEL_STEP`] rows per notch.
    pub(crate) fn on_scroll(&self, amount: ScrollAmount, point: Option<(f64, f64)>, mods: Mods) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        self.other_input();
        if point.is_some() {
            self.imp().pointer.set(point);
        }
        let (alternate, alternate_scroll) = terminal.wheel_modes();
        let target = scroll_target(terminal.program_has_mouse(), alternate, alternate_scroll);
        // A change of target (the program switched tracking on or off)
        // drops the remainders of the old one.
        let reporting = target == ScrollTarget::Report;
        if self.imp().wheel_reporting.replace(reporting) != reporting {
            self.imp().wheel_rows.set(0.0);
            self.imp().wheel_steps.set((0.0, 0.0));
        }
        if reporting {
            self.report_wheel(amount, mods);
            return;
        }
        let wheel_rows = &self.imp().wheel_rows;
        let mut pending = wheel_rows.get();
        let rows = take_rows(&mut pending, amount.rows_y(ROWS_PER_WHEEL_STEP));
        wheel_rows.set(pending);
        if rows == 0 {
            return;
        }
        match target {
            ScrollTarget::Scrollback => terminal.scroll_rows(rows),
            ScrollTarget::ArrowKeys => {
                let key = if rows < 0 {
                    Key::ArrowUp
                } else {
                    Key::ArrowDown
                };
                let count = rows.unsigned_abs().min(MAX_WHEEL_KEYS);
                for _ in 0..count {
                    for action in [Action::Press, Action::Release] {
                        let mut event = KeyEvent::press(key);
                        event.action = action;
                        if let Err(e) = self.send_input(&Input::Key(event)) {
                            log::warn!("cannot send input: {e}");
                            return;
                        }
                    }
                }
            }
            ScrollTarget::Report | ScrollTarget::Nothing => {}
        }
    }

    /// Sends the whole wheel steps of `amount` (plus the remainders of
    /// earlier scrolls) to the program as wheel presses at the last
    /// pointer position, vertical first, at most [`MAX_WHEEL_KEYS`] per
    /// axis. Clears the selection when a step goes out.
    fn report_wheel(&self, amount: ScrollAmount, mods: Mods) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        let imp = self.imp();
        let (dx, dy) = amount.report_steps();
        let (mut pending_x, mut pending_y) = imp.wheel_steps.get();
        let x = take_rows(&mut pending_x, dx);
        let y = take_rows(&mut pending_y, dy);
        imp.wheel_steps.set((pending_x, pending_y));
        if x == 0 && y == 0 {
            return;
        }
        terminal.clear_selection();
        let point = imp.pointer.get().unwrap_or_default();
        let buttons = route::wheel_buttons(y, false, MAX_WHEEL_KEYS).chain(route::wheel_buttons(
            x,
            true,
            MAX_WHEEL_KEYS,
        ));
        for button in buttons {
            // A wheel step is a press without a release (ADR 0018).
            self.report(MouseAction::Press, Some(button), point, mods, true);
        }
    }

    /// The position of the viewport in the scrollback. For the
    /// automation interface.
    pub(crate) fn scroll_position(&self) -> Option<ScrollPosition> {
        self.terminal()?.scroll_position()
    }

    /// Sends GTK accelerators ("<Control>c", "Up", "ccaron") as key presses
    /// and releases, through the same mapping and encoder as the keyboard
    /// (but not through the input method). Nothing is sent when one of
    /// them is invalid. For the automation interface.
    pub(crate) fn send_accelerators(&self, accelerators: &[String]) -> anyhow::Result<()> {
        let display = self.display();
        let mut inputs = Vec::new();
        for accelerator in accelerators {
            inputs.extend(input::from_accelerator(&display, accelerator)?);
        }
        for input in &inputs {
            self.send_input(input)?;
        }
        Ok(())
    }

    /// Gives the keyboard focus to the view, or takes it away (to the
    /// next focusable widget of the window, or none). For the automation
    /// interface.
    pub(crate) fn set_focused(&self, focused: bool) -> anyhow::Result<()> {
        if focused {
            if !self.grab_focus() {
                return Err(anyhow!("the view cannot take the focus"));
            }
            return Ok(());
        }
        let root = self
            .root()
            .ok_or_else(|| anyhow!("the view has no window"))?;
        root.set_focus(gtk::Widget::NONE);
        Ok(())
    }

    /// Device pixels per logical pixel: the surface's (possibly
    /// fractional) scale, else the integer scale factor.
    fn scale(&self) -> f64 {
        widget_scale(self.upcast_ref())
    }

    /// Renders the view at device resolution and saves it as a PNG file.
    /// Draws the view directly (not through a `WidgetPaintable`), so that
    /// the result does not depend on whether the window was mapped yet.
    pub(crate) fn screenshot(&self, path: &Path) -> anyhow::Result<()> {
        let (width, height) = (self.width(), self.height());
        if width <= 0 || height <= 0 {
            return Err(anyhow!("the terminal has no size yet"));
        }
        let renderer = self
            .native()
            .and_then(|n| n.renderer())
            .ok_or_else(|| anyhow!("the window has no renderer"))?;
        let scale = self.scale();
        let snapshot = gtk::Snapshot::new();
        snapshot.scale(scale as f32, scale as f32);
        self.imp().snapshot(&snapshot);
        let node = snapshot
            .to_node()
            .ok_or_else(|| anyhow!("the terminal drew nothing"))?;
        let viewport = graphene::Rect::new(
            0.0,
            0.0,
            (f64::from(width) * scale).round() as f32,
            (f64::from(height) * scale).round() as f32,
        );
        let texture = renderer.render_texture(&node, Some(&viewport));
        texture
            .save_to_png(path)
            .with_context(|| format!("cannot write {}", path.display()))?;
        Ok(())
    }
}

/// The keyboard layout group of the key event that the controller is
/// handling (0 when unknown).
fn key_group(controller: &gtk::EventControllerKey) -> i32 {
    controller
        .current_event()
        .and_then(|e| e.downcast::<gdk::KeyEvent>().ok())
        .and_then(|e| i32::try_from(e.layout()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_accumulate_and_reverse() {
        let mut pending = 0.0;
        assert_eq!(take_rows(&mut pending, 0.9), 0);
        assert_eq!(take_rows(&mut pending, 0.9), 1);
        assert_eq!(take_rows(&mut pending, 3.0), 3);
        assert_eq!(take_rows(&mut pending, -2.0), -2);
        assert_eq!(take_rows(&mut pending, -0.4), 0);
        assert_eq!(take_rows(&mut pending, -0.7), -1);
    }

    #[test]
    fn rows_ignore_hostile_deltas() {
        let mut pending = 0.0;
        for delta in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(take_rows(&mut pending, delta), 0);
        }
        assert_eq!(pending, 0.0);
        // A huge but finite delta saturates instead of wrapping.
        assert_eq!(take_rows(&mut pending, 1e300), isize::MAX);
        assert_eq!(take_rows(&mut 0.0, -1e300), isize::MIN);
    }

    #[test]
    fn the_wheel_goes_where_the_screen_says() {
        assert_eq!(scroll_target(false, false, true), ScrollTarget::Scrollback);
        assert_eq!(scroll_target(false, false, false), ScrollTarget::Scrollback);
        assert_eq!(scroll_target(false, true, true), ScrollTarget::ArrowKeys);
        assert_eq!(scroll_target(false, true, false), ScrollTarget::Nothing);
    }

    #[test]
    fn the_wheel_goes_to_a_program_that_has_the_mouse() {
        for (alternate, alternate_scroll) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            assert_eq!(
                scroll_target(true, alternate, alternate_scroll),
                ScrollTarget::Report
            );
        }
    }
}
