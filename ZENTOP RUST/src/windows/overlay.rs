use super::{Ink, Profile, THEMES, fmt};
use crate::{
    counters::Query,
    gpu_memory::{Activity, GpuMemorySampler, process_id},
    native::{Handle, working_set},
    resources_data::ResourcesSampler,
    sensors_data::{Monitor, battery_watts},
};
use gtk::{gdk, glib, prelude::*};
use std::{
    collections::VecDeque,
    io,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::RECT,
    System::{Power::*, ProcessStatus::*, Threading::*},
    UI::{Input::KeyboardAndMouse::GetAsyncKeyState, WindowsAndMessaging::*},
};
#[path = "rtss.rs"]
mod rtss;

pub(crate) struct Overlay {
    window: gtk::Window,
    timer: Option<glib::SourceId>,
}
impl Drop for Overlay {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        unsafe {
            self.window.destroy();
        }
    }
}
fn pressed(key: usize) -> bool {
    let down = |code| unsafe { GetAsyncKeyState(code) < 0 };
    match key {
        0 => down(0xa1) && down(0x7b),
        1 => down(0xa0) && down(0x7b),
        2 => down(0xa2) && down(0x7a),
        3 => down(0x79),
        _ => down(0x7b),
    }
}
impl Overlay {
    pub(super) fn start(profile: Profile) -> io::Result<Self> {
        let t = &THEMES[profile.theme];
        let [font, alpha, ms, x, y] = profile.numbers;
        let window = gtk::Window::new(gtk::WindowType::Popup);
        window.set_keep_above(true);
        window.set_accept_focus(false);
        window.set_focus_on_map(false);
        window.set_decorated(false);
        window.set_resizable(false);
        window.set_skip_taskbar_hint(true);
        window.set_skip_pager_hint(true);
        window.set_widget_name("zt-overlay");
        let label = gtk::Label::new(Some("ZENTOP"));
        label.set_xalign(0.);
        let ink = if fmt::contrast_ink(t.c1) == Ink::Black {
            "#18131C"
        } else {
            "#F6F6FA"
        };
        let css = gtk::CssProvider::new();
        let style = format!(
            "#zt-overlay {{background-color:alpha({},{:.2});}} #zt-overlay label {{color:{ink}; font: bold {font}px 'Inter'; padding:6px 10px;}}",
            t.c1,
            alpha as f64 / 100.
        );
        css.load_from_data(style.as_bytes())
            .map_err(io::Error::other)?;
        window
            .style_context()
            .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_USER);
        label
            .style_context()
            .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_USER);
        if let Some(visual) = gtk::prelude::WidgetExt::screen(&window).and_then(|s| s.rgba_visual())
        {
            window.set_visual(Some(&visual));
        }
        window.add(&label);
        window.connect_realize(|w| {
            if let Some(surface) = w.window() {
                surface.set_pass_through(true);
            }
        });
        let position = profile.position;
        window.connect_size_allocate(move |w, r| {
            let Some(mon) = gdk::Display::default().and_then(|d| d.primary_monitor()) else {
                return;
            };
            let area = mon.geometry();
            let dx = area.width() - r.width();
            let dy = area.height() - r.height();
            let left = match position {
                1 | 3 => dx - x,
                4 | 5 => dx / 2 + x,
                _ => x,
            };
            let top = if matches!(position, 2 | 3 | 5) {
                dy - y
            } else {
                y
            };
            w.move_(
                area.x() + left.clamp(0, dx.max(0)),
                area.y() + top.clamp(0, dy.max(0)),
            );
        });
        let (updates, rx) = mpsc::sync_channel(1);
        let (tx, requests) = mpsc::sync_channel(1);
        let key = profile.key;
        std::thread::Builder::new()
            .name("zentop-hud".into())
            .spawn(move || {
                let mut data = Data::new(&profile);
                while requests.recv().is_ok() {
                    if updates.send(data.render(&profile)).is_err() {
                        break;
                    }
                }
            })?;
        window.show_all();
        let w = window.clone();
        let mut last = None;
        let mut down = false;
        let mut busy = false;
        let timer = glib::timeout_add_local(Duration::from_millis(75), move || {
            let held = pressed(key);
            if held && !down {
                w.set_visible(!w.is_visible());
            }
            down = held;
            if let Ok(text) = rx.try_recv() {
                label.set_markup(&text);
                busy = false;
            }
            if w.is_visible()
                && !busy
                && last.is_none_or(|t: Instant| t.elapsed() >= Duration::from_millis(ms as u64))
            {
                busy = tx.try_send(()).is_ok();
                last = Some(Instant::now());
            }
            glib::ControlFlow::Continue
        });
        Ok(Self {
            window,
            timer: Some(timer),
        })
    }
}
// Profiles are immutable for the lifetime of the HUD worker.
struct SensorMetric {
    key: &'static str,
    hardware: &'static str,
    kind: &'static str,
    filter: &'static str,
    title: &'static str,
    unit: &'static str,
    value: Option<f64>,
}
impl SensorMetric {
    fn new(key: &'static str) -> Option<Self> {
        let (kind, filter, title, unit) = match key {
            "gpu_temp" => ("Temperature", "", "GPU", "°C"),
            "gpu_mem_temp" => ("Temperature", "memory", "VRAM", "°C"),
            "gpu_junction_temp" => ("Temperature", "hot spot", "HOTSPOT", "°C"),
            "gpu_voltage" => ("Voltage", "", "GPU", " V"),
            "gpu_core_clock" => ("Clock", "core", "GPU", " MHz"),
            "gpu_mem_clock" => ("Clock", "memory", "VRAM", " MHz"),
            "gpu_fan" => ("Fan", "", "FAN", " RPM"),
            "gpu_power_limit" => ("Power", "limit", "LIMIT", " W"),
            "gpu_power" => ("Power", "", "GPU", " W"),
            "cpu_power" => ("Power", "", "CPU", " W"),
            "cpu_temp" => ("Temperature", "", "CPU", "°C"),
            _ => return None,
        };
        let hardware = if key.starts_with("gpu_") {
            "gpu"
        } else {
            "cpu"
        };
        Some(Self {
            key,
            hardware,
            kind,
            filter,
            title,
            unit,
            value: None,
        })
    }
}

