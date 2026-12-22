#[path = "amd.rs"]
mod amd;
use crate::nvml::Nvml;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Power::*;
use wmi::{COMLibrary, WMIConnection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorKind {
    Power,
    Temp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RaplSetup {
    NotSetUp,
    NeedsRelogin,
    NeedsApply,
}

pub struct Sensor {
    pub kind: SensorKind,
    pub group: String,
    pub source: String,
    pub label: String,
    pub what: String,
    pub path: PathBuf,
    pub value: f64,
    pub low: f64,
    pub peak: f64,
    pub high: f64,
    pub crit: f64,
    pub locked: bool,
    pub note: Option<String>,
    sum: f64,
    count: u64,
}
impl Sensor {
    pub fn avg(&self) -> f64 {
        self.sum / self.count as f64
    }
    fn update(&mut self, v: f64) {
        self.value = v;
        if v.is_finite() {
            self.low = self.low.min(v);
            self.peak = self.peak.max(v);
            self.sum += v;
            self.count += 1;
        }
    }
}
#[derive(Default)]
pub(crate) struct Battery {
    pub changed: bool,
    pub level: Option<u8>,
    pub points: VecDeque<(i64, u8, bool)>,
    ac: bool,
    gap: bool,
}
impl Battery {
    pub fn interrupt(&mut self) {
        self.gap = true;
    }
    pub fn summary(&self) -> String {
        let status = if self.ac { "Plugged in" } else { "On battery" };
        let level = self.level.unwrap_or_default();
        let delta = self
            .points
            .front()
            .map_or(0, |(_, old, _)| level as i16 - *old as i16);
        format!("Battery  ·  {level}%  ·  {status}  ·  {delta:+} pp")
    }
    fn refresh(&mut self) {
        let mut status = SYSTEM_POWER_STATUS::default();
        let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
        self.level = (ok && status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent);
        let ac = status.ACLineStatus == 1;
        self.gap |= self.ac != ac;
        self.ac = ac;
        let now = gtk::glib::monotonic_time();
        self.changed = self.gap
            || self
                .points
                .back()
                .is_none_or(|p| p.1 != status.BatteryLifePercent || now - p.0 >= 15_000_000);
        if !self.changed {
            return;
        }
        while self.points.front().is_some_and(|p| now - p.0 > 600_000_000) {
            self.points.pop_front();
        }
        if let Some(level) = self.level {
            self.points.push_back((now, level, self.gap));
            self.gap = false;
        } else {
            self.gap = true;
        }
    }
}
pub(crate) fn battery_watts() -> Option<f64> {
    let mut s = SYSTEM_BATTERY_STATE::default();
    if unsafe {
        CallNtPowerInformation(
            SystemBatteryState,
            std::ptr::null(),
            0,
            std::ptr::addr_of_mut!(s).cast(),
            size_of_val(&s) as u32,
        )
    } != 0
        || !s.BatteryPresent
        || s.Rate == u32::MAX
    {
        return None;
    }
    let watts = (s.Rate as i32).unsigned_abs() as f64 / 1000.;
    (watts < 2000.).then_some(watts)
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Zone {
    instance_name: String,
    current_temperature: u32,
    critical_trip_point: Option<u32>,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Reading {
    identifier: String,
    name: String,
    sensor_type: String,
    value: Option<f64>,
}

pub(crate) struct Value {
    pub id: String,
    pub label: String,
    pub group: String,
    pub kind: String,
    pub source: &'static str,
    pub value: f64,
    critical: f64,
}
impl Value {
    fn new(
        id: String,
        group: String,
        label: String,
        kind: &str,
        source: &'static str,
        value: f64,
    ) -> Self {
        Self {
            id,
            group,
            label,
            kind: kind.into(),
            source,
            value,
            critical: f64::NAN,
        }
    }
}
fn celsius(raw: u32) -> f64 {
    let v = raw as f64 / 10. - 273.15;
    if (-80.0..=200.).contains(&v) {
        v
    } else {
        f64::NAN
    }
}
fn readings(
    acpi: Option<&WMIConnection>,
    lhm: Option<&WMIConnection>,
    nv: Option<&std::rc::Rc<Nvml>>,
    adl: Option<&amd::Adl>,
) -> Vec<Value> {
    let mut result = Vec::new();
    if let Some(conn)=acpi && let Ok(rows)=conn.raw_query::<Zone>("SELECT InstanceName, CurrentTemperature, CriticalTripPoint FROM MSAcpi_ThermalZoneTemperature"){
        for row in rows{
            let label=row.instance_name.rsplit('\\').next().unwrap_or("Zone").to_string();
            let mut v=Value::new(row.instance_name,"Thermal zones".into(),label,"Temperature","ACPI",celsius(row.current_temperature));
            v.critical=row.critical_trip_point.map_or(f64::NAN,celsius);
            result.push(v);
        }
    }
    if let Some(conn) = lhm
        && let Ok(rows) =
            conn.raw_query::<Reading>("SELECT Identifier, Name, SensorType, Value FROM Sensor")
    {
        for row in rows {
            let group = row
                .identifier
                .trim_start_matches('/')
                .split('/')
                .take(2)
                .collect::<Vec<_>>()
                .join(" ");
            result.push(Value::new(
                row.identifier,
                group,
                row.name,
                &row.sensor_type,
                "LHM",
                row.value.unwrap_or(f64::NAN),
            ));
        }
    }
    if let Some(api) = adl {
        api.append(&mut result);
    }
    if let Some(api) = nv {
        for i in 0..api.count().unwrap_or(0).min(32) {
            let Some(d) = api.device(i) else { continue };
            let name = d.name().unwrap_or_else(|| format!("GPU {i}"));
            let group = format!("GPU {i}");
            if d.has_temperature() {
                result.push(Value::new(
                    format!("nv/{i}/temp"),
                    group.clone(),
                    name.clone(),
                    "Temperature",
                    "NVML",
                    d.temperature(),
                ));
            }
            if d.has_power() {
                result.push(Value::new(
                    format!("nv/{i}/power"),
                    group,
                    name,
                    "Power",
                    "NVML",
                    d.power(),
                ));
            }
        }
    }
    if let Some(watts) = battery_watts() {
        result.push(Value::new(
            "battery".into(),
            "Battery".into(),
            "Charge / discharge".into(),
            "Power",
            "Windows",
            watts,
        ));
    }
    result.sort_by(|a, b| a.id.cmp(&b.id));
    result
}

// COM and driver calls live on a single worker, with at most one request in flight.
pub(crate) struct Monitor {
    tx: SyncSender<()>,
    rx: Receiver<Vec<Value>>,
    pending: bool,
    pub values: Vec<Value>,
    last: Option<Instant>,
}
impl Monitor {
    pub fn new() -> Self {
        let (tx, requests) = mpsc::sync_channel::<()>(1);
        let (output, rx) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("zentop-sensors".into())
            .spawn(move || {
                let com = COMLibrary::new().ok();
                let mut acpi = None;
                let mut lhm = None;
                let mut next = Instant::now();
                let mut nv = None;
                let mut adl = None;
                while requests.recv().is_ok() {
                    if Instant::now() >= next {
                        acpi = com
                            .and_then(|c| WMIConnection::with_namespace_path(r"ROOT\WMI", c).ok());
                        lhm = com.and_then(|c| {
                            WMIConnection::with_namespace_path(r"ROOT\LibreHardwareMonitor", c).ok()
                        });
                        if adl.is_none() {
                            adl = amd::Adl::open();
                        }
                        if let Some(api) = &mut adl {
                            api.detect();
                        }
                        if nv.is_none() {
                            nv = Nvml::open();
                        }
                        next = Instant::now() + Duration::from_secs(30);
                    }
                    if output
                        .send(readings(
                            acpi.as_ref(),
                            lhm.as_ref(),
                            nv.as_ref(),
                            adl.as_ref(),
                        ))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        Self {
            tx,
            rx,
            pending: false,
            values: vec![],
            last: None,
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Ok(data) = self.rx.try_recv() {
            self.pending = false;
            self.values = data;
            self.last = Some(Instant::now());
            changed = true;
        }
        if self
            .last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(5))
        {
            for v in &mut self.values {
                v.value = f64::NAN;
            }
        }
        if !self.pending {
            self.pending = self.tx.try_send(()).is_ok();
        }
        changed
    }
}
pub struct SensorHub {
    pub power: Vec<Sensor>,
    pub temps: Vec<Sensor>,
    pub rapl_locked: bool,
    pub group_title: HashMap<String, String>,
    pub group_device: HashMap<String, String>,
    pub(crate) batteries: Vec<Battery>,
    monitor: Monitor,
    ids: Vec<String>,
    fresh: bool,
}
impl Default for SensorHub {
    fn default() -> Self {
        Self::new()
    }
}
impl SensorHub {
    pub fn new() -> Self {
        let mut monitor = Monitor::new();
        monitor.poll();
        Self {
            power: vec![],
            temps: vec![],
            rapl_locked: false,
            group_title: HashMap::new(),
            group_device: HashMap::new(),
            batteries: vec![],
            monitor,
            ids: vec![],
            fresh: false,
        }
    }
    pub fn group_rank(group: &str) -> usize {
        if group.contains("cpu") || group.starts_with("AMD CPU") {
            0
        } else if group.contains("gpu") || group.starts_with("GPU") || group.starts_with("AMD GPU")
        {
            1
        } else {
            2
        }
    }
    pub fn rapl_setup() -> RaplSetup {
        RaplSetup::NotSetUp
    }
    pub(crate) fn probing(&self) -> bool {
        self.monitor.last.is_none()
    }
    pub fn topology_changed(&mut self) -> bool {
        let first = self.probing();
        self.fresh = self.monitor.poll();
        self.fresh
            && (first
                || self
                    .monitor
                    .values
                    .iter()
                    .filter(|v| matches!(v.kind.as_str(), "Power" | "Temperature"))
                    .map(|v| &v.id)
                    .ne(self.ids.iter()))
    }
    pub fn discover(&mut self) {
        self.power.clear();
        self.temps.clear();
        self.ids.clear();
        if self.batteries.is_empty() {
            self.batteries.push(Battery::default());
        }
        for v in &self.monitor.values {
            let (kind, rows) = match v.kind.as_str() {
                "Power" => (SensorKind::Power, &mut self.power),
                "Temperature" => (SensorKind::Temp, &mut self.temps),
                _ => continue,
            };
            self.ids.push(v.id.clone());
            let what = match v.source {
                "ACPI" => "Firmware thermal zone",
                "Windows" => "Battery power, absolute rate",
                "AMD ADL" => "AMD driver sensor",
                "NVML" => "NVIDIA GPU",
                _ => "LibreHardwareMonitor",
            };
            rows.push(Sensor {
                kind,
                group: v.group.clone(),
                source: v.source.into(),
                label: v.label.clone(),
                what: what.into(),
                path: v.id.clone().into(),
                value: f64::NAN,
                low: f64::NAN,
                peak: f64::NAN,
                high: f64::NAN,
                crit: v.critical,
                locked: false,
                note: None,
                sum: 0.,
                count: 0,
            });
        }
    }
    pub fn sample(&mut self, kind: SensorKind) {
        if kind == SensorKind::Power {
            for b in &mut self.batteries {
                b.refresh();
            }
        }
        let (rows, key) = match kind {
            SensorKind::Power => (&mut self.power, "Power"),
            SensorKind::Temp => (&mut self.temps, "Temperature"),
        };
        for (sensor, v) in rows
            .iter_mut()
            .zip(self.monitor.values.iter().filter(|v| v.kind == key))
        {
            if self.fresh {
                sensor.update(v.value);
            } else if !v.value.is_finite() {
                sensor.value = f64::NAN;
            }
        }
    }
}

#[test]
fn first_empty_probe_finishes_discovery_and_retries() {
    let mut hub = SensorHub::new();
    let (send, rx) = mpsc::sync_channel(1);
    hub.monitor.rx = rx;
    send.send(vec![]).unwrap();
    assert!(hub.topology_changed());
    hub.discover();
    send.send(vec![]).unwrap();
    assert!(!hub.topology_changed());
    send.send(vec![Value::new(
        "adl/0/33".into(),
        "AMD CPU 0".into(),
        "CPU".into(),
        "Power",
        "AMD ADL",
        23.,
    )])
    .unwrap();
    assert!(hub.topology_changed());
    hub.discover();
    hub.sample(SensorKind::Power);
    assert_eq!(hub.power[0].value, 23.);
    assert_eq!(hub.power[0].source, "AMD ADL");
}
