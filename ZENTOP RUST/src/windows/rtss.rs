//! Read-only RTSS v2 frame statistics. Only the foreground PID is matched.
//! Offsets follow RTSSSharedMemory.h (v2 common header and application prefix).
use windows_sys::Win32::{Foundation::CloseHandle, System::Memory::*};

pub(super) struct Frame {
    pub fps: f64,
    pub ms: f64,
    pub api: &'static str,
    pub end: u32,
}
struct View(MEMORY_MAPPED_VIEW_ADDRESS);
impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0);
        }
    }
}
pub(super) fn read(pid: u32) -> Option<Frame> {
    let name: Vec<_> = "RTSSSharedMemoryV2".encode_utf16().chain([0]).collect();
    let view = unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
        if h.is_null() {
            return None;
        }
        let v = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(h);
        if v.Value.is_null() {
            return None;
        }
        View(v)
    };
    let mut info = MEMORY_BASIC_INFORMATION::default();
    let base = view.0.Value.cast::<u8>();
    if unsafe { VirtualQuery(base.cast(), &mut info, size_of_val(&info)) } == 0 {
        return None;
    }
    let word = |offset: usize| {
        if offset.checked_add(4)? > info.RegionSize || !offset.is_multiple_of(4) {
            return None;
        }
        Some(unsafe { std::ptr::read_volatile(base.add(offset).cast::<u32>()) })
    };
    if word(0)? != u32::from_be_bytes(*b"RTSS") || word(4)? >> 16 != 2 {
        return None;
    }
    let stride = word(8)? as usize;
    let start = word(12)? as usize;
    let count = word(16)? as usize;
    if stride < 284
        || start < 20
        || count > 4096
        || start.checked_add(count.checked_mul(stride)?)? > info.RegionSize
    {
        return None;
    }
    for i in 0..count {
        let p = start + i * stride;
        if word(p)? != pid {
            continue;
        }
        let api = match word(p + 264)? & 0xffff {
            1 => "OpenGL",
            2 => "DirectDraw",
            3 => "D3D8",
            4 | 5 => "D3D9",
            6 => "D3D10",
            7 => "D3D11",
            8 | 9 => "D3D12",
            10 => "Vulkan",
            _ => "—",
        };
        let begin = word(p + 268)?;
        let end = word(p + 272)?;
        let span = end.wrapping_sub(begin);
        if begin == 0 || span == 0 || span > 60000 {
            return None;
        }
        let fps = 1000. * word(p + 276)? as f64 / span as f64;
        let ms = word(p + 280)? as f64 / 1000.;
        if word(p)? != pid || word(p + 272)? != end {
            return None;
        }
        return Some(Frame { fps, ms, api, end });
    }
    None
}
