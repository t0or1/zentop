use crate::{
    gpu_memory::{Activity, GpuDeviceMemory, GpuMemoryUsage},
    graphs::HistoryGraph,
    util::{AppContext, fmt, ui},
    widgets::EasedBar,
};
use gtk::prelude::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub struct GpuMemoryPage {
    widget: gtk::ScrolledWindow,
    content: gtk::Box,
    status: gtk::Label,
    ctx: Rc<AppContext>,
    devices: RefCell<HashMap<String, DeviceRow>>,
}

impl GpuMemoryPage {
    pub fn new(ctx: Rc<AppContext>) -> Self {
        let widget = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        widget.set_vexpand(true);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        ui::margins(&content, 12, 12, 12, 12);
        let status = ui::label("Waiting for GPU memory readings…", "theme-desc", 0.0);
        status.set_no_show_all(true);
        status.show();
        content.pack_start(&status, false, false, 0);
        widget.add(&content);
        Self {
            widget,
            content,
            status,
            ctx,
            devices: RefCell::default(),
        }
    }

    pub fn widget(&self) -> &gtk::ScrolledWindow {
        &self.widget
    }

    pub fn apply(&self, devices: &[GpuDeviceMemory]) {
        self.status.set_visible(devices.is_empty());
        if devices.is_empty() {
            ui::set_text(&self.status, "No GPU memory readings are available.");
        }
        let second = gtk::glib::monotonic_time() / 1_000_000;
        let mut rows = self.devices.borrow_mut();
        rows.retain(|id, row| {
            let keep = devices.iter().any(|device| device.id == *id);
            if !keep {
                self.content.remove(&row.widget);
            }
            keep
        });
        for (index, device) in devices.iter().enumerate() {
            let row = rows.entry(device.id.clone()).or_insert_with(|| {
                let row = DeviceRow::new(&self.ctx);
                self.content.pack_start(&row.widget, false, false, 0);
                row.widget.show_all();
                row
            });
            let position = index as i32 + 1;
            if self.content.child_property::<i32>(&row.widget, "position") != position {
                self.content.reorder_child(&row.widget, position);
            }
            row.apply(device, second);
        }
    }

    pub(crate) fn redraw(&self) {
        for row in self.devices.borrow().values() {
            row.vram.graph.widget().queue_draw();
            row.shared.graph.widget().queue_draw();
        }
    }
}

struct DeviceRow {
    widget: gtk::Box,
    heading: gtk::Label,
    activity: gtk::Label,
    details: gtk::Label,
    unavailable: gtk::Label,
    vram: MemoryRow,
    shared: MemoryRow,
}

impl DeviceRow {
    fn new(ctx: &AppContext) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 10);
        widget.style_context().add_class("zt-island");
        let (header, _) = ui::section_header(&widget, "GPU", 0, &ctx.tnum, false);
        let heading = ui::label("", "theme-name", 0.0);
        heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        header.pack_start(&heading, true, true, 0);
        let details = ui::label("", "theme-desc", 1.0);
        header.pack_end(&details, false, false, 0);
        let activity = ui::label("", "props-value", 0.);
        activity.set_attributes(Some(&ctx.tnum));
        activity.set_line_wrap(true);
        activity.set_tooltip_text(Some("Driver utilization when available. Engine estimates cover visible clients only. Engines may run in parallel."));
        widget.pack_start(&activity, false, false, 0);
        let unavailable = ui::label(
            "This driver does not report GPU memory readings.",
            "theme-desc",
            0.0,
        );
        widget.pack_start(&unavailable, false, false, 0);
        let vram = MemoryRow::new(&widget, ctx, "VRAM", "g-mem");
        let shared = MemoryRow::new(&widget, ctx, "GPU RAM", "g-rx");
        Self {
            widget,
            heading,
            activity,
            details,
            unavailable,
            vram,
            shared,
        }
    }

    fn apply(&mut self, device: &GpuDeviceMemory, second: i64) {
        ui::set_text(&self.heading, &device.name);
        ui::set_text(
            &self.details,
            &format!("{}  ·  {}", device.driver, device.id),
        );
        let activity = match &device.activity {
            Activity::Busy(v) => format!("GPU busy   {v}%"),
            Activity::Engines(values) => format!(
                "Visible clients  ·  {}  ·  estimate",
                values
                    .iter()
                    .map(|(engine, value)| format!("{engine} {value}%"))
                    .collect::<Vec<_>>()
                    .join("    ")
            ),
            Activity::Suspended => "GPU suspended".to_owned(),
            Activity::Unavailable => "GPU activity unavailable".to_owned(),
        };
        ui::set_text(&self.activity, &activity);
        let vram = self
            .vram
            .apply(device.vram, device.observed.vram, "", second);
        let shared = self.shared.apply(
            device.shared,
            device.observed.shared,
            if device.driver == "amdgpu" {
                "GTT budget"
            } else {
                "Driver budget"
            },
            second,
        );
        self.unavailable
            .set_visible(!vram && !shared && device.activity != Activity::Suspended);
    }
}

