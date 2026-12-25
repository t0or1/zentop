use super::WindowState;
use crate::{
    trace::{self, CAPACITY},
    util::{AppContext, ui},
};
use gtk::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Instant,
};

type Samples = Rc<RefCell<VecDeque<(Instant, [f64; 2])>>>;

pub(super) struct Compact {
    header: gtk::Box,
    panel: gtk::Box,
    pin: gtk::ToggleButton,
    cpu: gtk::Label,
    ram: gtk::Label,
    samples: Samples,
    normal: Cell<Option<((i32, i32), bool)>>,
    size: Cell<(i32, i32)>,
}

impl Compact {
    pub fn new(
        ctx: &AppContext,
        root: &gtk::Box,
        header: gtk::Box,
        restore: impl Fn() + 'static,
    ) -> Self {
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 6);
        panel.style_context().add_class("zt-toolbar");
        ui::margins(&panel, 6, 6, 6, 6);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bar.pack_start(&super::credits::logo(), true, true, 0);
        let pin = gtk::ToggleButton::with_label("PIN");
        pin.style_context().add_class("zt-icon-btn");
        pin.set_tooltip_text(Some(
            "Keep above other windows if supported by your desktop",
        ));
        let win = ctx.window().unwrap().downgrade();
        pin.connect_toggled(move |b| {
            if let Some(w) = win.upgrade() {
                w.set_keep_above(b.is_active())
            }
        });
        let full = gtk::Button::with_label("RESTORE");
        full.style_context().add_class("tree-toggle");
        full.connect_clicked(move |_| restore());
        bar.pack_start(&pin, false, false, 0);
        bar.pack_start(&full, false, false, 0);
        panel.pack_start(&bar, false, false, 0);
        let samples: Samples = Rc::default();
        let metric = |name, role, index: usize| {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let key = ui::label(name, "zt-stat-key", 0.0);
            key.set_width_chars(4);
            line.pack_start(&key, false, false, 0);
            let label = ui::label("", "zt-stat-value", 0.0);
            label.set_width_chars(16);
            label.set_attributes(Some(&ctx.tnum));
            line.pack_start(&label, false, false, 0);
            let graph = gtk::DrawingArea::new();
            graph.set_size_request(108, 24);
            let theme = ctx.theme.clone();
            let data = samples.clone();
            graph.connect_draw(move |w, cr| {
                let points = data.borrow();
                if let Some((now, _)) = points.back() {
                    trace::trace(
                        cr,
                        (w.allocated_width(), w.allocated_height()),
                        theme.borrow().get_role(role),
                        *now,
                        points.iter().map(|(at, v)| (*at, v[index], false)),
                    );
                }
                gtk::glib::Propagation::Proceed
            });
            line.pack_start(&graph, true, true, 0);
            panel.pack_start(&line, true, true, 0);
            label
        };
        let cpu = metric("CPU", "g-cpu", 0);
        let ram = metric("RAM", "g-mem", 1);
        panel.show_all();
        panel.set_no_show_all(true);
        panel.hide();
        root.pack_start(&panel, true, true, 0);
        Self {
            header,
            panel,
            pin,
            cpu,
            ram,
            samples,
            normal: Cell::new(None),
            size: Cell::new((384, 120)),
        }
    }
    pub fn active(&self) -> bool {
        self.normal.get().is_some()
    }
    pub fn push(&self, cpu: &str, ram: &str, values: [f64; 2]) {
        ui::set_text(&self.cpu, cpu);
        ui::set_text(&self.ram, ram);
        let mut samples = self.samples.borrow_mut();
        if samples.len() >= CAPACITY {
            samples.pop_front();
        }
        samples.push_back((Instant::now(), values));
        self.panel.queue_draw();
    }
}

impl WindowState {
    pub(super) fn toggle_compact(self: &Rc<Self>) {
        let c = &self.compact;
        let w = &self.window;
        if let Some(((width, height), maximized)) = c.normal.take() {
            if !w.is_maximized() {
                c.size.set(w.size());
            }
            w.unmaximize();
            c.pin.set_active(false);
            c.panel.hide();
            c.header.show();
            self.stack.show();
            w.resize(width, height);
            if maximized {
                w.maximize();
            }
            self.refresh_now();
        } else {
            c.normal.set(Some((w.size(), w.is_maximized())));
            if w.is_maximized() {
                w.unmaximize();
            }
            self.processes.interrupt_history();
            c.header.hide();
            self.stack.hide();
            c.samples.borrow_mut().clear();
            c.panel.show();
            let (width, height) = c.size.get();
            w.resize(width, height);
            self.refresh_header(true);
        }
    }
}
