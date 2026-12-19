mod battery;
use crate::hw_info::HwInfo;
use crate::nvml::{Nvml, NvmlDevice};
use crate::proc_reader::ProcReader;
use battery::Battery;
use gtk::glib::monotonic_time;
use rustix::fs::{Access, access};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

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

enum ReadMode {
    Direct,
    Energy {
        previous: Option<(i64, i64)>,
        wrap: i64,
    },
    CurrentVoltage(ProcReader),
    NvmlPower(NvmlDevice),
    NvmlTemp(NvmlDevice),
}

pub struct Sensor {
    pub kind: SensorKind,
    pub group: String,
    pub source: String,
    pub label: String,
    pub what: String,
    pub value: f64,
    pub low: f64,
    pub peak: f64,
    pub high: f64,
    pub crit: f64,
    pub sum: f64,
    pub samples: u64,
    pub locked: bool,
    pub note: Option<String>,
    pub path: PathBuf,
    mode: ReadMode,
    reader: Option<ProcReader>,
    status: Option<ProcReader>,
    scale: f64,
    dev_dir: Option<PathBuf>,
}

impl Sensor {
    fn new(kind: SensorKind, group: &str, source: &str, label: String, path: PathBuf) -> Self {
        Self {
            kind,
            group: group.into(),
            source: source.into(),
            label,
            what: String::new(),
            value: f64::NAN,
            low: f64::INFINITY,
            peak: f64::NEG_INFINITY,
            high: f64::NAN,
            crit: f64::NAN,
            sum: 0.0,
            samples: 0,
            locked: false,
            note: None,
            path,
            mode: ReadMode::Direct,
            reader: None,
            status: None,
            scale: 1.0,
            dev_dir: None,
        }
    }

    pub fn mode_is_energy(&self) -> bool {
        matches!(self.mode, ReadMode::Energy { .. })
    }

    pub fn avg(&self) -> f64 {
        if self.samples == 0 {
            f64::NAN
        } else {
            self.sum / self.samples as f64
        }
    }

    fn sample(&mut self, now: i64) {
        if self.locked {
            return;
        }
        self.value = self.read(now);
        if !self.value.is_nan() {
            self.low = self.low.min(self.value);
            self.peak = self.peak.max(self.value);
            self.sum += self.value;
            self.samples += 1;
        }
    }

    fn read(&mut self, now: i64) -> f64 {
        match &self.mode {
            ReadMode::NvmlPower(device) => return device.power(),
            ReadMode::NvmlTemp(device) => return device.temperature(),
            _ => {}
        }
        if let Some(status) = &mut self.status {
            self.note = status.read(true).then(|| {
                String::from_utf8_lossy(status.bytes())
                    .trim()
                    .to_lowercase()
            });
        }
        let reading = self.reader.as_mut().and_then(read_number);
        if let ReadMode::Energy { previous, wrap } = &mut self.mode {
            // Never interpret a failed counter read as a wrap, or span a gap.
            let Some(value) = reading.filter(|&n| n >= 0 && (*wrap <= 0 || n <= *wrap)) else {
                *previous = None;
                return f64::NAN;
            };
            let Some((old, sampled_at)) = previous.replace((value, now)) else {
                return f64::NAN;
            };
            let mut delta = i128::from(value) - i128::from(old);
            if delta < 0 && *wrap > 0 {
                delta += i128::from(*wrap);
            }
            return if delta >= 0 && now > sampled_at {
                delta as f64 / (now - sampled_at) as f64
            } else {
                f64::NAN
            };
        }
        let Some(value) = reading else {
            return f64::NAN;
        };
        match &mut self.mode {
            ReadMode::CurrentVoltage(voltage) => read_number(voltage).map_or(f64::NAN, |volt| {
                (value as f64 * volt as f64).abs() * self.scale
            }),
            _ if self.kind == SensorKind::Power => (value as f64).abs() * self.scale,
            _ => value as f64 * self.scale,
        }
    }
}

pub struct SensorHub {
    pub power: Vec<Sensor>,
    pub(crate) batteries: Vec<Battery>,
    pub temps: Vec<Sensor>,
    pub rapl_locked: bool,
    pub group_title: HashMap<String, String>,
    pub group_device: HashMap<String, String>,
    sys_root: PathBuf,
    hw_info: HwInfo,
    topology: Option<[Vec<String>; 4]>,
    nvml: Option<Rc<Nvml>>,
}

impl Default for SensorHub {
    fn default() -> Self {
        let sys_root =
            std::env::var_os("ZENTOP_SYSFS").map_or_else(|| "/sys".into(), PathBuf::from);
        let root = std::env::var_os("ZENTOP_TESTROOT").map_or_else(|| "/".into(), PathBuf::from);
        Self::with_roots(sys_root, root)
    }
}

