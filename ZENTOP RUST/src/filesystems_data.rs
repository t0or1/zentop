use rustix::fd::{AsFd, OwnedFd};
use rustix::fs::{self, AtFlags, CWD, FileType, Mode, OFlags, RawDir, Stat, StatVfs, StatxFlags};
use rustix::io::Errno;
use std::collections::HashSet;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread;

#[derive(Clone, Debug)]
pub struct Partition {
    pub device: PathBuf,
    pub mountpoint: PathBuf,
    pub fstype: String,
    pub total: u64,
    pub used: u64,
    pub free: u64,
    pub percent: f64,
    pub mount_id: Option<u64>,
}

impl Partition {
    pub(crate) fn same_mount(&self, other: &Self) -> bool {
        self.mountpoint == other.mountpoint
            && self.device == other.device
            && self.fstype == other.fstype
            && self.mount_id == other.mount_id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanEntry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

impl ScanEntry {
    pub fn new(name: impl Into<String>, size: u64, is_dir: bool) -> Self {
        Self {
            name: name.into(),
            size,
            is_dir,
        }
    }
}

#[derive(Default)]
pub struct PartitionReader {
    physical: HashSet<String>,
    virtual_types: HashSet<String>,
    loaded_types: bool,
}

impl PartitionReader {
    pub fn partitions(&mut self) -> Vec<Partition> {
        let Ok(mounts) = std::fs::read("/proc/self/mounts") else {
            return Vec::new();
        };
        if !self.loaded_types {
            self.load_types();
        }
        mounts
            .split(|&byte| byte == b'\n')
            .filter_map(|line| {
                let mut fields = line.split(|&byte| byte == b' ');
                let device = fields.next()?;
                let mountpoint = fields.next()?;
                let fstype = str::from_utf8(fields.next()?).ok()?;
                if device.is_empty() || device == b"none" || !self.is_physical(fstype) {
                    return None;
                }
                let mountpoint = unescape_mount(mountpoint);
                let stat = fs::statvfs(&mountpoint).ok()?;
                Some(partition(unescape_mount(device), mountpoint, fstype, stat))
            })
            .collect()
    }

    fn load_types(&mut self) {
        if let Ok(types) = std::fs::read_to_string("/proc/filesystems") {
            self.physical = physical_types(&types);
            self.loaded_types = true;
        }
    }

    fn is_physical(&mut self, fstype: &str) -> bool {
        if self.physical.contains(fstype) {
            return true;
        }
        if self.virtual_types.contains(fstype) {
            return false;
        }
        // A previously unseen type can appear when a filesystem module loads.
        self.load_types();
        if self.physical.contains(fstype) {
            return true;
        }
        if self.loaded_types {
            self.virtual_types.insert(fstype.to_owned());
        }
        false
    }
}

fn physical_types(types: &str) -> HashSet<String> {
    types
        .lines()
        .filter(|line| !line.starts_with("nodev"))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .chain(std::iter::once("zfs"))
        .map(str::to_owned)
        .collect()
}

fn unescape_mount(field: &[u8]) -> PathBuf {
    if !field.contains(&b'\\') {
        return PathBuf::from(OsStr::from_bytes(field));
    }
    let mut decoded = Vec::with_capacity(field.len());
    let mut bytes = field;
    while let Some((&first, rest)) = bytes.split_first() {
        if first == b'\\'
            && let Some(octal) = rest.get(..3)
            && octal.iter().all(|&byte| (b'0'..=b'7').contains(&byte))
        {
            decoded.push(((octal[0] - b'0') << 6) | ((octal[1] - b'0') << 3) | (octal[2] - b'0'));
            bytes = &rest[3..];
        } else {
            decoded.push(first);
            bytes = rest;
        }
    }
    OsString::from_vec(decoded).into()
}

fn partition(device: PathBuf, mountpoint: PathBuf, fstype: &str, stat: StatVfs) -> Partition {
    // An overdrawn allocation can expose a negative f_bavail in an unsigned field.
    let total = stat.f_blocks.saturating_mul(stat.f_frsize);
    let used = stat
        .f_blocks
        .saturating_sub(stat.f_bfree)
        .saturating_mul(stat.f_frsize);
    let available = if stat.f_bavail > i64::MAX as u64 {
        0
    } else {
        stat.f_bavail.min(stat.f_bfree).min(stat.f_blocks)
    };
    let free = available.saturating_mul(stat.f_frsize);
    let usable = used.saturating_add(free);
    let percent = if usable == 0 {
        0.0
    } else {
        used as f64 / usable as f64 * 100.0
    };
    let mount_id = mount_id(CWD, &mountpoint, AtFlags::empty());
    Partition {
        device,
        mountpoint,
        fstype: fstype.to_owned(),
        total,
        used,
        free,
        percent,
        mount_id,
    }
}

struct Job {
    directory: DirectoryJob,
    top: usize,
}

enum DirectoryJob {
    RootChild { name: CString, inode: u64 },
    Open(OwnedFd),
}

#[derive(Default)]
struct Work {
    queue: Vec<Job>,
    busy: usize,
    sizes: Vec<u64>,
    first_error: Option<Errno>,
}

struct Walker<'a> {
    root: &'a OwnedFd,
    root_dev: u64,
    cancel: &'a AtomicBool,
    work: Mutex<Work>,
    wake: Condvar,
    idle: AtomicUsize,
    linked: Mutex<HashSet<(u64, u64)>>,
}

impl Walker<'_> {
    fn run(&self, threads: usize) {
        thread::scope(|scope| {
            for _ in 1..threads {
                // The caller still walks all jobs if a worker cannot start.
                let _ = thread::Builder::new()
                    .name("fs-walk".into())
                    .spawn_scoped(scope, || self.work());
            }
            self.work();
        });
    }

