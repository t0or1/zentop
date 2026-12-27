mod inspector;
use crate::{
    native,
    process_scan::{ProcessRow, start_ticks},
    util::{AppContext, fmt, ui},
};
use gtk::{gdk, gio, glib, prelude::*};
use inspector::Inspector;
#[cfg(windows)]
#[path = "windows/actions.rs"]
mod actions;
#[cfg(windows)]
use actions::{Pid, Signal};
#[cfg(unix)]
use rustix::{
    fd::OwnedFd,
    io::Errno,
    process::{
        Pid, PidfdFlags, Signal, getpriority_process, pidfd_open, pidfd_send_signal,
        setpriority_process,
    },
    thread::CpuSet,
};
use std::cell::RefCell;
#[cfg(unix)]
use std::{ffi::OsStr, fs};
use std::{path::Path, rc::Rc};

#[derive(Clone, Copy)]
struct Target {
    pid: Pid,
    start_ticks: i64,
}

impl Target {
    fn matches(self) -> bool {
        start_ticks(self.pid.as_raw_pid()) == Some(self.start_ticks)
    }
}

#[derive(Clone)]
pub struct ProcessActions {
    ctx: Rc<AppContext>,
    changed: Rc<dyn Fn()>,
    inspector: Rc<RefCell<Option<Inspector>>>,
}

impl ProcessActions {
    pub fn new(ctx: Rc<AppContext>, changed: impl Fn() + 'static) -> Self {
        Self {
            ctx,
            changed: Rc::new(changed),
            inspector: Rc::default(),
        }
    }

