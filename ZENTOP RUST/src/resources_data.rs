use crate::proc_reader::{ProcReader, Scan};
use rustix::fs::{Access, access};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy, Default)]
struct CpuTimes {
    busy: u64,
    total: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MemSnapshot {
    pub total: u64,
    pub used: u64,
    pub percent: f64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub swap_percent: f64,
}

struct NetworkSample {
    rx: u64,
    tx: u64,
    at: Instant,
}

enum FrequencySource {
    CpuFreq(Vec<Option<ProcReader>>),
    CpuInfo(ProcReader),
    Unavailable,
}

pub struct ResourcesSampler {
    stat_file: ProcReader,
    mem_file: ProcReader,
    net_file: ProcReader,
    cpuinfo_path: PathBuf,
    sys_root: PathBuf,
    core_ids: Vec<usize>,
    prev_total: CpuTimes,
    prev_cores: Vec<(usize, CpuTimes)>,
    now_cores: Vec<(usize, CpuTimes)>,
    has_cpu_sample: bool,
    prev_net: Option<NetworkSample>,
    freq_source: Option<FrequencySource>,
    pub cpu_total: f64,
    pub cpu_cores: Vec<f64>,
    pub rx_rate: f64,
    pub tx_rate: f64,
    pub mem: MemSnapshot,
    pub core_mhz: Vec<f64>,
    pub has_freq: bool,
}

impl Default for ResourcesSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl ResourcesSampler {
    pub fn new() -> Self {
        // /proc/stat covers the system, even when this process has a smaller affinity mask.
        // SAFETY: sysconf needs only a valid configuration constant.
        let configured = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
        let core_count = usize::try_from(configured)
            .ok()
            .filter(|count| *count > 0)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from));
        let sys_root =
            std::env::var_os("ZENTOP_SYSFS").map_or_else(|| PathBuf::from("/sys"), PathBuf::from);
        Self::with_roots(Path::new("/proc"), &sys_root, core_count)
    }

    /// Create a sampler for the given procfs and sysfs trees.
    pub fn with_roots(proc_root: &Path, sys_root: &Path, core_count: usize) -> Self {
        let mut core_ids = fs::read_to_string(sys_root.join("devices/system/cpu/present"))
            .map(|list| parse_cpu_list(&list))
            .unwrap_or_default();
        if core_ids.is_empty() {
            core_ids.extend(0..core_count);
        }
        let core_count = core_ids.len();
        Self {
            stat_file: ProcReader::new(proc_root.join("stat"), 512 + 128 * core_count),
            mem_file: ProcReader::new(proc_root.join("meminfo"), 8192),
            net_file: ProcReader::new(proc_root.join("net/dev"), 8192),
            cpuinfo_path: proc_root.join("cpuinfo"),
            sys_root: sys_root.to_owned(),
            core_ids,
            prev_total: CpuTimes::default(),
            prev_cores: Vec::with_capacity(core_count),
            now_cores: Vec::with_capacity(core_count),
            has_cpu_sample: false,
            prev_net: None,
            freq_source: None,
            cpu_total: 0.0,
            cpu_cores: vec![f64::NAN; core_count],
            rx_rate: 0.0,
            tx_rate: 0.0,
            mem: MemSnapshot::default(),
            core_mhz: Vec::new(),
            has_freq: false,
        }
    }

    /// The actual Linux CPU IDs for the usage and frequency slots.
    pub fn core_ids(&self) -> &[usize] {
        &self.core_ids
    }

    pub fn sample_cpu(&mut self) {
        if !self.stat_file.read_all(true) {
            return;
        }

        let mut scan = Scan::new(self.stat_file.bytes());
        let mut total = CpuTimes::default();
        self.now_cores.clear();
        while scan.starts_with(b"cpu") {
            let aggregate = scan.starts_with(b"cpu ");
            scan.skip(3);
            if aggregate {
                total = parse_cpu(&mut scan);
            } else if let Some(id) = scan
                .next_uint()
                .and_then(|value| usize::try_from(value).ok())
            {
                self.now_cores.push((id, parse_cpu(&mut scan)));
            }
            scan.next_line();
        }
        if self.has_cpu_sample {
            self.cpu_total = cpu_percent(total, self.prev_total);
        }
        self.now_cores.sort_unstable_by_key(|&(id, _)| id);
        if !self
            .now_cores
            .iter()
            .map(|(id, _)| id)
            .eq(self.prev_cores.iter().map(|(id, _)| id))
        {
            // Keep offline slots and discover newly added cores. Refresh
            // cpufreq descriptors that may have appeared as cores came online.
            if self
                .now_cores
                .iter()
                .any(|(id, _)| self.core_ids.binary_search(id).is_err())
            {
                self.core_ids
                    .extend(self.now_cores.iter().map(|&(id, _)| id));
                self.core_ids.sort_unstable();
                self.core_ids.dedup();
                self.cpu_cores.resize(self.core_ids.len(), f64::NAN);
            }
            self.freq_source = None;
        }
        self.cpu_cores.fill(f64::NAN);
        for &(id, current) in &self.now_cores {
            let slot = self
                .core_ids
                .binary_search(&id)
                .expect("sampled CPU has a slot");
            self.cpu_cores[slot] = self
                .prev_cores
                .binary_search_by_key(&id, |&(id, _)| id)
                .map_or(0.0, |index| cpu_percent(current, self.prev_cores[index].1));
        }
        std::mem::swap(&mut self.prev_cores, &mut self.now_cores);
        self.prev_total = total;
        self.has_cpu_sample = true;
    }

    pub fn sample_memory(&mut self) -> MemSnapshot {
        if self.mem_file.read(true) {
            self.mem = parse_memory(self.mem_file.bytes());
        }
        self.mem
    }

    pub fn sample_network(&mut self) {
        self.sample_network_at(Instant::now());
    }

    fn sample_network_at(&mut self, now: Instant) {
        if !self.net_file.read_all(true) {
            return;
        }
        let (rx, tx) = parse_network(self.net_file.bytes());
        if let Some(previous) = &self.prev_net {
            let dt = now.duration_since(previous.at).as_secs_f64();
            self.rx_rate = counter_rate(rx, previous.rx, dt);
            self.tx_rate = counter_rate(tx, previous.tx, dt);
        }
        self.prev_net = Some(NetworkSample { rx, tx, at: now });
    }

    pub fn sample_freqs(&mut self) {
        if self.freq_source.is_none() {
            let source = self.open_freq_source();
            self.has_freq = !matches!(source, FrequencySource::Unavailable);
            self.freq_source = Some(source);
            self.core_mhz.clear();
            self.core_mhz.resize(self.core_ids.len(), f64::NAN);
        }

        match self.freq_source.as_mut() {
            Some(FrequencySource::CpuFreq(files)) => {
                for (mhz, file) in self.core_mhz.iter_mut().zip(files) {
                    let khz = file.as_mut().and_then(|file| {
                        if file.read(true) {
                            Scan::new(file.bytes()).next_uint()
                        } else {
                            None
                        }
                    });
                    *mhz = khz
                        .filter(|&value| value > 0)
                        .map_or(f64::NAN, |value| value as f64 / 1000.0);
                }
            }
            Some(FrequencySource::CpuInfo(file)) => {
                self.core_mhz.fill(f64::NAN);
                if file.read_all(true) {
                    let mut scan = Scan::new(file.bytes());
                    let mut slot = None;
                    while !scan.at_end() {
                        if scan.starts_with(b"\n") {
                            slot = None;
                        } else if scan.starts_with(b"processor") && scan.skip_past(b':') {
                            slot = scan
                                .next_uint()
                                .and_then(|id| usize::try_from(id).ok())
                                .and_then(|id| self.core_ids.binary_search(&id).ok());
                        } else if scan.starts_with(b"cpu MHz")
                            && scan.skip_past(b':')
                            && let Some(slot) = slot
                        {
                            self.core_mhz[slot] = parse_decimal(&mut scan);
                        }
                        scan.next_line();
                    }
                }
            }
            _ => return,
        }
        if self.has_cpu_sample {
            for (mhz, usage) in self.core_mhz.iter_mut().zip(&self.cpu_cores) {
                if usage.is_nan() {
                    *mhz = f64::NAN;
                }
            }
        }
    }

    fn open_freq_source(&self) -> FrequencySource {
        let files: Vec<_> = self
            .core_ids
            .iter()
            .map(|index| {
                let path = self.sys_root.join(format!(
                    "devices/system/cpu/cpu{index}/cpufreq/scaling_cur_freq"
                ));
                access(&path, Access::READ_OK)
                    .is_ok()
                    .then(|| ProcReader::new(path, 32))
            })
            .collect();
        if files.iter().any(Option::is_some) {
            return FrequencySource::CpuFreq(files);
        }
        let mut info = ProcReader::new(&self.cpuinfo_path, 4096 + 2048 * self.core_ids.len());
        if info.read_all(true)
            && info
                .bytes()
                .windows(b"cpu MHz".len())
                .any(|window| window == b"cpu MHz")
        {
            FrequencySource::CpuInfo(info)
        } else {
            FrequencySource::Unavailable
        }
    }
}

