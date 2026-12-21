#![cfg(unix)]

use gtk::{gdk, glib, prelude::*};
use rustix::{
    process::{Pid, getpriority_process},
    thread::{CpuSet, sched_getaffinity, sched_setaffinity},
};
use std::{
    cell::{Cell, RefCell},
    fs,
    os::unix::process::ExitStatusExt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    process::{Child, Command},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use zentop::{
    config::ProcessConfig,
    native,
    process_actions::ProcessActions,
    process_scan::{ProcessCache, ProcessRow},
    util::AppContext,
};

#[test]
#[ignore = "requires a display and GSETTINGS_BACKEND=memory"]
fn menu_actions_use_the_selected_child_and_isolated_preferences() {
    assert_eq!(
        std::env::var("GSETTINGS_BACKEND").as_deref(),
        Ok("memory"),
        "run the GTK color chooser with GSETTINGS_BACKEND=memory"
    );
    gtk::init().expect("GTK display");
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let settings = tempfile::tempdir().unwrap();
    let ctx = Rc::new(AppContext::new(&window));
    ctx.process_config
        .replace(ProcessConfig::in_dir(settings.path()));
    let refreshes = Rc::new(Cell::new(0));
    let actions = ProcessActions::new(ctx.clone(), {
        let refreshes = refreshes.clone();
        move || refreshes.set(refreshes.get() + 1)
    });
    let mut child = FixtureChild::spawn();
    let mut row = child.row();
    let pid = Pid::from_raw(row.pid).unwrap();
    let menu = actions.menu_for(&row).unwrap();
    assert_eq!(
        menu.children()
            .into_iter()
            .map(|widget| {
                if widget.is::<gtk::SeparatorMenuItem>() {
                    String::new()
                } else {
                    widget
                        .downcast::<gtk::MenuItem>()
                        .unwrap()
                        .label()
                        .unwrap()
                        .into()
                }
            })
            .collect::<Vec<String>>(),
        [
            "Pin to Top",
            "",
            "End Process",
            "Kill Process",
            "",
            "Stop",
            "Continue",
            "",
            "Change Priority",
            "CPU Affinity...",
            "",
            "Open File Location",
            "",
            "Highlight Color...",
            "",
            "Properties...",
        ],
    );

    row.gpu_memory.vram = Some(512 * 1024 * 1024);
    row.gpu_memory.shared = Some(64);
    let properties = actions.menu_for(&row).unwrap();
    respond(
        &item(&properties, "Properties..."),
        gtk::ResponseType::Close,
        |dialog| {
            let grid = dialog
                .content_area()
                .children()
                .into_iter()
                .find_map(|widget| widget.downcast::<gtk::ScrolledWindow>().ok())
                .unwrap()
                .child()
                .and_downcast::<gtk::Viewport>()
                .unwrap()
                .child()
                .and_downcast::<gtk::Grid>()
                .unwrap();
            let labels: Vec<_> = grid
                .children()
                .into_iter()
                .filter_map(|widget| widget.downcast::<gtk::Label>().ok())
                .map(|label| label.text().to_string())
                .collect();
            assert!(labels.iter().any(|label| label == "VRAM"));
            assert!(labels.iter().any(|label| label == "Shared GPU RAM"));
            assert!(
                labels
                    .iter()
                    .any(|label| matches!(label.as_str(), "512.0MB" | "512,0MB"))
            );
            assert!(labels.iter().any(|label| label == "64B"));
            let widgets = dialog.content_area().children();
            let controls = widgets[1].downcast_ref::<gtk::Box>().unwrap().children();
            let read = controls[2].downcast_ref::<gtk::Button>().unwrap();
            let value = controls[3].downcast_ref::<gtk::Label>().unwrap();
            assert!(value.text().is_empty());
            read.clicked();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !read.is_sensitive() && Instant::now() < deadline {
                glib::MainContext::default().iteration(false);
                thread::sleep(Duration::from_millis(1));
            }
            assert!(read.is_sensitive());
            assert!(
                value.text().starts_with("PSS  ")
                    || matches!(
                        value.text().as_str(),
                        "Permission denied" | "PSS unavailable"
                    )
            );
            assert!(
                widgets
                    .iter()
                    .filter_map(|w| w.downcast_ref::<gtk::Label>())
                    .any(|l| l.text().starts_with("RSS ") && l.text().contains("Peak"))
            );
        },
    );

    item(&menu, "Pin to Top").activate();
    assert!(ctx.process_config.borrow().is_pinned(&row.name));
    respond(
        &item(&menu, "Highlight Color..."),
        gtk::ResponseType::Ok,
        |dialog| {
            let chooser = dialog.downcast_ref::<gtk::ColorChooserDialog>().unwrap();
            chooser.set_rgba(&gdk::RGBA::parse("#224466").unwrap());
        },
    );
    assert_eq!(
        ctx.process_config.borrow().highlight_color(&row.name),
        Some("#224466")
    );
    row.pinned = true;
    let menu = actions.menu_for(&row).unwrap();
    item(&menu, "Unpin").activate();
    item(&menu, "Remove Highlight").activate();
    let config = ProcessConfig::in_dir(settings.path());
    assert!(!config.is_pinned(&row.name));
    assert_eq!(config.highlight_color(&row.name), None);
    assert_eq!(refreshes.get(), 4);

    let priority = item(&menu, "Change Priority")
        .submenu()
        .unwrap()
        .downcast::<gtk::Menu>()
        .unwrap();
    let current = getpriority_process(Some(pid)).unwrap();
    assert!(!item(&priority, &format!("Current priority: {current}")).is_sensitive());
    let target = (current + 1).min(19);
    respond(
        &item(&priority, "Custom..."),
        gtk::ResponseType::Ok,
        move |dialog| {
            let spin = dialog
                .content_area()
                .children()
                .into_iter()
                .find_map(|widget| widget.downcast::<gtk::SpinButton>().ok())
                .unwrap();
            assert_eq!(spin.value_as_int(), current);
            spin.set_value(f64::from(target));
        },
    );
    assert_eq!(getpriority_process(Some(pid)).unwrap(), target);
    assert_eq!(refreshes.get(), 5);

    let affinity = native::get_affinity(row.pid, CpuSet::MAX_CPU);
    let chosen = *affinity.last().expect("child has an allowed CPU");
    let original = sched_getaffinity(None).unwrap();
    let mut restricted = CpuSet::new();
    restricted.set(chosen);
    sched_setaffinity(None, &restricted).unwrap();
    let result = catch_unwind(AssertUnwindSafe(|| {
        respond(
            &item(&menu, "CPU Affinity..."),
            gtk::ResponseType::Ok,
            move |dialog| {
                let grid = dialog
                    .content_area()
                    .children()
                    .into_iter()
                    .find_map(|widget| widget.downcast::<gtk::Grid>().ok())
                    .unwrap();
                let mut checked = Vec::new();
                for widget in grid.children() {
                    let check = widget.downcast::<gtk::CheckButton>().unwrap();
                    let label = check.label().unwrap();
                    let cpu = label
                        .strip_prefix("CORE ")
                        .unwrap()
                        .parse::<usize>()
                        .unwrap();
                    if check.is_active() {
                        checked.push(cpu);
                    }
                    check.set_active(cpu == chosen);
                }
                checked.sort_unstable();
                assert_eq!(checked, affinity);
            },
        );
    }));
    sched_setaffinity(None, &original).unwrap();
    if let Err(error) = result {
        resume_unwind(error);
    }
    assert_eq!(native::get_affinity(row.pid, CpuSet::MAX_CPU), [chosen]);
    assert_eq!(refreshes.get(), 5);

    respond(
        &item(&menu, "Kill Process"),
        gtk::ResponseType::No,
        move |dialog| {
            let warning = dialog.downcast_ref::<gtk::MessageDialog>().unwrap();
            assert_eq!(warning.message_type(), gtk::MessageType::Warning);
            assert_eq!(
                warning.text().unwrap(),
                format!("Kill process PID {pid} with SIGKILL?")
            );
        },
    );
    assert!(child.0.try_wait().unwrap().is_none());
    item(&menu, "Stop").activate();
    wait_until(|| is_stopped(row.pid).filter(|stopped| *stopped));
    item(&menu, "Continue").activate();
    wait_until(|| is_stopped(row.pid).filter(|stopped| !*stopped));
    item(&menu, "End Process").activate();
    let status = wait_until(|| child.0.try_wait().unwrap());
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert_eq!(refreshes.get(), 8);

    let mut other_child = FixtureChild::spawn();
    let mut other_row = other_child.row();
    let other_menu = actions.menu_for(&other_row).unwrap();
    respond(
        &item(&other_menu, "Kill Process"),
        gtk::ResponseType::Yes,
        |_| {},
    );
    let status = wait_until(|| other_child.0.try_wait().unwrap());
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert_eq!(refreshes.get(), 9);
    let mut replacement = FixtureChild::spawn();
    let mut stale = replacement.row();
    stale.start_ticks -= 1;
    let stale_menu = actions.menu_for(&stale).unwrap();
    respond(
        &item(&stale_menu, "End Process"),
        gtk::ResponseType::Close,
        |dialog| {
            assert_eq!(
                dialog
                    .downcast_ref::<gtk::MessageDialog>()
                    .unwrap()
                    .message_type(),
                gtk::MessageType::Error
            );
        },
    );
    assert!(replacement.0.try_wait().unwrap().is_none());
    assert_eq!(refreshes.get(), 9);
    for invalid_pid in [0, -1] {
        other_row.pid = invalid_pid;
        assert!(actions.menu_for(&other_row).is_none());
    }
    // SAFETY: the local window is never used after destruction.
    unsafe { window.destroy() };
}

fn item(menu: &gtk::Menu, label: &str) -> gtk::MenuItem {
    menu.children()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::MenuItem>().ok())
        .find(|item| item.label().as_deref() == Some(label))
        .unwrap_or_else(|| panic!("missing menu item {label}"))
}

