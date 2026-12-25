use crate::{
    gpu_devices::{drm_device_id, pci_bdf},
    gpu_memory::ProcessGpuMemory,
    process_scan::{ProcessRow, start_ticks_at},
};
use rustix::fs::{Mode, OFlags, RawDir, open, readlinkat_raw};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::{self, File},
    io::Read,
    mem::MaybeUninit,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const DISCOVERY_INTERVAL: Duration = Duration::from_secs(6);
const FDINFO_LIMIT: u64 = 64 * 1024;

pub(crate) struct DrmMemory {
    proc_root: PathBuf,
    sys_root: PathBuf,
    clients: HashMap<i32, Candidate>,
    next_discovery: Option<Instant>,
    fdinfo: String,
    previous: Option<(Instant, EngineCounters)>,
}

struct Candidate {
    start_ticks: i64,
    stat: PathBuf,
    fds: Vec<(PathBuf, PathBuf)>,
}

#[derive(Default)]
struct Stats {
    memory: ProcessGpuMemory,
    engines: HashMap<String, Counter>,
}
#[derive(Default, Copy, Clone)]
struct Counter {
    ns: u64,
    capacity: u64,
}
type ClientMemory = HashMap<String, HashMap<u64, Stats>>;
type EngineCounters = HashMap<(String, u64, String), Counter>;
type Activity = HashMap<String, Vec<(String, u8)>>;
pub(crate) type DrmProcessMemory = HashMap<String, HashMap<i32, ProcessGpuMemory>>;

impl DrmMemory {
    pub(crate) fn new(proc_root: &Path, sys_root: &Path) -> Self {
        Self {
            proc_root: proc_root.to_owned(),
            sys_root: sys_root.to_owned(),
            clients: HashMap::new(),
            next_discovery: None,
            previous: None,
            fdinfo: String::with_capacity(2048),
        }
    }

    fn refresh_clients(&mut self, rows: Option<&[ProcessRow]>) {
        let now = Instant::now();
        if self.next_discovery.is_none_or(|next| now >= next) {
            self.discover(rows);
            self.next_discovery = Some(Instant::now() + DISCOVERY_INTERVAL);
        }
    }

    pub(crate) fn sample_devices(&mut self) -> (HashMap<String, ProcessGpuMemory>, Activity) {
        self.sample_at(Instant::now())
    }
    fn sample_at(&mut self, now: Instant) -> (HashMap<String, ProcessGpuMemory>, Activity) {
        self.refresh_clients(None);
        let mut global = ClientMemory::new();
        for candidate in self.clients.values() {
            for (device, clients) in
                sample_clients(&self.sys_root, candidate, &mut self.fdinfo, true)
            {
                let merged = global.entry(device).or_default();
                for (id, memory) in clients {
                    merge_client(merged, id, memory);
                }
            }
        }
        let mut current = EngineCounters::new();
        let memory = global
            .into_iter()
            .map(|(device, clients)| {
                let total = sum(clients.into_iter().map(|(id, stats)| {
                    for (engine, counter) in stats.engines {
                        current.insert((device.clone(), id, engine), counter);
                    }
                    stats.memory
                }));
                (device, total)
            })
            .collect();
        let mut usage = Activity::new();
        if let Some((at, prev)) = &self.previous {
            let dt = now.duration_since(*at);
            if !dt.is_zero() && dt <= Duration::from_secs(3) {
                let mut totals = HashMap::new();
                for (key, v) in &mut current {
                    let Some(old) = prev.get(key) else { continue };
                    if old.capacity != v.capacity || v.capacity == 0 {
                        continue;
                    }
                    let Some(delta) = v.ns.checked_sub(old.ns) else {
                        // DRM counters can dip temporarily. Preserve the high-water
                        // mark so the next interval does not count old work again.
                        v.ns = old.ns;
                        continue;
                    };
                    let fraction = delta as f64 / dt.as_nanos() as f64 / v.capacity as f64;
                    *totals.entry((&key.0, &key.2)).or_insert(0.) += fraction;
                }
                for ((device, engine), value) in totals {
                    usage
                        .entry(device.clone())
                        .or_default()
                        .push((engine.clone(), (value.min(1.) * 100.).round() as u8));
                }
                for list in usage.values_mut() {
                    list.sort_unstable();
                }
            }
        }
        self.previous = Some((now, current));
        (memory, usage)
    }