    fn work(&self) {
        loop {
            let mut work = self.work.lock().unwrap();
            while work.queue.is_empty() && work.busy > 0 && !self.cancel.load(Ordering::Relaxed) {
                self.idle.fetch_add(1, Ordering::Relaxed);
                work = self.wake.wait(work).unwrap();
                self.idle.fetch_sub(1, Ordering::Relaxed);
            }
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let Some(job) = work.queue.pop() else { return };
            work.busy += 1;
            drop(work);

            let fd = match job.directory {
                DirectoryJob::RootChild { name, inode } => {
                    self.keep(self.open_child(self.root, &name, inode))
                }
                DirectoryJob::Open(fd) => Some(fd),
            };
            let total = fd.map_or(0, |fd| self.walk(fd, job.top));

            let mut work = self.work.lock().unwrap();
            work.sizes[job.top] += total;
            work.busy -= 1;
            if work.busy == 0 {
                self.wake.notify_all();
            }
        }
    }

    fn walk(&self, fd: OwnedFd, top: usize) -> u64 {
        let mut buf = Vec::with_capacity(8192);
        let mut dir = RawDir::new(&fd, buf.spare_capacity_mut());
        let mut total = 0;
        while !self.cancel.load(Ordering::Relaxed)
            && let Some(entry) = dir.next().and_then(|entry| self.keep(entry))
        {
            let name = entry.file_name();
            let Some(stat) = self
                .keep(entry_stat(&fd, name, entry.file_type(), self.root_dev))
                .flatten()
            else {
                continue;
            };
            if FileType::from_raw_mode(stat.st_mode) == FileType::Directory {
                total += allocated(&stat);
                let Some(child) = self.keep(self.open_child(&fd, name, stat.st_ino)) else {
                    continue;
                };
                if self.idle.load(Ordering::Relaxed) > 0 {
                    let mut work = self.work.lock().unwrap();
                    if work.queue.len() < self.idle.load(Ordering::Relaxed) {
                        work.queue.push(Job {
                            directory: DirectoryJob::Open(child),
                            top,
                        });
                        self.wake.notify_one();
                        continue;
                    }
                }
                total += self.walk(child, top);
            } else if self.count_file(&stat) {
                total += allocated(&stat);
            }
        }
        total
    }

    fn open_child(&self, parent: &OwnedFd, name: &CStr, inode: u64) -> rustix::io::Result<OwnedFd> {
        let child = open_dir(parent, name, OFlags::NOFOLLOW)?;
        let stat = fs::fstat(&child)?;
        if stat.st_dev != self.root_dev || stat.st_ino != inode {
            return Err(Errno::STALE);
        }
        Ok(child)
    }

    fn keep<T>(&self, result: rustix::io::Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.work.lock().unwrap().first_error.get_or_insert(error);
                None
            }
        }
    }

    fn count_file(&self, stat: &Stat) -> bool {
        stat.st_nlink <= 1
            || self
                .linked
                .lock()
                .unwrap()
                .insert((stat.st_dev, stat.st_ino))
    }
}

fn open_dir(
    dir: impl AsFd,
    path: impl rustix::path::Arg,
    extra: OFlags,
) -> rustix::io::Result<OwnedFd> {
    fs::openat(
        dir,
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | extra,
        Mode::empty(),
    )
}

