use crate::{gpu_memory::ProcessGpuMemory, util::fmt};
use rustix::{
    fs::{Mode, OFlags, RawDir, open},
    io::Errno,
    process::{Resource, getrlimit},
};
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{self, Read};
use std::mem::MaybeUninit;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const IO_EVERY_N_TICKS: u64 = 3;

#[derive(Clone, Debug)]
pub struct ProcessRow {
    pub pid: i32,
    /// Kernel start time in ticks since boot, before rounding for display.
    pub start_ticks: i64,
    pub ppid: i32,
    pub name: Arc<str>,
    pub name_key: Arc<str>,
    pub user: Arc<str>,
    /// Percentage of one logical CPU.
    pub cpu: f64,
    pub cpuid: i32,
    pub mem: u64,
    pub gpu_memory: ProcessGpuMemory,
    pub read_total: i64,
    pub write_total: i64,
    pub read_rate: f64,
    pub write_rate: f64,
    pub priority: i32,
    pub status: &'static str,
    pub create_time: i64,
    pub started: Arc<str>,
    pub cputime: f64,
    pub pinned: bool,
    pub highlight_color: Option<String>,
}

struct StatSample {
    ppid: i32,
    ticks: i64,
    nice: i32,
    start_ticks: i64,
    rss_pages: u64,
    cpu_id: i32,
    status: &'static str,
}

struct IoSample {
    read: i64,
    written: i64,
    read_rate: f64,
    write_rate: f64,
    at: Instant,
}

#[derive(Default)]
enum IoFile {
    #[default]
    Unopened,
    Open(File),
    Denied {
        retry_at: Instant,
        delay_secs: u64,
    },
}

struct Identity {
    comm: Box<[u8]>,
    start_ticks: i64,
    name: Arc<str>,
    name_key: Arc<str>,
    user: Arc<str>,
    create_time: i64,
    started: Arc<str>,
    started_day: i32,
    cpu: Option<(i64, Instant)>,
    status_file: Option<File>,
    io_file: IoFile,
    io: Option<IoSample>,
}

struct PidState {
    stat_path: PathBuf,
    status_path: PathBuf,
    io_path: PathBuf,
    stat_file: Option<File>,
    seen: u64,
    identity: Option<Identity>,
}

impl PidState {
    fn new(root: &Path, pid: i32) -> Self {
        let dir = root.join(pid.to_string());
        Self {
            stat_path: dir.join("stat"),
            status_path: dir.join("status"),
            io_path: dir.join("io"),
            stat_file: None,
            seen: 0,
            identity: None,
        }
    }

