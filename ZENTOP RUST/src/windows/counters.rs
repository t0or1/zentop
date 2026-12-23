use std::ptr;
use windows_sys::Win32::System::Performance::*;
// A query owns every counter. A missing object must not hide unrelated readings.
pub(crate) struct Query {
    handle: PDH_HQUERY,
    counters: Vec<PDH_HCOUNTER>,
}
impl Drop for Query {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                PdhCloseQuery(self.handle);
            }
        }
    }
}
impl Query {
    pub fn new(paths: &[&str]) -> Self {
        let mut handle = ptr::null_mut();
        let mut counters = vec![ptr::null_mut(); paths.len()];
        unsafe {
            if PdhOpenQueryW(ptr::null(), 0, &mut handle) == 0 {
                for (slot, path) in counters.iter_mut().zip(paths) {
                    let text: Vec<_> = path.encode_utf16().chain([0]).collect();
                    if PdhAddEnglishCounterW(handle, text.as_ptr(), 0, slot) != 0 {
                        *slot = ptr::null_mut();
                    }
                }
                PdhCollectQueryData(handle);
            }
        }
        Self { handle, counters }
    }
    pub fn collect(&mut self) -> bool {
        !self.handle.is_null() && unsafe { PdhCollectQueryData(self.handle) } == 0
    }
    pub fn single(&self, i: usize) -> Option<f64> {
        let h = self.counters[i];
        let mut v = PDH_FMT_COUNTERVALUE::default();
        if h.is_null()
            || unsafe { PdhGetFormattedCounterValue(h, PDH_FMT_DOUBLE, ptr::null_mut(), &mut v) }
                != 0
            || v.CStatus > 1
        {
            return None;
        }
        Some(unsafe { v.Anonymous.doubleValue })
    }
    pub fn values(&self, i: usize, visit: impl FnMut(&str, f64)) {
        self.formatted(i, PDH_FMT_DOUBLE, visit);
    }
    pub fn performance(&self, mut visit: impl FnMut(usize, f64)) {
        const PDH_FMT_NOCAP100: u32 = 0x8000;
        self.formatted(0, PDH_FMT_DOUBLE | PDH_FMT_NOCAP100, |key, pct| {
            if let Some(index) = key.strip_prefix("0,").and_then(|n| n.parse().ok()) {
                visit(index, pct);
            }
        });
    }
    fn formatted(&self, i: usize, format: u32, mut visit: impl FnMut(&str, f64)) {
        self.formatted_wide(i, format, |name, v| {
            visit(&String::from_utf16_lossy(name), v)
        });
    }
    pub fn wide_values(&self, i: usize, visit: impl FnMut(&[u16], f64)) {
        self.formatted_wide(i, PDH_FMT_DOUBLE, visit);
    }
    fn formatted_wide(&self, i: usize, format: u32, mut visit: impl FnMut(&[u16], f64)) {
        let h = self.counters[i];
        if h.is_null() {
            return;
        }
        for _ in 0..3 {
            let (mut n, mut count) = (0u32, 0u32);
            if unsafe {
                PdhGetFormattedCounterArrayW(h, format, &mut n, &mut count, ptr::null_mut())
            } != PDH_MORE_DATA
                || n > 64 * 1024 * 1024
            {
                return;
            }
            let mut data = vec![0u64; (n as usize).div_ceil(8)];
            let bytes = size_of_val(data.as_slice());
            let items = data.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let status =
                unsafe { PdhGetFormattedCounterArrayW(h, format, &mut n, &mut count, items) };
            if status == PDH_MORE_DATA {
                continue;
            }
            if status != 0 || count as usize > bytes / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() {
                return;
            }
            // Names and formatted values share this aligned allocation.
            for item in unsafe { std::slice::from_raw_parts(items, count as usize) } {
                if item.FmtValue.CStatus > 1 {
                    continue;
                }
                let Some(pos) = (item.szName as usize).checked_sub(items as usize) else {
                    continue;
                };
                if pos >= bytes || pos % 2 != 0 {
                    continue;
                }
                let name = unsafe { std::slice::from_raw_parts(item.szName, (bytes - pos) / 2) };
                if let Some(end) = name.iter().position(|&v| v == 0) {
                    let v = unsafe { item.FmtValue.Anonymous.doubleValue };
                    if v.is_finite() {
                        visit(&name[..end], v);
                    }
                }
            }
            return;
        }
    }
}
