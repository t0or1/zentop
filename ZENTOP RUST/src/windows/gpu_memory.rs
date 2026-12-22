pub use crate::model::{Activity, GpuDeviceMemory, GpuMemoryUsage, ProcessGpuMemory};
use crate::{counters::Query, process_scan::ProcessRow};
use std::collections::{BTreeMap, HashMap};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

#[derive(Default)]
pub(crate) struct GpuMemorySampler {
    adapters: Option<Adapters>,
    detected: Option<std::time::Instant>,
    devices: Option<Query>,
    processes: Option<Query>,
}
fn adapters() -> Option<Adapters> {
    let mut result = BTreeMap::new();
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return None;
    };
    for i in 0..64 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else {
            break;
        };
        let Ok(d) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if d.Flags & 2 != 0 {
            continue;
        }
        let end = d
            .Description
            .iter()
            .position(|&v| v == 0)
            .unwrap_or(d.Description.len());
        let id = format!(
            "luid_0x{:08x}_0x{:08x}_phys_0",
            d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart
        );
        result.insert(
            id,
            (
                String::from_utf16_lossy(&d.Description[..end]),
                d.DedicatedVideoMemory as u64,
                d.SharedSystemMemory as u64,
            ),
        );
    }
    Some(result)
}
fn memory(query: &Query) -> HashMap<String, ProcessGpuMemory> {
    let mut map = HashMap::<String, ProcessGpuMemory>::new();
    for i in 0..2 {
        query.values(i, |name, n| {
            let row = map.entry(name.to_ascii_lowercase()).or_default();
            let slot = if i == 0 {
                &mut row.vram
            } else {
                &mut row.shared
            };
            *slot = Some(slot.unwrap_or(0).saturating_add(n as u64));
        });
    }
    map
}
fn usage(n: Option<u64>, total: u64) -> Option<GpuMemoryUsage> {
    let used = n?;
    (total > 0).then_some(GpuMemoryUsage {
        used,
        total,
        free: total.saturating_sub(used),
        reserved: None,
    })
}
type Adapters = BTreeMap<String, (String, u64, u64)>;
// WDDM also reports software devices and counters left by disconnected GPUs.
// Only use counter-only identities if DXGI itself could not be queried.
fn device_list(adapters: Option<&Adapters>, stats: &HashMap<String, ProcessGpuMemory>) -> Adapters {
    adapters.cloned().unwrap_or_else(|| {
        stats
            .keys()
            .enumerate()
            .map(|(i, id)| (id.clone(), (format!("WDDM adapter {i}"), 0, 0)))
            .collect()
    })
}
impl GpuMemorySampler {
    pub(crate) fn new() -> Self {
        Self::default()
    }
    pub(crate) fn sample_devices(&mut self) -> Vec<GpuDeviceMemory> {
        let q = self.devices.get_or_insert_with(|| {
            Query::new(&[
                r"\GPU Adapter Memory(*)\Dedicated Usage",
                r"\GPU Adapter Memory(*)\Shared Usage",
                r"\GPU Engine(*)\Utilization Percentage",
            ])
        });
        let ok = q.collect();
        let stats = if ok { memory(q) } else { HashMap::new() };
        // Adapter names, LUIDs and capacities are stable between hot-plug events.
        if self.detected.is_none_or(|t| t.elapsed().as_secs() >= 15) {
            self.adapters = adapters();
            self.detected = Some(std::time::Instant::now());
        }
        let list = device_list(self.adapters.as_ref(), &stats);
        let mut engines = HashMap::<String, f64>::new();
        if ok {
            q.values(2, |key, value| {
                if let Some((_, suffix)) = key.split_once("_luid_") {
                    *engines
                        .entry(format!("luid_{suffix}").to_ascii_lowercase())
                        .or_default() += value;
                }
            });
        }
        list.into_iter()
            .map(|(id, (name, dedicated, shared))| {
                let observed = stats.get(&id).copied().unwrap_or_default();
                let prefix = format!("{id}_eng_");
                let activity = engines
                    .iter()
                    .filter(|(k, _)| k.starts_with(&prefix))
                    .map(|(_, v)| *v)
                    .reduce(f64::max)
                    .map_or(Activity::Unavailable, |v| {
                        Activity::Busy(v.round().clamp(0., 100.) as u8)
                    });
                GpuDeviceMemory {
                    id,
                    name,
                    activity,
                    driver: "WDDM".into(),
                    vram: usage(observed.vram, dedicated),
                    shared: usage(observed.shared, shared),
                    observed,
                }
            })
            .collect()
    }
    pub(crate) fn sample_processes(&mut self, rows: &mut [ProcessRow]) {
        let q = self.processes.get_or_insert_with(|| {
            Query::new(&[
                r"\GPU Process Memory(*)\Dedicated Usage",
                r"\GPU Process Memory(*)\Shared Usage",
            ])
        });
        if !q.collect() {
            return;
        }
        let mut map = HashMap::<i32, ProcessGpuMemory>::new();
        for (key, data) in memory(q) {
            let Some(pid) = key
                .strip_prefix("pid_")
                .and_then(|s| s.split('_').next()?.parse().ok())
            else {
                continue;
            };
            let row = map.entry(pid).or_default();
            let add = |slot: &mut Option<u64>, n: Option<u64>| {
                if let Some(n) = n {
                    *slot = Some(slot.unwrap_or(0).saturating_add(n));
                }
            };
            add(&mut row.vram, data.vram);
            add(&mut row.shared, data.shared);
        }
        for row in rows {
            row.gpu_memory = map.remove(&row.pid).unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn do_not_reintroduce_software_or_orphan_counters() {
        let physical = BTreeMap::from([("radeon".into(), ("Radeon".into(), 8, 12))]);
        let stats = HashMap::from([("unknown".into(), ProcessGpuMemory::default())]);
        assert_eq!(device_list(Some(&physical), &stats).len(), 1);
        assert!(device_list(Some(&Adapters::new()), &stats).is_empty());
        assert_eq!(device_list(None, &stats).len(), 1);
    }
}