impl SensorHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_roots(sys_root: impl Into<PathBuf>, root: impl Into<PathBuf>) -> Self {
        let sys_root = sys_root.into();
        let hw_info = HwInfo::with_roots(sys_root.clone(), root);
        Self {
            power: Vec::new(),
            batteries: Vec::new(),
            temps: Vec::new(),
            rapl_locked: false,
            group_title: HashMap::new(),
            group_device: HashMap::new(),
            sys_root,
            hw_info,
            topology: None,
            nvml: None,
        }
    }

    pub fn topology_changed(&mut self) -> bool {
        let mut lists = ["hwmon", "power_supply", "powercap", "thermal"]
            .map(|name| list_dir(&self.sys_root.join("class").join(name)));
        lists[3].retain(|name| name.starts_with("thermal_zone"));
        // A hotplugged core may add a channel without adding a hwmon device.
        // Compare filenames only on the existing topology poll, never readings.
        let base = self.sys_root.join("class/hwmon");
        let chips = &mut lists[0];
        for i in 0..chips.len() {
            let dir = base.join(&chips[i]);
            for file in list_dir(&dir) {
                if file.ends_with("_input") || file.ends_with("_average") {
                    chips.push(format!("{}/{file}", chips[i]));
                }
            }
        }
        if self.topology.as_ref() == Some(&lists) {
            return false;
        }
        self.topology = Some(lists);
        true
    }

    pub fn discover(&mut self) {
        self.batteries.clear();
        self.power.clear();
        self.temps.clear();
        self.rapl_locked = false;
        self.topology_changed();
        let base = self.sys_root.join("class/hwmon");
        let mut counts = HashMap::new();
        for entry in list_dir(&base) {
            let dir = base.join(&entry);
            let name = read_line(dir.join("name")).unwrap_or(entry);
            let count = counts.entry(name.clone()).or_insert(0);
            *count += 1;
            self.discover_hwmon(&dir, &name, *count);
        }
        self.discover_rapl();
        self.discover_batteries();
        self.discover_thermal_zones(&counts);
        self.discover_nvml();
        self.identify();
    }

    pub fn sample(&mut self, kind: SensorKind) {
        self.sample_at(kind, monotonic_time());
    }

    fn sample_at(&mut self, kind: SensorKind, now: i64) {
        let sensors = match kind {
            SensorKind::Power => &mut self.power,
            SensorKind::Temp => &mut self.temps,
        };
        for sensor in sensors {
            sensor.sample(now);
        }
        if kind == SensorKind::Power {
            for battery in &mut self.batteries {
                battery.sample(now, &self.power);
            }
        }
    }

    fn attach(&mut self, mut sensor: Sensor) -> bool {
        sensor.locked = access(&sensor.path, Access::READ_OK).is_err();
        if !sensor.locked {
            sensor.reader = Some(ProcReader::new(&sensor.path, 64));
        }
        let locked = sensor.locked;
        match sensor.kind {
            SensorKind::Power => self.power.push(sensor),
            SensorKind::Temp => self.temps.push(sensor),
        }
        locked
    }

    fn discover_hwmon(&mut self, dir: &Path, name: &str, nth: usize) {
        let group = group_for(name, dir, nth);
        let files = list_dir(dir);
        let temp_count = files
            .iter()
            .filter(|file| channel_index(file, "temp", "_input").is_some())
            .count();
        for file in files {
            let path = dir.join(&file);
            let mut sensor = if let Some(index) = channel_index(&file, "temp", "_input") {
                let label =
                    read_line(dir.join(format!("temp{index}_label"))).unwrap_or_else(|| {
                        if temp_count == 1 {
                            "Temperature".into()
                        } else {
                            format!("Temp {index}")
                        }
                    });
                let mut sensor = Sensor::new(SensorKind::Temp, &group, name, label, path);
                sensor.scale = 0.001;
                sensor.high = threshold(dir.join(format!("temp{index}_max")));
                sensor.crit = threshold(dir.join(format!("temp{index}_crit")));
                sensor
            } else if let Some(index) = channel_index(&file, "power", "_input")
                .or_else(|| channel_index(&file, "power", "_average"))
            {
                if file.ends_with("_average") && dir.join(format!("power{index}_input")).exists() {
                    continue;
                }
                let label = read_line(dir.join(format!("power{index}_label")))
                    .unwrap_or_else(|| format!("Power {index}"));
                let mut sensor = Sensor::new(SensorKind::Power, &group, name, label, path);
                sensor.scale = 0.000001;
                sensor
            } else if let Some(index) = channel_index(&file, "energy", "_input") {
                let label = read_line(dir.join(format!("energy{index}_label")))
                    .unwrap_or_else(|| format!("Energy {index}"));
                let mut sensor = Sensor::new(SensorKind::Power, &group, name, label, path);
                sensor.mode = ReadMode::Energy {
                    previous: None,
                    wrap: 0,
                };
                sensor
            } else {
                continue;
            };
            sensor.dev_dir = Some(dir.to_owned());
            self.attach(sensor);
        }
    }

    fn discover_rapl(&mut self) {
        let base = self.sys_root.join("class/powercap");
        let zones = list_dir(&base);
        let have_msr = zones.iter().any(|zone| zone.starts_with("intel-rapl:"));
        for zone in zones {
            let dir = base.join(&zone);
            let path = dir.join("energy_uj");
            if !path.exists() || (have_msr && zone.starts_with("intel-rapl-mmio")) {
                continue;
            }
            let zone = read_line(dir.join("name")).unwrap_or(zone);
            let (group, label) = match zone.as_str() {
                "package-0" => ("CPU", "Package".into()),
                "core" => ("CPU", "Cores".into()),
                "uncore" => ("CPU", "Uncore / iGPU".into()),
                "dram" => ("Memory", "DRAM".into()),
                "psys" => ("Platform", "Whole platform (psys)".into()),
                zone if zone.starts_with("package") => {
                    ("CPU", format!("Package {}", zone.get(8..).unwrap_or("")))
                }
                _ => ("RAPL", zone),
            };
            let mut sensor = Sensor::new(SensorKind::Power, group, "RAPL", label, path);
            let wrap = read_line(dir.join("max_energy_range_uj"))
                .and_then(|text| text.parse().ok())
                .unwrap_or(0);
            sensor.mode = ReadMode::Energy {
                previous: None,
                wrap,
            };
            let locked = self.attach(sensor);
            self.rapl_locked |= locked;
        }
    }

    fn discover_batteries(&mut self) {
        let base = self.sys_root.join("class/power_supply");
        for name in list_dir(&base) {
            let dir = base.join(&name);
            if read_line(dir.join("type")).as_deref() != Some("Battery")
                || read_line(dir.join("scope")).as_deref() == Some("Device")
            {
                continue;
            }
            if dir.join("capacity").is_file() {
                self.batteries.push(Battery::new(&name, dir.clone()));
            }
            let power = dir.join("power_now");
            let current = dir.join("current_now");
            let voltage = dir.join("voltage_now");
            let (path, scale, mode) = if power.exists() {
                (power, 0.000001, ReadMode::Direct)
            } else if current.exists() && voltage.exists() {
                (
                    current,
                    1e-12,
                    ReadMode::CurrentVoltage(ProcReader::new(voltage, 64)),
                )
            } else {
                continue;
            };
            let mut sensor = Sensor::new(SensorKind::Power, "Battery", &name, name.clone(), path);
            sensor.mode = mode;
            sensor.scale = scale;
            let status = dir.join("status");
            if status.exists() {
                sensor.status = Some(ProcReader::new(status, 64));
            }
            sensor.dev_dir = Some(dir);
            self.attach(sensor);
        }
    }

    fn discover_thermal_zones(&mut self, hwmon_names: &HashMap<String, usize>) {
        let base = self.sys_root.join("class/thermal");
        for name in list_dir(&base) {
            if !name.starts_with("thermal_zone") {
                continue;
            }
            let dir = base.join(&name);
            let label = read_line(dir.join("type")).unwrap_or_else(|| name.clone());
            if hwmon_names.contains_key(&label) || label == "x86_pkg_temp" {
                continue;
            }
            let mut sensor = Sensor::new(
                SensorKind::Temp,
                "Thermal zones",
                &name,
                label,
                dir.join("temp"),
            );
            sensor.scale = 0.001;
            for file in list_dir(&dir) {
                if let Some(index) = channel_index(&file, "trip_point_", "_type")
                    && read_line(dir.join(&file)).as_deref() == Some("critical")
                {
                    sensor.crit = read_scaled(dir.join(format!("trip_point_{index}_temp")));
                    break;
                }
            }
            self.attach(sensor);
        }
    }

    fn discover_nvml(&mut self) {
        if self.sys_root != Path::new("/sys") {
            return;
        }
        if self.nvml.is_none() {
            self.nvml = Nvml::open();
        }
        let Some(api) = &self.nvml else { return };
        let Some(count) = api.count() else { return };
        for index in 0..count {
            let Some(device) = api.device(index) else {
                continue;
            };
            let name = device.name().unwrap_or_else(|| "NVIDIA GPU".into());
            let group = if count > 1 {
                format!("GPU {} {name}", index + 1)
            } else {
                format!("GPU {name}")
            };
            if device.has_power() {
                let mut sensor = Sensor::new(
                    SensorKind::Power,
                    &group,
                    "NVML",
                    "Board power".into(),
                    "NVML".into(),
                );
                sensor.mode = ReadMode::NvmlPower(device.clone());
                self.power.push(sensor);
            }
            if device.has_temperature() {
                let mut sensor = Sensor::new(
                    SensorKind::Temp,
                    &group,
                    "NVML",
                    "GPU".into(),
                    "NVML".into(),
                );
                sensor.mode = ReadMode::NvmlTemp(device);
                self.temps.push(sensor);
            }
        }
    }

    fn identify(&mut self) {
        self.group_title.clear();
        self.group_device.clear();
        for sensor in self.power.iter_mut().chain(&mut self.temps) {
            sensor.what = Self::describe(sensor);
            if self.group_title.contains_key(&sensor.group) {
                continue;
            }
            let (title, device) = identify_group(sensor, &self.hw_info);
            self.group_title.insert(sensor.group.clone(), title);
            self.group_device.insert(sensor.group.clone(), device);
        }
    }

    pub fn rapl_setup() -> RaplSetup {
        let rules = Path::new("/etc/udev/rules.d");
        if !rules.join("70-zentop-rapl.rules").exists()
            && !rules.join("70-intel-rapl.rules").exists()
        {
            return RaplSetup::NotSetUp;
        }
        let Some(group) = rapl_gid() else {
            return RaplSetup::NotSetUp;
        };
        if rustix::process::getgroups()
            .is_ok_and(|groups| groups.iter().any(|gid| gid.as_raw() == group))
        {
            RaplSetup::NeedsApply
        } else {
            RaplSetup::NeedsRelogin
        }
    }

    pub fn group_rank(group: &str) -> usize {
        const ORDER: [&str; 12] = [
            "CPU",
            "GPU",
            "Memory",
            "Platform",
            "Battery",
            "NVMe",
            "Disk",
            "Chipset",
            "Motherboard",
            "Wi-Fi",
            "ACPI",
            "Thermal zones",
        ];
        ORDER
            .iter()
            .position(|prefix| group.starts_with(prefix))
            .unwrap_or(ORDER.len())
    }

    pub fn describe(sensor: &Sensor) -> String {
        let label = sensor.label.as_str();
        let lower = label.to_lowercase();
        let source = sensor.source.to_lowercase();
        let number_start = label.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
        let number = label[number_start..].parse::<i32>().unwrap_or(-1);
        let power = sensor.kind == SensorKind::Power;
        match sensor.source.as_str() {
            "RAPL" => {
                return match label {
                    l if l.starts_with("Package") => {
                        "Whole CPU package: cores, cache, iGPU, memory controller"
                    }
                    "Cores" => "CPU cores only",
                    l if l.starts_with("Uncore") => "Integrated GPU and the rest of the uncore",
                    "DRAM" => "Memory (DRAM)",
                    _ if lower.contains("psys") => "Whole platform: processor, memory and more",
                    _ => "",
                }
                .into();
            }
            "NVML" => return graphics_name(power, "Whole graphics card", "GPU core").into(),
            _ => {}
        }
        if sensor.group == "Battery" {
            return "Charge / discharge rate".into();
        }
        if sensor.group == "Thermal zones" {
            return describe_zone(&lower).into();
        }

        match source.as_str() {
            "k10temp" | "zenpower" => match label {
                "Tctl" => "The value fans follow (on some Ryzen it includes an offset)",
                "Tdie" => "CPU die",
                _ if lower.starts_with("tccd") => {
                    return format!("Core complex die {number} (one chiplet of cores)");
                }
                l if l.starts_with("SVI2_P_Core") => "CPU cores, from the voltage regulator",
                l if l.starts_with("SVI2_P_SoC") => "SoC: memory controller, iGPU and I/O",
                _ => "",
            },
            "coretemp" => match label {
                l if l.starts_with("Package") => "Whole CPU package (the hottest core)",
                l if l.starts_with("Core") => return format!("CPU core {number}"),
                _ => "",
            },
            "zenergy" | "amd_energy" => {
                if lower.starts_with("esocket") {
                    "Whole CPU socket"
                } else if lower.starts_with("ecore") {
                    return format!("CPU core {number}");
                } else {
                    ""
                }
            }
            "amdgpu" | "radeon" => match label {
                "edge" => "GPU die, edge sensor",
                "junction" => "GPU hotspot: the hottest point on the die",
                "mem" => "Video memory (VRAM)",
                "PPT" | "slowPPT" => "Package power: on Ryzen APUs the whole chip, CPU + GPU",
                "fastPPT" => "Short-term package power limit tracking",
                _ => graphics_name(power, "Graphics power", "GPU"),
            },
            "nouveau" => graphics_name(power, "Whole graphics card", "GPU core"),
            "i915" | "xe" => graphics_name(power, "Graphics power", "GPU"),
            "nvme" => match (label, number) {
                ("Composite", _) => "Drive temperature it reports and throttles on",
                (_, 1) => "Usually the controller",
                (_, 2) => "Usually the flash memory (NAND)",
                _ => "Extra drive sensor",
            },
            "drivetemp" => "Drive temperature (SMART)",
            d if wifi_driver(d) => "Wi-Fi card",
            d if d.starts_with("pch_") => "Chipset (PCH)",
            "acpitz" => "Defined by the firmware: often a board or case estimate",
            "spd5118" | "jc42" => "Memory module (DIMM)",
            d if d == "cpu_thermal" || d.starts_with("via_cputemp") => "CPU",
            _ if sensor.group.starts_with("Motherboard") => describe_board(&label.to_uppercase()),
            _ => "",
        }
        .into()
    }
}

