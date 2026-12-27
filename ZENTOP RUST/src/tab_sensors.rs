use crate::{
    graphs::{HistoryGraph, SERIES},
    sensors_data::{RaplSetup, Sensor, SensorHub, SensorKind},
    table_text::{TableText, cell_style},
    theme::Ink,
    util::{AppContext, fmt, ui},
};
use gtk::{gdk_pixbuf::Pixbuf, prelude::*};
use std::{borrow::Cow, cell::RefCell, collections::HashMap, rc::Rc};

const TEMP_HOT_FALLBACK: f64 = 85.0;
const NORMAL: i32 = 400;
const BOLD: i32 = 700;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Col {
    Chip,
    Name,
    What,
    Source,
    Now,
    C1,
    C2,
    C3,
    C4,
    NameStyle,
    NowStyle,
    WhatStyle,
    ChipPix,
}

const COLUMNS: [Col; 9] = [
    Col::Chip,
    Col::Name,
    Col::What,
    Col::Source,
    Col::Now,
    Col::C1,
    Col::C2,
    Col::C3,
    Col::C4,
];

#[derive(Default)]
struct Readings {
    numbers: Option<[u64; 5]>,
    texts: [String; 5],
    note: Option<String>,
    hot: bool,
}

struct SensorRow {
    readings: Readings,
    sensor: usize,
    iter: gtk::TreeIter,
    role: Option<&'static str>,
}

#[derive(Default)]
struct PageState {
    graph: Option<HistoryGraph>,
    rows: Vec<SensorRow>,
    leads: Vec<usize>,
    swatches: HashMap<String, Pixbuf>,
    batteries: Vec<(gtk::Box, gtk::Label, gtk::DrawingArea)>,
}

pub struct SensorsPage {
    root: gtk::Box,
    ctx: Rc<AppContext>,
    hub: Rc<RefCell<SensorHub>>,
    kind: SensorKind,
    graph_holder: gtk::Box,
    store: gtk::TreeStore,
    view: gtk::TreeView,
    note: gtk::Label,
    empty: gtk::Label,
    state: Rc<RefCell<PageState>>,
}

impl SensorsPage {
    pub fn new(ctx: Rc<AppContext>, hub: Rc<RefCell<SensorHub>>, kind: SensorKind) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        ui::margins(&root, 12, 12, 12, 12);
        let title = match kind {
            SensorKind::Power => "POWER DRAW  ·  LAST 60 S",
            SensorKind::Temp => "TEMPERATURE  ·  LAST 60 S",
        };
        root.pack_start(&ui::section_label(title), false, false, 0);
        let graph_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.pack_start(&graph_holder, false, false, 0);

        let mut types = [String::static_type(); Col::ChipPix as usize + 1];
        for style in [Col::NameStyle, Col::NowStyle, Col::WhatStyle] {
            types[style as usize] = i32::static_type();
        }
        types[Col::ChipPix as usize] = Pixbuf::static_type();
        let store = gtk::TreeStore::new(&types);
        let view = gtk::TreeView::with_model(&store);
        view.style_context().add_class("data-table");
        view.set_show_expanders(false);
        view.set_level_indentation(0);
        view.selection().set_mode(gtk::SelectionMode::None);
        view.set_has_tooltip(true);
        build_columns(&view, &ctx, kind);
        view.set_fixed_height_mode(true);
        let scroller = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroller.set_vexpand(true);
        scroller.add(&view);
        scroller.style_context().add_class("zt-table");
        root.pack_start(&scroller, true, true, 0);

        let empty = ui::label("", "bar-label", 0.0);
        empty.set_line_wrap(true);
        empty.set_no_show_all(true);
        root.pack_start(&empty, false, false, 0);
        let note = ui::label("", "bar-label", 0.0);
        note.set_line_wrap(true);
        note.set_selectable(true);
        note.set_no_show_all(true);
        root.pack_start(&note, false, false, 0);

