use crate::gpu_memory::GpuMemoryUsage;
#[cfg(unix)]
use libloading::os::unix::{Library, RTLD_LAZY, RTLD_LOCAL};
#[cfg(windows)]
use libloading::os::windows::Library;
use std::{
    collections::HashMap,
    ffi::{CStr, OsStr, c_char, c_int, c_uint, c_ulonglong, c_void},
    rc::Rc,
};

const SUCCESS: c_int = 0;
const INSUFFICIENT_SIZE: c_int = 7;
const MAX_PROCESSES: usize = 65_536;

type Handle = *mut c_void;
type Init = unsafe extern "C" fn() -> c_int;
type Count = unsafe extern "C" fn(*mut c_uint) -> c_int;
type Device = unsafe extern "C" fn(c_uint, *mut Handle) -> c_int;
type Name = unsafe extern "C" fn(Handle, *mut c_char, c_uint) -> c_int;
type Power = unsafe extern "C" fn(Handle, *mut c_uint) -> c_int;
type Temp = unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int;
type Pci = unsafe extern "C" fn(Handle, *mut PciInfo) -> c_int;
type MemoryQuery<T> = unsafe extern "C" fn(Handle, *mut T) -> c_int;
type ProcessQuery<T> = unsafe extern "C" fn(Handle, *mut c_uint, *mut T) -> c_int;