fn group_for(name: &str, dir: &Path, nth: usize) -> String {
    let lower = name.to_lowercase();
    let group = match lower.as_str() {
        "k10temp" | "zenpower" | "coretemp" | "amd_energy" | "zenergy" | "cpu_thermal" => {
            "CPU".into()
        }
        n if n.starts_with("via_cputemp") => "CPU".into(),
        "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => "GPU".into(),
        "nvme" => format!(
            "NVMe {}",
            read_line(dir.join("device/model")).unwrap_or_else(|| "SSD".into())
        ),
        "drivetemp" => format!(
            "Disk {}",
            read_line(dir.join("device/model")).unwrap_or_default()
        ),
        "acpitz" => "ACPI".into(),
        n if n.starts_with("pch_") => "Chipset".into(),
        n if wifi_driver(n) => "Wi-Fi".into(),
        "spd5118" | "jc42" => "Memory".into(),
        "gigabyte_wmi" | "dell_smm" | "thinkpad" => "Motherboard".into(),
        n if ["nct", "it87", "asus", "f718"]
            .iter()
            .any(|prefix| n.starts_with(prefix)) =>
        {
            "Motherboard".into()
        }
        n if n.starts_with("bat") => "Battery".into(),
        _ => name.to_owned(),
    };
    if nth > 1 {
        format!("{} {nth}", group.trim())
    } else {
        group.trim().to_owned()
    }
}