fn entry_stat(
    fd: &OwnedFd,
    name: &CStr,
    kind: FileType,
    root_dev: u64,
) -> rustix::io::Result<Option<Stat>> {
    if matches!(name.to_bytes(), b"." | b"..") || kind == FileType::Symlink {
        return Ok(None);
    }
    let stat = fs::statat(fd, name, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(
        (stat.st_dev == root_dev && FileType::from_raw_mode(stat.st_mode) != FileType::Symlink)
            .then_some(stat),
    )
}

fn mount_id(dir: impl AsFd, path: impl rustix::path::Arg, flags: AtFlags) -> Option<u64> {
    let stat = fs::statx(dir, path, flags, StatxFlags::MNT_ID).ok()?;
    (stat.stx_mask & StatxFlags::MNT_ID.bits() != 0).then_some(stat.stx_mnt_id)
}

fn allocated(stat: &Stat) -> u64 {
    stat.st_blocks as u64 * 512
}

/// Returns usage for the direct children, including bytes used by descendants.
/// Cancellation returns the partial results collected so far.
pub fn scan(mountpoint: impl AsRef<Path>, cancel: &AtomicBool) -> io::Result<Vec<ScanEntry>> {
    let report = scan_inner(mountpoint.as_ref(), None, cancel)?;
    report.error.map_or(Ok(report.entries), Err)
}

pub(crate) struct ScanReport {
    pub entries: Vec<ScanEntry>,
    pub error: Option<io::Error>,
}

pub(crate) fn scan_partition(partition: &Partition, cancel: &AtomicBool) -> io::Result<ScanReport> {
    scan_inner(&partition.mountpoint, partition.mount_id, cancel)
}

fn scan_inner(
    mountpoint: &Path,
    expected_mount: Option<u64>,
    cancel: &AtomicBool,
) -> io::Result<ScanReport> {
    let fd = open_dir(CWD, mountpoint, OFlags::empty())?;
    if expected_mount.is_some() && mount_id(&fd, c"", AtFlags::EMPTY_PATH) != expected_mount {
        return Err(Errno::STALE.into());
    }
    let root_dev = fs::fstat(&fd)?.st_dev;
    let mut walker = Walker {
        root: &fd,
        root_dev,
        cancel,
        work: Mutex::default(),
        wake: Condvar::new(),
        idle: AtomicUsize::new(0),
        linked: Mutex::default(),
    };
    let mut buf = Vec::with_capacity(8192);
    let mut dir = RawDir::new(&fd, buf.spare_capacity_mut());
    let mut entries = Vec::new();
    let mut jobs = Vec::new();
    while !cancel.load(Ordering::Relaxed)
        && let Some(entry) = dir.next().and_then(|entry| walker.keep(entry))
    {
        let name = entry.file_name();
        let Some(stat) = walker
            .keep(entry_stat(&fd, name, entry.file_type(), root_dev))
            .flatten()
        else {
            continue;
        };
        let is_dir = FileType::from_raw_mode(stat.st_mode) == FileType::Directory;
        if is_dir {
            jobs.push(Job {
                directory: DirectoryJob::RootChild {
                    name: name.to_owned(),
                    inode: stat.st_ino,
                },
                top: entries.len(),
            });
        } else if !walker.count_file(&stat) {
            continue;
        }
        entries.push(ScanEntry::new(
            name.to_string_lossy(),
            allocated(&stat),
            is_dir,
        ));
    }
    if !jobs.is_empty() {
        let work = walker.work.get_mut().unwrap();
        work.queue = jobs;
        work.sizes.resize(entries.len(), 0);
        let threads = thread::available_parallelism().map_or(1, |n| n.get().min(8));
        walker.run(threads);
        let sizes = std::mem::take(&mut walker.work.get_mut().unwrap().sizes);
        for (entry, size) in entries.iter_mut().zip(sizes) {
            entry.size += size;
        }
    }
    entries.retain(|entry| entry.size > 0);
    let error = walker.work.get_mut().unwrap().first_error.map(Into::into);
    Ok(ScanReport { entries, error })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_paths_decode_kernel_escapes_and_keep_raw_bytes() {
        let path = unescape_mount(br"/media/my\040disk\011A\012B\134\377");
        assert_eq!(path.as_os_str().as_bytes(), b"/media/my disk\tA\nB\\\xff");
        assert_eq!(unescape_mount(br"\01x"), PathBuf::from(r"\01x"));
    }

    #[test]
    fn physical_types_excludes_nodev_but_keeps_the_zfs_exception() {
        let types = physical_types("nodev\ttmpfs\n\text4\n\tbtrfs\nnodev\tzfs\n");
        assert_eq!(
            types,
            HashSet::from(["ext4".into(), "btrfs".into(), "zfs".into()]),
        );
    }

    #[test]
    fn entries_from_another_device_are_excluded() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("child")).unwrap();
        let fd = open_dir(CWD, root.path(), OFlags::empty()).unwrap();
        let device = fs::fstat(&fd).unwrap().st_dev;
        assert!(
            entry_stat(&fd, c"child", FileType::Directory, device)
                .unwrap()
                .is_some()
        );
        assert!(
            entry_stat(&fd, c"child", FileType::Directory, device ^ 1)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            entry_stat(&fd, c"missing", FileType::Unknown, device).unwrap_err(),
            Errno::NOENT
        );
    }
    #[test]
    fn inconsistent_filesystem_counters_never_inflate_free_or_used_space() {
        let mut stats = fs::statvfs(".").unwrap();
        stats.f_frsize = 4096;
        stats.f_blocks = 100;
        stats.f_bfree = 20;
        stats.f_bavail = u64::MAX;
        let p = partition("disk".into(), ".".into(), "ext4", stats);
        assert_eq!((p.used, p.free, p.percent), (80 * 4096, 0, 100.));
        let mut stats = fs::statvfs(".").unwrap();
        stats.f_blocks = 100;
        stats.f_frsize = 4096;
        stats.f_bfree = 101;
        stats.f_bavail = 101;
        let p = partition("disk".into(), ".".into(), "ext4", stats);
        assert!(p.used <= p.total && p.free <= p.total);
    }
}
