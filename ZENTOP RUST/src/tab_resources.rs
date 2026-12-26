#[cfg_attr(windows, path = "windows/pressure.rs")]
mod pressure;
use crate::{
    gpu_memory::GpuDeviceMemory,
    graphs::HistoryGraph,
    hw_info::HwInfo,
    sensors_data::{SensorHub, SensorKind},
    tab_gpu_memory::GpuMemoryPage,
    tab_sensors::SensorsPage,
    util::{AppContext, fmt, ui},
    widgets::EasedBar,
};
use gtk::{pango, prelude::*};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

pub struct ResourcesTab {
    inner: Rc<ResourcesInner>,
}

struct ResourcesInner {
    root: gtk::Box,
    ctx: Rc<AppContext>,
    pages: gtk::Stack,
    general: GeneralPage,
    sensors: RefCell<SensorPages>,
    gpu: OnceCell<GpuMemoryPage>,
    request_gpu: Box<dyn Fn()>,
    ticks: Cell<u32>,
}

#[derive(Default)]
struct SensorPages {
    hub: Option<Rc<RefCell<SensorHub>>>,
    pages: [Option<SensorsPage>; 2],
}

impl ResourcesTab {
    pub fn new(ctx: Rc<AppContext>) -> Self {
        Self::with_gpu(ctx, || {})
    }

    pub(crate) fn with_gpu(ctx: Rc<AppContext>, request_gpu: impl Fn() + 'static) -> Self {
        Self::build(ctx, HwInfo::new(), Box::new(request_gpu))
    }

    pub fn with_hardware(ctx: Rc<AppContext>, hardware: HwInfo) -> Self {
        Self::build(ctx, hardware, Box::new(|| {}))
    }

    fn build(ctx: Rc<AppContext>, hardware: HwInfo, request_gpu: Box<dyn Fn()>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let pages = gtk::Stack::new();
        ctx.add_stack(&pages);
        let switcher = ctx.subtabs(&pages);
        switcher.set_halign(gtk::Align::Start);
        ui::margins(&switcher, 12, 12, 12, 0);
        root.pack_start(&switcher, false, false, 0);

        let general = GeneralPage::new(ctx.clone(), hardware);
        pages.add_titled(&general.widget, "general", "GENERAL MEASUREMENTS");
        pages.add_titled(
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
            "power",
            "POWER CONSUMPTION",
        );
        pages.add_titled(
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
            "temps",
            "TEMPERATURES",
        );
        pages.add_titled(
            &gtk::Box::new(gtk::Orientation::Vertical, 0),
            "gpu",
            "GPU MEMORY",
        );
        root.pack_start(&pages, true, true, 0);
        let inner = Rc::new(ResourcesInner {
            root,
            ctx,
            pages,
            general,
            sensors: RefCell::default(),
            gpu: OnceCell::new(),
            request_gpu,
            ticks: Cell::default(),
        });
        inner.pages.connect_visible_child_name_notify({
            let weak = Rc::downgrade(&inner);
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.refresh_page(true);
                }
            }
        });
        Self { inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    /// Returns true because the shared CPU and memory readings are current.
    pub fn refresh(&self) -> bool {
        self.inner.ticks.set(self.inner.ticks.get().wrapping_add(1));
        self.inner.refresh_page(false);
        true
    }

    pub fn redraw(&self) {
        self.inner.general.redraw();
        if let Some(page) = self.inner.gpu.get() {
            page.redraw();
        }
        for page in self.inner.sensors.borrow().pages.iter().flatten() {
            page.redraw();
        }
    }

    pub(crate) fn gpu_visible(&self) -> bool {
        self.inner.pages.visible_child_name().as_deref() == Some("gpu")
    }

    pub(crate) fn apply_gpu(&self, devices: &[GpuDeviceMemory]) {
        if let Some(page) = self.inner.gpu.get() {
            page.apply(devices);
        }
    }
}