fn wifi_driver(name: &str) -> bool {
    ["iwlwifi", "mt79", "ath", "rtw"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn identify_group(sensor: &Sensor, hw: &HwInfo) -> (String, String) {
    let group = sensor.group.as_str();
    if (group.starts_with("NVMe ") || group.starts_with("Disk ") || sensor.source == "NVML")
        && let Some((title, device)) = group.split_once(' ')
    {
        let numbered =
            sensor.source == "NVML" && matches!(device.as_bytes(), [b'0'..=b'9', b' ', _, ..]);
        return if numbered {
            (format!("{title} {}", &device[..1]), device[2..].to_owned())
        } else {
            (title.to_owned(), device.to_owned())
        };
    }
    let device = if group == "CPU" || group.starts_with("CPU ") {
        hw.cpu_model().to_owned()
    } else if group == "Memory" {
        hw.ram_summary()
    } else if group.starts_with("Motherboard") {
        hw.board_name().unwrap_or_default()
    } else if group.starts_with("ACPI") {
        "Firmware (ACPI) thermal zone".into()
    } else if group == "Platform" {
        "Processor and the platform around it".into()
    } else if group == "Thermal zones" {
        "Zones the firmware and platform drivers define".into()
    } else if let Some(dir) = &sensor.dev_dir {
        if group == "Battery" {
            let maker = read_line(dir.join("manufacturer")).unwrap_or_default();
            let model = read_line(dir.join("model_name")).unwrap_or_default();
            format!("{maker} {model}").trim().to_owned()
        } else {
            hw.device_name(dir.join("device")).unwrap_or_default()
        }
    } else {
        String::new()
    };
    (group.to_owned(), device)
}

fn graphics_name(
    power: bool,
    power_name: &'static str,
    temperature_name: &'static str,
) -> &'static str {
    if power { power_name } else { temperature_name }
}

fn describe_board(label: &str) -> &'static str {
    match label {
        "SYSTIN" => "Motherboard",
        "CPUTIN" => "Next to the CPU socket (board sensor)",
        l if l.starts_with("AUXTIN") => {
            "Auxiliary input: VRM, chipset or case, depends on the board"
        }
        l if l.starts_with("PECI") => "CPU, reported over PECI",
        l if l.starts_with("SMBUSMASTER") => "CPU, read over SMBus (often matches Tctl)",
        l if l.starts_with("TSI") => "CPU, read over AMD TSI",
        l if l.starts_with("PCH") => "Chipset",
        _ => "Board sensor",
    }
}