        if kind == SensorKind::Power {
            let weak = Rc::downgrade(&hub);
            root.connect_unmap(move |_| {
                if let Some(hub) = weak.upgrade() {
                    for pack in &mut hub.borrow_mut().batteries {
                        pack.interrupt();
                    }
                }
            });
        }
        let state = Rc::new(RefCell::new(PageState::default()));
        view.connect_query_tooltip({
            let hub = hub.clone();
            let state = state.clone();
            let store = store.clone();
            move |view, mut x, mut y, keyboard, tooltip| {
                let Some((_, path, _)) = view.tooltip_context(&mut x, &mut y, keyboard) else {
                    return false;
                };
                let (Ok(state), Ok(hub)) = (state.try_borrow(), hub.try_borrow()) else {
                    return false;
                };
                for row in &state.rows {
                    if store.path(&row.iter).as_ref() == Some(&path)
                        && let Some(sensor) = sensors(&hub, kind).get(row.sensor)
                    {
                        tooltip.set_text(Some(&sensor.path.to_string_lossy()));
                        view.set_tooltip_row(tooltip, &path);
                        return true;
                    }
                }
                false
            }
        });
        Self {
            root,
            ctx,
            hub,
            kind,
            graph_holder,
            store,
            view,
            note,
            empty,
            state,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn rebuild(&self) {
        let hub = self.hub.borrow();
        let sensors = sensors(&hub, self.kind);
        let mut groups: Vec<_> = sensors.iter().map(|sensor| sensor.group.as_str()).collect();
        groups.sort_unstable_by(|a, b| {
            SensorHub::group_rank(a)
                .cmp(&SensorHub::group_rank(b))
                .then_with(|| a.cmp(b))
        });
        groups.dedup();

        let mut state = self.state.borrow_mut();
        self.store.clear();
        state.rows.clear();
        state.leads.clear();
        for group in groups {
            let parent = self.store.append(None);
            let title = hub.group_title.get(group).map_or(group, String::as_str);
            let device = hub.group_device.get(group).map_or("", String::as_str);
            self.store.set(
                &parent,
                &[
                    (Col::Name as u32, &title),
                    (Col::What as u32, &device),
                    (Col::NameStyle as u32, &cell_style(Ink::Default, BOLD)),
                ],
            );
            let mut has_lead = false;
            for (index, sensor) in sensors
                .iter()
                .enumerate()
                .filter(|(_, sensor)| sensor.group == group)
            {
                let role = if !has_lead && !sensor.locked && state.leads.len() < SERIES.len() {
                    let role = SERIES[state.leads.len()];
                    state.leads.push(index);
                    has_lead = true;
                    Some(role)
                } else {
                    None
                };
                let pixbuf = role.map(|role| self.swatch(&mut state.swatches, role));
                let iter = self.store.append(Some(&parent));
                self.store.set(
                    &iter,
                    &[
                        (Col::Name as u32, &sensor.label),
                        (Col::What as u32, &sensor.what),
                        (Col::Source as u32, &sensor.source),
                        (Col::WhatStyle as u32, &cell_style(Ink::Idle, NORMAL)),
                        (Col::ChipPix as u32, &pixbuf),
                    ],
                );
                // Access is checked during discovery, before rebuild.
                if sensor.locked {
                    self.store.set(
                        &iter,
                        &[
                            (Col::Now as u32, &"no access"),
                            (Col::NowStyle as u32, &cell_style(Ink::Idle, NORMAL)),
                        ],
                    );
                }
                state.rows.push(SensorRow {
                    readings: Readings::default(),
                    sensor: index,
                    iter,
                    role,
                });
            }
        }
        self.view.expand_all();
        if let Some(graph) = state.graph.take() {
            self.graph_holder.remove(graph.widget());
        }
        let count = state.leads.len();
        if count > 0 {
            let graph = HistoryGraph::new(self.ctx.theme.clone(), &SERIES[..count], 1.0, true, 140);
            graph.set_min_top(5.0);
            graph.set_fill(count <= 2);
            let temperature = self.kind == SensorKind::Temp;
            graph.set_float_bottom(temperature);
            graph.set_scale_text(move |value| {
                if temperature {
                    format!("{value:.0}°C")
                } else if value < 10.0 {
                    fmt::one_decimal(value, " W")
                } else {
                    format!("{value:.0} W")
                }
            });
            self.graph_holder
                .pack_start(graph.widget(), false, false, 0);
            graph.widget().show();
            state.graph = Some(graph);
        }

        for (line, _, _) in state.batteries.drain(..) {
            self.root.remove(&line);
        }
        if self.kind == SensorKind::Power {
            for index in 0..hub.batteries.len() {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                line.set_no_show_all(true);
                let label = ui::label("", "theme-name", 0.);
                label.set_width_chars(39);
                line.pack_start(&label, false, false, 0);
                let graph = gtk::DrawingArea::new();
                graph.set_size_request(120, 24);
                graph.set_tooltip_text(Some(
                    "Battery level  ·  Last 10 minutes  ·  pp = percentage points",
                ));
                let source = Rc::downgrade(&self.hub);
                let theme = self.ctx.theme.clone();
                graph.connect_draw(move |area, cr| {
                    if let Some(source) = source.upgrade()
                        && let Some(pack) = source.borrow().batteries.get(index)
                        && let Some(&(end, _, _)) = pack.points.back()
                    {
                        crate::trace::ages(
                            cr,
                            (area.allocated_width(), area.allocated_height()),
                            theme.borrow().get_role("g-mem"),
                            600.,
                            30.,
                            pack.points.iter().map(|&(t, level, gap)| {
                                ((end - t) as f64 / 1e6, f64::from(level) / 100., gap)
                            }),
                        );
                    }
                    gtk::glib::Propagation::Proceed
                });
                line.pack_start(&graph, true, true, 0);
                line.pack_end(
                    &ui::label("CHARGE  ·  10 MIN", "theme-desc", 1.),
                    false,
                    false,
                    0,
                );
                for child in line.children() {
                    child.show();
                }
                self.root.pack_start(&line, false, false, 0);
                self.root.reorder_child(&line, 2 + index as i32);
                state.batteries.push((line, label, graph));
            }
        }

        self.empty.set_label(match self.kind {
            #[cfg(windows)]
            _ if hub.probing() => "Checking Windows and hardware sensors…",
            SensorKind::Power if cfg!(windows) => "No power readings available. For additional CPU sensors, run LibreHardwareMonitor with WMI enabled. ZENTOP retries automatically.",
            SensorKind::Temp if cfg!(windows) => "No temperature readings available. For additional CPU sensors, run LibreHardwareMonitor with WMI enabled. ZENTOP retries automatically.",
            SensorKind::Power => "No power sensors found. They come from RAPL, hwmon drivers (amdgpu, zenpower, i915), batteries and NVIDIA's NVML.",
            SensorKind::Temp => "No temperature sensors found. They come from hwmon drivers; running \"sudo sensors-detect\" (lm-sensors) can load the right ones.",
        });
        self.empty.set_visible(sensors.is_empty());
        let hint = self.kind == SensorKind::Power && hub.rapl_locked;
        if hint {
            self.note.set_label(match SensorHub::rapl_setup() {
                #[cfg(unix)]
                RaplSetup::NotSetUp if crate::theme::system_install() => "RAPL counters require permission. To grant your user read access, run once: bash /usr/share/zentop/install.sh --rapl",
                RaplSetup::NotSetUp => "RAPL counters (CPU package, cores, DRAM) are root-only since 2020, a fix for the PLATYPUS power side-channel. To read them as your user, run once in the zentop folder: bash install.sh --rapl",
                RaplSetup::NeedsRelogin => "RAPL access is set up. Log out and back in (or reboot) so this session joins the rapl group.",
                RaplSetup::NeedsApply => "You're in the rapl group but the counters are still locked. Reboot once, or run: sudo udevadm trigger --subsystem-match=powercap --action=add",
            });
        }
        self.note.set_visible(hint);
    }

    pub fn refresh(&self) {
        let mut hub = self.hub.borrow_mut();
        hub.sample(self.kind);
        let sensors = sensors(&hub, self.kind);
        let mut state = self.state.borrow_mut();
        for ((line, label, graph), battery) in state.batteries.iter().zip(&hub.batteries) {
            if !battery.changed && line.is_visible() {
                continue;
            }
            line.set_visible(battery.level.is_some());
            if battery.level.is_some() {
                ui::set_text(label, &battery.summary());
                graph.queue_draw();
            }
        }
        for row in &mut state.rows {
            let Some(sensor) = sensors.get(row.sensor) else {
                continue;
            };
            self.update_readings(row, sensor);
        }
        if let Some(graph) = &state.graph {
            let mut values = [f64::NAN; SERIES.len()];
            for (value, &index) in values.iter_mut().zip(&state.leads) {
                if let Some(sensor) = sensors.get(index) {
                    *value = sensor.value;
                }
            }
            graph.push_second(
                &values[..state.leads.len()],
                gtk::glib::monotonic_time() / 1_000_000,
            );
        }
    }

    pub fn redraw(&self) {
        let mut state = self.state.borrow_mut();
        for (_, _, graph) in &state.batteries {
            graph.queue_draw();
        }
        let PageState {
            rows,
            swatches,
            graph,
            ..
        } = &mut *state;
        for row in rows {
            if let Some(role) = row.role {
                self.store.set(
                    &row.iter,
                    &[(Col::ChipPix as u32, &self.swatch(swatches, role))],
                );
            }
        }
        self.view.queue_draw();
        if let Some(graph) = graph {
            graph.widget().queue_draw();
        }
    }

    fn swatch(&self, swatches: &mut HashMap<String, Pixbuf>, role: &str) -> Pixbuf {
        let theme = self.ctx.theme.borrow();
        let hex = theme.hex(role);
        if let Some(pixbuf) = swatches.get(hex) {
            return pixbuf.clone();
        }
        let pixbuf = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 10, 10)
            .expect("allocate 10 px graph swatch");
        let rgb = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or_default();
        pixbuf.fill((rgb << 8) | 0xff);
        swatches.insert(hex.to_owned(), pixbuf.clone());
        pixbuf
    }

