use super::{Ink, Profile, THEMES, fmt};
use crate::{
    counters::Query,
    gpu_memory::{Activity, GpuMemorySampler},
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
struct Data {
    resources: ResourcesSampler,
    gpu: GpuMemorySampler,
    monitor: Option<Monitor>,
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
        let sensors = p.metrics.iter().any(|k| {
            matches!(
                *k,
                "gpu_temp"
                    | "gpu_core_clock"
                    | "gpu_mem_clock"
                    | "gpu_power"
                    | "cpu_temp"
                    | "cpu_power"
                    | "gpu_fan"
                    | "gpu_voltage"
                    | "gpu_mem_temp"
                    | "gpu_junction_temp"
                    | "gpu_power_limit"
            )
        });
        Self {
            resources: ResourcesSampler::new(),
            gpu: GpuMemorySampler::new(),
            monitor: sensors.then(Monitor::new),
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
    fn sensor(&self, gpu: bool, kind: &str, filter: &str) -> Option<f64> {
        self.monitor
            .as_ref()?
            .values
            .iter()
            .filter(|v| {
                let group = v.group.to_lowercase();
                let label = v.label.to_lowercase();
                let hardware = if gpu {
                    group.contains("gpu")
                } else {
                    group.contains("cpu")
                };
                hardware && v.kind == kind && v.value.is_finite() && label.contains(filter)
            })
            .map(|v| v.value)
            .reduce(f64::max)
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
                let prefix = format!("pid_{pid}_");
                if q.collect() {
                    q.values(0, |name, n| {
                        if name.starts_with(&prefix) {
                            *self.game_vram.get_or_insert(0) += n as u64;
                        }
                    });
                }
            }
        }
        let mut rss = None;
        let mut read = None;
        let mut write = None;
        if (has("procmem") || has("procmem_shared") || has("io_read") || has("io_write"))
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
            if unsafe { GetProcessIoCounters(h.0, &mut io) } != 0 {
                let now = Instant::now();
                if let Some((id, t, r, w)) =
                    self.prev_io
                        .replace((ticks, now, io.ReadTransferCount, io.WriteTransferCount))
                    && ticks == id
                {
                    let elapsed = now.duration_since(t).as_secs_f64().max(0.001);
                    read = Some(fmt::rate(
                        io.ReadTransferCount.saturating_sub(r) as f64 / elapsed,
                    ));
                    write = Some(fmt::rate(
                        io.WriteTransferCount.saturating_sub(w) as f64 / elapsed,
                    ));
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
                "gpu_temp" => ("GPU", number(self.sensor(true, "Temperature", ""), "°C")),
                "gpu_mem_temp" => (
                    "VRAM",
                    number(self.sensor(true, "Temperature", "memory"), "°C"),
                ),
                "gpu_junction_temp" => (
                    "HOTSPOT",
                    number(self.sensor(true, "Temperature", "hot spot"), "°C"),
                ),
                "gpu_voltage" => ("GPU", number(self.sensor(true, "Voltage", ""), " V")),
                "gpu_core_clock" => ("GPU", number(self.sensor(true, "Clock", "core"), " MHz")),
                "gpu_mem_clock" => ("VRAM", number(self.sensor(true, "Clock", "memory"), " MHz")),
                "gpu_fan" => ("FAN", number(self.sensor(true, "Fan", ""), " RPM")),
                "gpu_power_limit" => ("LIMIT", number(self.sensor(true, "Power", "limit"), " W")),
                "gpu_power" => ("GPU", number(self.sensor(true, "Power", ""), " W")),
                "cpu_power" => ("CPU", number(self.sensor(false, "Power", ""), " W")),
                "cpu_temp" => ("CPU", number(self.sensor(false, "Temperature", ""), "°C")),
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
                _ => continue,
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
