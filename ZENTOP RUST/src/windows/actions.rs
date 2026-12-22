use super::*;
use native::Handle;
use windows_sys::Win32::{Foundation::HWND, System::Threading::*, UI::WindowsAndMessaging::*};
#[derive(Clone, Copy)]
pub(super) struct Pid(i32);
impl Pid {
    pub(super) fn from_raw(pid: i32) -> Option<Self> {
        (pid > 0).then_some(Self(pid))
    }
    pub(super) fn as_raw_pid(self) -> i32 {
        self.0
    }
}
impl std::fmt::Display for Pid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
#[expect(
    clippy::upper_case_acronyms,
    reason = "shared actions use rustix signal names on both platforms"
)]
pub(super) enum Signal {
    TERM,
    KILL,
    STOP,
    CONT,
}
pub(super) fn details(target: Target) -> (String, Option<std::path::PathBuf>, String) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let raw = target.pid.0;
    let pid = sysinfo::Pid::from_u32(raw as u32);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::Always)
            .with_cwd(UpdateKind::Always),
    );
    let p = system.process(pid);
    let command = p
        .map(|p| {
            p.cmd()
                .join(std::ffi::OsStr::new(" "))
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default();
    let handles =
        native::handles(raw, target.start_ticks).map_or_else(|| "—".into(), |n| n.to_string());
    (
        command,
        p.and_then(|p| p.cwd()).map(Path::to_owned),
        handles,
    )
}
struct Close {
    pid: u32,
    sent: bool,
}
unsafe extern "system" fn request_close(hwnd: HWND, data: isize) -> i32 {
    // EnumWindows calls back synchronously while the verified process handle is held.
    unsafe {
        let state = &mut *(data as *mut Close);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == state.pid && IsWindowVisible(hwnd) != 0 {
            state.sent |= PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0;
        }
    }
    1
}
impl ProcessActions {
    pub(super) fn signal(&self, target: Target, signal: Signal) {
        let pid = target.pid.0;
        let access = match signal {
            Signal::TERM => 0,
            Signal::KILL => PROCESS_TERMINATE,
            _ => PROCESS_SUSPEND_RESUME,
        };
        let Some(h) = Handle::mutable(pid, target.start_ticks, access) else {
            self.ctx
                .show_error("Process exited, protected or access denied.");
            return;
        };
        let ok = unsafe {
            match signal {
                Signal::TERM => {
                    let mut state = Close {
                        pid: pid as u32,
                        sent: false,
                    };
                    EnumWindows(Some(request_close), std::ptr::addr_of_mut!(state) as isize);
                    if !state.sent {
                        self.ctx
                            .show_error("No accessible window accepted the close request.");
                    }
                    return;
                }
                Signal::KILL => TerminateProcess(h.0, 1) != 0,
                Signal::STOP => ntapi::ntpsapi::NtSuspendProcess(h.0.cast()) >= 0,
                Signal::CONT => ntapi::ntpsapi::NtResumeProcess(h.0.cast()) >= 0,
            }
        };
        if !ok {
            self.ctx.show_error("Windows declined the process action.");
        }
    }
    pub(super) fn priority_item(&self, target: Target) -> gtk::MenuItem {
        let item = gtk::MenuItem::with_label("Change Priority");
        let submenu = gtk::Menu::new();
        let current = Handle::verified(target.pid.0, target.start_ticks, 0)
            .map(|h| unsafe { GetPriorityClass(h.0) });
        for (name, class) in [
            ("High", HIGH_PRIORITY_CLASS),
            ("Above normal", ABOVE_NORMAL_PRIORITY_CLASS),
            ("Normal", NORMAL_PRIORITY_CLASS),
            ("Below normal", BELOW_NORMAL_PRIORITY_CLASS),
            ("Idle", IDLE_PRIORITY_CLASS),
        ] {
            let label = if current == Some(class) {
                format!("✓ {name}")
            } else {
                name.into()
            };
            self.add_item(&submenu, &label, move |this| {
                if !Handle::mutable(target.pid.0, target.start_ticks, PROCESS_SET_INFORMATION)
                    .is_some_and(|h| unsafe { SetPriorityClass(h.0, class) != 0 })
                {
                    this.ctx.show_error("Cannot set priority for this process.");
                }
            });
        }
        item.set_submenu(Some(&submenu));
        item
    }
}
