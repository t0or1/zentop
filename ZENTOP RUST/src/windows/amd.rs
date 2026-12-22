// Read-only AMD Display Library. No SDK files or driver install required.
// https://gpuopen-librariesandsdks.github.io/adl/group__OVERDRIVE8API.html
use super::Value;
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use std::{ffi::c_void, ptr};

#[path = "pmlog.rs"]
mod pmlog;
use pmlog::Log;

type Handle = *mut c_void;
type Create =
    unsafe extern "C" fn(unsafe extern "system" fn(i32) -> Handle, i32, *mut Handle) -> i32;
type Destroy = unsafe extern "C" fn(Handle) -> i32;
type Count = unsafe extern "C" fn(Handle, *mut i32) -> i32;
type Info = unsafe extern "C" fn(Handle, *mut Adapter, i32) -> i32;
type Read = unsafe extern "C" fn(Handle, i32, *mut Log) -> i32;

// Windows AdapterInfo, ADL_MAX_PATH = 256. Only PCI identity and indices are used.
#[repr(C)]
#[derive(Clone)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    pci: [i32; 3],
    vendor: i32,
    name: [u8; 256],
    display: [u8; 256],
    present: i32,
    exists: i32,
    paths: [[u8; 256]; 3],
    os_index: i32,
}
const _: () = assert!(size_of::<Adapter>() == 1572);

unsafe extern "system" fn allocate(n: i32) -> Handle {
    if n <= 0 {
        return ptr::null_mut();
    }
    unsafe { libc::malloc(n as usize) }
}

pub(super) struct Adl {
    _library: Library,
    handle: Handle,
    destroy: Destroy,
    read: Read,
    count: Count,
    info: Info,
    indices: Vec<i32>,
}
impl Drop for Adl {
    fn drop(&mut self) {
        // Context belongs to this worker and is destroyed before unloading ADL.
        unsafe {
            (self.destroy)(self.handle);
        }
    }
}
impl Adl {
    pub fn open() -> Option<Self> {
        // Load only the OS driver library. Resolve all symbols before creating the context.
        unsafe {
            let lib =
                Library::load_with_flags("atiadlxx.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let create = *lib.get::<Create>(b"ADL2_Main_Control_Create").ok()?;
            let destroy = *lib.get::<Destroy>(b"ADL2_Main_Control_Destroy").ok()?;
            let read = *lib.get::<Read>(b"ADL2_New_QueryPMLogData_Get").ok()?;
            let count = *lib
                .get::<Count>(b"ADL2_Adapter_NumberOfAdapters_Get")
                .ok()?;
            let info = *lib.get::<Info>(b"ADL2_Adapter_AdapterInfo_Get").ok()?;
            let mut handle = ptr::null_mut();
            if create(allocate, 1, &mut handle) != 0 || handle.is_null() {
                return None;
            }
            Some(Self {
                _library: lib,
                handle,
                destroy,
                read,
                count,
                info,
                indices: vec![],
            })
        }
    }
    pub fn detect(&mut self) {
        self.indices.clear();
        let mut n = 0;
        if unsafe { (self.count)(self.handle, &mut n) } != 0 || !(1..=256).contains(&n) {
            return;
        }
        // Adapter consists entirely of integers and byte arrays.
        let mut adapters = vec![unsafe { std::mem::zeroed::<Adapter>() }; n as usize];
        for a in &mut adapters {
            a.size = size_of::<Adapter>() as i32;
        }
        if unsafe {
            (self.info)(
                self.handle,
                adapters.as_mut_ptr(),
                size_of_val(adapters.as_slice()) as i32,
            )
        } != 0
        {
            return;
        }
        let mut seen = Vec::new();
        for a in adapters {
            if a.present != 0
                && matches!(a.vendor, 1002 | 0x1002)
                && a.index >= 0
                && !seen.contains(&a.pci)
            {
                seen.push(a.pci);
                self.indices.push(a.index);
            }
        }
    }
    pub fn append(&self, rows: &mut Vec<Value>) {
        for &i in &self.indices {
            let mut log = Log::new();
            if unsafe { (self.read)(self.handle, i, &mut log) } != 0 {
                continue;
            }
            for (index, device, kind, label, value) in log.readings() {
                rows.push(Value::new(
                    format!("adl/{i}/{index}"),
                    format!("AMD {device} {i}"),
                    label.into(),
                    kind,
                    "AMD ADL",
                    value,
                ));
            }
        }
    }
}