    pub(crate) fn sample_processes(&mut self, rows: &[ProcessRow]) -> DrmProcessMemory {
        self.refresh_clients(Some(rows));
        let mut processes = DrmProcessMemory::new();
        for row in rows {
            let Some(candidate) = self
                .clients
                .get(&row.pid)
                .filter(|candidate| candidate.start_ticks == row.start_ticks)
            else {
                continue;
            };
            for (device, clients) in
                sample_clients(&self.sys_root, candidate, &mut self.fdinfo, false)
            {
                processes
                    .entry(device)
                    .or_default()
                    .insert(row.pid, sum(clients.into_values().map(|v| v.memory)));
            }
        }
        processes
    }

    fn discover(&mut self, rows: Option<&[ProcessRow]>) {
        self.clients.clear();
        if let Some(rows) = rows {
            for row in rows {
                if let Some(candidate) =
                    discover_candidate(&self.proc_root, row.pid, Some(row.start_ticks))
                {
                    self.clients.insert(row.pid, candidate);
                }
            }
        } else if let Ok(entries) = fs::read_dir(&self.proc_root) {
            for entry in entries.flatten() {
                let file = entry.file_name();
                if let Some(pid) = file.to_str().and_then(|name| name.parse::<i32>().ok())
                    && pid > 0
                    && let Some(candidate) = discover_candidate(&self.proc_root, pid, None)
                {
                    self.clients.insert(pid, candidate);
                }
            }
        }
    }
}

fn discover_candidate(proc_root: &Path, pid: i32, expected: Option<i64>) -> Option<Candidate> {
    let base = proc_root.join(pid.to_string());
    let mut fds = Vec::new();
    let folder = base.join("fd");
    let dir = open(
        &folder,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let mut block = [MaybeUninit::uninit(); 8192];
    let mut entries = RawDir::new(&dir, &mut block);
    let mut link = [0u8; 256];
    while let Some(entry) = entries.next() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => break,
        };
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let Ok(n) = readlinkat_raw(&dir, name, &mut link[..]) else {
            continue;
        };
        let item = OsStr::from_bytes(name.to_bytes());
        // A full buffer may be truncated. Recheck on the same directory handle.
        let is_drm = if n == link.len() {
            rustix::fs::readlinkat(&dir, name, Vec::new())
                .ok()
                .is_some_and(|s| drm_node(Path::new(OsStr::from_bytes(s.as_bytes()))).is_some())
        } else {
            drm_node(Path::new(OsStr::from_bytes(&link[..n]))).is_some()
        };
        if is_drm {
            fds.push((folder.join(item), base.join("fdinfo").join(item)));
        }
    }
    if fds.is_empty() {
        return None;
    }
    let stat = base.join("stat");
    let start_ticks = start_ticks_at(&stat)?;
    if expected.is_some_and(|ticks| ticks != start_ticks) {
        return None;
    }
    Some(Candidate {
        start_ticks,
        stat,
        fds,
    })
}

fn drm_node(target: &Path) -> Option<&str> {
    if target.parent()? != Path::new("/dev/dri") {
        return None;
    }
    let name = target.file_name()?.to_str()?;
    let name = name.strip_suffix(" (deleted)").unwrap_or(name);
    ["card", "renderD", "controlD"]
        .into_iter()
        .any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|index| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
        })
        .then_some(name)
}