    fn format_value(&self, value: f64) -> Cow<'static, str> {
        if !value.is_finite() {
            return Cow::Borrowed("-");
        }
        Cow::Owned(match self.kind {
            SensorKind::Temp => fmt::one_decimal(value, "°C"),
            SensorKind::Power if value < 10.0 => fmt::decimal(value, 2, " W"),
            SensorKind::Power => fmt::one_decimal(value, " W"),
        })
    }

    fn update_readings(&self, row: &mut SensorRow, sensor: &Sensor) {
        let last = &mut row.readings;
        if sensor.locked {
            return;
        }

        // In display order. Compare bits so a missing reading (NaN)
        // doesn't keep triggering redraws. Never skip sampling the graph.
        let (values, width) = match self.kind {
            SensorKind::Power => ([sensor.value, sensor.low, sensor.avg(), sensor.peak, 0.], 4),
            SensorKind::Temp => (
                [
                    sensor.value,
                    sensor.low,
                    sensor.peak,
                    sensor.high,
                    sensor.crit,
                ],
                5,
            ),
        };
        let bits = values.map(f64::to_bits);
        if last.numbers == Some(bits) && last.note == sensor.note {
            return;
        }
        let previous = last.numbers.replace(bits);
        let mut changed: [(u32, &dyn gtk::glib::value::ToValue); 7] = [(0, &""); 7];
        let mut count = 0;
        let name;
        if last.note != sensor.note {
            last.note.clone_from(&sensor.note);
            name = match sensor.note.as_deref() {
                None | Some("" | "unknown") => sensor.label.clone(),
                Some(note) => format!("{} ({note})", sensor.label),
            };
            changed[count] = (Col::Name as u32, &name);
            count += 1;
        }
        for (i, text) in last.texts.iter_mut().enumerate().take(width) {
            if previous.is_some_and(|old| old[i] == bits[i]) {
                continue;
            }
            // Different raw readings can still have identical rounded text.
            let formatted = self.format_value(values[i]);
            if formatted != *text {
                *text = formatted.into_owned();
                changed[count] = (Col::Now as u32 + i as u32, text);
                count += 1;
            }
        }
        let hot = self.kind == SensorKind::Temp && is_hot(sensor);
        let style = if hot { cell_style(Ink::Hot, BOLD) } else { 0 };
        if last.hot != hot {
            last.hot = hot;
            changed[count] = (Col::NowStyle as u32, &style);
            count += 1;
        }
        if count != 0 {
            self.store.set(&row.iter, &changed[..count]);
        }
    }
}

