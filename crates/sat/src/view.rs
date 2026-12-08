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

use std::path::Path;

use anyhow::{Context as _, anyhow};
use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};

use crate::{
    input::{self, Input},
    render::CellMetrics,
    terminal::Terminal,
};
use sat_term::Action;

mod imp {
    use std::{
        cell::{OnceCell, RefCell},
        collections::HashSet,
        time::Instant,
    };

    use gtk::{glib, pango, prelude::*, subclass::prelude::*};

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
        pub(super) font: OnceCell<pango::FontDescription>,
        /// The input method of the keyboard.
        pub(super) im: gtk::IMMulticontext,
        /// The text that the input method is composing.
        pub(super) preedit: RefCell<String>,
        /// Hardware keycodes whose press was sent and not yet released
        /// (a second press of one of them is an auto-repeat).
        pub(super) down: RefCell<HashSet<u32>>,
        /// The handler of the scale changes of the surface.
        pub(super) surface_scale: RefCell<Option<glib::SignalHandlerId>>,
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
            let metrics = renderer.metrics(&obj.pango_context(), self.font(), obj.scale());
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
        }

        fn realize(&self) {
            self.parent_realize();
            // A fractional scale can change without a scale factor change.
            let obj = self.obj();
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
        }

        fn unrealize(&self) {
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
            let Ok(mut renderer) = self.renderer.try_borrow_mut() else {
                return;
            };
            let pango = obj.pango_context();
            let preedit = self.preedit.borrow();
            let params = DrawParams {
                pango: &pango,
                font: self.font(),
                scale: obj.scale(),
                focused: obj.has_focus(),
                width,
                height,
                preedit: &preedit,
            };
            let drawn = terminal.with_screen(|screen| renderer.draw(screen, snapshot, &params));
            if drawn.is_none() {
                log::debug!("terminal busy; frame skipped");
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
        pub(super) fn font(&self) -> &pango::FontDescription {
            self.font.get_or_init(font::terminal_font)
        }
    }
}

/// The natural size of the view in columns and rows: what the window asks
/// for at first, before the user resizes it.
pub(crate) const DEFAULT_GRID: (u16, u16) = (100, 30);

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
                view.queue_draw();
            }
        });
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
        self.queue_draw();
    }

    /// The cell metrics for the current font and scale, `None` while the
    /// renderer is in use.
    fn metrics(&self) -> Option<CellMetrics> {
        let imp = self.imp();
        let mut renderer = imp.renderer.try_borrow_mut().ok()?;
        Some(renderer.metrics(&self.pango_context(), imp.font(), self.scale()))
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

    /// Connects the focus, click and key controllers and the input method.
    fn setup_input(&self) {
        let imp = self.imp();
        let im = &imp.im;
        im.set_client_widget(Some(self));
        im.set_input_purpose(gtk::InputPurpose::Terminal);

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

        let click = gtk::GestureClick::new();
        let weak = self.downgrade();
        click.connect_pressed(move |_, _, _, _| {
            if let Some(view) = weak.upgrade() {
                view.grab_focus();
            }
        });
        self.add_controller(click);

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
        if !released && input::intercept(keyval, state) {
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
    pub(crate) fn send_input(&self, input: &Input) -> anyhow::Result<()> {
        let terminal = self
            .terminal()
            .ok_or_else(|| anyhow!("the view has no terminal"))?;
        if terminal.has_ended() {
            return Err(anyhow!("the shell has ended"));
        }
        match input {
            Input::Key(event) => terminal.send_key(event)?,
            Input::Text(text) => terminal.send_text(text)?,
        }
        Ok(())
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
        self.native()
            .and_then(|n| n.surface())
            .map(|s| s.scale())
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or_else(|| f64::from(self.scale_factor().max(1)))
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