fn sample_clients(
    sys_root: &Path,
    candidate: &Candidate,
    fdinfo: &mut String,
    engines: bool,
) -> ClientMemory {
    let mut clients = ClientMemory::new();
    if start_ticks_at(&candidate.stat) != Some(candidate.start_ticks) {
        return clients;
    }
    for (fd, info) in &candidate.fds {
        // Descriptors can close or be reused between discovery and sampling.
        let Ok(target) = fs::read_link(fd) else {
            continue;
        };
        let Some(node) = drm_node(&target) else {
            continue;
        };
        let Ok(file) = File::open(info) else {
            continue;
        };
        fdinfo.clear();
        if file
            .take(FDINFO_LIMIT + 1)
            .read_to_string(fdinfo)
            .ok()
            .is_none_or(|len| len as u64 > FDINFO_LIMIT)
        {
            continue;
        }
        if let Some(client) = parse_stats(fdinfo, engines) {
            let device = client.pdev.and_then(pci_bdf).unwrap_or_else(|| {
                drm_device_id(&sys_root.join("class/drm").join(node).join("device"), node)
            });
            merge_client(
                clients.entry(device).or_default(),
                client.client,
                Stats {
                    memory: client.memory,
                    engines: client.engines,
                },
            );
        }
    }
    if !clients.is_empty() && start_ticks_at(&candidate.stat) != Some(candidate.start_ticks) {
        return ClientMemory::new();
    }
    clients
}

fn merge_client(clients: &mut HashMap<u64, Stats>, id: u64, usage: Stats) {
    let previous = clients.entry(id).or_default();
    previous.memory.vram = previous.memory.vram.max(usage.memory.vram);
    previous.memory.shared = previous.memory.shared.max(usage.memory.shared);
    for (engine, counter) in usage.engines {
        let prev = previous.engines.entry(engine).or_default();
        if prev.ns <= counter.ns {
            *prev = counter;
        }
    }
}

fn sum(values: impl IntoIterator<Item = ProcessGpuMemory>) -> ProcessGpuMemory {
    let mut total = ProcessGpuMemory::default();
    for value in values {
        add(&mut total.vram, value.vram);
        add(&mut total.shared, value.shared);
    }
    total
}

fn add(total: &mut Option<u64>, value: Option<u64>) {
    if let Some(value) = value {
        *total = Some(total.unwrap_or_default().saturating_add(value));
    }
}

struct FdInfo<'a> {
    pdev: Option<&'a str>,
    client: u64,
    memory: ProcessGpuMemory,
    engines: HashMap<String, Counter>,
}

#[cfg(test)]
fn parse_fdinfo(contents: &str) -> Option<FdInfo<'_>> {
    parse_stats(contents, false)
}

fn parse_stats(contents: &str, collect: bool) -> Option<FdInfo<'_>> {
    let mut engines = HashMap::new();
    let mut capacities = HashMap::new();
    let mut driver = None;
    let mut client = None;
    let mut pdev = None;
    let mut regions = Vec::new();
    for (key, value) in contents.lines().filter_map(|line| line.split_once(':')) {
        let value = value.trim();
        match key.trim() {
            "drm-driver" => driver = Some(value),
            "drm-client-id" => client = value.parse().ok(),
            "drm-pdev" => pdev = Some(value).filter(|addr| !addr.is_empty()),
            key if collect && key.starts_with("drm-engine-") => {
                let suffix = &key["drm-engine-".len()..];
                if let Some(engine) = suffix.strip_prefix("capacity-") {
                    capacities.insert(engine, value.parse::<u64>().unwrap_or_default());
                } else if !suffix.is_empty()
                    && let Some(ns) = value
                        .strip_suffix(" ns")
                        .and_then(|v| v.trim().parse().ok())
                {
                    engines.insert(suffix.to_owned(), Counter { ns, capacity: 1 });
                }
            }
            key => {
                // drm-memory is AMDGPU's legacy spelling for resident.
                // drm-total includes allocations with no backing store.
                let resident = key.strip_prefix("drm-resident-");
                if let Some(region) = resident.or_else(|| key.strip_prefix("drm-memory-"))
                    && let Some(bytes) = memory_bytes(value)
                {
                    regions.push((region, resident.is_some(), bytes));
                }
            }
        }
    }
    let driver = driver.filter(|name| !name.is_empty())?;
    let client = client?;
    let local = regions.iter().any(|(region, _, _)| local_region(region));
    let mut memory = ProcessGpuMemory::default();
    for &(region, resident, bytes) in &regions {
        if !resident
            && regions
                .iter()
                .any(|(other, resident, _)| *resident && *other == region)
        {
            continue;
        }
        if local_region(region) || (driver == "xe" && local && region == "stolen") {
            add(&mut memory.vram, Some(bytes));
        } else if ["memory", "system", "stolen-system", "gtt"]
            .into_iter()
            .any(|prefix| numbered_region(region, prefix))
            || (driver == "xe" && region == "stolen")
        {
            add(&mut memory.shared, Some(bytes));
        }
    }
    for (name, capacity) in capacities {
        if let Some(counter) = engines.get_mut(name) {
            counter.capacity = capacity;
        }
    }
    (memory != ProcessGpuMemory::default() || !engines.is_empty()).then_some(FdInfo {
        engines,
        pdev,
        client,
        memory,
    })
}