impl ResourcesInner {
    fn refresh_page(&self, switching: bool) {
        let name = self.pages.visible_child_name();
        let general_visible = name.as_deref() == Some("general");
        if !switching || general_visible {
            self.general.refresh(general_visible);
        }
        let (name, kind, index) = match name.as_deref() {
            Some("power") => ("power", SensorKind::Power, 0),
            Some("temps") => ("temps", SensorKind::Temp, 1),
            Some("gpu") => {
                self.gpu.get_or_init(|| {
                    let page = GpuMemoryPage::new(self.ctx.clone());
                    let holder = self
                        .pages
                        .child_by_name("gpu")
                        .and_downcast::<gtk::Box>()
                        .expect("GPU page placeholder");
                    holder.pack_start(page.widget(), true, true, 0);
                    page.widget().show_all();
                    page
                });
                (self.request_gpu)();
                return;
            }
            _ => return,
        };
        let mut sensors = self.sensors.borrow_mut();
        let hub = sensors
            .hub
            .get_or_insert_with(|| {
                let mut hub = SensorHub::new();
                hub.discover();
                Rc::new(RefCell::new(hub))
            })
            .clone();
        if sensors.pages[index].is_none() {
            let page = SensorsPage::new(self.ctx.clone(), hub.clone(), kind);
            let holder = self
                .pages
                .child_by_name(name)
                .unwrap()
                .downcast::<gtk::Box>()
                .unwrap();
            holder.pack_start(page.widget(), true, true, 0);
            page.widget().show_all();
            page.rebuild();
            sensors.pages[index] = Some(page);
        }

        let ticks = self.ticks.get();
        if (cfg!(windows) || ticks.is_multiple_of(10)) && hub.borrow_mut().topology_changed() {
            hub.borrow_mut().discover();
            for page in sensors.pages.iter().flatten() {
                page.rebuild();
            }
        }
        // Both sensor charts have one slot per second, just like the page timer.
        sensors.pages[index].as_ref().unwrap().refresh();
    }
}

struct GeneralPage {
    widget: gtk::ScrolledWindow,
    ctx: Rc<AppContext>,
    hardware: HwInfo,
    pressure: Option<pressure::Pressure>,
    cpu_graph: HistoryGraph,
    mem_graph: HistoryGraph,
    net_graph: HistoryGraph,
    cpu_value: gtk::Label,
    mem_value: gtk::Label,
    swap_value: gtk::Label,
    rx_label: gtk::Label,
    tx_label: gtk::Label,
    ram_bar: EasedBar,
    swap_bar: EasedBar,
    core_grid: gtk::FlowBox,
    cores: RefCell<Vec<CoreRow>>,
    swap_desc: gtk::Label,
    net_desc: gtk::Label,
    ticks: Cell<u32>,
    descriptions_due: Cell<bool>,
}

struct CoreRow {
    bar: EasedBar,
    value: gtk::Label,
    freq: gtk::Label,
}

impl GeneralPage {
    fn new(ctx: Rc<AppContext>, hardware: HwInfo) -> Self {
        let widget = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        widget.set_vexpand(true);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        ui::margins(&content, 12, 12, 12, 12);
        widget.add(&content);

        let island = || {
            let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
            panel.style_context().add_class("zt-island");
            content.pack_start(&panel, false, false, 0);
            panel
        };
        let cpu = island();
        let (cpu_row, cpu_value) = ui::section_header(&cpu, "CPU", 0, &ctx.tnum, true);
        describe(&cpu_row, hardware.cpu_model());
        let cpu_graph = HistoryGraph::new(ctx.theme.clone(), ["g-cpu"], 100.0, false, 104);
        cpu.pack_start(cpu_graph.widget(), false, false, 0);
        let core_grid = gtk::FlowBox::new();
        core_grid.set_row_spacing(10);
        core_grid.set_column_spacing(18);
        core_grid.set_homogeneous(true);
        core_grid.set_min_children_per_line(1);
        core_grid.set_selection_mode(gtk::SelectionMode::None);
        core_grid.set_margin_top(6);
        let cores = {
            let mut sampler = ctx.sampler.borrow_mut();
            sampler.sample_freqs();
            build_core_rows(&ctx, &core_grid, sampler.core_ids())
        };
        cpu.pack_start(&core_grid, false, false, 0);

        let memory = island();
        let (mem_row, mem_value) = ui::section_header(&memory, "MEMORY", 0, &ctx.tnum, true);
        describe(&mem_row, &hardware.ram_summary());
        let ram_bar = EasedBar::new(ctx.theme.clone(), "ram-bar");
        memory.pack_start(&ram_bar.bar, false, false, 0);
        let (swap_row, swap_value) = ui::section_header(&memory, "SWAP", 8, &ctx.tnum, true);
        let swap_desc = describe(&swap_row, &hardware.swap_summary());
        let swap_bar = EasedBar::new(ctx.theme.clone(), "swap-bar");
        memory.pack_start(&swap_bar.bar, false, false, 0);
        let mem_graph =
            HistoryGraph::new(ctx.theme.clone(), ["g-mem", "g-swap"], 100.0, false, 104);
        mem_graph.widget().set_margin_top(6);
        memory.pack_start(mem_graph.widget(), false, false, 0);

        let network = island();
        let (net_row, _) = ui::section_header(&network, "NETWORK", 0, &ctx.tnum, false);
        let net_desc = describe(&net_row, &hardware.net_summary());
        let tx_label = ui::label("TX 0.0B/s", "net-sent-label", 0.0);
        tx_label.set_attributes(Some(&ctx.tnum));
        let rx_label = ui::label("RX 0.0B/s", "net-recv-label", 0.0);
        rx_label.set_attributes(Some(&ctx.tnum));
        rx_label.set_margin_end(18);
        net_row.pack_end(&tx_label, false, false, 0);
        net_row.pack_end(&network_key(true), false, false, 0);
        net_row.pack_end(&rx_label, false, false, 0);
        net_row.pack_end(&network_key(false), false, false, 0);
        let net_graph = HistoryGraph::new(ctx.theme.clone(), ["g-rx", "g-tx"], 1.0, true, 104);
        net_graph.set_scale_text(fmt::rate);
        network.pack_start(net_graph.widget(), false, false, 0);
        let pressure = pressure::Pressure::new(&content, &ctx.sampler.borrow().pressure_dir());
        Self {
            widget,
            ctx,
            hardware,
            pressure,
            cpu_graph,
            mem_graph,
            net_graph,
            cpu_value: cpu_value.unwrap(),
            mem_value: mem_value.unwrap(),
            swap_value: swap_value.unwrap(),
            rx_label,
            tx_label,
            ram_bar,
            swap_bar,
            core_grid,
            cores: RefCell::new(cores),
            swap_desc,
            net_desc,
            ticks: Cell::default(),
            descriptions_due: Cell::default(),
        }
    }