fn update_sensors<'a>(
    metrics: &mut [SensorMetric],
    readings: impl Iterator<Item = (&'a str, &'a str, &'a str, f64)>,
) {
    // poll() can expire readings even when no new sample arrived.
    for metric in &mut *metrics {
        metric.value = None;
    }
    for (group, kind, label, value) in readings {
        if !value.is_finite() {
            continue;
        }
        let mut hardware = None;
        let mut name = None;
        for metric in &mut *metrics {
            if kind != metric.kind
                || !hardware
                    .get_or_insert_with(|| group.to_lowercase())
                    .contains(metric.hardware)
                || (!metric.filter.is_empty()
                    && !name
                        .get_or_insert_with(|| label.to_lowercase())
                        .contains(metric.filter))
            {
                continue;
            }
            metric.value = Some(metric.value.map_or(value, |v| v.max(value)));
        }
    }
}

struct Data {
    resources: ResourcesSampler,
    gpu: GpuMemorySampler,
    monitor: Option<Monitor>,
    sensors: Vec<SensorMetric>,
    vram: Option<Query>,
    pid: u32,
    history: VecDeque<(f64, f64)>,
    last_frame: Option<(u32, Instant)>,
    slow: Option<Instant>,
    gpu_busy: Option<u8>,
    gpu_used: Option<u64>,
    game_vram: Option<u64>,
    prev_io: Option<(i64, Instant, u64, u64)>,
    shared: Option<u64>,
}
fn sum(values: impl Iterator<Item = u64>) -> Option<u64> {
    values.reduce(u64::saturating_add)
}
impl Data {
    fn new(p: &Profile) -> Self {
        let sensors: Vec<_> = p
            .metrics
            .iter()
            .copied()
            .filter_map(SensorMetric::new)
            .collect();
        Self {
            resources: ResourcesSampler::new(),
            gpu: GpuMemorySampler::new(),
            monitor: (!sensors.is_empty()).then(Monitor::new),
            sensors,
            vram: p
                .metrics
                .contains(&"proc_vram")
                .then(|| Query::new(&[r"\GPU Process Memory(*)\Dedicated Usage"])),
            pid: 0,
            history: VecDeque::new(),
            last_frame: None,
            slow: None,
            gpu_busy: None,
            gpu_used: None,
            game_vram: None,
            prev_io: None,
            shared: None,
        }
    }
    fn render(&mut self, p: &Profile) -> String {
        let has = |k| p.metrics.contains(&k);
        let mut rect = RECT::default();
        let mut pid = 0;
        unsafe {
            let hwnd = GetForegroundWindow();
            GetWindowThreadProcessId(hwnd, &mut pid);
            GetClientRect(hwnd, &mut rect);
        }
        if pid != self.pid {
            self.pid = pid;
            self.prev_io = None;
            self.last_frame = None;
            self.history.clear();
            self.slow = None;
            self.shared = None;
            self.game_vram = None;
        }
        let mut frame = if p
            .metrics
            .iter()
            .any(|k| k.starts_with("frame") || k.starts_with("fps") || *k == "engine_version")
        {
            rtss::read(pid)
        } else {
            None
        };
        if let Some(f) = &frame {
            if self.last_frame.is_none_or(|(stamp, _)| stamp != f.end) {
                self.last_frame = Some((f.end, Instant::now()));
                self.history.push_back((f.fps, f.ms));
                if self.history.len() > 1000 {
                    self.history.pop_front();
                }
            } else if self
                .last_frame
                .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(4))
            {
                frame = None;
            }
        }
        let slow = self
            .slow
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if slow {
            self.slow = Some(Instant::now());
            if has("cpu_stats") || has("core_load") {
                self.resources.sample_cpu();
            }
            if has("ram") || has("swap") {
                self.resources.sample_memory();
            }
            if has("network") {
                self.resources.sample_network();
            }
            if has("cpu_mhz") {
                self.resources.sample_freqs();
            }
            if let Some(m) = &mut self.monitor {
                m.poll();
                update_sensors(
                    &mut self.sensors,
                    m.values
                        .iter()
                        .map(|v| (v.group.as_str(), v.kind.as_str(), v.label.as_str(), v.value)),
                );
            }
            if has("gpu_stats") || has("vram") {
                let devices = self.gpu.sample_devices();
                self.gpu_busy = devices
                    .iter()
                    .filter_map(|d| {
                        if let Activity::Busy(n) = d.activity {
                            Some(n)
                        } else {
                            None
                        }
                    })
                    .max();
                self.gpu_used = sum(devices.iter().filter_map(|d| d.observed.vram));
            }
            if let Some(q) = &mut self.vram {
                self.game_vram = None;
                if q.collect() {
                    q.wide_values(0, |name, n| {
                        if process_id(name).and_then(|id| u32::try_from(id).ok()) == Some(pid) {
                            let total = self.game_vram.get_or_insert(0);
                            *total = total.saturating_add(n as u64);
                        }
                    });
                }
            }
        }
        let mut rss = None;
        let mut read = None;
        let mut write = None;
        let read_io = has("io_read");
        let write_io = has("io_write");
        if (has("procmem") || (has("procmem_shared") && slow) || read_io || write_io)
            && let Some(h) = Handle::open(pid as i32, 0)
            && let Some(ticks) = h.ticks()
        {
            let mut mem = PROCESS_MEMORY_COUNTERS::default();
            if has("procmem")
                && unsafe {
                    K32GetProcessMemoryInfo(
                        h.0,
                        &mut mem,
                        size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                    )
                } != 0
            {
                rss = Some(mem.WorkingSetSize as u64);
            }
            if has("procmem_shared") && slow {
                self.shared = working_set(pid as i32, ticks).map(|v| v.1);
            }
            let mut io = IO_COUNTERS::default();
            if (read_io || write_io) && unsafe { GetProcessIoCounters(h.0, &mut io) } != 0 {
                let now = Instant::now();
                if let Some((id, t, r, w)) =
                    self.prev_io
                        .replace((ticks, now, io.ReadTransferCount, io.WriteTransferCount))
                    && ticks == id
                {
                    let elapsed = now.duration_since(t).as_secs_f64().max(0.001);
                    read = read_io.then(|| {
                        fmt::rate(io.ReadTransferCount.saturating_sub(r) as f64 / elapsed)
                    });
                    write = write_io.then(|| {
                        fmt::rate(io.WriteTransferCount.saturating_sub(w) as f64 / elapsed)
                    });
                }
            }
        }
        let theme = &THEMES[p.theme];
        let mut lines = vec![];
        for &k in &p.metrics {
            let f = frame.as_ref();
            let number = |n: Option<f64>, unit: &str| {
                n.filter(|v| v.is_finite()).map(|v| format!("{v:.1}{unit}"))
            };
            let (title, value) = match k {
                "fps" => ("FPS", f.map(|f| format!("{:.0}", f.fps))),
                "frametime" => ("FRAME", number(f.map(|v| v.ms), " ms")),
                "frame_timing" => (
                    "MS",
                    f.map(|_| {
                        self.history
                            .iter()
                            .rev()
                            .take(30)
                            .rev()
                            .map(|v| {
                                ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
                                    [((v.1 / 4.) as usize).min(7)]
                            })
                            .collect()
                    }),
                ),
                "fps_metrics=avg,0.01,0.001" => (
                    "AVG / LOWS",
                    f.map(|_| {
                        let mut fps = self.history.iter().map(|v| v.0).collect::<Vec<_>>();
                        fps.sort_unstable_by(f64::total_cmp);
                        let n = fps.len();
                        format!(
                            "{:.0} / {:.0} / {:.0}",
                            fps.iter().sum::<f64>() / n as f64,
                            fps[n / 100],
                            fps[n / 1000]
                        )
                    }),
                ),
                "engine_version" => ("API", f.map(|v| v.api.into())),
                "resolution" => (
                    "WINDOW",
                    (rect.right > 0).then(|| format!("{}×{}", rect.right, rect.bottom)),
                ),
                "gpu_stats" => ("GPU", self.gpu_busy.map(|v| format!("{v}%"))),
                "vram" => ("VRAM", self.gpu_used.map(|v| fmt::bytes(v as i64))),
                "proc_vram" => ("GAME VRAM", self.game_vram.map(|v| fmt::bytes(v as i64))),
                "cpu_stats" => ("CPU", number(Some(self.resources.cpu_total), "%")),
                "cpu_mhz" => (
                    "CPU",
                    number(
                        self.resources
                            .core_mhz
                            .iter()
                            .copied()
                            .reduce(f64::max)
                            .filter(|v| *v > 0.),
                        " MHz",
                    ),
                ),
                "core_load" => (
                    "CORES",
                    Some(
                        self.resources
                            .cpu_cores
                            .iter()
                            .map(|n| format!("{n:.0}"))
                            .collect::<Vec<_>>()
                            .join(" "),
                    ),
                ),
                "ram" => ("RAM", Some(fmt::bytes(self.resources.mem.used as i64))),
                "swap" => (
                    "PAGE",
                    Some(fmt::bytes(self.resources.mem.swap_used as i64)),
                ),
                "procmem" => ("GAME", rss.map(|v| fmt::bytes(v as i64))),
                "procmem_shared" => ("SHARED", self.shared.map(|v| fmt::bytes(v as i64))),
                "io_read" => ("READ", read.clone()),
                "io_write" => ("WRITE", write.clone()),
                "network" => (
                    "NET",
                    Some(format!(
                        "↓{} ↑{}",
                        fmt::rate(self.resources.rx_rate),
                        fmt::rate(self.resources.tx_rate)
                    )),
                ),
                "battery" => {
                    let mut s = SYSTEM_POWER_STATUS::default();
                    (
                        "BAT",
                        (unsafe { GetSystemPowerStatus(&mut s) } != 0
                            && s.BatteryLifePercent <= 100)
                            .then(|| format!("{}%", s.BatteryLifePercent)),
                    )
                }
                "battery_watt" => ("BAT", number(battery_watts(), " W")),
                "time" => (
                    "TIME",
                    glib::DateTime::now_local()
                        .ok()
                        .and_then(|d| d.format("%H:%M:%S").ok())
                        .map(|s| s.to_string()),
                ),
                _ => {
                    let Some(metric) = self.sensors.iter().find(|m| m.key == k) else {
                        continue;
                    };
                    (metric.title, number(metric.value, metric.unit))
                }
            };
            let color = if k.starts_with("gpu") || k.contains("vram") {
                theme.c3
            } else {
                theme.c2
            };
            let v = value.unwrap_or_else(|| "—".into());
            lines.push(format!(
                "<span foreground=\"{color}\">{title}</span> {}",
                glib::markup_escape_text(&v)
            ));
        }
        lines.join(if p.horizontal { "   " } else { "\n" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_sensors_keep_maxima_and_expire() {
        let mut metrics: Vec<_> = [
            "gpu_temp",
            "gpu_mem_temp",
            "gpu_junction_temp",
            "cpu_temp",
            "fps",
        ]
        .into_iter()
        .filter_map(SensorMetric::new)
        .collect();
        assert_eq!(metrics.len(), 4);
        update_sensors(
            &mut metrics,
            [
                ("GPU 0", "Temperature", "Hot Spot", 79.),
                ("GPU 0", "Temperature", "Memory", 67.),
                ("GPU 1", "Temperature", "MEMORY", 70.),
                ("GPU 0", "Clock", "Memory", 1100.),
                ("CPU", "Temperature", "Core", 50.),
            ]
            .into_iter(),
        );
        assert_eq!(
            metrics.iter().map(|m| m.value).collect::<Vec<_>>(),
            [Some(79.), Some(70.), Some(79.), Some(50.)]
        );
        update_sensors(
            &mut metrics,
            [("GPU", "Temperature", "Memory", f64::NAN)].into_iter(),
        );
        assert!(metrics.iter().all(|m| m.value.is_none()));
    }
    #[test]
    fn clock_power_and_fan_filters_do_not_cross_devices() {
        let mut metrics: Vec<_> = [
            "gpu_voltage",
            "gpu_core_clock",
            "gpu_mem_clock",
            "gpu_fan",
            "gpu_power_limit",
            "gpu_power",
            "cpu_power",
        ]
        .into_iter()
        .filter_map(SensorMetric::new)
        .collect();
        update_sensors(
            &mut metrics,
            [
                ("GPU", "Voltage", "Chip", 1.1),
                ("GPU", "Clock", "Core", 1200.),
                ("GPU", "Clock", "Memory", 800.),
                ("GPU", "Fan", "Fan", 750.),
                ("GPU", "Power", "Limit", 75.),
                ("GPU", "Power", "Total", 80.),
                ("CPU", "Power", "Package", 52.),
            ]
            .into_iter(),
        );
        assert_eq!(
            metrics.iter().map(|m| m.value.unwrap()).collect::<Vec<_>>(),
            [1.1, 1200., 800., 750., 75., 80., 52.]
        );
    }
}