fn local_region(region: &str) -> bool {
    ["vram", "local", "stolen-local"]
        .into_iter()
        .any(|prefix| numbered_region(region, prefix))
}

fn numbered_region(region: &str, prefix: &str) -> bool {
    region
        .strip_prefix(prefix)
        .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit()))
}

fn memory_bytes(value: &str) -> Option<u64> {
    let mut fields = value.split_ascii_whitespace();
    let amount = fields.next()?.parse::<u64>().ok()?;
    let scale = match fields.next() {
        None | Some("B") => 1,
        Some("KiB") => 1024,
        Some("MiB") => 1024 * 1024,
        _ => return None,
    };
    (fields.next().is_none())
        .then(|| amount.checked_mul(scale))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_scan::ProcessCache;
    use std::os::unix::fs::symlink;

    #[test]
    fn uses_resident_drm_regions_and_converts_units() {
        let fdinfo = parse_fdinfo(
            "drm-driver: xe\ndrm-client-id: 3\ndrm-pdev: 0000:03:00.0\n\
             drm-resident-vram0: 2 MiB\ndrm-memory-vram0: 500 MiB\n\
             drm-resident-vram1: 512 KiB\ndrm-total-system: 512 MiB\n\
             drm-resident-system: 6\ndrm-resident-gtt: 1 KiB\n\
             drm-resident-stolen: 2 KiB\ndrm-resident-unknown: 1 MiB\n",
        )
        .unwrap();
        assert_eq!(fdinfo.pdev, Some("0000:03:00.0"));
        assert_eq!(fdinfo.client, 3);
        assert_eq!(fdinfo.memory.vram, Some(2 * 1024 * 1024 + 514 * 1024));
        assert_eq!(fdinfo.memory.shared, Some(6 + 1024));
        let i915 = parse_fdinfo(
            "drm-driver: i915\ndrm-client-id: 1\ndrm-resident-system0: 8 KiB\n\
             drm-resident-stolen-system0: 16 KiB\n",
        )
        .unwrap();
        assert_eq!(i915.memory.vram, None);
        assert_eq!(i915.memory.shared, Some(24 * 1024));
        let amd = parse_fdinfo(
            "drm-driver: amdgpu\ndrm-client-id: 1\ndrm-memory-vram: 128 KiB\n\
             drm-memory-gtt: 1 MiB\ndrm-memory-cpu: 10 MiB\n",
        )
        .unwrap();
        assert_eq!(amd.memory.vram, Some(128 * 1024));
        assert_eq!(amd.memory.shared, Some(1024 * 1024));
        let invalid = "drm-driver: xe\ndrm-client-id: 5\ndrm-resident-system: 18446744073709551615 MiB\n\
                       drm-resident-vram0: 4 W\ndrm-total-system: 42 MiB\n";
        assert!(parse_fdinfo(invalid).is_none());
        let nouveau =
            parse_fdinfo("drm-driver: nvidia-drm\ndrm-client-id: 2\ndrm-resident-vram: 12 KiB\n")
                .unwrap();
        assert_eq!(nouveau.memory.vram, Some(12 * 1024));
        assert!(parse_fdinfo("drm-driver: i915\ndrm-resident-system0: 12 KiB\n").is_none());
    }

    #[test]
    fn deduplicates_clients_per_pid_and_across_pids_for_device_totals() {
        let root = tempfile::tempdir().unwrap();
        let a = process(root.path(), 10, 100);
        let b = process(root.path(), 20, 200);
        let node = "/dev/dri/renderD128";
        let intel = "drm-driver: i915\ndrm-client-id: 1\ndrm-pdev: 0000:00:02.0\n\
                     drm-resident-system0: 3 KiB\n";
        fd(&a, 3, node, intel);
        fd(&a, 9, node, intel);
        fd(&b, 4, node, intel);
        fd(
            &a,
            6,
            "/dev/dri/renderD129",
            "drm-driver: amdgpu\ndrm-client-id: 1\ndrm-pdev: 0000:03:00.0\n\
             drm-memory-vram: 12 KiB\ndrm-memory-gtt: 1 KiB\n",
        );
        fd(
            &a,
            7,
            "/dev/null",
            "drm-driver: i915\ndrm-client-id: 9\ndrm-resident-system0: 10 MiB\n",
        );
        fd(
            &b,
            8,
            "/dev/dri/card5",
            "drm-driver: nouveau\ndrm-client-id: 11\ndrm-resident-vram: 24 KiB\n",
        );

        let mut reader = DrmMemory::new(root.path(), root.path());
        let (devices, _) = reader.sample_devices();
        assert_eq!(devices["0000:00:02.0"].shared, Some(3 * 1024));
        assert_eq!(devices["0000:03:00.0"].vram, Some(12 * 1024));
        assert_eq!(devices["drm:card5"].vram, Some(24 * 1024));
        let mut cache = ProcessCache::with_proc_root(root.path());
        let rows = cache.refresh();
        let processes = reader.sample_processes(&rows);
        let intel = &processes["0000:00:02.0"];
        assert_eq!(intel[&10].shared, Some(3 * 1024));
        assert_eq!(intel[&20].shared, Some(3 * 1024));
        let amd = &processes["0000:03:00.0"];
        assert_eq!(amd[&10].vram, Some(12 * 1024));
        assert_eq!(amd[&10].shared, Some(1024));
    }

    #[test]
    fn engine_estimates_deduplicate_shared_clients_and_skip_resets_and_gaps() {
        let root = tempfile::tempdir().unwrap();
        let a = process(root.path(), 10, 100);
        let b = process(root.path(), 20, 200);
        let record = |client, ns| {
            format!(
                "drm-driver: i915\ndrm-client-id: {client}\ndrm-pdev: 0000:00:02.0\ndrm-engine-render: {ns} ns\ndrm-engine-capacity-render: 2\n"
            )
        };
        for base in [&a, &b] {
            fd(base, 3, "/dev/dri/renderD128", &record(1, 0));
        }
        fd(&b, 4, "/dev/dri/renderD128", &record(2, 0));
        let mut reader = DrmMemory::new(root.path(), root.path());
        let now = Instant::now();
        assert!(reader.sample_at(now).1.is_empty());
        for base in [&a, &b] {
            fs::write(base.join("fdinfo/3"), record(1, 500_000_000)).unwrap();
        }
        fs::write(b.join("fdinfo/4"), record(2, 100_000_000)).unwrap();
        assert_eq!(
            reader.sample_at(now + Duration::from_secs(1)).1["0000:00:02.0"],
            [("render".into(), 30)]
        );
        for base in [&a, &b] {
            fs::write(base.join("fdinfo/3"), record(1, 10)).unwrap();
        }
        fs::write(b.join("fdinfo/4"), record(2, 10)).unwrap();
        assert!(reader.sample_at(now + Duration::from_secs(2)).1.is_empty());
        for base in [&a, &b] {
            fs::write(base.join("fdinfo/3"), record(1, 600_000_000)).unwrap();
        }
        fs::write(b.join("fdinfo/4"), record(2, 200_000_000)).unwrap();
        assert_eq!(
            reader.sample_at(now + Duration::from_secs(3)).1["0000:00:02.0"],
            [("render".into(), 10)]
        );
        assert!(reader.sample_at(now + Duration::from_secs(9)).1.is_empty());
    }

    #[test]
    fn preserves_identity_and_refreshes_candidate_descriptors() {
        let root = tempfile::tempdir().unwrap();
        let a = process(root.path(), 10, 100);
        let intel = "drm-driver: i915\ndrm-client-id: 1\ndrm-pdev: 0000:00:02.0\n\
                     drm-resident-system0: 3 KiB\n";
        fd(&a, 3, "/dev/dri/renderD128", intel);
        let mut cache = ProcessCache::with_proc_root(root.path());
        let old = cache.refresh();
        assert_eq!(old[0].start_ticks, 100);
        let mut reader = DrmMemory::new(root.path(), root.path());
        assert!(reader.sample_processes(&old)["0000:00:02.0"].contains_key(&10));

        // A cached FD can have been closed and reused by a different file.
        fs::remove_file(a.join("fd/3")).unwrap();
        symlink("/dev/null", a.join("fd/3")).unwrap();
        assert!(reader.sample_processes(&old).is_empty());

        process(root.path(), 10, 200);
        fd(&a, 4, "/dev/dri/renderD128", intel);
        reader.next_discovery = None;
        assert!(reader.sample_processes(&old).is_empty());
        reader.next_discovery = None;
        let live = cache.refresh();
        assert_eq!(live[0].start_ticks, 200);
        assert!(reader.sample_processes(&live)["0000:00:02.0"].contains_key(&10));
    }

    #[test]
    fn discovery_rechecks_full_buffers_and_keeps_only_drm_descriptors() {
        let root = tempfile::tempdir().unwrap();
        let base = process(root.path(), 10, 100);
        let long = format!("/dev/dri/card{}", "1".repeat(300));
        fd(&base, 3, &format!("{long}x"), "");
        fd(&base, 4, "socket:[42]", "");
        fd(&base, 5, &long, "");
        fd(&base, 6, "/dev/dri/renderD128 (deleted)", "");
        let mut found = discover_candidate(root.path(), 10, Some(100)).unwrap().fds;
        found.sort();
        assert_eq!(
            found,
            [5, 6].map(|n| (
                base.join(format!("fd/{n}")),
                base.join(format!("fdinfo/{n}"))
            ))
        );
        assert!(discover_candidate(root.path(), 10, Some(101)).is_none());
    }

    fn process(root: &Path, pid: i32, ticks: i64) -> PathBuf {
        let path = root.join(pid.to_string());
        fs::create_dir_all(path.join("fd")).unwrap();
        fs::create_dir_all(path.join("fdinfo")).unwrap();
        let mut fields = [0_i64; 36];
        fields[18] = ticks;
        let fields: Vec<_> = fields.iter().map(i64::to_string).collect();
        fs::write(
            path.join("stat"),
            format!("{pid} (GPU client (fixture)) S {}\n", fields.join(" ")),
        )
        .unwrap();
        path
    }

    fn fd(process: &Path, fd: u32, node: &str, fdinfo: &str) {
        symlink(node, process.join("fd").join(fd.to_string())).unwrap();
        fs::write(process.join("fdinfo").join(fd.to_string()), fdinfo).unwrap();
    }
}
