pub use crate::model::ProcessRow;
use crate::{native, util::fmt};
use ntapi::ntexapi::{
    NtQuerySystemInformation, SYSTEM_PROCESS_INFORMATION as Info,
    SYSTEM_THREAD_INFORMATION as Thread, SystemProcessInformation,
};
use std::{collections::HashMap, mem::offset_of, sync::Arc, time::Instant};

pub(crate) fn start_ticks(pid: i32) -> Option<i64> {
    native::Handle::open(pid, 0)?.ticks()
}

// Only keep fields consumed by the next sample. The key also includes
// the creation time, so a recycled PID never inherits another process's data.
struct Previous {
    name: Arc<str>,
    name_key: Arc<str>,
    user: Arc<str>,
    started: Arc<str>,
    // None means Pie skipped affinity. Some(-1) is a real multi-core/unknown result.
    cpuid: Option<i32>,
    cputime: f64,
    read_total: i64,
    write_total: i64,
}

impl Previous {
    fn from_row(row: &ProcessRow, pie: bool) -> Self {
        Self {
            name: row.name.clone(),
            name_key: row.name_key.clone(),
            user: row.user.clone(),
            started: row.started.clone(),
            cpuid: (!pie).then_some(row.cpuid),
            cputime: row.cputime,
            read_total: row.read_total,
            write_total: row.write_total,
        }
    }
}

#[derive(Default)]
pub struct ProcessCache {
    buffer: Vec<u64>,
    previous: HashMap<(i32, i64), Previous>,
    last: Option<Instant>,
    day: i32,
    round: u64,
}
impl ProcessCache {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn refresh(&mut self) -> Vec<ProcessRow> {
        self.collect(false)
    }
    pub(crate) fn refresh_pie(&mut self) -> Vec<ProcessRow> {
        self.collect(true)
    }

