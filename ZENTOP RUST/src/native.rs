use rustix::process::Pid;
use rustix::thread::{CpuSet, sched_getaffinity, sched_setaffinity};
use std::fs;
use std::path::PathBuf;

pub(crate) fn online_cpu_ids(allowed: &[usize]) -> Vec<usize> {
    let mut cpus = fs::read_to_string("/sys/devices/system/cpu/online")
        .map(|text| crate::resources_data::parse_cpu_list(&text))
        .unwrap_or_default();
    if cpus.is_empty() {
        // SAFETY: sysconf accepts this configuration constant.
        let configured = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) };
        let count = usize::try_from(configured)
            .unwrap_or(1)
            .min(CpuSet::MAX_CPU);
        cpus.extend(0..count);
    }
    cpus.extend_from_slice(allowed);
    cpus.retain(|&cpu| cpu < CpuSet::MAX_CPU);
    cpus.sort_unstable();
    cpus.dedup();
    cpus
}

pub fn get_affinity(pid: i32, core_count: usize) -> Vec<usize> {
    if pid < 0 {
        return Vec::new();
    }
    let Ok(mask) = sched_getaffinity(Pid::from_raw(pid)) else {
        return Vec::new();
    };
    (0..core_count.min(CpuSet::MAX_CPU))
        .filter(|&core| mask.is_set(core))
        .collect()
}

pub fn set_affinity(pid: i32, cores: &[usize]) -> bool {
    if pid < 0 || cores.iter().any(|&core| core >= CpuSet::MAX_CPU) {
        return false;
    }

    let mut mask = CpuSet::new();
    for &core in cores {
        mask.set(core);
    }
    sched_setaffinity(Pid::from_raw(pid), &mask).is_ok()
}

pub fn get_exe_path(pid: i32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}