// These layouts and their versioned symbols are defined in NVIDIA's nvml.h.
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct PciInfo {
    bus_id_legacy: [u8; 16],
    domain: c_uint,
    bus: c_uint,
    device: c_uint,
    pci_device_id: c_uint,
    pci_subsystem_id: c_uint,
    bus_id: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct MemoryV1 {
    total: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

#[repr(C)]
#[derive(Default)]
struct MemoryV2 {
    version: c_uint,
    total: c_ulonglong,
    reserved: c_ulonglong,
    free: c_ulonglong,
    used: c_ulonglong,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct ProcessV1 {
    pid: c_uint,
    used: c_ulonglong,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct ProcessV2 {
    pid: c_uint,
    used: c_ulonglong,
    gpu_instance_id: c_uint,
    compute_instance_id: c_uint,
}

enum ProcessVersion {
    V1(ProcessQuery<ProcessV1>),
    V2(ProcessQuery<ProcessV2>),
}

impl ProcessVersion {
    unsafe fn load(library: &Library, v3: &[u8], v2: &[u8], v1: &[u8]) -> Option<Self> {
        // SAFETY: the call sites use the versioned symbols for these layouts.
        unsafe {
            library
                .get(v3)
                .or_else(|_| library.get(v2))
                .map(|symbol| Self::V2(*symbol))
                .or_else(|_| library.get(v1).map(|symbol| Self::V1(*symbol)))
                .ok()
        }
    }

    fn sample(&self, device: Handle, processes: &mut HashMap<i32, u64>) -> bool {
        let mut update = |pid: c_uint, bytes: c_ulonglong| {
            if let Ok(pid) = i32::try_from(pid)
                && pid > 0
                && bytes != c_ulonglong::MAX
            {
                // Graphics and compute can report the same PID on this GPU.
                let current = processes.entry(pid).or_insert(0);
                *current = (*current).max(bytes);
            }
        };
        match self {
            Self::V1(query) => read_processes(device, *query, |item| update(item.pid, item.used)),
            Self::V2(query) => read_processes(device, *query, |item| update(item.pid, item.used)),
        }
    }
}

fn read_processes<T: Copy + Default>(
    device: Handle,
    query: ProcessQuery<T>,
    mut record: impl FnMut(T),
) -> bool {
    let mut count = 0;
    // A null buffer is the documented count-only call. The process list
    // can grow between that call and the call which fills the array.
    match unsafe { query(device, &mut count, std::ptr::null_mut()) } {
        SUCCESS if count == 0 => return true,
        INSUFFICIENT_SIZE if count != 0 => {}
        _ => return false,
    }
    for _ in 0..3 {
        let capacity = ((count as usize).saturating_add(8)).min(MAX_PROCESSES);
        if capacity < count as usize {
            return false;
        }
        let mut rows = vec![T::default(); capacity];
        count = capacity as c_uint;
        // SAFETY: count gives the number of initialized elements in rows.
        match unsafe { query(device, &mut count, rows.as_mut_ptr()) } {
            SUCCESS if count as usize <= capacity => {
                rows.truncate(count as usize);
                rows.into_iter().for_each(&mut record);
                return true;
            }
            INSUFFICIENT_SIZE if count as usize > capacity => continue,
            _ => return false,
        }
    }
    false
}

pub(crate) struct Nvml {
    _library: Library,
    shutdown: Init,
    count: Count,
    device: Device,
    name: Name,
    uuid: Option<Name>,
    power: Option<Power>,
    temp: Option<Temp>,
    pci: Option<Pci>,
    utilization: Option<MemoryQuery<Utilization>>,
    memory_v1: Option<MemoryQuery<MemoryV1>>,
    memory_v2: Option<MemoryQuery<MemoryV2>>,
    graphics: Option<ProcessVersion>,
    compute: Option<ProcessVersion>,
}

#[derive(Clone)]
pub(crate) struct NvmlDevice {
    // Keep the initialized library alive for the lifetime of each handle.
    api: Rc<Nvml>,
    handle: Handle,
}

impl Nvml {
    pub(crate) fn open() -> Option<Rc<Self>> {
        #[cfg(unix)]
        {
            Self::open_from(OsStr::new("libnvidia-ml.so.1"))
        }
        #[cfg(windows)]
        {
            use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
            let mut path = [0; 32768];
            let n = unsafe {
                windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
                    path.as_mut_ptr(),
                    path.len() as u32,
                )
            };
            if n == 0 || n as usize >= path.len() {
                return None;
            }
            let dir = PathBuf::from(OsString::from_wide(&path[..n as usize]));
            Self::open_from(dir.join("nvml.dll").as_os_str())
        }
    }

    fn open_from(path: &OsStr) -> Option<Rc<Self>> {
        // SAFETY: NVIDIA's API specifies these symbol signatures. Self keeps
        // the library loaded as long as copied function pointers are live.
        unsafe {
            #[cfg(windows)]
            let library = Library::new(path).ok()?;
            #[cfg(unix)]
            let library = Library::open(Some(path), RTLD_LAZY | RTLD_LOCAL).ok()?;
            let init = *library.get::<Init>(b"nvmlInit_v2").ok()?;
            let shutdown = *library.get::<Init>(b"nvmlShutdown").ok()?;
            let count = *library.get::<Count>(b"nvmlDeviceGetCount_v2").ok()?;
            let device = *library
                .get::<Device>(b"nvmlDeviceGetHandleByIndex_v2")
                .ok()?;
            let name = *library.get::<Name>(b"nvmlDeviceGetName").ok()?;
            let uuid = library.get(b"nvmlDeviceGetUUID").ok().map(|s| *s);
            let power = library.get(b"nvmlDeviceGetPowerUsage").ok().map(|s| *s);
            let temp = library.get(b"nvmlDeviceGetTemperature").ok().map(|s| *s);
            let utilization = library
                .get(b"nvmlDeviceGetUtilizationRates")
                .ok()
                .map(|s| *s);
            let pci = library.get(b"nvmlDeviceGetPciInfo_v3").ok().map(|s| *s);
            let memory_v1 = library.get(b"nvmlDeviceGetMemoryInfo").ok().map(|s| *s);
            let memory_v2 = library.get(b"nvmlDeviceGetMemoryInfo_v2").ok().map(|s| *s);
            let graphics = ProcessVersion::load(
                &library,
                b"nvmlDeviceGetGraphicsRunningProcesses_v3",
                b"nvmlDeviceGetGraphicsRunningProcesses_v2",
                b"nvmlDeviceGetGraphicsRunningProcesses",
            );
            let compute = ProcessVersion::load(
                &library,
                b"nvmlDeviceGetComputeRunningProcesses_v3",
                b"nvmlDeviceGetComputeRunningProcesses_v2",
                b"nvmlDeviceGetComputeRunningProcesses",
            );
            if init() != SUCCESS {
                return None;
            }
            Some(Rc::new(Self {
                _library: library,
                shutdown,
                count,
                device,
                name,
                uuid,
                power,
                temp,
                pci,
                utilization,
                memory_v1,
                memory_v2,
                graphics,
                compute,
            }))
        }
    }

    pub(crate) fn count(&self) -> Option<c_uint> {
        let mut count = 0;
        // SAFETY: the out parameter points to initialized c_uint storage.
        (unsafe { (self.count)(&mut count) } == SUCCESS).then_some(count)
    }

    pub(crate) fn device(self: &Rc<Self>, index: c_uint) -> Option<NvmlDevice> {
        let mut handle = std::ptr::null_mut();
        // SAFETY: NVML returns an opaque handle through this pointer.
        let status = unsafe { (self.device)(index, &mut handle) };
        (status == SUCCESS && !handle.is_null()).then(|| NvmlDevice {
            api: Rc::clone(self),
            handle,
        })
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: initialization succeeded, and the library is still loaded.
        unsafe { (self.shutdown)() };
    }
}

impl NvmlDevice {
    pub(crate) fn name(&self) -> Option<String> {
        self.get_text(self.api.name)
    }

    pub(crate) fn uuid(&self) -> Option<String> {
        self.get_text(self.api.uuid?)
    }

    fn get_text(&self, query: Name) -> Option<String> {
        let mut buffer = [0_u8; 96];
        // SAFETY: NVML receives the actual buffer length and a live handle.
        let status = unsafe {
            query(
                self.handle,
                buffer.as_mut_ptr().cast(),
                buffer.len() as c_uint,
            )
        };
        (status == SUCCESS)
            .then(|| CStr::from_bytes_until_nul(&buffer).ok())
            .flatten()
            .filter(|text| !text.is_empty())
            .map(|text| text.to_string_lossy().into_owned())
    }

    pub(crate) fn pci_bus_id(&self) -> Option<String> {
        let query = self.api.pci?;
        let mut pci = PciInfo::default();
        // SAFETY: the v3 query writes a complete nvmlPciInfo_t.
        if unsafe { query(self.handle, &mut pci) } != SUCCESS {
            return None;
        }
        [pci.bus_id.as_slice(), pci.bus_id_legacy.as_slice()]
            .into_iter()
            .find_map(|id| {
                let id = CStr::from_bytes_until_nul(id).ok()?.to_str().ok()?;
                (!id.is_empty()).then(|| id.to_owned())
            })
    }

    pub(crate) fn busy(&self) -> Option<u8> {
        utilization(self.handle, self.api.utilization?)
    }

    pub(crate) fn memory(&self) -> Option<GpuMemoryUsage> {
        if let Some(query) = self.api.memory_v2 {
            let mut memory = MemoryV2 {
                version: (2 << 24) | std::mem::size_of::<MemoryV2>() as c_uint,
                ..MemoryV2::default()
            };
            // SAFETY: memory is a writable v2 record with its version set.
            if unsafe { query(self.handle, &mut memory) } == SUCCESS
                && let Some(usage) = usage(memory.total, memory.free, Some(memory.reserved))
            {
                return Some(usage);
            }
        }
        let query = self.api.memory_v1?;
        let mut memory = MemoryV1::default();
        // SAFETY: memory is a writable nvmlMemory_t.
        if unsafe { query(self.handle, &mut memory) } == SUCCESS {
            usage(memory.total, memory.free, None)
        } else {
            None
        }
    }

    pub(crate) fn processes(&self) -> Option<HashMap<i32, u64>> {
        let mut processes = HashMap::new();
        let mut success = false;
        for query in [&self.api.graphics, &self.api.compute]
            .into_iter()
            .flatten()
        {
            success |= query.sample(self.handle, &mut processes);
        }
        success.then_some(processes)
    }

    pub(crate) fn has_power(&self) -> bool {
        self.api.power.is_some()
    }

    pub(crate) fn has_temperature(&self) -> bool {
        self.api.temp.is_some()
    }

    pub(crate) fn power(&self) -> f64 {
        let Some(query) = self.api.power else {
            return f64::NAN;
        };
        let mut milliwatts = 0;
        // SAFETY: the handle belongs to the live library and output is writable.
        if unsafe { query(self.handle, &mut milliwatts) } == SUCCESS {
            f64::from(milliwatts) / 1000.0
        } else {
            f64::NAN
        }
    }

    pub(crate) fn temperature(&self) -> f64 {
        let Some(query) = self.api.temp else {
            return f64::NAN;
        };
        let mut degrees = 0;
        // SAFETY: NVML_TEMPERATURE_GPU is 0. The handle and output are valid.
        if unsafe { query(self.handle, 0, &mut degrees) } == SUCCESS {
            f64::from(degrees)
        } else {
            f64::NAN
        }
    }
}

fn utilization(handle: Handle, query: MemoryQuery<Utilization>) -> Option<u8> {
    let mut value = Utilization::default();
    // SAFETY: nvmlDeviceGetUtilizationRates writes two unsigned integers.
    let status = unsafe { query(handle, &mut value) };
    (status == SUCCESS && value.gpu <= 100).then_some(value.gpu as u8)
}

fn usage(total: u64, free: u64, reserved: Option<u64>) -> Option<GpuMemoryUsage> {
    let used = total.checked_sub(free)?;
    (total > 0).then_some(GpuMemoryUsage {
        used,
        total,
        free,
        reserved: reserved.filter(|&bytes| bytes <= used),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utilization_is_gpu_time_and_not_memory_traffic() {
        unsafe extern "C" fn sample(_: Handle, ptr: *mut Utilization) -> c_int {
            unsafe {
                *ptr = Utilization { gpu: 71, memory: 3 };
            }
            SUCCESS
        }
        unsafe extern "C" fn denied(_: Handle, _: *mut Utilization) -> c_int {
            3
        }
        assert_eq!(utilization(std::ptr::null_mut(), sample), Some(71));
        assert_eq!(utilization(std::ptr::null_mut(), denied), None);
    }

    #[test]
    fn memory_uses_occupied_bytes_and_exposes_reservation_as_a_subset() {
        assert_eq!(
            usage(16_384, 10_240, Some(2_048)),
            Some(GpuMemoryUsage {
                total: 16_384,
                used: 6_144,
                free: 10_240,
                reserved: Some(2_048),
            })
        );
        assert_eq!(usage(16_384, 10_240, Some(8_192)).unwrap().reserved, None);
        assert_eq!(usage(16_384, 16_385, None), None);
        assert_eq!(usage(0, 0, None), None);
    }

    unsafe extern "C" fn graphics(_: Handle, count: *mut c_uint, rows: *mut ProcessV2) -> c_int {
        // SAFETY: count is writable. A non-null rows pointer has capacity
        // equal to the input count.
        unsafe {
            if rows.is_null() {
                *count = 1;
                return INSUFFICIENT_SIZE;
            }
            if *count < 16 {
                *count = 16;
                return INSUFFICIENT_SIZE;
            }
            *rows = ProcessV2 {
                pid: 12,
                used: 1024,
                ..Default::default()
            };
            *rows.add(1) = ProcessV2 {
                pid: 13,
                used: u64::MAX,
                ..Default::default()
            };
            *count = 2;
            SUCCESS
        }
    }

    unsafe extern "C" fn compute(_: Handle, count: *mut c_uint, rows: *mut ProcessV1) -> c_int {
        // SAFETY: same array contract as graphics, with v1 layout.
        unsafe {
            if rows.is_null() || *count < 2 {
                *count = 2;
                return INSUFFICIENT_SIZE;
            }
            *rows = ProcessV1 {
                pid: 12,
                used: 2048,
            };
            *rows.add(1) = ProcessV1 { pid: 14, used: 0 };
            *count = 2;
            SUCCESS
        }
    }

    #[test]
    fn process_queries_retry_count_growth_and_deduplicate_by_pid() {
        let mut processes = HashMap::new();
        let device = std::ptr::null_mut();
        assert!(ProcessVersion::V2(graphics).sample(device, &mut processes));
        assert!(ProcessVersion::V1(compute).sample(device, &mut processes));
        assert_eq!(processes, HashMap::from([(12, 2048), (14, 0)]));
    }

    #[test]
    fn denied_and_empty_arrays_do_not_invent_process_allocations() {
        unsafe extern "C" fn denied(_: Handle, _: *mut c_uint, _: *mut ProcessV2) -> c_int {
            4 // NVML_ERROR_NO_PERMISSION
        }
        unsafe extern "C" fn empty(_: Handle, _: *mut c_uint, _: *mut ProcessV2) -> c_int {
            SUCCESS
        }
        let mut processes = HashMap::new();
        let device = std::ptr::null_mut();
        assert!(!ProcessVersion::V2(denied).sample(device, &mut processes));
        assert!(ProcessVersion::V2(empty).sample(device, &mut processes));
        assert!(processes.is_empty());
    }
}
