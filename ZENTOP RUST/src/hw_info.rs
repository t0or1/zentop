use crate::util::fmt;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

const PCI_DATABASES: [&str; 3] = [
    "usr/share/hwdata/pci.ids",
    "usr/share/misc/pci.ids",
    "usr/share/pci.ids",
];

pub struct HwInfo {
    sys_root: PathBuf,
    data_root: PathBuf,
    host_root: PathBuf,
    cpu_model: OnceCell<String>,
    devices: RefCell<HashMap<PathBuf, Option<String>>>,
}

impl Default for HwInfo {
    fn default() -> Self {
        Self::new()
    }
}

impl HwInfo {
    pub fn new() -> Self {
        let sys_root =
            std::env::var_os("ZENTOP_SYSFS").map_or_else(|| PathBuf::from("/sys"), PathBuf::from);
        let mut info = Self::with_roots(sys_root, "/");
        if let Some(root) = std::env::var_os("ZENTOP_TESTROOT") {
            info.data_root = root.into();
        }
        info
    }

    /// Use explicit filesystem roots for hardware fixtures.
    pub fn with_roots(sys_root: impl Into<PathBuf>, root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            sys_root: sys_root.into(),
            data_root: root.clone(),
            host_root: root,
            cpu_model: OnceCell::new(),
            devices: RefCell::new(HashMap::new()),
        }
    }

    pub fn cpu_model(&self) -> &str {
        self.cpu_model.get_or_init(|| {
            let Ok(text) = fs::read_to_string(self.host_root.join("proc/cpuinfo")) else {
                return String::new();
            };
            let mut model = "";
            // x86 first, followed by the keys found on other architectures.
            for key in ["model name", "Hardware", "Model", "cpu model"] {
                if let Some(value) = text.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    (name.trim_ascii_end() == key).then(|| value.trim_ascii())
                }) {
                    model = value;
                    if !model.is_empty() {
                        break;
                    }
                }
            }
            let mut model = model.to_owned();
            for mark in ["(R)", "(r)", "(TM)", "(tm)"] {
                if model.contains(mark) {
                    model = model.replace(mark, "");
                }
            }
            while model.contains("  ") {
                model = model.replace("  ", " ");
            }
            model.trim_ascii().to_owned()
        })
    }

    pub fn device_name(&self, node: impl AsRef<Path>) -> Option<String> {
        let device = fs::canonicalize(node).ok()?;
        self.devices
            .borrow_mut()
            .entry(device)
            .or_insert_with_key(|path| self.find_device_name(path))
            .clone()
    }

    fn find_device_name(&self, device: &Path) -> Option<String> {
        // The sensor may sit several levels below its bus device.
        for dir in device
            .ancestors()
            .take(5)
            .filter(|dir| *dir != Path::new("/"))
        {
            let subsystem = fs::read_link(dir.join("subsystem")).ok();
            match subsystem
                .as_ref()
                .and_then(|path| path.file_name())
                .and_then(OsStr::to_str)
            {
                Some("pci") => {
                    let ven = hex_id(dir, "vendor")?;
                    let dev = hex_id(dir, "device")?;
                    let sven = hex_id(dir, "subsystem_vendor");
                    let sdev = hex_id(dir, "subsystem_device");
                    let ids = PCI_DATABASES
                        .iter()
                        .find_map(|db| File::open(self.host_root.join(db)).ok())?;
                    let subsystem = sven.as_deref().zip(sdev.as_deref());
                    let names = pci_lookup(BufReader::new(ids), &ven, &dev, subsystem)?;
                    let product = if sven.as_deref() == Some(&ven) {
                        names.subsystem.as_deref().unwrap_or(&names.device)
                    } else {
                        &names.device
                    };
                    let vendor = short_vendor(&names.vendor);
                    return if product.is_empty() {
                        (!vendor.is_empty()).then(|| vendor.to_owned())
                    } else {
                        Some(format!("{vendor} {product}"))
                    };
                }
                Some("usb") => {
                    if let Some(product) = read_trimmed(dir.join("product")) {
                        let maker = read_trimmed(dir.join("manufacturer"));
                        let name = match maker {
                            Some(maker) if !product.starts_with(&maker) => {
                                format!("{maker} {product}")
                            }
                            _ => product,
                        };
                        return (!name.is_empty()).then_some(name);
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub fn board_name(&self) -> Option<String> {
        let dir = self.sys_root.join("class/dmi/id");
        let name = read_trimmed(dir.join("board_name"))?;
        if name.is_empty() || name.to_ascii_lowercase().contains("to be filled") {
            return None;
        }
        match read_trimmed(dir.join("board_vendor")).filter(|vendor| !vendor.is_empty()) {
            Some(vendor) => Some(format!("{} {name}", short_vendor(&vendor))),
            None => Some(name),
        }
    }

    pub fn ram_summary(&self) -> String {
        let Ok(text) = fs::read_to_string(self.data_root.join("run/udev/data/+dmi:id")) else {
            return String::new();
        };
        let props: HashMap<_, _> = text
            .lines()
            .filter_map(|line| {
                let (key, value) = line.strip_prefix("E:")?.split_once('=')?;
                (!key.is_empty()).then_some((key, value))
            })
            .collect();

        let mut modules = Vec::new();
        let mut ram_type = "";
        let mut speed = None::<i32>;
        let mut slots = 0;
        for slot in 0..64 {
            let get = |field| {
                props
                    .get(format!("MEMORY_DEVICE_{slot}_{field}").as_str())
                    .copied()
            };
            let present = get("PRESENT");
            let size = get("SIZE");
            if present.is_none() && size.is_none() && get("LOCATOR").is_none() {
                break;
            }
            slots += 1;
            if present == Some("0") || size.is_none() {
                continue;
            }
            let bytes = size
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or_default();
            let form = match get("FORM_FACTOR").unwrap_or_default() {
                "Row Of Chips" => "soldered",
                form => form,
            };
            modules.push((bytes, form));
            if ram_type.is_empty()
                && let Some(t) = get("TYPE")
                && !matches!(t, "" | "Unknown" | "Other")
            {
                ram_type = t;
            }
            let module_speed = get("CONFIGURED_SPEED_MTS").or_else(|| get("SPEED_MTS"));
            if let Some(value) = module_speed.and_then(|value| value.parse::<i32>().ok())
                && value > 0
            {
                speed = Some(speed.map_or(value, |prev| prev.min(value)));
            }
        }
        let Some(&(first_size, first_form)) = modules.first() else {
            return String::new();
        };
        let same_size = modules.iter().all(|&(size, _)| size == first_size);
        let same_form = modules.iter().all(|&(_, form)| form == first_form);
        let mut description = if same_size && same_form {
            if modules.len() == 1 {
                size_words(first_size)
            } else {
                format!("{} × {}", modules.len(), size_words(first_size))
            }
        } else {
            modules
                .iter()
                .map(|&(size, form)| {
                    let size = size_words(size);
                    if same_form || form.is_empty() {
                        size
                    } else {
                        format!("{size} {form}")
                    }
                })
                .collect::<Vec<_>>()
                .join(" + ")
        };
        if slots > modules.len() {
            description.push_str(&format!(" ({} of {slots} slots)", modules.len()));
        }
        let mut parts = Vec::new();
        if !ram_type.is_empty() {
            parts.push(ram_type.to_owned());
        }
        if let Some(speed) = speed {
            parts.push(format!("{speed} MT/s"));
        }
        parts.push(description);
        parts.join(" · ")
    }

    pub fn swap_summary(&self) -> String {
        let mut parts = Vec::new();
        if let Ok(text) = fs::read_to_string(self.data_root.join("proc/swaps")) {
            for line in text.lines().skip(1) {
                let mut fields = line.split_ascii_whitespace();
                let (Some(name), Some(kind)) = (fields.next(), fields.next()) else {
                    continue;
                };
                let name = name.replace("\\040", " ");
                let basename = Path::new(&name)
                    .file_name()
                    .and_then(OsStr::to_str)
                    .unwrap_or(&name);
                if basename.starts_with("zram") {
                    parts.push(self.zram_summary(basename));
                } else if kind == "partition" {
                    parts.push(format!("partition {basename}"));
                } else {
                    parts.push(format!("file {name}"));
                }
            }
        }
        let zswap = self.sys_root.join("module/zswap/parameters");
        if read_trimmed(zswap.join("enabled")).as_deref() == Some("Y") {
            let description = read_trimmed(zswap.join("compressor")).map_or_else(
                || "zswap cache".to_owned(),
                |compressor| format!("zswap cache ({compressor})"),
            );
            parts.push(description);
        }
        parts.join(" + ")
    }

    fn zram_summary(&self, name: &str) -> String {
        let mut text = "zram".to_owned();
        let dir = self.sys_root.join("block").join(name);
        if let Some(algorithm) = read_trimmed(dir.join("comp_algorithm"))
            && let (Some(open), Some(close)) = (algorithm.find('['), algorithm.find(']'))
            && close > open
        {
            text.push_str(" · ");
            text.push_str(&algorithm[open + 1..close]);
        }
        if let Some(stats) = read_trimmed(dir.join("mm_stat")) {
            let mut fields = stats.split_ascii_whitespace().map(str::parse::<f64>);
            if let (Some(Ok(orig)), Some(Ok(compressed))) = (fields.next(), fields.next())
                && orig > 0.0
                && compressed > 0.0
            {
                text.push_str(" · ");
                text.push_str(&fmt::decimal(orig / compressed, 1, ":1"));
            }
        }
        text
    }

    pub fn net_summary(&self) -> String {
        let net_dir = self.sys_root.join("class/net");
        let routes = fs::read_to_string(self.data_root.join("proc/net/route")).unwrap_or_default();
        let iface = default_interface(&routes)
            .map(OsStr::new)
            .map(OsStr::to_owned)
            .or_else(|| {
                fs::read_dir(&net_dir)
                    .ok()?
                    .filter_map(Result::ok)
                    .find_map(|entry| {
                        let name = entry.file_name();
                        (name != "lo"
                            && read_trimmed(entry.path().join("operstate")).as_deref()
                                == Some("up"))
                        .then_some(name)
                    })
            });
        let Some(iface) = iface else {
            return String::new();
        };
        let dir = net_dir.join(&iface);
        let mut parts = vec![iface.to_string_lossy().into_owned()];
        if let Some(card) = self.device_name(dir.join("device")) {
            parts.push(card);
        }
        if dir.join("wireless").exists() || dir.join("phy80211").exists() {
            parts.push("Wi-Fi".to_owned());
        } else if read_trimmed(dir.join("type")).as_deref() == Some("1") {
            parts.push("Ethernet".to_owned());
        }
        if let Some(mbps) =
            read_trimmed(dir.join("speed")).and_then(|text| text.parse::<i32>().ok())
            && mbps > 0
        {
            parts.push(if mbps >= 1000 {
                fmt::general(f64::from(mbps) / 1000.0, " Gb/s")
            } else {
                format!("{mbps} Mb/s")
            });
        }
        parts.join(" · ")
    }
}

pub fn short_vendor(vendor: &str) -> &str {
    if let (Some(open), Some(close)) = (vendor.find('['), vendor.find(']'))
        && close > open
    {
        return vendor[open + 1..close]
            .split('/')
            .next()
            .unwrap_or_default();
    }
    let mut name = vendor.split(',').next().unwrap_or_default().trim_ascii();
    let suffixes = [
        " Corporation",
        " Corp.",
        " Corp",
        " Inc.",
        " Inc",
        " Co.",
        " Co",
        " Ltd.",
        " Ltd",
        " Limited",
        " Semiconductor",
        " Electronics",
        " Technology",
        " Technologies",
        " International",
    ];
    while let Some(shorter) = suffixes.iter().find_map(|suffix| name.strip_suffix(suffix)) {
        name = shorter.trim_ascii_end();
    }
    name
}

fn read_trimmed(path: PathBuf) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim_ascii().to_owned())
}

fn hex_id(dir: &Path, file: &str) -> Option<String> {
    let id = read_trimmed(dir.join(file))?;
    Some(id.strip_prefix("0x").unwrap_or(&id).to_ascii_lowercase())
}

#[derive(Default)]
struct PciNames {
    vendor: String,
    device: String,
    subsystem: Option<String>,
}

fn pci_lookup(
    mut db: impl BufRead,
    vendor: &str,
    device: &str,
    subsystem: Option<(&str, &str)>,
) -> Option<PciNames> {
    let vendor_prefix = format!("{vendor}  ");
    let device_prefix = format!("\t{device}  ");
    let subsystem_prefix = subsystem.map(|(vendor, device)| format!("\t\t{vendor} {device}  "));
    let mut names = PciNames::default();
    let (mut in_vendor, mut in_device) = (false, false);
    let mut line = String::new();
    while db.read_line(&mut line).ok()? != 0 {
        let entry = line.trim_end_matches(['\n', '\r']);
        if !entry.is_empty() && !entry.starts_with('#') {
            if !entry.starts_with('\t') {
                if in_vendor {
                    break;
                }
                if let Some(name) = entry.strip_prefix(&vendor_prefix) {
                    in_vendor = true;
                    names.vendor = name.to_owned();
                }
            } else if in_vendor {
                if entry.starts_with("\t\t") {
                    if in_device
                        && let Some(name) = subsystem_prefix
                            .as_deref()
                            .and_then(|prefix| entry.strip_prefix(prefix))
                    {
                        names.subsystem = Some(name.to_owned());
                    }
                } else if in_device {
                    break;
                } else if let Some(name) = entry.strip_prefix(&device_prefix) {
                    in_device = true;
                    names.device = name.to_owned();
                }
            }
        }
        line.clear();
    }
    (!names.vendor.is_empty()).then_some(names)
}

fn size_words(bytes: u64) -> String {
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        fmt::decimal(gb, u8::from(gb.fract() != 0.0), " GB")
    } else {
        fmt::decimal(bytes as f64 / 1_048_576.0, 0, " MB")
    }
}

fn default_interface(routes: &str) -> Option<&str> {
    routes
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let iface = fields.next()?;
            if fields.next()? != "00000000" {
                return None;
            }
            let flags = i32::from_str_radix(fields.nth(1)?, 16).ok()?;
            let metric: i32 = fields.nth(2)?.parse().ok()?;
            (flags & 1 != 0 && metric < i32::MAX).then_some((iface, metric))
        })
        .min_by_key(|&(_, metric)| metric)
        .map(|(iface, _)| iface)
}
