use crate::{
    drm_memory::{DrmMemory, DrmProcessMemory},
    gpu_devices::GpuDevices,
    process_scan::{ProcessRow, start_ticks_at},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcessGpuMemory {
    pub vram: Option<u64>,
    pub shared: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuMemoryUsage {
    pub used: u64,
    pub total: u64,
    pub free: u64,
    pub reserved: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Activity {
    Busy(u8),
    Engines(Vec<(String, u8)>),
    Suspended,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GpuDeviceMemory {
    pub activity: Activity,
    pub id: String,
    pub name: String,
    pub driver: String,
    pub vram: Option<GpuMemoryUsage>,
    pub shared: Option<GpuMemoryUsage>,
    pub observed: ProcessGpuMemory,
}
pub(crate) struct GpuMemorySampler {
    proc_root: PathBuf,
    devices: GpuDevices,
    clients: DrmMemory,
}

impl GpuMemorySampler {
    pub(crate) fn new() -> Self {
        let sys_root =
            std::env::var_os("ZENTOP_SYSFS").map_or_else(|| PathBuf::from("/sys"), PathBuf::from);
        Self::with_roots(&sys_root, Path::new("/proc"))
    }

    fn with_roots(sys_root: &Path, proc_root: &Path) -> Self {
        Self {
            proc_root: proc_root.to_owned(),
            devices: GpuDevices::new(sys_root),
            clients: DrmMemory::new(proc_root, sys_root),
        }
    }

    pub(crate) fn sample_devices(&mut self) -> Vec<GpuDeviceMemory> {
        let mut devices = self.devices.sample_devices();
        let (mut observed, mut engines) = self.clients.sample_devices();
        for device in &mut devices {
            if device.activity == Activity::Unavailable
                && let Some(usage) = engines.remove(&device.id)
            {
                device.activity = Activity::Engines(usage);
            }
            if let Some(memory) = observed.remove(&device.id) {
                device.observed = memory;
            }
        }
        for (id, memory) in observed {
            devices.push(GpuDeviceMemory {
                activity: engines
                    .remove(&id)
                    .map_or(Activity::Unavailable, Activity::Engines),
                name: id.clone(),
                id,
                driver: "DRM".into(),
                vram: None,
                shared: None,
                observed: memory,
            });
        }
        devices.sort_unstable_by(|left, right| left.id.cmp(&right.id));
        devices
    }

    pub(crate) fn sample_processes(&mut self, rows: &mut [ProcessRow]) {
        let mut nvml = self.devices.sample_processes();
        let drm = self.clients.sample_processes(rows);
        // NVML returns only PIDs. Discard readings whose process identity
        // could have changed since the corresponding process scan.
        if !nvml.is_empty() {
            let identities: HashMap<_, _> =
                rows.iter().map(|row| (row.pid, row.start_ticks)).collect();
            for processes in nvml.values_mut() {
                processes.retain(|pid, _| {
                    identities.get(pid).is_some_and(|&ticks| {
                        let stat = self.proc_root.join(pid.to_string()).join("stat");
                        start_ticks_at(&stat) == Some(ticks)
                    })
                });
            }
        }
        let mut memory_by_pid = combine_processes(drm, nvml);
        for row in rows {
            row.gpu_memory = memory_by_pid.remove(&row.pid).unwrap_or_default();
        }
    }
}

fn combine_processes(
    mut drm: DrmProcessMemory,
    nvml: HashMap<String, HashMap<i32, u64>>,
) -> HashMap<i32, ProcessGpuMemory> {
    for (id, processes) in nvml {
        let device = drm.entry(id).or_default();
        for (pid, used) in processes {
            // Prefer the device driver's NVIDIA query when both sources
            // describe the same process on the same physical GPU.
            device.entry(pid).or_default().vram = Some(used);
        }
    }
    let mut total: HashMap<i32, ProcessGpuMemory> = HashMap::new();
    for device in drm.into_values() {
        for (pid, memory) in device {
            let row = total.entry(pid).or_default();
            if let Some(used) = memory.vram {
                row.vram = Some(row.vram.unwrap_or(0).saturating_add(used));
            }
            if let Some(used) = memory.shared {
                row.shared = Some(row.shared.unwrap_or(0).saturating_add(used));
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_scan::ProcessCache;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn same_platform_gpu_is_matched_across_card_and_render_nodes() {
        let fixture = tempfile::tempdir().unwrap();
        let sys = fixture.path().join("sys");
        let proc = fixture.path().join("proc");
        let physical = sys.join("devices/platform/example-gpu");
        fs::create_dir_all(&physical).unwrap();
        fs::write(physical.join("uevent"), "DRIVER=example\n").unwrap();
        for node in ["card0", "renderD128"] {
            let dir = sys.join("class/drm").join(node);
            fs::create_dir_all(&dir).unwrap();
            symlink(&physical, dir.join("device")).unwrap();
        }
        let pid = proc.join("42");
        fs::create_dir_all(pid.join("fd")).unwrap();
        fs::create_dir_all(pid.join("fdinfo")).unwrap();
        fs::write(
            pid.join("stat"),
            format!("42 (render client) S {}\n", "0 ".repeat(36)),
        )
        .unwrap();
        for (fd, node) in [("3", "card0"), ("4", "renderD128")] {
            symlink(format!("/dev/dri/{node}"), pid.join("fd").join(fd)).unwrap();
            fs::write(
                pid.join("fdinfo").join(fd),
                "drm-driver: example\ndrm-client-id: 10\ndrm-resident-memory: 64 KiB\n",
            )
            .unwrap();
        }
        let mut gpu = GpuMemorySampler::with_roots(&sys, &proc);
        let devices = gpu.sample_devices();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].observed.shared, Some(64 * 1024));
        assert_eq!(devices[0].observed.vram, None);
        let mut rows = ProcessCache::with_proc_root(&proc).refresh();
        gpu.sample_processes(&mut rows);
        assert_eq!(rows[0].gpu_memory.shared, Some(64 * 1024));
    }

    #[test]
    fn overlapping_nvml_replaces_drm_vram_on_one_device_and_other_devices_add() {
        let drv = |vram, shared| ProcessGpuMemory {
            vram: Some(vram),
            shared: Some(shared),
        };
        let drm = HashMap::from([
            ("0000:03:00.0".into(), HashMap::from([(10, drv(120, 15))])),
            (
                "0000:05:00.0".into(),
                HashMap::from([(10, drv(400, 25)), (11, drv(0, 50))]),
            ),
        ]);
        let nvml = HashMap::from([("0000:05:00.0".into(), HashMap::from([(10, 320), (12, 0)]))]);
        let result = combine_processes(drm, nvml);
        assert_eq!(result[&10], drv(440, 40));
        assert_eq!(result[&11], drv(0, 50));
        assert_eq!(
            result[&12],
            ProcessGpuMemory {
                vram: Some(0),
                shared: None
            }
        );
    }
}
