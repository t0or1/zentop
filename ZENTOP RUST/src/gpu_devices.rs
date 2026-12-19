use crate::{
    gpu_memory::{Activity, GpuDeviceMemory, GpuMemoryUsage, ProcessGpuMemory},
    hw_info::HwInfo,
    nvml::{Nvml, NvmlDevice},
    proc_reader::ProcReader,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

const RESCAN_INTERVAL: Duration = Duration::from_secs(15);

pub(crate) type NvmlProcessMemory = HashMap<String, HashMap<i32, u64>>;

pub(crate) struct GpuDevices {
    sys_root: PathBuf,
    hardware: HwInfo,
    devices: BTreeMap<String, Device>,
    nvml: Option<Rc<Nvml>>,
    discovered: Option<Instant>,
}

struct Device {
    name: String,
    driver: String,
    runtime: Option<PathBuf>,
    busy: Option<ProcReader>,
    vram: Option<MemoryFiles>,
    shared: Option<MemoryFiles>,
    nvidia: Option<NvmlDevice>,
}

struct MemoryFiles {
    used: ProcReader,
    total: ProcReader,
}

impl GpuDevices {
    pub(crate) fn new(sys_root: &Path) -> Self {
        Self {
            sys_root: sys_root.to_owned(),
            hardware: HwInfo::with_roots(sys_root, "/"),
            devices: BTreeMap::new(),
            nvml: None,
            discovered: None,
        }
    }

    fn refresh_inventory(&mut self) {
        if self
            .discovered
            .is_none_or(|last| last.elapsed() >= RESCAN_INTERVAL)
        {
            self.discover();
            self.discovered = Some(Instant::now());
        }
    }

    pub(crate) fn sample_processes(&mut self) -> NvmlProcessMemory {
        self.refresh_inventory();
        self.devices
            .iter()
            .filter_map(|(id, device)| {
                let gpu = device.nvidia.as_ref()?;
                if device.suspended() {
                    return None;
                }
                let rows = gpu.processes()?;
                Some((id.clone(), rows))
            })
            .collect()
    }

    pub(crate) fn sample_devices(&mut self) -> Vec<GpuDeviceMemory> {
        self.refresh_inventory();
        let mut devices = Vec::with_capacity(self.devices.len());
        for (id, device) in &mut self.devices {
            let mut sample = GpuDeviceMemory {
                id: id.clone(),
                name: device.name.clone(),
                driver: device.driver.clone(),
                activity: Activity::Suspended,
                vram: None,
                shared: None,
                observed: ProcessGpuMemory::default(),
            };
            if device.suspended() {
                devices.push(sample);
                continue;
            }
            let busy = device
                .nvidia
                .as_ref()
                .and_then(NvmlDevice::busy)
                .or_else(|| {
                    let value = read_counter(device.busy.as_mut()?)?;
                    (value <= 100).then_some(value as u8)
                });
            sample.activity = busy.map_or(Activity::Unavailable, Activity::Busy);
            sample.vram = device
                .nvidia
                .as_ref()
                .and_then(NvmlDevice::memory)
                .or_else(|| device.vram.as_mut().and_then(MemoryFiles::sample));
            sample.shared = device.shared.as_mut().and_then(MemoryFiles::sample);
            devices.push(sample);
        }
        devices
    }

    fn discover(&mut self) {
        self.devices.clear();
        if let Ok(drm) = fs::read_dir(self.sys_root.join("class/drm")) {
            for entry in drm.flatten() {
                let node = entry.file_name();
                let Some(card) = node.to_str().filter(|name| is_card(name)) else {
                    continue;
                };
                let path = entry.path().join("device");
                if !path.is_dir() {
                    continue;
                }
                let uevent = fs::read_to_string(path.join("uevent")).unwrap_or_default();
                let driver = uevent
                    .lines()
                    .find_map(|line| line.strip_prefix("DRIVER="))
                    .filter(|driver| !driver.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        let target = fs::read_link(path.join("driver")).ok()?;
                        target.file_name()?.to_str().map(str::to_owned)
                    })
                    .unwrap_or_else(|| "DRM".into());
                let id = uevent
                    .lines()
                    .find_map(|line| line.strip_prefix("PCI_SLOT_NAME="))
                    .and_then(pci_bdf)
                    .unwrap_or_else(|| drm_device_id(&path, card));
                self.devices.entry(id).or_insert_with(|| Device {
                    name: self
                        .hardware
                        .device_name(&path)
                        .unwrap_or_else(|| format!("{driver} ({card})")),
                    runtime: Some(path.join("power/runtime_status")),
                    busy: (driver == "amdgpu" && path.join("gpu_busy_percent").is_file())
                        .then(|| ProcReader::new(path.join("gpu_busy_percent"), 32)),
                    driver,
                    vram: MemoryFiles::new(&path, "vram"),
                    // The GTT budget is for GPU-accessible system RAM.
                    shared: MemoryFiles::new(&path, "gtt"),
                    nvidia: None,
                });
            }
        }

        // Fixtures use isolated sysfs roots and must not enumerate real GPUs.
        if self
            .devices
            .values()
            .any(|d| d.driver.starts_with("nvidia") && d.suspended())
        {
            return;
        }
        if self.sys_root == Path::new("/sys") && self.nvml.is_none() {
            self.nvml = Nvml::open();
        }
        let Some(api) = &self.nvml else { return };
        for index in 0..api.count().unwrap_or(0) {
            let Some(device) = api.device(index) else {
                continue;
            };
            let id = device
                .pci_bus_id()
                .as_deref()
                .and_then(pci_bdf)
                .or_else(|| device.uuid())
                .unwrap_or_else(|| format!("nvidia{index}"));
            let name = device.name().unwrap_or_else(|| "NVIDIA GPU".into());
            let gpu = self.devices.entry(id.clone()).or_insert_with(|| Device {
                name: name.clone(),
                driver: "nvidia".into(),
                runtime: Some(
                    self.sys_root
                        .join("bus/pci/devices")
                        .join(&id)
                        .join("power/runtime_status"),
                ),
                busy: None,
                vram: None,
                shared: None,
                nvidia: None,
            });
            gpu.name = name;
            gpu.nvidia = Some(device);
        }
    }
}