fn sensors(hub: &SensorHub, kind: SensorKind) -> &[Sensor] {
    match kind {
        SensorKind::Power => &hub.power,
        SensorKind::Temp => &hub.temps,
    }
}

fn is_hot(sensor: &Sensor) -> bool {
    let limit = TEMP_HOT_FALLBACK.min(sensor.high).min(sensor.crit - 10.0);
    sensor.value >= limit
}

fn build_columns(view: &gtk::TreeView, ctx: &AppContext, kind: SensorKind) {
    let heads = match kind {
        SensorKind::Power => [
            "",
            "SENSOR",
            "WHAT IT MEASURES",
            "SOURCE",
            "NOW",
            "MIN",
            "AVG",
            "PEAK",
            "",
        ],
        SensorKind::Temp => [
            "",
            "SENSOR",
            "WHAT IT MEASURES",
            "SOURCE",
            "NOW",
            "MIN",
            "PEAK",
            "HIGH",
            "CRIT",
        ],
    };
    for (col, title) in COLUMNS.into_iter().zip(heads) {
        if col != Col::Chip && title.is_empty() {
            continue;
        }
        let column = gtk::TreeViewColumn::new();
        column.set_title(title);
        column.set_sizing(gtk::TreeViewColumnSizing::Fixed);
        if col == Col::Chip {
            let chip = gtk::CellRendererPixbuf::new();
            chip.set_padding(2, 0);
            gtk::prelude::TreeViewColumnExt::pack_start(&column, &chip, false);
            gtk::prelude::TreeViewColumnExt::add_attribute(
                &column,
                &chip,
                "pixbuf",
                Col::ChipPix as i32,
            );
            column.set_fixed_width(18);
        } else {
            let numeric = col as u32 >= Col::Now as u32;
            let renderer = TableText::new(
                ctx.theme.clone(),
                if numeric { 1.0 } else { 0.0 },
                numeric.then_some(&ctx.tnum),
                8,
                3,
            );
            gtk::prelude::TreeViewColumnExt::pack_start(&column, &renderer, true);
            let style = match col {
                Col::Name => Some(Col::NameStyle as i32),
                Col::Now => Some(Col::NowStyle as i32),
                Col::What => Some(Col::WhatStyle as i32),
                _ => None,
            };
            renderer.bind(&column, col as i32, style, None);
            column.set_fixed_width(match col {
                Col::What => 240,
                Col::Name => 180,
                Col::Source => 120,
                _ => 96,
            });
            column.set_expand(col == Col::What);
            column.set_resizable(true);
        }
        view.append_column(&column);
    }
}