    fn refresh(&self, visible: bool) {
        let tick = self.ticks.get().wrapping_add(1);
        self.ticks.set(tick);
        if tick.is_multiple_of(10) {
            self.descriptions_due.set(true);
        }
        let mut sampler = self.ctx.sampler.borrow_mut();
        sampler.sample_cpu();
        let mem = sampler.sample_memory();
        sampler.sample_network();
        let second = gtk::glib::monotonic_time() / 1_000_000;
        self.cpu_graph.push_second(&[sampler.cpu_total], second);
        let memory = if mem.total == 0 {
            [f64::NAN; 2]
        } else {
            [mem.percent, mem.swap_percent]
        };
        self.mem_graph.push_second(&memory, second);
        self.net_graph
            .push_second(&[sampler.rx_rate, sampler.tx_rate], second);

        // The header and histories keep sampling while a sensor page is
        // visible. Frequencies, descriptions and labels are only for General.
        if !visible {
            return;
        }
        if let Some(pressure) = &self.pressure {
            pressure.refresh();
        }
        if self.descriptions_due.replace(false) {
            set_description(&self.swap_desc, &self.hardware.swap_summary());
            set_description(&self.net_desc, &self.hardware.net_summary());
        }
        sampler.sample_freqs();
        {
            let mut cores = self.cores.borrow_mut();
            if cores.len() != sampler.core_ids().len() {
                *cores = build_core_rows(&self.ctx, &self.core_grid, sampler.core_ids());
            }
            for ((core, &percent), &mhz) in
                cores.iter().zip(&sampler.cpu_cores).zip(&sampler.core_mhz)
            {
                if percent.is_nan() {
                    core.bar.set_value(0.0);
                    ui::set_text(&core.value, "-");
                } else {
                    core.bar.set_value(percent / 100.0);
                    ui::set_text(&core.value, &fmt::decimal(percent, 0, "%"));
                }
                if sampler.has_freq {
                    ui::set_text(&core.freq, &format_mhz(mhz));
                }
                if core.freq.is_visible() != sampler.has_freq {
                    core.freq.set_visible(sampler.has_freq);
                }
            }
        }
        if sampler.cpu_total.is_finite() {
            ui::set_text(&self.cpu_value, &fmt::decimal(sampler.cpu_total, 0, "%"));
        } else {
            ui::set_text(&self.cpu_value, "-");
        }
        self.ram_bar.set_value(mem.percent / 100.0);
        ui::set_text(
            &self.mem_value,
            &memory_text(mem.used, mem.total, mem.percent),
        );
        self.swap_bar.set_value(mem.swap_percent / 100.0);
        if mem.total == 0 {
            ui::set_text(&self.swap_value, "-");
        } else if mem.swap_total > 0 {
            ui::set_text(
                &self.swap_value,
                &memory_text(mem.swap_used, mem.swap_total, mem.swap_percent),
            );
        } else {
            ui::set_text(&self.swap_value, "No swap");
        }
        ui::set_text(
            &self.rx_label,
            &format!("RX {}", fmt::rate(sampler.rx_rate)),
        );
        ui::set_text(
            &self.tx_label,
            &format!("TX {}", fmt::rate(sampler.tx_rate)),
        );
    }