impl Device {
    fn suspended(&self) -> bool {
        self.runtime
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .is_some_and(|s| matches!(s.trim(), "suspended" | "suspending" | "resuming"))
    }
}

impl MemoryFiles {
    fn new(device: &Path, region: &str) -> Option<Self> {
        let used = device.join(format!("mem_info_{region}_used"));
        let total = device.join(format!("mem_info_{region}_total"));
        (used.is_file() && total.is_file()).then(|| Self {
            used: ProcReader::new(used, 32),
            total: ProcReader::new(total, 32),
        })
    }

    fn sample(&mut self) -> Option<GpuMemoryUsage> {
        let total = read_counter(&mut self.total)?;
        let used = read_counter(&mut self.used)?;
        (total != 0).then_some(GpuMemoryUsage {
            total,
            used,
            free: total.checked_sub(used)?,
            reserved: None,
        })
    }
}

fn read_counter(reader: &mut ProcReader) -> Option<u64> {
    if !reader.read(true) {
        return None;
    }
    std::str::from_utf8(reader.bytes())
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn is_card(name: &str) -> bool {
    name.strip_prefix("card")
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_digit()))
}

pub(crate) fn drm_device_id(device: &Path, node: &str) -> String {
    let physical = device.canonicalize().ok();
    let name = physical
        .as_deref()
        .filter(|path| path != &device)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str());
    name.and_then(pci_bdf)
        .unwrap_or_else(|| format!("drm:{}", name.unwrap_or(node)))
}