pub(crate) fn parse_cpu_list(list: &str) -> Vec<usize> {
    let mut ids = Vec::new();
    for range in list.trim().split(',') {
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let (Ok(first), Ok(last)) = (first.parse::<usize>(), last.parse::<usize>()) else {
            return Vec::new();
        };
        if first > last {
            return Vec::new();
        }
        ids.extend(first..=last);
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn parse_cpu(scan: &mut Scan<'_>) -> CpuTimes {
    let mut total = 0_u64;
    let mut idle = 0_u64;
    // Guest time is already part of user time. I/O wait is idle here.
    for field in 0..8 {
        let Some(value) = scan.next_uint() else { break };
        total = total.saturating_add(value);
        if field == 3 || field == 4 {
            idle = idle.saturating_add(value);
        }
    }
    CpuTimes {
        busy: total.saturating_sub(idle),
        total,
    }
}

fn cpu_percent(now: CpuTimes, previous: CpuTimes) -> f64 {
    if now.total <= previous.total {
        return 0.0;
    }
    let busy = now.busy.saturating_sub(previous.busy);
    let total = now.total - previous.total;
    100.0 * (busy.min(total) as f64 / total as f64)
}

fn parse_memory(bytes: &[u8]) -> MemSnapshot {
    let mut scan = Scan::new(bytes);
    let mut snapshot = MemSnapshot::default();
    let (mut free, mut buffers, mut cached, mut reclaimable, mut swap_free) =
        (0_u64, 0_u64, 0_u64, 0_u64, 0_u64);
    let mut available = None;
    while !scan.at_end() {
        let start = scan.pos;
        if scan.skip_past(b':') {
            let key = &bytes[start..scan.pos - 1];
            let value = scan.next_uint().unwrap_or_default().saturating_mul(1024);
            match key {
                b"MemTotal" => snapshot.total = value,
                b"MemFree" => free = value,
                b"MemAvailable" => available = Some(value),
                b"Buffers" => buffers = value,
                b"Cached" => cached = value,
                b"SReclaimable" => reclaimable = value,
                b"SwapTotal" => snapshot.swap_total = value,
                b"SwapFree" => swap_free = value,
                _ => {}
            }
        }
        scan.next_line();
    }
    let unused = free
        .saturating_add(buffers)
        .saturating_add(cached)
        .saturating_add(reclaimable);
    snapshot.used = if snapshot.total > unused {
        snapshot.total - unused
    } else {
        snapshot.total.saturating_sub(free)
    };
    snapshot.percent = usage_percent(
        snapshot.total.saturating_sub(available.unwrap_or(unused)),
        snapshot.total,
    );
    snapshot.swap_used = snapshot.swap_total.saturating_sub(swap_free);
    snapshot.swap_percent = usage_percent(snapshot.swap_used, snapshot.swap_total);
    snapshot
}

fn usage_percent(used: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        100.0 * (used as f64 / total as f64)
    }
}

fn parse_network(bytes: &[u8]) -> (u64, u64) {
    let mut scan = Scan::new(bytes);
    let (mut rx, mut tx) = (0_u64, 0_u64);
    // The total includes every interface, including loopback.
    while !scan.at_end() {
        if scan.skip_past(b':') {
            rx = rx.saturating_add(scan.next_uint().unwrap_or_default());
            for _ in 0..7 {
                scan.next_uint();
            }
            tx = tx.saturating_add(scan.next_uint().unwrap_or_default());
        }
        scan.next_line();
    }
    (rx, tx)
}

fn counter_rate(now: u64, previous: u64, elapsed: f64) -> f64 {
    if elapsed > 0.0 {
        now.saturating_sub(previous) as f64 / elapsed
    } else {
        0.0
    }
}

fn parse_decimal(scan: &mut Scan<'_>) -> f64 {
    let Some(whole) = scan.next_uint() else {
        return f64::NAN;
    };
    let mut value = whole as f64;
    if scan.starts_with(b".") {
        scan.skip(1);
        let mut scale = 0.1;
        while let Some(&digit @ b'0'..=b'9') = scan.bytes.get(scan.pos) {
            value += f64::from(digit - b'0') * scale;
            scale /= 10.0;
            scan.skip(1);
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    struct Fixture {
        _dir: tempfile::TempDir,
        proc_root: PathBuf,
        sys_root: PathBuf,
        sampler: ResourcesSampler,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let proc_root = dir.path().join("proc");
            let sys_root = dir.path().join("sys");
            fs::create_dir_all(proc_root.join("net")).unwrap();
            let sampler = ResourcesSampler::with_roots(&proc_root, &sys_root, 2);
            Self {
                _dir: dir,
                proc_root,
                sys_root,
                sampler,
            }
        }

        fn write_proc(&self, path: &str, contents: &str) {
            // Truncate and update the same inode so the kept fd sees the new sample.
            fs::write(self.proc_root.join(path), contents).unwrap();
        }
    }

    #[test]
    fn cpu_uses_deltas_excludes_wait_and_guest_and_preserves_ids_on_topology_change() {
        let mut f = Fixture::new();
        f.write_proc(
            "stat",
            "cpu 200 0 100 700 100 10 10 0 999 999\n\
             cpu0 100 0 50 350 50 5 5 0 499 499\n\
             cpu1 100 0 50 350 50 5 5 0 500 500\n",
        );
        f.sampler.sample_cpu();
        assert_eq!(f.sampler.cpu_total, 0.0);
        assert_eq!(f.sampler.cpu_cores, [0.0, 0.0]);
        f.write_proc(
            "stat",
            "cpu 220 0 100 720 120 10 10 0 9999 9999\n\
             cpu0 120 0 50 350 50 5 5 0 4999 4999\n\
             cpu1 100 0 50 370 70 5 5 0 5000 5000\n",
        );
        f.sampler.sample_cpu();
        assert!((f.sampler.cpu_total - 100.0 / 3.0).abs() < 1e-9);
        assert_eq!(f.sampler.cpu_cores, [100.0, 0.0]);
        f.write_proc("stat", "cpu 220 0 100 730\ncpu0 120 0 50 360\n");
        f.sampler.sample_cpu();
        assert_eq!(f.sampler.cpu_total, 0.0);
        assert_eq!(f.sampler.core_ids(), [0, 1]);
        assert_eq!(f.sampler.cpu_cores[0], 0.0);
        assert!(f.sampler.cpu_cores[1].is_nan());
    }

    #[test]
    fn memory_separates_used_bytes_from_available_percentage() {
        let mut f = Fixture::new();
        assert_eq!(f.sampler.sample_memory(), MemSnapshot::default());
        f.write_proc(
            "meminfo",
            "MemTotal: 1000 kB\nMemFree: 100 kB\nMemAvailable: 500 kB\n\
             Buffers: 50 kB\nCached: 200 kB\nSReclaimable: 50 kB\n\
             SwapTotal: 100 kB\nSwapFree: 25 kB\n",
        );
        assert_eq!(
            f.sampler.sample_memory(),
            MemSnapshot {
                total: 1000 * 1024,
                used: 600 * 1024,
                percent: 50.0,
                swap_total: 100 * 1024,
                swap_used: 75 * 1024,
                swap_percent: 75.0,
            },
        );
        f.write_proc(
            "meminfo",
            "MemTotal: 1000 kB\nMemFree: 100 kB\n\
             Buffers: 50 kB\nCached: 200 kB\nSReclaimable: 50 kB\n",
        );
        let mem = f.sampler.sample_memory();
        assert_eq!(
            (mem.used, mem.percent, mem.swap_percent),
            (600 * 1024, 60.0, 0.0)
        );
    }

    #[test]
    fn network_includes_loopback_and_clamps_reset_counters() {
        let mut f = Fixture::new();
        let start = Instant::now();
        f.write_proc(
            "net/dev",
            "lo: 10 1 0 0 0 0 0 0 20\neth0: 30 1 0 0 0 0 0 0 40\n",
        );
        f.sampler.sample_network_at(start);
        assert_eq!((f.sampler.rx_rate, f.sampler.tx_rate), (0.0, 0.0));
        f.write_proc(
            "net/dev",
            "lo: 50 1 0 0 0 0 0 0 100\neth0: 90 1 0 0 0 0 0 0 160\n",
        );
        f.sampler.sample_network_at(start + Duration::from_secs(2));
        assert_eq!((f.sampler.rx_rate, f.sampler.tx_rate), (50.0, 100.0));
        f.write_proc("net/dev", "lo: 1 1 0 0 0 0 0 0 360\n");
        f.sampler.sample_network_at(start + Duration::from_secs(4));
        assert_eq!((f.sampler.rx_rate, f.sampler.tx_rate), (0.0, 50.0));
    }

    #[test]
    fn network_reads_interfaces_beyond_the_initial_buffer() {
        let mut f = Fixture::new();
        let start = Instant::now();
        let mut network = String::new();
        for index in 0..300 {
            use std::fmt::Write;
            writeln!(
                network,
                "iface{index}: 1000 2 3 4 5 6 7 8 2000 2 3 4 5 6 7 8"
            )
            .unwrap();
        }
        let first = format!("{network}last0: 1000 2 3 4 5 6 7 8 2000\n");
        assert!(network.len() > 8192);
        f.write_proc("net/dev", &first);
        f.sampler.sample_network_at(start);
        f.write_proc(
            "net/dev",
            &format!("{network}last0: 1400 2 3 4 5 6 7 8 2600\n"),
        );
        f.sampler.sample_network_at(start + Duration::from_secs(2));
        assert_eq!((f.sampler.rx_rate, f.sampler.tx_rate), (200.0, 300.0));
    }

    #[test]
    fn cpuinfo_frequencies_follow_the_processor_id() {
        let mut f = Fixture::new();
        f.write_proc(
            "cpuinfo",
            "processor : 1\ncpu MHz : 2800.0\n\nprocessor : 0\ncpu MHz : 1600.0\n",
        );
        f.sampler.sample_freqs();
        assert_eq!(f.sampler.core_mhz, [1600.0, 2800.0]);
    }

    #[test]
    fn replacing_an_online_cpu_does_not_reuse_its_baseline() {
        let mut f = Fixture::new();
        f.write_proc("stat", "cpu 10 0 0 90\ncpu1 10 0 0 90\n");
        f.sampler.sample_cpu();
        f.write_proc("stat", "cpu 40 0 0 160\ncpu7 40 0 0 160\n");
        f.sampler.sample_cpu();
        assert_eq!(f.sampler.core_ids(), [0, 1, 7]);
        assert!(f.sampler.cpu_cores[1].is_nan());
        assert_eq!(f.sampler.cpu_cores[2], 0.0);
        assert_eq!(f.sampler.cpu_total, 30.0);
    }

    #[test]
    fn cpufreq_precedes_cpuinfo_and_missing_cores_remain_unknown() {
        let mut f = Fixture::new();
        let freq = f
            .sys_root
            .join("devices/system/cpu/cpu0/cpufreq/scaling_cur_freq");
        fs::create_dir_all(freq.parent().unwrap()).unwrap();
        fs::write(&freq, "2500500\n").unwrap();
        f.write_proc(
            "cpuinfo",
            "processor\t: 0\ncpu MHz\t: 1000.250\n\nprocessor\t: 1\ncpu MHz\t: 2000.500\n",
        );
        f.sampler.sample_freqs();
        assert!(f.sampler.has_freq);
        assert_eq!(f.sampler.core_mhz[0], 2500.5);
        assert!(f.sampler.core_mhz[1].is_nan());
        fs::write(&freq, "0\n").unwrap();
        f.sampler.sample_freqs();
        assert!(f.sampler.core_mhz[0].is_nan());

        let mut fallback =
            ResourcesSampler::with_roots(&f.proc_root, &f.sys_root.join("missing"), 2);
        fallback.sample_freqs();
        assert!(fallback.has_freq);
        assert_eq!(fallback.core_mhz, [1000.25, 2000.5]);
    }
}