struct MemoryRow {
    widget: gtk::Box,
    value: gtk::Label,
    statistics: gtk::Label,
    graph: HistoryGraph,
    bar: EasedBar,
    peak: u64,
    has_capacity: Option<bool>,
}

impl MemoryRow {
    fn new(parent: &gtk::Box, ctx: &AppContext, title: &str, color: &str) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 6);
        widget.set_no_show_all(true);
        parent.pack_start(&widget, false, false, 0);
        let (_, value) = ui::section_header(&widget, title, 0, &ctx.tnum, true);
        let statistics = ui::label("", "theme-desc", 0.0);
        statistics.set_line_wrap(true);
        widget.pack_start(&statistics, false, false, 0);
        let bar = EasedBar::new(ctx.theme.clone(), "ram-bar");
        widget.pack_start(&bar.bar, false, false, 0);
        let graph = HistoryGraph::new(ctx.theme.clone(), [color], 1.0, true, 100);
        graph.set_min_top(1024.0 * 1024.0);
        graph.set_scale_text(|value| fmt::optional_bytes(Some(value as u64)));
        widget.pack_start(graph.widget(), false, false, 0);
        for child in widget.children() {
            child.show_all();
        }
        Self {
            widget,
            value: value.expect("GPU memory value label"),
            statistics,
            graph,
            bar,
            peak: 0,
            has_capacity: None,
        }
    }

    fn apply(
        &mut self,
        usage: Option<GpuMemoryUsage>,
        observed: Option<u64>,
        budget_label: &str,
        second: i64,
    ) -> bool {
        let Some(used) = usage.map(|usage| usage.used).or(observed) else {
            self.widget.hide();
            self.graph.push_second(&[f64::NAN], second);
            return false;
        };
        // An estimate across visible DRM clients and a driver-wide reading
        // use different accounting. Start a separate series when switching sources.
        let capacity = Some(usage.is_some());
        if self.has_capacity.is_some() && self.has_capacity != capacity {
            self.peak = 0;
            self.graph.reset();
        }
        self.has_capacity = capacity;
        self.peak = self.peak.max(used);
        let peak = fmt::optional_bytes(Some(self.peak));
        let used_text = fmt::optional_bytes(Some(used));
        let summary = if let Some(usage) = usage {
            let fraction = used as f64 / usage.total.max(1) as f64;
            let percent = fmt::decimal(fraction * 100.0, 0, "%");
            let total = fmt::optional_bytes(Some(usage.total));
            let free = fmt::optional_bytes(Some(usage.free));
            ui::set_text(&self.value, &format!("{used_text} / {total}  ·  {percent}"));
            self.bar.set_value(fraction);
            let mut summary = format!("Free {free}  ·  Peak {peak}");
            if let Some(reserved) = usage.reserved {
                summary.push_str(&format!(
                    "  ·  Reserved {}",
                    fmt::optional_bytes(Some(reserved))
                ));
            }
            if !budget_label.is_empty() {
                summary.push_str(&format!("  ·  {budget_label}"));
            }
            summary
        } else {
            ui::set_text(&self.value, &used_text);
            format!("Resident memory of visible clients (estimate)  ·  Peak {peak}")
        };
        ui::set_text(&self.statistics, &summary);
        self.bar.bar.set_visible(usage.is_some());
        self.widget.show();
        self.graph.push_second(&[used as f64], second);
        true
    }
}