    pub fn popup(&self, row: &ProcessRow, event: &gdk::EventButton) {
        let Some(window) = self.ctx.window() else {
            return;
        };
        let Some(menu) = self.menu_for(row) else {
            return;
        };
        // GTK keeps the menu attached while the pointer popup is active.
        menu.set_attach_widget(Some(&window));
        menu.connect_unmap(|menu| {
            let menu = menu.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(menu) = menu.upgrade()
                    && !menu.is_mapped()
                    && menu.attach_widget().is_some()
                {
                    menu.detach();
                }
            });
        });
        menu.popup_at_pointer(Some(event));
        if !menu.is_mapped() && menu.attach_widget().is_some() {
            menu.detach();
        }
    }

    pub fn menu_for(&self, row: &ProcessRow) -> Option<gtk::Menu> {
        if row.pid <= 0 {
            return None;
        }
        let pid = Pid::from_raw(row.pid)?;
        let target = Target {
            pid,
            start_ticks: row.start_ticks,
        };
        let menu = gtk::Menu::new();
        let pin_label = if row.pinned { "Unpin" } else { "Pin to Top" };
        let name = row.name.clone();
        self.add_item(&menu, pin_label, move |this| {
            this.edit_preference(|config| config.toggle_pin(&name));
        });
        menu.append(&gtk::SeparatorMenuItem::new());
        self.add_item(&menu, "End Process", move |this| {
            this.signal(target, Signal::TERM)
        });
        self.add_item(&menu, "Kill Process", move |this| this.confirm_kill(target));
        menu.append(&gtk::SeparatorMenuItem::new());
        self.add_item(&menu, "Stop", move |this| this.signal(target, Signal::STOP));
        self.add_item(&menu, "Continue", move |this| {
            this.signal(target, Signal::CONT)
        });
        menu.append(&gtk::SeparatorMenuItem::new());
        menu.append(&self.priority_item(target));
        self.add_item(&menu, "CPU Affinity...", move |this| {
            this.affinity_dialog(target)
        });
        menu.append(&gtk::SeparatorMenuItem::new());
        self.add_item(&menu, "Open File Location", move |this| {
            this.open_location(target)
        });
        menu.append(&gtk::SeparatorMenuItem::new());
        let name = row.name.clone();
        self.add_item(&menu, "Highlight Color...", move |this| {
            this.highlight_dialog(&name)
        });
        if self
            .ctx
            .process_config
            .borrow()
            .highlight_color(&row.name)
            .is_some()
        {
            let name = row.name.clone();
            self.add_item(&menu, "Remove Highlight", move |this| {
                this.edit_preference(|config| config.remove_highlight(&name));
            });
        }
        menu.append(&gtk::SeparatorMenuItem::new());
        let row = row.clone();
        self.add_item(&menu, "Properties...", move |this| {
            this.properties_dialog(target, &row)
        });
        menu.show_all();
        Some(menu)
    }

    fn add_item(&self, menu: &gtk::Menu, label: &str, action: impl Fn(&Self) + 'static) {
        let item = gtk::MenuItem::with_label(label);
        let actions = self.clone();
        item.connect_activate(move |_| action(&actions));
        menu.append(&item);
    }

    fn check_target(&self, target: Target) -> bool {
        if target.matches() {
            return true;
        }
        self.ctx
            .show_error("The selected process is no longer available.");
        false
    }

    #[cfg(unix)]
    fn signal_fd(&self, target: Target) -> Option<OwnedFd> {
        // Open before checking /proc so an exit and reuse between the
        // identity check and the signal cannot redirect the signal.
        match pidfd_open(target.pid, PidfdFlags::empty()) {
            Ok(fd) if self.check_target(target) => Some(fd),
            Ok(_) => None,
            Err(Errno::NOSYS) => {
                self.ctx
                    .show_error("This kernel does not support safe process signaling (pidfd).");
                None
            }
            Err(error) => {
                self.signal_error(error);
                None
            }
        }
    }

    #[cfg(unix)]
    fn signal(&self, target: Target, signal: Signal) {
        if let Some(fd) = self.signal_fd(target) {
            self.send_signal(&fd, signal);
        }
    }

    #[cfg(unix)]
    fn send_signal(&self, fd: &OwnedFd, signal: Signal) {
        match pidfd_send_signal(fd, signal) {
            Ok(()) => (self.changed)(),
            Err(error) => self.signal_error(error),
        }
    }

    #[cfg(unix)]
    fn signal_error(&self, error: Errno) {
        match error {
            Errno::SRCH => self.ctx.show_error("The process does not exist."),
            Errno::PERM => self
                .ctx
                .show_error("Permission denied for that action on that process."),
            _ => self.ctx.show_error("Could not signal that process."),
        }
    }

    fn confirm_kill(&self, target: Target) {
        #[cfg(unix)]
        let Some(fd) = self.signal_fd(target) else {
            return;
        };
        let pid = target.pid;
        let parent = self.ctx.window();
        let dialog = gtk::MessageDialog::new(
            parent.as_ref(),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Warning,
            gtk::ButtonsType::YesNo,
            #[cfg(unix)]
            &format!("Kill process PID {pid} with SIGKILL?"),
            #[cfg(windows)]
            &format!("Force termination of PID {pid}? Unsaved changes will be lost."),
        );
        let response = dialog.run();
        // SAFETY: the dialog is no longer used after destruction.
        unsafe { dialog.destroy() };
        if response == gtk::ResponseType::Yes {
            #[cfg(unix)]
            self.send_signal(&fd, Signal::KILL);
            #[cfg(windows)]
            self.signal(target, Signal::KILL);
        }
    }

    #[cfg(unix)]
    fn priority_item(&self, target: Target) -> gtk::MenuItem {
        let current = getpriority_process(Some(target.pid)).unwrap_or(-1);
        let item = gtk::MenuItem::with_label("Change Priority");
        let submenu = gtk::Menu::new();
        let now = gtk::MenuItem::with_label(&format!("Current priority: {current}"));
        now.set_sensitive(false);
        submenu.append(&now);
        submenu.append(&gtk::SeparatorMenuItem::new());

        let mut group = None;
        for (label, value) in [
            ("Very High (-20)", -20),
            ("High (-10)", -10),
            ("Normal (0)", 0),
            ("Low (10)", 10),
            ("Very Low (19)", 19),
        ] {
            let radio = group.as_ref().map_or_else(
                || gtk::RadioMenuItem::with_label(label),
                |other| gtk::RadioMenuItem::with_label_from_widget(other, Some(label)),
            );
            radio.set_active(value == current);
            let actions = self.clone();
            radio.connect_toggled(move |radio| {
                if radio.is_active() && value != current {
                    actions.set_priority(target, value);
                }
            });
            submenu.append(&radio);
            group = Some(radio);
        }
        submenu.append(&gtk::SeparatorMenuItem::new());
        self.add_item(&submenu, "Custom...", move |this| {
            this.custom_priority(target, current)
        });
        item.set_submenu(Some(&submenu));
        item
    }

    #[cfg(unix)]
    fn set_priority(&self, target: Target, value: i32) {
        // Linux accepts a numeric PID for priority and affinity. Recheck
        // immediately before the call, including after modal dialogs.
        if !self.check_target(target) {
            return;
        }
        match setpriority_process(Some(target.pid), value) {
            Ok(()) => (self.changed)(),
            Err(Errno::SRCH) => self.ctx.show_error("The process does not exist."),
            Err(_) => self
                .ctx
                .show_error("Permission denied. Raising priority (a lower nice value) needs root."),
        }
    }

    #[cfg(unix)]
    fn custom_priority(&self, target: Target, current: i32) {
        let parent = self.ctx.window();
        let dialog = gtk::Dialog::with_buttons(
            Some("Custom priority"),
            parent.as_ref(),
            gtk::DialogFlags::MODAL,
            &[
                ("Cancel", gtk::ResponseType::Cancel),
                ("Apply", gtk::ResponseType::Ok),
            ],
        );
        let content = dialog.content_area();
        content.set_border_width(12);
        content.set_spacing(6);
        content.add(&gtk::Label::new(Some(&format!(
            "Nice value (-20 to 19). Current: {current}"
        ))));
        let adjustment = gtk::Adjustment::new(f64::from(current), -20.0, 19.0, 1.0, 1.0, 0.0);
        let spin = gtk::SpinButton::new(Some(&adjustment), 1.0, 0);
        content.add(&spin);
        dialog.show_all();
        if dialog.run() == gtk::ResponseType::Ok {
            self.set_priority(target, spin.value_as_int());
        }
        // SAFETY: the dialog and its children are no longer used.
        unsafe { dialog.destroy() };
    }

    fn apply_affinity(&self, target: Target, cores: &[usize]) -> bool {
        #[cfg(unix)]
        {
            native::set_affinity(target.pid.as_raw_pid(), cores)
        }
        #[cfg(windows)]
        {
            native::set_verified_affinity(target.pid.as_raw_pid(), target.start_ticks, cores)
        }
    }
    fn affinity_dialog(&self, target: Target) {
        if !self.check_target(target) {
            return;
        }
        let pid = target.pid;
        let raw = pid.as_raw_pid();
        let allowed = native::get_affinity(raw, cpu_limit());
        let cores = native::online_cpu_ids(&allowed);
        let parent = self.ctx.window();
        let dialog = gtk::Dialog::with_buttons(
            Some(&format!("CPU Affinity - PID {pid}")),
            parent.as_ref(),
            gtk::DialogFlags::MODAL,
            &[
                ("Cancel", gtk::ResponseType::Cancel),
                ("Apply", gtk::ResponseType::Ok),
            ],
        );
        let content = dialog.content_area();
        content.set_border_width(12);
        content.set_spacing(8);
        content.add(&gtk::Label::new(Some("Allowed cores:")));
        let grid = gtk::Grid::new();
        grid.set_row_spacing(4);
        grid.set_column_spacing(12);
        let checks = Rc::new(
            cores
                .into_iter()
                .enumerate()
                .map(|(i, cpu)| {
                    let check = gtk::CheckButton::with_label(&format!("CORE {cpu}"));
                    check.set_active(allowed.binary_search(&cpu).is_ok());
                    grid.attach(&check, (i % 4) as i32, (i / 4) as i32, 1, 1);
                    (cpu, check)
                })
                .collect::<Vec<_>>(),
        );
        content.add(&grid);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        for (label, active) in [("All", true), ("None", false)] {
            let button = gtk::Button::with_label(label);
            let checks = checks.clone();
            button.connect_clicked(move |_| {
                for (_, check) in checks.iter() {
                    check.set_active(active);
                }
            });
            buttons.pack_start(&button, false, false, 0);
        }
        content.add(&buttons);
        dialog.show_all();
        if dialog.run() == gtk::ResponseType::Ok {
            let chosen: Vec<_> = checks
                .iter()
                .filter_map(|(cpu, check)| check.is_active().then_some(*cpu))
                .collect();
            if chosen.is_empty() {
                self.ctx.show_error("Leave at least one core selected.");
            } else if self.check_target(target) && !self.apply_affinity(target, &chosen) {
                self.ctx.show_error("Permission denied.");
            }
        }
        // SAFETY: the dialog and its children are no longer used.
        unsafe { dialog.destroy() };
    }

    fn open_location(&self, target: Target) {
        if !self.check_target(target) {
            return;
        }
        let Some(exe) = native::get_exe_path(target.pid.as_raw_pid()) else {
            self.ctx.show_error("Could not obtain the executable path (permission denied, or it's a kernel thread).");
            return;
        };
        let directory = exe
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        #[cfg(windows)]
        if gio::AppInfo::launch_default_for_uri(
            &gio::File::for_path(directory).uri(),
            None::<&gio::AppLaunchContext>,
        )
        .is_err()
        {
            self.ctx.show_error("Unable to open this folder.");
        }
        #[cfg(unix)]
        if gio::Subprocess::newv(
            &[OsStr::new("xdg-open"), directory.as_os_str()],
            gio::SubprocessFlags::NONE,
        )
        .is_err()
        {
            self.ctx.show_error(
                "Could not launch 'xdg-open'. Check that the xdg-utils package is installed.",
            );
        }
    }

    fn edit_preference(
        &self,
        edit: impl FnOnce(&mut crate::config::ProcessConfig) -> std::io::Result<()>,
    ) {
        // Release the mutable borrow before refreshing or entering a modal GTK loop.
        let result = edit(&mut self.ctx.process_config.borrow_mut());
        match result {
            Ok(()) => (self.changed)(),
            Err(error) => self
                .ctx
                .show_error(&format!("Could not save process preferences.\n\n{error}")),
        }
    }

    fn highlight_dialog(&self, name: &str) {
        let parent = self.ctx.window();
        let dialog =
            gtk::ColorChooserDialog::new(Some(&format!("Color for \"{name}\"")), parent.as_ref());
        if let Some(color) = self
            .ctx
            .process_config
            .borrow()
            .highlight_color(name)
            .and_then(|hex| gdk::RGBA::parse(hex).ok())
        {
            dialog.set_rgba(&color);
        }
        if dialog.run() == gtk::ResponseType::Ok {
            let color = dialog.rgba();
            let hex = format!(
                "#{:02X}{:02X}{:02X}",
                (color.red() * 255.0).round() as u8,
                (color.green() * 255.0).round() as u8,
                (color.blue() * 255.0).round() as u8
            );
            dialog.hide();
            self.edit_preference(|config| config.set_highlight(name, &hex));
        }
        // SAFETY: the dialog is no longer used after destruction.
        unsafe { dialog.destroy() };
    }

    pub(crate) fn observe(&self, rows: &[ProcessRow]) {
        if let Some(i) = self.inspector.borrow_mut().as_mut() {
            i.update(rows);
        }
    }

    fn properties_dialog(&self, target: Target, row: &ProcessRow) {
        if !self.check_target(target) {
            return;
        }
        let pid = row.pid;
        #[cfg(windows)]
        let (command, cwd, open_files) = actions::details(target);
        #[cfg(unix)]
        let (command, cwd, open_files) = {
            let proc_dir = format!("/proc/{pid}");
            let mut command = fs::read(format!("{proc_dir}/cmdline")).unwrap_or_default();
            for byte in &mut command {
                if *byte == 0 {
                    *byte = b' ';
                }
            }
            let command = String::from_utf8_lossy(&command);
            let command = command.trim();
            let cwd = fs::read_link(format!("{proc_dir}/cwd")).ok();
            let open_files = fs::read_dir(format!("{proc_dir}/fd")).map_or_else(
                |_| "N/A".into(),
                |entries| entries.filter_map(Result::ok).count().to_string(),
            );
            (command.to_owned(), cwd, open_files)
        };
        let cores = native::get_affinity(pid, cpu_limit())
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let executable = native::get_exe_path(pid);
        if !self.check_target(target) {
            return;
        }
        let fields = [
            ("PID", pid.to_string()),
            ("Name", row.name.to_string()),
            ("Status", row.status.into()),
            ("User", row.user.to_string()),
            ("Executable", path_text(executable.as_deref())),
            ("Directory", path_text(cwd.as_deref())),
            (
                "Command",
                if command.is_empty() {
                    "-".into()
                } else {
                    command
                },
            ),
            ("Started", row.started.to_string()),
            ("VRAM", fmt::optional_bytes(row.gpu_memory.vram)),
            ("Shared GPU RAM", fmt::optional_bytes(row.gpu_memory.shared)),
            (
                "CPU Affinity",
                if cores.is_empty() { "-".into() } else { cores },
            ),
            (
                if cfg!(windows) {
                    "Handles"
                } else {
                    "Open files"
                },
                open_files,
            ),
        ];
        let parent = self.ctx.window();
        let dialog = gtk::Dialog::with_buttons(
            Some(&format!("Properties - PID {pid}")),
            parent.as_ref(),
            gtk::DialogFlags::MODAL,
            &[("Close", gtk::ResponseType::Close)],
        );
        dialog.set_default_size(560, 590);
        let content = dialog.content_area();
        content.set_border_width(16);
        let grid = gtk::Grid::new();
        grid.set_row_spacing(6);
        grid.set_column_spacing(16);
        for (row, (key, value)) in fields.iter().enumerate() {
            let key = ui::label(key, "props-key", 0.0);
            let value = ui::label(value, "props-value", 0.0);
            value.set_wrap(true);
            value.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            value.set_max_width_chars(42);
            value.set_selectable(true);
            grid.attach(&key, 0, row as i32, 1, 1);
            grid.attach(&value, 1, row as i32, 1, 1);
        }
        content.set_spacing(7);
        let details = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        details.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        details.set_min_content_height(120);
        details.add(&grid);
        content.pack_start(&details, true, true, 0);
        let mut inspector = Inspector::new(&self.ctx, target, &content, executable.as_deref());
        inspector.update(std::slice::from_ref(row));
        self.inspector.replace(Some(inspector));
        dialog.show_all();
        dialog.run();
        self.inspector.take();
        // SAFETY: the dialog and its children are no longer used.
        unsafe { dialog.destroy() };
    }
}

fn path_text(path: Option<&Path>) -> String {
    path.map_or_else(|| "-".into(), |path| path.to_string_lossy().into_owned())
}

fn cpu_limit() -> usize {
    #[cfg(unix)]
    {
        CpuSet::MAX_CPU
    }
    #[cfg(windows)]
    {
        usize::BITS as usize
    }
}