    fn snapshot(&mut self) -> Option<usize> {
        if self.buffer.is_empty() {
            self.buffer.resize(65536, 0);
        }
        for _ in 0..6 {
            let mut n = 0;
            let len = size_of_val(self.buffer.as_slice()) as u32;
            // One aligned kernel snapshot contains processes, threads and UTF-16 names.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.buffer.as_mut_ptr().cast(),
                    len,
                    &mut n,
                )
            };
            if status >= 0 {
                return (n <= len).then_some(n as usize);
            }
            if status as u32 != 0xc0000004 || n > 256 * 1024 * 1024 {
                return None;
            }
            self.buffer.resize(n.max(len) as usize / 8 + 16384, 0);
        }
        None
    }
    fn collect(&mut self, pie: bool) -> Vec<ProcessRow> {
        let Some(len) = self.snapshot() else {
            return Vec::new();
        };
        let now = Instant::now();
        let elapsed = self
            .last
            .replace(now)
            .map_or(0., |t| now.duration_since(t).as_secs_f64());
        let day = fmt::today_ymd();
        let mut rows = Vec::with_capacity(self.previous.len());
        let mut offset = 0;
        let base = self.buffer.as_ptr() as usize;
        let header = offset_of!(Info, Threads);
        while offset + header <= len {
            // Bounds of the fixed record, thread array and inline name are checked separately.
            let ptr = unsafe { self.buffer.as_ptr().cast::<u8>().add(offset) };
            // Records are variable length. Wine can start the next one at a
            // non-aligned UTF-16 boundary. The trailing thread is a flexible array.
            let mut p = std::mem::MaybeUninit::<Info>::zeroed();
            let p = unsafe {
                std::ptr::copy_nonoverlapping(ptr, p.as_mut_ptr().cast::<u8>(), header);
                p.assume_init()
            };
            let step = p.NextEntryOffset as usize;
            let size = if step == 0 { len - offset } else { step };
            if size > len - offset || size < header {
                break;
            }
            let pid = p.UniqueProcessId as i32;
            let ticks = unsafe { *p.CreateTime.QuadPart() };
            let old = self.previous.get(&(pid, ticks));
            if pid > 0 {
                let name = old.map(|r| r.name.clone()).unwrap_or_else(|| {
                    let start = p.ImageName.Buffer as usize;
                    let bytes = p.ImageName.Length as usize;
                    if bytes > 0
                        && start >= base
                        && start.is_multiple_of(2)
                        && start.saturating_add(bytes) <= base + len
                    {
                        let text =
                            unsafe { std::slice::from_raw_parts(p.ImageName.Buffer, bytes / 2) };
                        String::from_utf16_lossy(text).into()
                    } else {
                        format!("PID {pid}").into()
                    }
                });
                let name_key =
                    old.map_or_else(|| name.to_lowercase().into(), |r| r.name_key.clone());
                let user = old
                    .filter(|r| !r.user.is_empty())
                    .map(|r| r.user.clone())
                    .unwrap_or_else(|| {
                        if pie {
                            Arc::from("")
                        } else {
                            native::user(pid, ticks)
                                .unwrap_or_else(|| "—".into())
                                .into()
                        }
                    });
                // Windows schedules threads independently. Only a single-bit affinity
                // mask gives an unambiguous process-level CPU number.
                let cpuid = if pie {
                    -1
                } else {
                    old.and_then(|r| r.cpuid)
                        .filter(|_| !self.round.wrapping_add(pid as u64).is_multiple_of(10))
                        .unwrap_or_else(|| native::single_cpu(pid))
                };
                let create_time = (ticks / 10_000_000 - 11_644_473_600).max(0);
                let started = old.filter(|_| self.day == day).map_or_else(
                    || fmt::started(create_time, day).as_str().into(),
                    |r| r.started.clone(),
                );
                let (cputime, read_total, write_total) = unsafe {
                    (
                        (*p.UserTime.QuadPart() + *p.KernelTime.QuadPart()) as f64 / 1e7,
                        *p.ReadTransferCount.QuadPart(),
                        *p.WriteTransferCount.QuadPart(),
                    )
                };
                let (cpu, read_rate, write_rate) =
                    old.filter(|_| elapsed > 0.).map_or((0., 0., 0.), |r| {
                        let rate = |v: i64, was: i64| v.saturating_sub(was).max(0) as f64 / elapsed;
                        (
                            (cputime - r.cputime).max(0.) * 100. / elapsed,
                            rate(read_total, r.read_total),
                            rate(write_total, r.write_total),
                        )
                    });
                let count = p.NumberOfThreads as usize;
                let status = if count == 0 || count > (size - header) / size_of::<Thread>() {
                    "—"
                } else {
                    let mut state = "suspended";
                    for i in 0..count {
                        // Both the count and the record bounds were checked above.
                        let t = unsafe {
                            ptr.add(header + i * size_of::<Thread>())
                                .cast::<Thread>()
                                .read_unaligned()
                        };
                        if matches!(t.ThreadState, 1 | 2 | 3 | 7) {
                            state = "running";
                            break;
                        }
                        if t.ThreadState != 5 || !matches!(t.WaitReason, 5 | 12) {
                            state = "waiting";
                        }
                    }
                    state
                };
                rows.push(ProcessRow {
                    pid,
                    start_ticks: ticks,
                    ppid: p.InheritedFromUniqueProcessId as i32,
                    name,
                    name_key,
                    user,
                    cpu,
                    cpuid,
                    mem: p.WorkingSetSize as u64,
                    gpu_memory: Default::default(),
                    read_total,
                    write_total,
                    read_rate,
                    write_rate,
                    priority: p.BasePriority,
                    status,
                    create_time,
                    started,
                    cputime,
                    pinned: false,
                    highlight_color: None,
                });
            }
            if step == 0 {
                break;
            }
            offset += step;
        }
        self.previous.clear();
        self.previous.extend(
            rows.iter()
                .map(|r| ((r.pid, r.start_ticks), Previous::from_row(r, pie))),
        );
        self.day = day;
        self.round = self.round.wrapping_add(1);
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pie_never_caches_skipped_affinity_as_an_observation() {
        let mut cache = ProcessCache::new();
        let pid = std::process::id() as i32;
        let mut row = cache.refresh().into_iter().find(|r| r.pid == pid).unwrap();
        let key = (pid, row.start_ticks);
        assert_eq!(cache.previous[&key].cpuid, Some(row.cpuid));
        row.cpuid = 3;
        assert_eq!(Previous::from_row(&row, false).cpuid, Some(3));
        row.cpuid = -1;
        assert_eq!(Previous::from_row(&row, false).cpuid, Some(-1));
        cache.refresh_pie();
        assert_eq!(cache.previous[&key].cpuid, None);
        assert!(!cache.previous.contains_key(&(pid, key.1 + 1)));
        cache.refresh();
        assert_eq!(cache.previous[&key].cpuid, Some(native::single_cpu(pid)));
        assert!(size_of::<Previous>() < size_of::<ProcessRow>());
    }
}
