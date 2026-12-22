#[path = "scan_errors.rs"]
mod scan_errors;
pub use crate::model::{Partition, ScanEntry};
use scan_errors::ScanErrors;
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};
use windows_sys::Win32::Storage::FileSystem::*;

#[derive(Default)]
pub struct PartitionReader {
    drives: u32,
}
impl PartitionReader {
    pub fn partitions(&mut self) -> Vec<Partition> {
        self.drives = unsafe { GetLogicalDrives() };
        (0..26)
            .filter(|i| self.drives & (1 << i) != 0)
            .filter_map(volume)
            .collect()
    }
}
fn volume(index: u8) -> Option<Partition> {
    let root = format!("{}:\\", char::from(b'A' + index));
    let path: Vec<_> = root.encode_utf16().chain([0]).collect();
    let (mut name, mut kind) = ([0u16; 261], [0u16; 261]);
    let (mut serial, mut total, mut free) = (0, 0, 0);
    // Only local removable, fixed and RAM drives. Don't wake network mounts.
    unsafe {
        if !matches!(GetDriveTypeW(path.as_ptr()), 2 | 3 | 6)
            || GetDiskFreeSpaceExW(path.as_ptr(), ptr::null_mut(), &mut total, &mut free) == 0
            || GetVolumeInformationW(
                path.as_ptr(),
                name.as_mut_ptr(),
                261,
                &mut serial,
                ptr::null_mut(),
                ptr::null_mut(),
                kind.as_mut_ptr(),
                261,
            ) == 0
        {
            return None;
        }
    }
    let text = |buf: &[u16]| {
        String::from_utf16_lossy(&buf[..buf.iter().position(|&v| v == 0).unwrap_or(buf.len())])
    };
    let used = total.saturating_sub(free);
    let label = text(&name);
    Some(Partition {
        device: format!("{label} [{serial:08X}]").into(),
        mountpoint: root.into(),
        fstype: text(&kind),
        total,
        free,
        used,
        percent: 100. * used as f64 / total.max(1) as f64,
        mount_id: Some(serial as u64),
    })
}
pub(crate) struct ScanReport {
    pub entries: Vec<ScanEntry>,
    pub error: Option<io::Error>,
}
pub(crate) fn scan_partition(partition: &Partition, cancel: &AtomicBool) -> io::Result<ScanReport> {
    // Synthetic directories supplied through FilesystemsTab::with_sources
    // have no volume identity. Real drives always carry a volume serial.
    if partition.mount_id.is_none() {
        return scan_inner(&partition.mountpoint, cancel);
    }
    let validate = || {
        PartitionReader::default()
            .partitions()
            .iter()
            .any(|p| p.same_mount(partition))
    };
    if !validate() {
        return Err(io::Error::other("Drive changed"));
    }
    let report = scan_inner(&partition.mountpoint, cancel)?;
    if !cancel.load(Ordering::Relaxed) && !validate() {
        return Err(io::Error::other("Drive changed"));
    }
    Ok(report)
}
pub fn scan(path: impl AsRef<Path>, cancel: &AtomicBool) -> io::Result<Vec<ScanEntry>> {
    let report = scan_inner(path.as_ref(), cancel)?;
    report.error.map_or(Ok(report.entries), Err)
}
fn scan_inner(path: &Path, cancel: &AtomicBool) -> io::Result<ScanReport> {
    if fs::symlink_metadata(path)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("Cannot scan a reparse point"));
    }
    let mut report = ScanReport {
        entries: vec![],
        error: None,
    };
    let mut issues = ScanErrors::default();
    let mut jobs = Vec::new();
    for entry in fs::read_dir(path)? {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        match entry.and_then(|e| Ok((e.metadata()?, e))) {
            Ok((m, e)) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
                jobs.push((
                    e.path(),
                    ScanEntry::new(
                        e.file_name().to_string_lossy(),
                        if m.is_dir() { 0 } else { m.len() },
                        m.is_dir(),
                    ),
                    ScanErrors::default(),
                ));
            }
            Err(error) => {
                issues.record(error);
            }
            _ => {}
        }
    }
    let workers = thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let group_size = jobs.len().div_ceil(workers).max(1);
    thread::scope(|s| {
        for chunk in jobs.chunks_mut(group_size) {
            s.spawn(move || {
                for (path, entry, error) in chunk {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if entry.is_dir {
                        entry.size = directory_size(path.clone(), cancel, error);
                    }
                }
            });
        }
    });
    for (_, entry, err) in jobs {
        report.entries.push(entry);
        issues.merge(err);
    }
    report.error = issues.finish();
    Ok(report)
}
// Logical sizes only. Directory enumeration already contains file lengths.
// Never descend through junctions, symlinks or cloud placeholders.
fn directory_size(root: PathBuf, cancel: &AtomicBool, error: &mut ScanErrors) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let reader = match fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) => {
                error.record(e);
                continue;
            }
        };
        for file in reader {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            match file.and_then(|e| Ok((e.metadata()?, e))) {
                Ok((m, e)) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {
                    if m.is_dir() {
                        stack.push(e.path());
                    } else {
                        total = total.saturating_add(m.len());
                    }
                }
                Err(e) => {
                    error.record(e);
                }
                _ => {}
            }
        }
    }
    total
}