pub(crate) fn pci_bdf(value: &str) -> Option<String> {
    let (domain, rest) = value.trim().split_once(':')?;
    let (bus, rest) = rest.split_once(':')?;
    let (device, function) = rest.split_once('.')?;
    if !(4..=8).contains(&domain.len())
        || bus.len() != 2
        || device.len() != 2
        || function.len() != 1
        || ![domain, bus, device, function]
            .into_iter()
            .all(|part| part.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return None;
    }
    let domain = u32::from_str_radix(domain, 16).ok()?;
    let bus = u8::from_str_radix(bus, 16).ok()?;
    let device = u8::from_str_radix(device, 16).ok()?;
    let function = u8::from_str_radix(function, 16).ok()?;
    (device <= 31 && function <= 7)
        .then(|| format!("{domain:04x}:{bus:02x}:{device:02x}.{function:x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(root: &Path, card: &str, pci: &str, driver: &str) -> PathBuf {
        let path = root.join("class/drm").join(card).join("device");
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("uevent"),
            format!("DRIVER={driver}\nPCI_SLOT_NAME={pci}\n"),
        )
        .unwrap();
        path
    }

    #[test]
    fn amdgpu_busy_preserves_zero_and_skips_suspended_devices() {
        let sys = tempfile::tempdir().unwrap();
        let path = card(sys.path(), "card0", "0000:04:00.0", "amdgpu");
        fs::create_dir_all(path.join("power")).unwrap();
        let mut sampler = GpuDevices::new(sys.path());
        for (state, value, expected) in [
            ("suspended", "40", Activity::Suspended),
            ("active", "0", Activity::Busy(0)),
            ("active", "47", Activity::Busy(47)),
            ("active", "105", Activity::Unavailable),
        ] {
            fs::write(path.join("power/runtime_status"), state).unwrap();
            fs::write(path.join("gpu_busy_percent"), value).unwrap();
            assert_eq!(sampler.sample_devices()[0].activity, expected);
        }
    }

    #[test]
    fn discovers_drm_cards_and_keeps_vram_and_gtt_separate() {
        let sys = tempfile::tempdir().unwrap();
        let amd = card(sys.path(), "card0", "0000:03:00.0", "amdgpu");
        card(sys.path(), "card2", "0000:00:02.0", "i915");
        card(sys.path(), "card2-HDMI-A-1", "0000:00:02.0", "i915");
        card(sys.path(), "renderD128", "0000:03:00.0", "amdgpu");
        for (name, value) in [
            ("mem_info_vram_total", "8192\n"),
            ("mem_info_vram_used", "2048\n"),
            ("mem_info_gtt_total", "16384\n"),
            ("mem_info_gtt_used", "1024\n"),
        ] {
            fs::write(amd.join(name), value).unwrap();
        }

        let mut sampler = GpuDevices::new(sys.path());
        assert!(sampler.sample_processes().is_empty());
        // Process sampling should leave the counters unopened. Replacing the
        // fixture before the first device sample exposes any retained FD.
        let replacement = amd.join("new_vram_used");
        fs::write(&replacement, "4096\n").unwrap();
        fs::rename(replacement, amd.join("mem_info_vram_used")).unwrap();
        let devices = sampler.sample_devices();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "0000:00:02.0");
        assert_eq!(devices[0].driver, "i915");
        assert!(devices[0].vram.is_none() && devices[0].shared.is_none());
        assert_eq!(devices[1].id, "0000:03:00.0");
        let vram = devices[1].vram.as_ref().unwrap();
        assert_eq!((vram.used, vram.total, vram.free), (4096, 8192, 4096));
        let shared = devices[1].shared.as_ref().unwrap();
        assert_eq!(
            (shared.used, shared.total, shared.free),
            (1024, 16384, 15360)
        );

        fs::write(amd.join("mem_info_vram_used"), "6144\n").unwrap();
        fs::write(amd.join("mem_info_gtt_used"), "invalid\n").unwrap();
        let devices = sampler.sample_devices();
        assert_eq!(devices[1].vram.as_ref().unwrap().used, 6144);
        assert!(devices[1].shared.is_none());
    }

    #[test]
    fn rediscovers_removed_and_added_cards_after_the_inventory_interval() {
        let sys = tempfile::tempdir().unwrap();
        card(sys.path(), "card1", "0000:01:00.0", "amdgpu");
        let mut sampler = GpuDevices::new(sys.path());
        assert_eq!(sampler.sample_devices()[0].id, "0000:01:00.0");

        fs::remove_dir_all(sys.path().join("class/drm/card1")).unwrap();
        card(sys.path(), "card3", "0000:0A:00.0", "nouveau");
        card(sys.path(), "card4", "0000:0A:00.0", "nouveau");
        sampler.discovered = Instant::now().checked_sub(RESCAN_INTERVAL);
        let devices = sampler.sample_devices();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id, "0000:0a:00.0");
    }

    #[test]
    fn normalizes_nvidia_and_drm_pci_addresses() {
        assert_eq!(pci_bdf("00000000:0A:1F.7").as_deref(), Some("0000:0a:1f.7"));
        assert_eq!(pci_bdf("0000:00:02.0").as_deref(), Some("0000:00:02.0"));
        assert_eq!(
            pci_bdf("00010000:00:02.0").as_deref(),
            Some("10000:00:02.0")
        );
        assert!(pci_bdf("0000:00:20.0").is_none());
        assert!(pci_bdf("0000:00:02.8").is_none());
        assert!(pci_bdf("card0").is_none());
    }
}