fn describe_zone(zone: &str) -> &'static str {
    match zone {
        t if t.starts_with("int3400") => "Intel DPTF policy zone (virtual)",
        t if t == "tcpu" || t.starts_with("cpu") => "CPU",
        t if t == "b0d4" || t == "b0db" || t.starts_with("proc") => {
            "Intel processor thermal device"
        }
        t if t.contains("skin") || t == "tskn" => "Laptop surface (skin)",
        "tmem" => "Memory area",
        t if t == "tamb" || t.starts_with("amb") => "Ambient air inside the case",
        t if t == "tchg" || t.starts_with("chrg") || t.contains("charger") => "Battery charger",
        t if t == "tvr" || t.starts_with("vr") => "Voltage regulator",
        t if t.starts_with("sen") => "Board sensor (DPTF)",
        t if t.starts_with("soc_dts") => "SoC thermal sensor",
        t if t.starts_with("gpu") => "GPU",
        t if t.starts_with("iwlwifi") => "Wi-Fi card",
        t if t.starts_with("pch_") => "Chipset (PCH)",
        "acpitz" => "Defined by the firmware: often a board or case estimate",
        _ => "",
    }
}

fn read_line(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

fn list_dir(path: &Path) -> Vec<String> {
    let mut entries: Vec<_> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    entries.sort_by(|a, b| natural_cmp(a, b));
    entries
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(&x), Some(&y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            fn digits(s: &[u8]) -> (&[u8], &[u8]) {
                let end = s.iter().take_while(|c| c.is_ascii_digit()).count();
                let start = s[..end].iter().take_while(|&&c| c == b'0').count();
                (&s[start..end], &s[end..])
            }
            let (x, rest_a) = digits(a);
            let (y, rest_b) = digits(b);
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (rest_a, rest_b);
        } else {
            let order = x.cmp(&y);
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (&a[1..], &b[1..]);
        }
    }
    a.len().cmp(&b.len())
}

