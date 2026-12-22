#[path = "clock.rs"]
mod clock;
use crate::counters::Query;
pub use crate::model::MemSnapshot;
use ntapi::ntexapi::{
    NtQuerySystemInformation, SYSTEM_PAGEFILE_INFORMATION as PageFile,
    SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION as Times, SystemPageFileInformation,
    SystemProcessorPerformanceInformation,
};
use std::{path::PathBuf, time::Instant};
use sysinfo::{MemoryRefreshKind, Networks, System};
use windows_sys::Win32::System::{Power::*, SystemInformation::*};

pub struct ResourcesSampler {
    system: System,
    network: Option<(Networks, Instant)>,
    page: u64,
    samples: Vec<Times>,
    previous: Vec<Option<(i64, i64)>>,
    performance: Option<Query>,
    frequency: Vec<PROCESSOR_POWER_INFORMATION>,
    files: Vec<u64>,
    ids: Vec<usize>,
    pub cpu_total: f64,
    pub cpu_cores: Vec<f64>,
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub mem: MemSnapshot,
    pub core_mhz: Vec<f64>,
    pub has_freq: bool,
}

fn page_files(buffer: &mut [u64]) -> (u64, u64) {
    let mut n = 0;
    let capacity = size_of_val(buffer) as u32;
    let ok = unsafe {
        NtQuerySystemInformation(
            SystemPageFileInformation,
            buffer.as_mut_ptr().cast(),
            capacity,
            &mut n,
        )
    };
    if ok < 0 || n > capacity {
        return (0, 0);
    }
    let (mut total, mut used, mut offset) = (0, 0, 0usize);
    while offset + size_of::<PageFile>() <= n as usize {
        let record = unsafe {
            buffer
                .as_ptr()
                .cast::<u8>()
                .add(offset)
                .cast::<PageFile>()
                .read_unaligned()
        };
        total += u64::from(record.TotalSize);
        used += u64::from(record.TotalInUse);
        if record.NextEntryOffset < size_of::<PageFile>() as u32 {
            break;
        }
        offset += record.NextEntryOffset as usize;
    }
    (total, used)
}
impl Default for ResourcesSampler {
    fn default() -> Self {
        Self::new()
    }
}
impl ResourcesSampler {
    pub fn new() -> Self {
        let system = System::new();
        let mut info = SYSTEM_INFO::default();
        unsafe {
            GetSystemInfo(&mut info);
        }
        let n = (info.dwNumberOfProcessors as usize).max(1);
        let mut result = Self {
            samples: vec![unsafe { std::mem::zeroed() }; n],
            previous: vec![None; n],
            performance: None,
            frequency: vec![PROCESSOR_POWER_INFORMATION::default(); n],
            files: vec![0; 2048],
            system,
            network: None,
            page: info.dwPageSize as u64,
            ids: (0..n).collect(),
            cpu_total: f64::NAN,
            cpu_cores: vec![f64::NAN; n],
            rx_rate: f64::NAN,
            tx_rate: f64::NAN,
            mem: MemSnapshot::default(),
            core_mhz: vec![0.; n],
            has_freq: false,
        };
        result.sample_cpu();
        result
    }
    pub fn core_ids(&self) -> &[usize] {
        &self.ids
    }
    pub(crate) fn online_cpus(&self) -> usize {
        self.ids.len().max(1)
    }
    pub(crate) fn pressure_dir(&self) -> PathBuf {
        PathBuf::new()
    }
    pub fn sample_cpu(&mut self) {
        let mut returned = 0;
        let bytes = size_of_val(self.samples.as_slice()) as u32;
        let status = unsafe {
            NtQuerySystemInformation(
                SystemProcessorPerformanceInformation,
                self.samples.as_mut_ptr().cast(),
                bytes,
                &mut returned,
            )
        };
        self.cpu_total = f64::NAN;
        self.cpu_cores.fill(f64::NAN);
        if status < 0 || returned > bytes {
            return;
        }
        let (mut total, mut busy) = (0., 0.);
        for (i, record) in self
            .samples
            .iter()
            .take(returned as usize / size_of::<Times>())
            .enumerate()
        {
            let (time, idle) = unsafe {
                (
                    *record.KernelTime.QuadPart() + *record.UserTime.QuadPart(),
                    *record.IdleTime.QuadPart(),
                )
            };
            if let Some((last, prev_idle)) = self.previous[i].replace((time, idle))
                && time > last
                && idle >= prev_idle
            {
                let delta = (time - last) as f64;
                let work = (delta - (idle - prev_idle) as f64).max(0.);
                total += delta;
                busy += work;
                self.cpu_cores[i] = 100. * work / delta;
            }
        }
        if total > 0. {
            self.cpu_total = 100. * busy / total;
        }
    }
    pub fn sample_freqs(&mut self) {
        let size = size_of_val(self.frequency.as_slice()) as u32;
        let status = unsafe {
            CallNtPowerInformation(
                ProcessorInformation,
                std::ptr::null(),
                0,
                self.frequency.as_mut_ptr().cast(),
                size,
            )
        };
        self.core_mhz.fill(f64::NAN);
        let query = self.performance.get_or_insert_with(|| {
            Query::new(&[r"\Processor Information(*)\% Processor Performance"])
        });
        if query.collect() {
            query.performance(|i, pct| {
                if let Some(slot) = self.core_mhz.get_mut(i) {
                    *slot = pct;
                }
            });
        }
        self.has_freq = false;
        for (v, cpu) in self.core_mhz.iter_mut().zip(&self.frequency) {
            *v = if status == 0 {
                clock::effective_mhz(cpu.MaxMhz, cpu.CurrentMhz, *v)
            } else {
                f64::NAN
            };
            self.has_freq |= v.is_finite();
        }
    }
    pub fn sample_memory(&mut self) -> MemSnapshot {
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        let total = self.system.total_memory();
        let used = total.saturating_sub(self.system.available_memory());
        let counts = page_files(&mut self.files);
        let (swap_total, swap_used) = (counts.0 * self.page, counts.1 * self.page);
        let pct = |n: u64, d: u64| 100. * n as f64 / d.max(1) as f64;
        self.mem = MemSnapshot {
            total,
            used,
            percent: pct(used, total),
            swap_total,
            swap_used,
            swap_percent: pct(swap_used, swap_total),
        };
        self.mem
    }
    pub fn sample_network(&mut self) {
        let now = Instant::now();
        let Some((net, last)) = &mut self.network else {
            self.network = Some((Networks::new_with_refreshed_list(), now));
            return;
        };
        net.refresh(true);
        let elapsed = now.duration_since(*last).as_secs_f64().max(0.001);
        *last = now;
        let (rx, tx) = net
            .iter()
            .filter(|(name, _)| !name.starts_with("Loopback"))
            .fold((0u64, 0u64), |(rx, tx), (_, n)| {
                (
                    rx.saturating_add(n.received()),
                    tx.saturating_add(n.transmitted()),
                )
            });
        self.rx_rate = rx as f64 / elapsed;
        self.tx_rate = tx as f64 / elapsed;
    }
}
