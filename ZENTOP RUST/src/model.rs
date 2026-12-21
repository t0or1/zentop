use std::{path::PathBuf, sync::Arc};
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcessGpuMemory {
    pub vram: Option<u64>,
    pub shared: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuMemoryUsage {
    pub used: u64,
    pub total: u64,
    pub free: u64,
    pub reserved: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Activity {
    Busy(u8),
    Engines(Vec<(String, u8)>),
    Suspended,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GpuDeviceMemory {
    pub activity: Activity,
    pub id: String,
    pub name: String,
    pub driver: String,
    pub vram: Option<GpuMemoryUsage>,
    pub shared: Option<GpuMemoryUsage>,
    pub observed: ProcessGpuMemory,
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

#[derive(Clone, Debug)]
pub struct ProcessRow {
    pub pid: i32,
    /// Process identity timestamp. Linux uses ticks since boot and Windows uses FILETIME.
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
