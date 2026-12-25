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
// PDH returns pid_<decimal>_luid_... in UTF-16. The adapter suffix can
// be much longer than the identifier and is irrelevant to per-process totals.
pub(crate) fn process_id(name: &[u16]) -> Option<i32> {
    let (prefix, rest) = name.split_at_checked(4)?;
    if !prefix
        .iter()
        .zip(b"pid_")
        .all(|(&ch, expected)| ch <= 0x7f && (ch as u8).eq_ignore_ascii_case(expected))
    {
        return None;
    }
    let digits = rest.split(|&ch| ch == u16::from(b'_')).next()?;
    if digits.is_empty() {
        return None;
    }
    // Preserve signed parsing for unusual instance names.
    if digits[0] == u16::from(b'+') || digits[0] == u16::from(b'-') {
        return String::from_utf16_lossy(digits).parse().ok();
    }
    digits.iter().try_fold(0i32, |pid, &ch| {
        let digit = ch.checked_sub(u16::from(b'0'))?;
        if digit > 9 {
            return None;
        }
        pid.checked_mul(10)?.checked_add(i32::from(digit))
    })
}

fn add_usage(row: &mut ProcessGpuMemory, counter: usize, bytes: u64) {
    let slot = if counter == 0 {
        &mut row.vram
    } else {
        &mut row.shared
    };
    *slot = Some(slot.unwrap_or(0).saturating_add(bytes));
}

fn memory<K: Eq + std::hash::Hash>(
    query: &Query,
    key: impl Fn(&[u16]) -> Option<K>,
) -> HashMap<K, ProcessGpuMemory> {
    let mut map = HashMap::new();
    for i in 0..2 {
        query.wide_values(i, |name, n| {
            if let Some(id) = key(name) {
                add_usage(map.entry(id).or_default(), i, n as u64);
            }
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

fn engine_usage(engines: &mut HashMap<String, f64>, raw: &[u16], value: f64) {
    // PDH keys are normally short ASCII strings. Borrow the scratch key for hits.
    const MARKER: [u16; 6] = [
        b'_' as u16,
        b'l' as u16,
        b'u' as u16,
        b'i' as u16,
        b'd' as u16,
        b'_' as u16,
    ];
    let Some(pos) = raw.windows(MARKER.len()).position(|s| s == MARKER) else {
        return;
    };
    let tail = &raw[pos + 1..];
    let mut bytes = [0u8; 128];
    if tail.len() <= bytes.len() && tail.iter().all(|&c| c < 128) {
        for (dst, &c) in bytes.iter_mut().zip(tail) {
            *dst = (c as u8).to_ascii_lowercase();
        }
        let key = std::str::from_utf8(&bytes[..tail.len()]).unwrap();
        if let Some(total) = engines.get_mut(key) {
            *total += value;
        } else {
            engines.insert(key.to_owned(), value);
        }
    } else {
        let mut key = String::from_utf16_lossy(tail);
        key.make_ascii_lowercase();
        *engines.entry(key).or_default() += value;
    }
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
        let stats = if ok {
            memory(q, |name| {
                let mut id = String::from_utf16_lossy(name);
                id.make_ascii_lowercase();
                Some(id)
            })
        } else {
            HashMap::new()
        };
        // Adapter names, LUIDs and capacities are stable between hot-plug events.
        if self.detected.is_none_or(|t| t.elapsed().as_secs() >= 15) {
            self.adapters = adapters();
            self.detected = Some(std::time::Instant::now());
        }
        let list = device_list(self.adapters.as_ref(), &stats);
        let mut engines = HashMap::<String, f64>::new();
        if ok {
            q.wide_values(2, |key, value| engine_usage(&mut engines, key, value));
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
        let mut map = memory(q, process_id);
        for row in rows {
            row.gpu_memory = map.remove(&row.pid).unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn engine_aggregation_matches_utf16_decoding_and_keeps_distinct_engines() {
        let mut actual = HashMap::new();
        let mut expected = HashMap::<String, f64>::new();
        let mut names: Vec<Vec<u16>> = [
            "pid_1_luid_0xAB_phys_0_eng_0",
            "pid_2_luid_0xab_phys_0_eng_0",
            "pid_2_luid_0xab_phys_0_eng_1",
            "pid_3_luid_é_phys_1_eng_0",
            "_Total",
            &format!("pid_4_luid_{}", "x".repeat(180)),
        ]
        .into_iter()
        .map(|s| s.encode_utf16().collect())
        .collect();
        names[3].push(0xd800);
        for raw in names {
            engine_usage(&mut actual, &raw, 1.5);
            if let Some((_, suffix)) = String::from_utf16_lossy(&raw).split_once("_luid_") {
                *expected
                    .entry(format!("luid_{suffix}").to_ascii_lowercase())
                    .or_default() += 1.5;
            }
        }
        assert_eq!(actual, expected);
        assert_eq!(actual["luid_0xab_phys_0_eng_0"], 3.0);
    }

    #[test]
    fn parses_only_the_instance_pid() {
        let parse = |s: &str| process_id(&s.encode_utf16().collect::<Vec<_>>());
        assert_eq!(parse("PID_0042_luid_0x0000_phys_0"), Some(42));
        assert_eq!(parse("pid_0"), Some(0));
        assert_eq!(parse("pid_2147483647_x"), Some(i32::MAX));
        assert_eq!(parse("pid_+42"), Some(42));
        for bad in [
            "",
            "pi",
            "pid",
            "pid_",
            "pid__0",
            "_Total",
            "pid_42z_1",
            "pid_2147483648",
            "pid_３",
        ] {
            assert_eq!(parse(bad), None);
        }
        let mut name: Vec<u16> = "pid_17_".encode_utf16().collect();
        name.push(0xd800);
        assert_eq!(process_id(&name), Some(17));
    }
    #[test]
    fn aggregates_adapters_without_inventing_missing_values() {
        let mut row = ProcessGpuMemory::default();
        add_usage(&mut row, 1, 0);
        assert_eq!(
            row,
            ProcessGpuMemory {
                vram: None,
                shared: Some(0)
            }
        );
        add_usage(&mut row, 0, 42);
        add_usage(&mut row, 0, 21);
        add_usage(&mut row, 1, u64::MAX);
        add_usage(&mut row, 1, 1);
        assert_eq!(
            row,
            ProcessGpuMemory {
                vram: Some(63),
                shared: Some(u64::MAX)
            }
        );
    }
    #[test]
    fn do_not_reintroduce_software_or_orphan_counters() {
        let physical = BTreeMap::from([("radeon".into(), ("Radeon".into(), 8, 12))]);
        let stats = HashMap::from([("unknown".into(), ProcessGpuMemory::default())]);
        assert_eq!(device_list(Some(&physical), &stats).len(), 1);
        assert!(device_list(Some(&Adapters::new()), &stats).is_empty());
        assert_eq!(device_list(None, &stats).len(), 1);
    }
}
