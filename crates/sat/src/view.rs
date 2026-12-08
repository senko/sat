//! `TerminalView`: the GTK widget that shows the screen of one
//! [`Terminal`] (ADR 0006).
//!
//! The widget asks for the size of the terminal grid, draws the grid at the
//! top left and fills the rest with the background color. It redraws when
//! the terminal reports a changed screen, when the focus changes (hollow
//! cursor without focus), and when the scale changes. Drawing is in
//! [`crate::render`]. Input and resizing come with later M1 features.

use std::path::Path;

use anyhow::{Context as _, anyhow};
use gtk::{glib, graphene, prelude::*, subclass::prelude::*};

use crate::terminal::Terminal;

mod imp {
    use std::{
        cell::{OnceCell, RefCell},
        time::Instant,
    };

    use gtk::{glib, pango, prelude::*, subclass::prelude::*};

    use crate::{
        font,
        render::{DrawParams, Renderer},
        terminal::Terminal,
    };

    #[derive(Default)]
    pub(crate) struct TerminalView {
        pub(super) terminal: OnceCell<Terminal>,
        pub(super) renderer: RefCell<Renderer>,
        pub(super) font: OnceCell<pango::FontDescription>,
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
            let focus = gtk::EventControllerFocus::new();
            let weak = obj.downgrade();
            focus.connect_enter(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.queue_draw();
                }
            });
            let weak = obj.downgrade();
            focus.connect_leave(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.queue_draw();
                }
            });
            obj.add_controller(focus);
            obj.connect_scale_factor_notify(|view| {
                view.queue_resize();
                view.queue_draw();
            });
        }
    }

    impl WidgetImpl for TerminalView {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let obj = self.obj();
            let Some(terminal) = self.terminal.get() else {
                return (0, 0, -1, -1);
            };
            let Ok(mut renderer) = self.renderer.try_borrow_mut() else {
                return (0, 0, -1, -1);
            };
            let metrics = renderer.metrics(&obj.pango_context(), self.font(), obj.scale());
            let (cols, rows) = terminal.size();
            let (w, h) = metrics.grid_size(cols, rows);
            let (one_w, one_h) = metrics.grid_size(1, 1);
            match orientation {
                gtk::Orientation::Horizontal => (one_w, w.max(one_w), -1, -1),
                _ => (one_h, h.max(one_h), -1, -1),
            }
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
            let params = DrawParams {
                pango: &pango,
                font: self.font(),
                scale: obj.scale(),
                focused: obj.has_focus(),
                width,
                height,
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