fn respond(
    item: &gtk::MenuItem,
    response: gtk::ResponseType,
    inspect: impl FnOnce(&gtk::Dialog) + 'static,
) {
    let outcome = Rc::new(RefCell::new(None));
    let unexpected = Rc::new(Cell::new(false));
    let source = glib::timeout_add_local(Duration::from_millis(10), {
        let outcome = outcome.clone();
        let unexpected = unexpected.clone();
        let mut inspect = Some(inspect);
        let mut responded = Vec::new();
        move || {
            for dialog in gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|window| window.downcast::<gtk::Dialog>().ok())
                .filter(WidgetExt::is_visible)
            {
                if responded.contains(&dialog.as_ptr()) {
                    continue;
                }
                responded.push(dialog.as_ptr());
                if let Some(inspect) = inspect.take() {
                    let result = catch_unwind(AssertUnwindSafe(|| inspect(&dialog)));
                    let response = if result.is_ok() {
                        response
                    } else {
                        gtk::ResponseType::Cancel
                    };
                    outcome.replace(Some(result));
                    dialog.response(response);
                } else {
                    unexpected.set(true);
                    dialog.response(gtk::ResponseType::Close);
                }
            }
            glib::ControlFlow::Continue
        }
    });
    item.activate();
    source.remove();
    let result = outcome.borrow_mut().take().expect("no dialog opened");
    if let Err(error) = result {
        resume_unwind(error);
    }
    assert!(!unexpected.get(), "an extra error dialog opened");
}

struct FixtureChild(Child);

impl FixtureChild {
    fn spawn() -> Self {
        Self(Command::new("/bin/sleep").arg("30").spawn().unwrap())
    }

    fn row(&self) -> ProcessRow {
        ProcessCache::new()
            .refresh()
            .into_iter()
            .find(|row| row.pid == self.0.id() as i32)
            .unwrap()
    }
}

impl Drop for FixtureChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn is_stopped(pid: i32) -> Option<bool> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    Some(status.contains("State:\tT "))
}

fn wait_until<T>(mut value: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if let Some(value) = value() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "child did not reach the expected state"
        );
        thread::sleep(Duration::from_millis(5));
    }
}