    fn redraw(&self) {
        for graph in [&self.cpu_graph, &self.mem_graph, &self.net_graph] {
            graph.widget().queue_draw();
        }
    }
}

fn network_key(sent: bool) -> gtk::DrawingArea {
    let sample = gtk::DrawingArea::new();
    sample.set_width_request(28);
    sample.set_margin_end(6);
    sample.style_context().add_class(if sent {
        "net-sent-label"
    } else {
        "net-recv-label"
    });
    sample.connect_draw(move |widget, cr| {
        let color = widget.style_context().color(widget.state_flags());
        cr.set_source_rgb(color.red(), color.green(), color.blue());
        cr.set_line_width(2.0);
        if sent {
            cr.set_dash(crate::graphs::TX_DASH, 0.0);
        }
        let mid = f64::from(widget.allocated_height() / 2);
        cr.move_to(0.0, mid);
        cr.line_to(f64::from(widget.allocated_width()), mid);
        let _ = cr.stroke();
        gtk::glib::Propagation::Proceed
    });
    sample
}

fn build_core_rows(ctx: &AppContext, grid: &gtk::FlowBox, ids: &[usize]) -> Vec<CoreRow> {
    for child in grid.children() {
        grid.remove(&child);
    }
    grid.set_max_children_per_line(if ids.len() <= 4 { 2 } else { 4 });
    let mut cores = Vec::with_capacity(ids.len());
    for id in ids {
        let name = ui::label(&format!("CORE {id}"), "bar-label", 0.0);
        name.set_width_chars(7);
        let bar = EasedBar::new(ctx.theme.clone(), "cpu-bar");
        bar.bar.set_hexpand(true);
        bar.bar.set_valign(gtk::Align::Center);
        let value = ui::label("-", "bar-label", 1.0);
        value.set_width_chars(4);
        value.set_attributes(Some(&ctx.tnum));
        let freq = ui::label("", "bar-label", 1.0);
        freq.set_width_chars(8);
        freq.set_attributes(Some(&ctx.tnum));
        freq.set_no_show_all(true);
        #[cfg(windows)]
        freq.set_tooltip_text(Some("Estimated from processor performance when available. Otherwise the Windows-reported clock may stay at its nominal value."));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.pack_start(&name, false, false, 0);
        line.pack_start(&freq, false, false, 0);
        line.pack_start(&bar.bar, true, true, 0);
        line.pack_start(&value, false, false, 0);
        let cell = gtk::FlowBoxChild::new();
        cell.set_can_focus(false);
        cell.add(&line);
        grid.insert(&cell, -1);
        cores.push(CoreRow { bar, value, freq });
    }
    grid.show_all();
    cores
}

fn describe(row: &gtk::Box, text: &str) -> gtk::Label {
    let label = ui::label(text, "bar-label", 0.0);
    label.set_ellipsize(pango::EllipsizeMode::End);
    label.set_tooltip_text((!text.is_empty()).then_some(text));
    row.pack_start(&label, false, false, 0);
    label
}

fn set_description(label: &gtk::Label, text: &str) {
    if label.label() != text {
        label.set_label(text);
        label.set_tooltip_text((!text.is_empty()).then_some(text));
    }
}

fn format_mhz(mhz: f64) -> String {
    if mhz.is_nan() {
        "-".into()
    } else if mhz >= 1000.0 {
        fmt::decimal(mhz / 1000.0, 2, " GHz")
    } else {
        fmt::decimal(mhz, 0, " MHz")
    }
}

fn memory_text(used: u64, total: u64, percent: f64) -> String {
    if total == 0 {
        return "-".into();
    }
    format!(
        "{} / {}  ·  {}",
        fmt::bytes(used as i64),
        fmt::bytes(total as i64),
        fmt::decimal(percent, 0, "%")
    )
}