    fn read_stat(&mut self, buf: &mut [u8], keep_file: bool) -> io::Result<usize> {
        if let Some(file) = &self.stat_file {
            if let Ok(n @ 1..) = file.read_at(buf, 0) {
                return Ok(n);
            }
            // A procfs descriptor still points to the old process after PID reuse.
            self.stat_file = None;
            self.identity = None;
        }
        let file = File::open(&self.stat_path)?;
        let n = file.read_at(buf, 0)?;
        if keep_file && n != 0 {
            self.stat_file = Some(file);
        }
        Ok(n)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Details {
    Pie,
    Table,
    TableWithIo,
}

pub struct ProcessCache {
    root: PathBuf,
    states: HashMap<i32, PidState>,
    users: HashMap<u32, Arc<str>>,
    buf: [u8; 4095],
    clk_tck: f64,
    page_size: u64,
    boot_time: i64,
    tick: u64,
    was_pie: bool,
    file_cache_slots: usize,
    status_cache_slots: usize,
}

// Reserve stat and I/O first. Otherwise a third descriptor per process
// displaces hot stat files on desktops with a low RLIMIT_NOFILE.
fn cache_slots(limit: u64) -> (usize, usize) {
    let budget = limit.saturating_sub(64); // GTK, disk scans and temporary reads
    let main = (budget / 2).min(4096);
    let status = (budget - 2 * main).min(main);
    (main as usize, status as usize)
}

impl Default for ProcessCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessCache {
    pub fn new() -> Self {
        Self::with_proc_root("/proc")
    }

    pub fn with_proc_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let boot_time = fs::read_to_string(root.join("stat"))
            .ok()
            .and_then(|text| {
                text.lines()
                    .find_map(|line| line.strip_prefix("btime ")?.trim().parse().ok())
            })
            .unwrap_or_default();
        // SAFETY: sysconf accepts these valid configuration constants without pointers.
        let (clk_tck, page_size) = unsafe {
            (
                libc::sysconf(libc::_SC_CLK_TCK),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        let (file_cache_slots, status_cache_slots) =
            cache_slots(getrlimit(Resource::Nofile).current.unwrap_or(u64::MAX));
        Self {
            root,
            states: HashMap::new(),
            users: HashMap::new(),
            buf: [0; 4095],
            clk_tck: if clk_tck > 0 { clk_tck as f64 } else { 100.0 },
            page_size: if page_size > 0 {
                page_size as u64
            } else {
                4096
            },
            boot_time,
            tick: 0,
            was_pie: false,
            file_cache_slots,
            status_cache_slots,
        }
    }

    pub fn refresh(&mut self) -> Vec<ProcessRow> {
        self.refresh_at(Instant::now(), fmt::today_ymd(), false)
    }

    pub(crate) fn refresh_pie(&mut self) -> Vec<ProcessRow> {
        self.refresh_at(Instant::now(), fmt::today_ymd(), true)
    }

    fn refresh_at(&mut self, now: Instant, today: i32, pie_only: bool) -> Vec<ProcessRow> {
        self.tick = self.tick.wrapping_add(1);
        // Preserve CPU history across tabs, but catch up on skipped details
        // before the very first table update, including newly discovered PIDs.
        let details = if pie_only {
            Details::Pie
        } else if self.was_pie || self.tick.is_multiple_of(IO_EVERY_N_TICKS) {
            Details::TableWithIo
        } else {
            Details::Table
        };
        let open_proc = |root: &Path| {
            open(
                root,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
                Mode::empty(),
            )
        };
        let mut directory = open_proc(&self.root);
        if matches!(directory, Err(Errno::MFILE | Errno::NFILE)) {
            self.release_cached_files();
            directory = open_proc(&self.root);
        }
        let Ok(dir) = directory else {
            return Vec::new();
        };
        self.was_pie = pie_only;
        let mut rows = Vec::with_capacity(self.states.len());
        let mut dir_buf = [MaybeUninit::uninit(); 8192];
        let mut entries = RawDir::new(dir, &mut dir_buf);
        while let Some(Ok(entry)) = entries.next() {
            let entry = entry.file_name().to_bytes();
            if !matches!(entry.first(), Some(b'1'..=b'9')) {
                continue;
            }
            if let Some(pid) = number::<i32>(entry)
                && let Some(row) = self.read_process(pid, now, today, details)
            {
                rows.push(row);
            }
        }
        self.states.retain(|_, state| state.seen == self.tick);
        rows
    }

    fn read_process(
        &mut self,
        pid: i32,
        now: Instant,
        today: i32,
        details: Details,
    ) -> Option<ProcessRow> {
        let keep_file = self.states.len() < self.file_cache_slots;
        let keep_status = self.states.len() < self.status_cache_slots;
        let state = self
            .states
            .entry(pid)
            .or_insert_with(|| PidState::new(&self.root, pid));
        let (n, state) = match state.read_stat(&mut self.buf, keep_file) {
            Ok(n) => (n, state),
            Err(error) if matches!(error.raw_os_error(), Some(libc::EMFILE | libc::ENFILE)) => {
                self.release_cached_files();
                let state = self.states.get_mut(&pid)?;
                (state.read_stat(&mut self.buf, false).ok()?, state)
            }
            Err(_) => return None,
        };
        let (stat, comm) = parse_stat(&self.buf[..n])?;
        let new_identity = state
            .identity
            .as_ref()
            .is_none_or(|old| old.start_ticks != stat.start_ticks);
        if new_identity {
            let name = process_name(comm, &state.stat_path);
            let name_key = name.to_lowercase().into();
            let create_time = self
                .boot_time
                .saturating_add((stat.start_ticks as f64 / self.clk_tck) as i64);
            state.identity = Some(Identity {
                comm: comm.into(),
                start_ticks: stat.start_ticks,
                name,
                name_key,
                user: "-".into(),
                create_time,
                started: fmt::started(create_time, today).as_str().into(),
                started_day: today,
                cpu: None,
                status_file: None,
                io_file: IoFile::default(),
                io: None,
            });
        }

        let identity = state.identity.as_mut().expect("identity initialized");
        // exec and task renames preserve start_ticks and CPU history.
        let renamed = identity.comm.as_ref() != comm;
        if renamed {
            identity.comm = comm.into();
            identity.name = process_name(comm, &state.stat_path);
            identity.name_key = identity.name.to_lowercase().into();
            identity.io_file = IoFile::Unopened;
            identity.status_file = None;
        }
        state.seen = self.tick;
        if identity.started_day != today {
            identity.started = fmt::started(identity.create_time, today).as_str().into();
            identity.started_day = today;
        }
        let cpu = identity.cpu.map_or(0.0, |(previous, at)| {
            rate(stat.ticks, previous, now, at) / self.clk_tck * 100.0
        });
        identity.cpu = Some((stat.ticks, now));

        let fetch_io = details == Details::TableWithIo;
        if fetch_io || ((new_identity || renamed) && details != Details::Pie) {
            let uid = effective_uid(
                &state.status_path,
                &mut identity.status_file,
                &mut self.buf,
                keep_status && self.file_cache_slots != 0,
            );
            if let Some(uid) = uid {
                let user = self
                    .users
                    .entry(uid)
                    .or_insert_with_key(|uid| lookup_user(*uid));
                if identity.user != *user {
                    identity.io_file = IoFile::Unopened;
                    identity.user = user.clone();
                }
            } else {
                // A stale owner also gives incorrect results in the "My Processes" filter.
                identity.status_file = None;
                if identity.user.as_ref() != "-" {
                    identity.user = "-".into();
                }
            }
        }
        if fetch_io {
            sample_io(
                identity,
                &state.io_path,
                &mut self.buf,
                now,
                keep_file && self.file_cache_slots != 0,
            );
        }

        let (read_total, write_total, read_rate, write_rate) =
            identity.io.as_ref().map_or((-1, -1, -1.0, -1.0), |io| {
                (io.read, io.written, io.read_rate, io.write_rate)
            });
        Some(ProcessRow {
            pid,
            start_ticks: stat.start_ticks,
            ppid: stat.ppid,
            name: identity.name.clone(),
            name_key: identity.name_key.clone(),
            user: identity.user.clone(),
            cpu,
            cpuid: stat.cpu_id,
            mem: stat.rss_pages.saturating_mul(self.page_size),
            gpu_memory: ProcessGpuMemory::default(),
            read_total,
            write_total,
            read_rate,
            write_rate,
            priority: stat.nice,
            status: stat.status,
            create_time: identity.create_time,
            started: identity.started.clone(),
            cputime: stat.ticks as f64 / self.clk_tck,
            pinned: false,
            highlight_color: None,
        })
    }

    fn release_cached_files(&mut self) {
        if self.file_cache_slots == 0 {
            return;
        }
        self.file_cache_slots = 0;
        self.status_cache_slots = 0;
        for state in self.states.values_mut() {
            state.stat_file = None;
            if let Some(identity) = &mut state.identity {
                identity.status_file = None;
                if matches!(identity.io_file, IoFile::Open(_)) {
                    identity.io_file = IoFile::Unopened;
                }
            }
        }
    }
}

pub(crate) fn start_ticks(pid: i32) -> Option<i64> {
    start_ticks_at(Path::new(&format!("/proc/{pid}/stat")))
}

pub(crate) fn start_ticks_at(path: &Path) -> Option<i64> {
    let file = File::open(path).ok()?;
    let mut buf = [0; 4095];
    let n = file.read_at(&mut buf, 0).ok()?;
    Some(parse_stat(&buf[..n])?.0.start_ticks)
}

fn effective_uid(
    path: &Path,
    cached: &mut Option<File>,
    buf: &mut [u8],
    keep: bool,
) -> Option<u32> {
    // Cache the descriptor, never the credentials. A new identity starts
    // with no descriptor, and a failed read retries via the current path.
    let n = if let Some(n @ 1..) = cached.as_ref().and_then(|file| file.read_at(buf, 0).ok()) {
        n
    } else {
        *cached = None;
        let file = File::open(path).ok()?;
        let n = file.read_at(buf, 0).ok()?;
        if keep && n != 0 {
            *cached = Some(file);
        }
        n
    };
    let ids = buf[..n]
        .split(|&byte| byte == b'\n')
        .find_map(|line| line.strip_prefix(b"Uid:"))?;
    number(
        ids.split(u8::is_ascii_whitespace)
            .filter(|field| !field.is_empty())
            .nth(1)?,
    )
}

fn number<T: std::str::FromStr>(bytes: &[u8]) -> Option<T> {
    str::from_utf8(bytes).ok()?.parse().ok()
}

fn parse_stat(bytes: &[u8]) -> Option<(StatSample, &[u8])> {
    let open = bytes.iter().position(|&b| b == b'(')?;
    let close = memchr::memrchr(b')', bytes)?;
    let comm = bytes.get(open + 1..close)?;
    // comm may contain arbitrary Unix bytes. Only the trailing fields
    // are ASCII, so validate those once instead of once per number.
    let mut fields = str::from_utf8(bytes.get(close + 2..)?)
        .ok()?
        .split_ascii_whitespace();
    let status = status_word(*fields.next()?.as_bytes().first()?);
    // Indexes count the state as zero, immediately after the process name.
    let ppid = fields.next()?.parse().ok()?;
    let user_ticks: i64 = fields.nth(9)?.parse().ok()?;
    let system_ticks: i64 = fields.next()?.parse().ok()?;
    let nice = fields.nth(3)?.parse().ok()?;
    let start_ticks = fields.nth(2)?.parse().ok()?;
    let rss_pages = fields.nth(1)?.parse::<i64>().ok()?.max(0) as u64;
    let cpu_id = fields.nth(14)?.parse().ok()?;
    Some((
        StatSample {
            ppid,
            ticks: user_ticks.saturating_add(system_ticks),
            nice,
            start_ticks,
            rss_pages,
            cpu_id,
            status,
        },
        comm,
    ))
}

fn status_word(value: u8) -> &'static str {
    match value {
        b'R' => "running",
        b'S' => "sleeping",
        b'D' => "disk-sleep",
        b'T' => "stopped",
        b't' => "tracing-stop",
        b'Z' => "zombie",
        b'X' | b'x' => "dead",
        b'I' => "idle",
        b'P' => "parked",
        _ => "unknown",
    }
}

fn process_name(comm: &[u8], stat_path: &Path) -> Arc<str> {
    let comm_text = String::from_utf8_lossy(comm);
    if comm.len() >= 15
        && let Ok(mut file) = File::open(stat_path.with_file_name("cmdline"))
    {
        let mut buf = [0; 4095];
        if let Ok(n) = file.read(&mut buf) {
            let arg = buf[..n]
                .split(|&b| b == 0 || b == b' ')
                .next()
                .unwrap_or_default();
            let arg = String::from_utf8_lossy(arg);
            if let Some(base) = Path::new(arg.as_ref())
                .file_name()
                .and_then(|name| name.to_str())
                && base.starts_with(comm_text.as_ref())
            {
                return base.into();
            }
        }
    }
    comm_text.as_ref().into()
}

fn lookup_user(uid: u32) -> Arc<str> {
    let mut buf = vec![0_u8; 16 * 1024];
    loop {
        let mut pwd = MaybeUninit::<libc::passwd>::uninit();
        let mut result = std::ptr::null_mut();
        // SAFETY: pwd, result and the scratch buffer are valid writable allocations.
        let status = unsafe {
            libc::getpwuid_r(
                uid,
                pwd.as_mut_ptr(),
                buf.as_mut_ptr().cast(),
                buf.len(),
                &mut result,
            )
        };
        if status == libc::ERANGE {
            buf.resize(buf.len() * 2, 0);
        } else if status == 0 && !result.is_null() {
            // SAFETY: on success, the initialized record's pw_name is NUL-terminated
            // and remains valid in the scratch buffer until the next lookup.
            let name = unsafe { CStr::from_ptr((*result).pw_name) };
            return name.to_string_lossy().as_ref().into();
        } else {
            return uid.to_string().into();
        }
    }
}

fn rate(current: i64, previous: i64, now: Instant, at: Instant) -> f64 {
    let elapsed = now.duration_since(at).as_secs_f64();
    if elapsed > 0.0 {
        current.saturating_sub(previous).max(0) as f64 / elapsed
    } else {
        0.0
    }
}

fn sample_io(identity: &mut Identity, path: &Path, buf: &mut [u8], now: Instant, keep_file: bool) {
    // Only scheduled samples reach here. A failed sample invalidates the old
    // rates and descriptor, so recovery starts at a clean baseline.
    let previous = identity.io.take();
    let delay_secs = match identity.io_file {
        IoFile::Denied { retry_at, .. } if now < retry_at => return,
        IoFile::Denied { delay_secs, .. } => (delay_secs * 2).min(30),
        _ => 3,
    };
    let file = match std::mem::take(&mut identity.io_file) {
        IoFile::Open(file) => Ok(file),
        _ => File::open(path),
    };
    let (file, n) = match file.and_then(|f| f.read_at(buf, 0).map(|n| (f, n))) {
        Ok(sample) => sample,
        Err(err) => {
            if err.kind() == io::ErrorKind::PermissionDenied {
                identity.io_file = IoFile::Denied {
                    retry_at: now + Duration::from_secs(delay_secs),
                    delay_secs,
                };
            }
            return;
        }
    };
    let mut read = None;
    let mut written = None;
    for line in buf[..n].split(|&byte| byte == b'\n') {
        if let Some(value) = line.strip_prefix(b"read_bytes: ") {
            read = number(value);
        } else if let Some(value) = line.strip_prefix(b"write_bytes: ") {
            written = number(value);
        }
    }
    let (Some(read), Some(written)) = (read, written) else {
        return;
    };
    if read < 0 || written < 0 {
        return;
    }
    if keep_file {
        identity.io_file = IoFile::Open(file);
    }
    let (read_rate, write_rate) = previous.map_or((0.0, 0.0), |previous| {
        (
            rate(read, previous.read, now, previous.at),
            rate(written, previous.written, now, previous.at),
        )
    });
    identity.io = Some(IoSample {
        read,
        written,
        read_rate,
        write_rate,
        at: now,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::fmt::ymd;
    use gtk::glib::DateTime;

    const PID: i32 = 123;
    const BOOT: i64 = 1_700_000_000;

    struct Fixture {
        _root: tempfile::TempDir,
        pid_dir: PathBuf,
        cache: ProcessCache,
        clock: Instant,
        today: i32,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            fs::write(
                root.path().join("stat"),
                format!("cpu 1 2 3 4\nbtime {BOOT}\n"),
            )
            .unwrap();
            let pid_dir = root.path().join(PID.to_string());
            fs::create_dir(&pid_dir).unwrap();
            let mut cache = ProcessCache::with_proc_root(root.path());
            cache.clk_tck = 100.0;
            cache.page_size = 4096;
            Self {
                _root: root,
                pid_dir,
                cache,
                clock: Instant::now(),
                today: ymd(&DateTime::from_unix_local(BOOT + 10).unwrap()),
            }
        }

        fn stat(&self, comm: &str, start_ticks: i64, cpu_ticks: i64) {
            let mut fields = [0_i64; 36];
            fields[0] = 42; // ppid
            fields[10] = cpu_ticks - 10; // utime
            fields[11] = 10; // stime
            fields[15] = -3; // nice
            fields[18] = start_ticks;
            fields[20] = 12; // RSS pages
            fields[35] = 7; // last CPU
            let numbers = fields
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(" ");
            fs::write(
                self.pid_dir.join("stat"),
                format!("{PID} ({comm}) S {numbers}\n"),
            )
            .unwrap();
        }

        fn io(&self, read: i64, written: i64) {
            fs::write(
                self.pid_dir.join("io"),
                format!("rchar: 10\nread_bytes: {read}\nwrite_bytes: {written}\ncancelled_write_bytes: 90\n"),
            ).unwrap();
        }

        fn scan(&mut self) -> Vec<ProcessRow> {
            self.clock += Duration::from_secs(1);
            self.cache.refresh_at(self.clock, self.today, false)
        }

        fn row(&mut self) -> ProcessRow {
            let mut rows = self.scan();
            assert_eq!(rows.len(), 1);
            rows.pop().unwrap()
        }
    }

    #[test]
    fn stat_accepts_non_utf8_names_and_rejects_truncated_counters() {
        let f = Fixture::new();
        f.stat("abc", 1000, 140);
        let mut data = fs::read(f.pid_dir.join("stat")).unwrap();
        let start = data.iter().position(|&c| c == b'(').unwrap() + 1;
        data[start] = 0xff;
        let (sample, name) = parse_stat(&data).unwrap();
        assert_eq!(name, b"\xffbc");
        assert_eq!(sample.ticks, 140);
        assert!(parse_stat(&data[..start + 10]).is_none());
    }

    #[test]
    fn stat_parses_nested_parentheses_and_reuses_metadata() {
        let mut f = Fixture::new();
        let short = "Zen)Top-Example";
        let long = "Zen)Top-Example-Complete";
        f.stat(short, 1000, 140);
        fs::write(
            f.pid_dir.join("cmdline"),
            format!("/usr/bin/{long}\0--flag\0"),
        )
        .unwrap();
        let row = f.row();
        assert_eq!(
            (row.pid, row.ppid, row.cpuid, row.priority),
            (PID, 42, 7, -3)
        );
        assert_eq!(
            (&*row.name, &*row.name_key),
            (long, "zen)top-example-complete")
        );
        assert_eq!(row.status, "sleeping");
        assert_eq!(row.mem, 12 * 4096);
        assert_eq!(row.create_time, BOOT + 10);
        assert_eq!(row.cputime, 1.4);
        assert_eq!(row.cpu, 0.0);
        let dt = DateTime::from_unix_local(row.create_time).unwrap();
        assert_eq!(&*row.started, dt.format("%H:%M:%S").unwrap().as_str());

        f.stat("Name_changed", 1000, 340);
        f.today += 1;
        let updated = f.row();
        assert_eq!(&*updated.name, "Name_changed");
        assert_eq!(&*updated.name_key, "name_changed");
        assert!(Arc::ptr_eq(&updated.name, &f.row().name));
        assert_eq!(updated.cpu, 200.0);
        assert_eq!(&*updated.started, dt.format("%b %d").unwrap().as_str());
        f.stat("name_changed", 1000, 90);
        assert_eq!(f.row().cpu, 0.0);
    }

    #[test]
    fn pie_skips_user_and_io_but_keeps_cpu_history_and_resumes_full_details() {
        let mut f = Fixture::new();
        f.stat("worker", 1000, 100);
        f.io(100, 200);
        fs::write(f.pid_dir.join("status"), "Uid: 0 424242 0 0\n").unwrap();
        for _ in 0..3 {
            f.clock += Duration::from_secs(1);
            let rows = f.cache.refresh_at(f.clock, f.today, true);
            assert_eq!((rows[0].mem, rows[0].read_total), (12 * 4096, -1));
            assert!(f.cache.users.is_empty());
        }
        f.stat("worker", 1000, 125);
        let row = f.row();
        assert_eq!(row.user, lookup_user(424242));
        assert_eq!((row.cpu, row.read_total, row.write_total), (25.0, 100, 200));
        f.io(140, 280);
        for _ in 0..3 {
            f.clock += Duration::from_secs(1);
            f.cache.refresh_at(f.clock, f.today, true);
        }
        let resumed = f.row();
        assert_eq!((resumed.read_rate, resumed.write_rate), (10.0, 20.0));
    }

    #[test]
    fn disk_counters_are_sampled_every_third_tick_and_rates_use_sample_interval() {
        let mut f = Fixture::new();
        f.stat("proc", 1000, 140);
        f.io(100, 200);
        assert_eq!(f.row().read_total, -1);
        assert_eq!(f.row().write_total, -1);
        let first = f.row();
        assert_eq!(
            (
                first.read_total,
                first.write_total,
                first.read_rate,
                first.write_rate
            ),
            (100, 200, 0.0, 0.0)
        );
        f.io(130, 260);
        assert_eq!(f.row().read_total, 100);
        assert_eq!(f.row().write_total, 200);
        let next = f.row();
        assert_eq!(
            (
                next.read_total,
                next.write_total,
                next.read_rate,
                next.write_rate
            ),
            (130, 260, 10.0, 20.0)
        );
        f.io(1, 2);
        f.row();
        f.row();
        let reset = f.row();
        assert_eq!(
            (
                reset.read_total,
                reset.write_total,
                reset.read_rate,
                reset.write_rate
            ),
            (1, 2, 0.0, 0.0)
        );
    }

    #[test]
    fn stale_stat_descriptor_and_reused_pid_discard_old_identity_and_samples() {
        let mut f = Fixture::new();
        f.stat("old", 1000, 140);
        f.io(100, 200);
        f.row();
        f.row();
        let previous = f.row();
        assert_eq!(previous.read_total, 100);

        let stat_path = f.pid_dir.join("stat");
        fs::write(&stat_path, "").unwrap();
        fs::rename(stat_path, f.pid_dir.join("old_stat")).unwrap();
        f.stat("new", 2000, 400);
        let replacement = f.row();
        assert_eq!(&*replacement.name, "new");
        assert_eq!(replacement.create_time, BOOT + 20);
        assert_eq!(replacement.cpu, 0.0);
        assert_eq!(replacement.read_total, -1);
        assert_eq!(replacement.write_rate, -1.0);

        fs::remove_dir_all(&f.pid_dir).unwrap();
        assert!(f.scan().is_empty());
        assert!(f.cache.states.is_empty());
    }

    #[test]
    fn io_recovers_after_access_is_restored() {
        use std::os::unix::fs::PermissionsExt;
        let mut f = Fixture::new();
        f.stat("same", 1000, 140);
        f.io(100, 200);
        let path = f.pid_dir.join("io");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(&path).is_ok() {
            return;
        } // Privileged test runner.
        for _ in 0..3 {
            assert_eq!(f.row().read_total, -1);
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(File::open(&path).is_ok());
        for _ in 0..29 {
            f.row();
        }
        let cached = f.row().read_total;
        let mut fresh = ProcessCache::with_proc_root(f._root.path());
        fresh.refresh();
        fresh.refresh();
        let value = fresh.refresh()[0].read_total;
        assert_eq!(value, 100);
        assert_eq!(cached, value);
    }
    #[test]
    fn invalid_io_clears_totals_and_rates() {
        let mut f = Fixture::new();
        f.stat("same", 1000, 140);
        f.io(100, 200);
        for _ in 0..3 {
            f.row();
        }
        f.io(400, 800);
        f.row();
        f.row();
        assert_eq!(f.row().read_rate, 100.);
        fs::write(f.pid_dir.join("io"), "").unwrap();
        for _ in 0..8 {
            f.row();
        }
        let failed = f.row();
        assert_eq!((failed.read_total, failed.read_rate), (-1, -1.));
        f.io(900, 1800);
        f.row();
        f.row();
        let back = f.row();
        assert_eq!((back.read_total, back.read_rate), (900, 0.));
    }

    #[test]
    fn invalid_or_truncated_stat_is_skipped() {
        let mut f = Fixture::new();
        fs::write(f.pid_dir.join("stat"), format!("{PID} (no state)")).unwrap();
        assert!(f.scan().is_empty());
        fs::write(
            f.pid_dir.join("stat"),
            format!("{PID} (truncated) R 42 0\n"),
        )
        .unwrap();
        assert!(f.scan().is_empty());
        f.stat("valid", 1000, 140);
        assert_eq!(&*f.row().name, "valid");
    }

    #[test]
    fn username_comes_from_effective_uid_in_status() {
        let mut f = Fixture::new();
        f.stat("nondumpable", 1000, 140);
        fs::write(
            f.pid_dir.join("status"),
            "Name:\tnondumpable\nUid:\t0\t424242\t0\t0\n",
        )
        .unwrap();
        assert_eq!(f.row().user, lookup_user(424242));
        let status = f.pid_dir.join("status");
        fs::write(&status, "Uid: 0 424243 0 0").unwrap();
        f.row();
        assert_eq!(f.row().user, lookup_user(424243));
        fs::remove_file(&status).unwrap();
        fs::write(&status, "Uid: 0 424244 0 0").unwrap();
        f.stat("replacement", 2000, 10);
        assert_eq!(f.row().user, lookup_user(424244));
    }

    #[test]
    fn status_cache_uses_only_the_remaining_descriptor_budget() {
        assert_eq!(cache_slots(24), (0, 0));
        assert_eq!(cache_slots(1024), (480, 0));
        assert_eq!(cache_slots(64 + 8192 + 12), (4096, 12));
        assert_eq!(cache_slots(u64::MAX), (4096, 4096));
    }

    #[test]
    fn low_descriptor_limits_keep_all_process_rows() {
        const CHILD: &str = "ZENTOP_TEST_LOW_FD_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let outcome = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "process_scan::tests::low_descriptor_limits_keep_all_process_rows",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                outcome.status.success(),
                "{}",
                String::from_utf8_lossy(&outcome.stdout)
            );
            return;
        }

        let mut f = Fixture::new();
        f.stat("proc", 1000, 140);
        f.io(10, 20);
        for pid in PID + 1..PID + 40 {
            let dir = f.cache.root.join(pid.to_string());
            fs::create_dir(&dir).unwrap();
            fs::copy(f.pid_dir.join("stat"), dir.join("stat")).unwrap();
            fs::copy(f.pid_dir.join("io"), dir.join("io")).unwrap();
        }
        rustix::process::setrlimit(
            rustix::process::Resource::Nofile,
            rustix::process::Rlimit {
                current: Some(24),
                maximum: Some(24),
            },
        )
        .unwrap();
        for _ in 0..4 {
            assert_eq!(f.scan().len(), 40);
        }
    }
    #[test]
    fn unavailable_effective_user_is_not_the_previous_owner() {
        let mut f = Fixture::new();
        f.stat("worker", 1000, 100);
        let path = f.pid_dir.join("status");
        fs::write(&path, "Uid: 0 424242 0 0").unwrap();
        assert_eq!(f.row().user, lookup_user(424242));
        fs::write(&path, "Name: worker\nUid: 0").unwrap();
        f.row();
        assert_eq!(&*f.row().user, "-");
        fs::write(&path, "Uid: 0 424243 0 0").unwrap();
        f.row();
        f.row();
        assert_eq!(f.row().user, lookup_user(424243));
    }
    #[test]
    fn renamed_task_refreshes_owner_before_next_io_tick() {
        let mut f = Fixture::new();
        f.stat("launcher", 1000, 100);
        let path = f.pid_dir.join("status");
        fs::write(&path, "Uid: 0 424242 0 0").unwrap();
        assert_eq!(f.row().user, lookup_user(424242));
        fs::write(&path, "Uid: 0 424243 0 0").unwrap();
        f.stat("worker", 1000, 140);
        let row = f.row();
        assert_eq!(row.user, lookup_user(424243));
        assert_eq!(row.cpu, 40.);
    }
}