fn read_number(reader: &mut ProcReader) -> Option<i64> {
    if !reader.read(true) {
        return None;
    }
    let bytes = reader.bytes();
    let start = bytes
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t'))?;
    let negative = bytes[start] == b'-';
    let digits_start = start + usize::from(negative);
    let digits_end = digits_start
        + bytes[digits_start..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
    str::from_utf8(&bytes[start..digits_end]).ok()?.parse().ok()
}

fn read_scaled(path: impl AsRef<Path>) -> f64 {
    read_line(path)
        .and_then(|text| text.parse::<i64>().ok())
        .map_or(f64::NAN, |value| value as f64 * 0.001)
}

fn threshold(path: impl AsRef<Path>) -> f64 {
    let value = read_scaled(path);
    if value > 0.0 { value } else { f64::NAN }
}

fn channel_index<'a>(file: &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    file.strip_prefix(prefix)?.strip_suffix(suffix)
}

fn rapl_gid() -> Option<libc::gid_t> {
    let mut record = std::mem::MaybeUninit::<libc::group>::uninit();
    let mut result = std::ptr::null_mut();
    let mut buffer = vec![0_u8; 4096];
    loop {
        // getgrnam_r writes to record and points result at it on success.
        let status = unsafe {
            libc::getgrnam_r(
                c"rapl".as_ptr(),
                record.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut result,
            )
        };
        match status {
            0 if !result.is_null() => return Some(unsafe { record.assume_init().gr_gid }),
            libc::ERANGE if buffer.len() < 1024 * 1024 => buffer.resize(buffer.len() * 2, 0),
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn sysfs(root: &Path, directory: &str, files: &[(&str, &str)]) {
        let directory = root.join("class").join(directory);
        for (name, contents) in files {
            let path = directory.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
    }

    #[test]
    fn discovery_preserves_order_thresholds_labels_and_deduplication() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        sysfs(
            root,
            "hwmon/hwmon10",
            &[("name", "k10temp"), ("temp1_input", "41000")],
        );
        sysfs(
            root,
            "hwmon/hwmon2",
            &[
                ("name", "k10temp"),
                ("temp2_input", "55250"),
                ("temp2_label", "Tctl"),
                ("temp2_max", "90000"),
                ("temp2_crit", "0"),
                ("temp10_input", "-1500"),
                ("temp10_label", "Tccd2"),
            ],
        );
        sysfs(
            root,
            "hwmon/hwmon12",
            &[
                ("name", "nvme"),
                ("temp1_input", "42000"),
                ("temp1_label", "Composite"),
                ("device/model", "Example SSD"),
            ],
        );
        sysfs(
            root,
            "hwmon/hwmon20",
            &[
                ("name", "amdgpu"),
                ("power2_input", "2250000"),
                ("power2_average", "8750000"),
                ("power2_label", "PPT"),
                ("power10_average", "-3500000"),
            ],
        );
        sysfs(
            root,
            "thermal/thermal_zone1",
            &[("type", "k10temp"), ("temp", "12345")],
        );
        sysfs(
            root,
            "thermal/thermal_zone2",
            &[("type", "x86_pkg_temp"), ("temp", "12345")],
        );
        sysfs(
            root,
            "thermal/thermal_zone10",
            &[
                ("type", "tskn"),
                ("temp", "38000"),
                ("trip_point_2_type", "critical"),
                ("trip_point_2_temp", "60000"),
                ("trip_point_10_type", "critical"),
                ("trip_point_10_temp", "80000"),
            ],
        );

        let mut hub = SensorHub::with_roots(root, root);
        hub.discover();
        hub.sample_at(SensorKind::Power, 1_000);
        hub.sample_at(SensorKind::Temp, 1_000);
        let temps: Vec<_> = hub.temps.iter().filter(|s| s.source != "NVML").collect();
        let display: Vec<_> = temps
            .iter()
            .map(|s| (s.group.as_str(), s.label.as_str(), s.value))
            .collect();
        assert_eq!(
            display,
            [
                ("CPU", "Tctl", 55.25),
                ("CPU", "Tccd2", -1.5),
                ("CPU 2", "Temperature", 41.0),
                ("NVMe Example SSD", "Composite", 42.0),
                ("Thermal zones", "tskn", 38.0),
            ]
        );
        assert_eq!(temps[0].high, 90.0);
        assert!(temps[0].crit.is_nan());
        assert_eq!(temps[1].what, "Core complex die 2 (one chiplet of cores)");
        assert_eq!(temps[4].crit, 60.0);
        assert_eq!(temps[4].what, "Laptop surface (skin)");
        assert_eq!(hub.group_title["NVMe Example SSD"], "NVMe");
        assert_eq!(hub.group_device["NVMe Example SSD"], "Example SSD");
        let powers: Vec<_> = hub.power.iter().filter(|s| s.source == "amdgpu").collect();
        assert_eq!(powers.len(), 2);
        assert_eq!((&*powers[0].label, powers[0].value), ("PPT", 2.25));
        assert_eq!((&*powers[1].label, powers[1].value), ("Power 10", 3.5));
    }

    #[test]
    fn rapl_never_counts_invalid_energy_as_a_wrap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let zone = "powercap/intel-rapl:0";
        sysfs(
            root,
            zone,
            &[("energy_uj", "800"), ("max_energy_range_uj", "1000")],
        );
        let mut hub = SensorHub::with_roots(root, root);
        hub.discover();
        hub.sample_at(SensorKind::Power, 1000);
        for (time, reading) in [
            (2000, "-1"),
            (3000, "900"),
            (4000, "unavailable"),
            (5000, "5"),
        ] {
            sysfs(root, zone, &[("energy_uj", reading)]);
            hub.sample_at(SensorKind::Power, time);
            assert!(hub.power[0].value.is_nan());
            assert_eq!(hub.power[0].samples, 0);
        }
        sysfs(root, zone, &[("energy_uj", "15")]);
        hub.sample_at(SensorKind::Power, 6000);
        assert_eq!(hub.power[0].value, 0.01);
        assert_eq!(hub.power[0].samples, 1);
    }

    #[test]
    fn rapl_wrap_and_permissions_preserve_energy_statistics() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let package = "powercap/intel-rapl:0";
        sysfs(
            root,
            package,
            &[
                ("name", "package-0"),
                ("energy_uj", "999"),
                ("max_energy_range_uj", "1000"),
            ],
        );
        sysfs(
            root,
            "powercap/intel-rapl:0:0",
            &[("name", "dram"), ("energy_uj", "200")],
        );
        sysfs(
            root,
            "powercap/intel-rapl-mmio:0",
            &[("name", "package-0"), ("energy_uj", "777")],
        );
        let path = root.join("class/powercap/intel-rapl:0:0/energy_uj");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let expected_locked = access(&path, Access::READ_OK).is_err();

        let mut hub = SensorHub::with_roots(root, root);
        hub.discover();
        hub.sample_at(SensorKind::Power, 1_000);
        let rapl: Vec<_> = hub.power.iter().filter(|s| s.source == "RAPL").collect();
        assert_eq!(rapl.len(), 2);
        assert_eq!(rapl[0].label, "Package");
        assert!(rapl[0].mode_is_energy());
        assert!(rapl[0].value.is_nan());
        assert_eq!(rapl[0].samples, 0);
        assert_eq!((&*rapl[1].label, rapl[1].locked), ("DRAM", expected_locked));
        assert_eq!(hub.rapl_locked, expected_locked);

        sysfs(root, package, &[("energy_uj", "9")]);
        hub.sample_at(SensorKind::Power, 2_000);
        sysfs(root, package, &[("energy_uj", "39")]);
        hub.sample_at(SensorKind::Power, 3_000);
        let sensor = &hub.power[0];
        assert_eq!(
            (sensor.low, sensor.peak, sensor.value, sensor.samples),
            (0.01, 0.03, 0.03, 2)
        );
        assert!((sensor.avg() - 0.02).abs() < 1e-12);
    }

    #[test]
    fn battery_sources_preserve_status_and_ignore_bad_samples() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        sysfs(
            root,
            "power_supply/BAT0",
            &[
                ("type", "Battery"),
                ("power_now", "-5250000"),
                ("current_now", "100000"),
                ("voltage_now", "10000000"),
                ("status", "Discharging\n"),
                ("manufacturer", "Example"),
                ("model_name", "Laptop Battery"),
            ],
        );
        sysfs(
            root,
            "power_supply/BAT1",
            &[
                ("type", "Battery"),
                ("current_now", "-700000"),
                ("voltage_now", "10000000"),
                ("status", "Charging\n"),
            ],
        );
        sysfs(
            root,
            "power_supply/hid",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("power_now", "150000"),
            ],
        );
        let mut hub = SensorHub::with_roots(root, root);
        hub.discover();
        hub.sample_at(SensorKind::Power, 1_000);
        let batteries: Vec<_> = hub.power.iter().filter(|s| s.group == "Battery").collect();
        assert_eq!(batteries.len(), 2);
        assert_eq!(
            (
                &*batteries[0].label,
                batteries[0].value,
                batteries[0].note.as_deref()
            ),
            ("BAT0", 5.25, Some("discharging"))
        );
        assert_eq!(
            (
                &*batteries[1].label,
                batteries[1].value,
                batteries[1].note.as_deref()
            ),
            ("BAT1", 7.0, Some("charging"))
        );
        assert_eq!(hub.group_device["Battery"], "Example Laptop Battery");
        sysfs(root, "power_supply/BAT1", &[("voltage_now", "unreadable")]);
        hub.sample_at(SensorKind::Power, 2_000);
        let sensor = hub.power.iter().find(|s| s.source == "BAT1").unwrap();
        assert!(sensor.value.is_nan());
        assert_eq!(
            (sensor.low, sensor.peak, sensor.avg(), sensor.samples),
            (7.0, 7.0, 7.0, 1)
        );
    }

    #[test]
    fn detects_channels_appearing_and_disappearing_on_the_same_chip() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let chip = "hwmon/hwmon1";
        sysfs(
            root,
            chip,
            &[("name", "coretemp"), ("temp1_input", "40000")],
        );
        let mut hub = SensorHub::with_roots(root, root);
        hub.discover();
        assert!(!hub.topology_changed());
        sysfs(root, chip, &[("temp2_input", "47000")]);
        assert!(hub.topology_changed());
        hub.discover();
        assert_eq!(
            hub.temps.iter().filter(|s| s.source == "coretemp").count(),
            2
        );
        fs::remove_file(root.join("class/hwmon/hwmon1/temp2_input")).unwrap();
        assert!(hub.topology_changed());
    }

    #[test]
    fn topology_tracks_device_lists_separately_from_values() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut hub = SensorHub::with_roots(root, root);
        assert!(hub.topology_changed());
        assert!(!hub.topology_changed());
        sysfs(root, "hwmon/hwmon2", &[("temp1_input", "42000")]);
        assert!(hub.topology_changed());
        sysfs(root, "hwmon/hwmon2", &[("temp1_input", "43000")]);
        assert!(!hub.topology_changed());
        sysfs(root, "powercap/intel-rapl:0", &[("energy_uj", "50")]);
        assert!(hub.topology_changed());
        fs::remove_dir_all(root.join("class/hwmon/hwmon2")).unwrap();
        assert!(hub.topology_changed());
        assert!(!hub.topology_changed());
        sysfs(
            root,
            "thermal/thermal_zone0",
            &[("type", "acpitz"), ("temp", "42000")],
        );
        assert!(hub.topology_changed());
        sysfs(root, "thermal/thermal_zone0", &[("temp", "45000")]);
        assert!(!hub.topology_changed());
        fs::remove_dir_all(root.join("class/thermal/thermal_zone0")).unwrap();
        assert!(hub.topology_changed());
    }
}
