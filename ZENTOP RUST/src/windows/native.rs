use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr};
use windows_sys::Win32::{
    Foundation::*,
    Security::*,
    System::{
        ProcessStatus::K32QueryWorkingSet,
        SystemInformation::{GetSystemInfo, SYSTEM_INFO},
        Threading::*,
    },
};

pub(crate) struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Handle {
    pub(crate) fn open(pid: i32, access: u32) -> Option<Self> {
        if pid <= 0 {
            return None;
        }
        let h = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
        (!h.is_null()).then(|| Self(h))
    }
    pub(crate) fn ticks(&self) -> Option<i64> {
        let mut times = [FILETIME::default(); 4];
        if unsafe {
            GetProcessTimes(
                self.0,
                &mut times[0],
                &mut times[1],
                &mut times[2],
                &mut times[3],
            )
        } == 0
        {
            return None;
        }
        Some(((times[0].dwHighDateTime as i64) << 32) | times[0].dwLowDateTime as i64)
    }
    pub(crate) fn verified(pid: i32, ticks: i64, access: u32) -> Option<Self> {
        let h = Self::open(pid, access)?;
        (ticks > 0 && h.ticks() == Some(ticks)).then_some(h)
    }
    pub(crate) fn mutable(pid: i32, ticks: i64, access: u32) -> Option<Self> {
        if pid <= 4 || pid as u32 == std::process::id() {
            return None;
        }
        let h = Self::verified(pid, ticks, access)?;
        let mut critical = 1;
        (unsafe { IsProcessCritical(h.0, &mut critical) } != 0 && critical == 0).then_some(h)
    }
}

pub(crate) fn user(pid: i32, ticks: i64) -> Option<String> {
    let h = Handle::verified(pid, ticks, 0)?;
    let mut raw = ptr::null_mut();
    if unsafe { OpenProcessToken(h.0, TOKEN_QUERY, &mut raw) } == 0 {
        return None;
    }
    let token = Handle(raw);
    let mut data = [0usize; 128];
    let mut len = 0;
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut len,
        )
    } == 0
    {
        return None;
    }
    // The SID points into data and remains valid through the lookup.
    let sid = unsafe { (*data.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut n, mut d, mut kind) = (256, 256, 0);
    if unsafe {
        LookupAccountSidW(
            ptr::null(),
            sid,
            name.as_mut_ptr(),
            &mut n,
            domain.as_mut_ptr(),
            &mut d,
            &mut kind,
        )
    } == 0
    {
        return None;
    }
    Some(String::from_utf16_lossy(&name[..n as usize]))
}
pub fn get_exe_path(pid: i32) -> Option<PathBuf> {
    let h = Handle::open(pid, 0)?;
    let mut buf = vec![0; 32768];
    let mut n = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut n) } == 0 {
        return None;
    }
    Some(OsString::from_wide(&buf[..n as usize]).into())
}
pub fn online_cpu_ids(_: &[usize]) -> Vec<usize> {
    (0..unsafe { GetActiveProcessorCount(0) }.min(usize::BITS) as usize).collect()
}
pub fn get_affinity(pid: i32, count: usize) -> Vec<usize> {
    let Some(h) = Handle::open(pid, PROCESS_QUERY_INFORMATION) else {
        return vec![];
    };
    let (mut mask, mut system) = (0, 0);
    if unsafe { GetProcessAffinityMask(h.0, &mut mask, &mut system) } == 0 {
        return vec![];
    }
    (0..count.min(usize::BITS as usize))
        .filter(|i| mask & (1usize << i) != 0)
        .collect()
}
pub(crate) fn set_verified_affinity(pid: i32, ticks: i64, cores: &[usize]) -> bool {
    let Some(h) = Handle::mutable(pid, ticks, PROCESS_SET_INFORMATION) else {
        return false;
    };
    let mask = cores.iter().fold(0usize, |m, i| {
        m | 1usize.checked_shl(*i as u32).unwrap_or(0)
    });
    mask != 0 && unsafe { SetProcessAffinityMask(h.0, mask) } != 0
}
pub(crate) fn handles(pid: i32, ticks: i64) -> Option<u32> {
    let h = Handle::verified(pid, ticks, 0)?;
    let mut n = 0;
    (unsafe { GetProcessHandleCount(h.0, &mut n) } != 0).then_some(n)
}
// PSAPI reports at most seven sharers for a resident page.
pub(crate) fn working_set(pid: i32, ticks: i64) -> Option<(u64, u64)> {
    let h = Handle::verified(pid, ticks, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let mut info = SYSTEM_INFO::default();
    unsafe {
        GetSystemInfo(&mut info);
    }
    let mut buf = vec![0usize; 8192];
    for _ in 0..5 {
        if unsafe {
            K32QueryWorkingSet(
                h.0,
                buf.as_mut_ptr().cast(),
                size_of_val(buf.as_slice()) as u32,
            )
        } != 0
        {
            let (mut proportional, mut shared) = (0., 0);
            for flags in buf.get(1..=buf[0])? {
                let count = if flags & 0x100 != 0 {
                    (flags >> 5) & 7
                } else {
                    1
                };
                if count > 1 {
                    shared += info.dwPageSize as u64;
                }
                proportional += info.dwPageSize as f64 / count.max(1) as f64;
            }
            return Some((proportional as u64, shared));
        }
        if unsafe { GetLastError() } != ERROR_BAD_LENGTH {
            return None;
        }
        let len = buf[0].saturating_add(1024).max(buf.len() * 2);
        if len > 16 * 1024 * 1024 {
            return None;
        }
        buf.resize(len, 0);
    }
    None
}

pub(crate) fn single_cpu(pid: i32) -> i32 {
    let Some(h) = Handle::open(pid, PROCESS_QUERY_INFORMATION) else {
        return -1;
    };
    let (mut mask, mut system) = (0usize, 0);
    if unsafe { GetProcessAffinityMask(h.0, &mut mask, &mut system) } != 0 && mask.is_power_of_two()
    {
        mask.trailing_zeros() as i32
    } else {
        -1
    }
}
