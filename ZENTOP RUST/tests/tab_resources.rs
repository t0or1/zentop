#![cfg(unix)]

use gtk::prelude::*;
use std::{fs, rc::Rc};
use zentop::{
    hw_info::HwInfo, resources_data::ResourcesSampler, tab_resources::ResourcesTab,
    util::AppContext,
};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn resources_lazily_loads_sensors_and_keeps_general_readings_current() {
    gtk::disable_setlocale();
    gtk::init().expect("GTK display");
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let proc_root = root.join("proc");
    let sys_root = root.join("sys");
    let freq = sys_root.join("devices/system/cpu/cpu0/cpufreq");
    fs::create_dir_all(proc_root.join("net")).unwrap();
    fs::create_dir_all(&freq).unwrap();
    fs::write(sys_root.join("devices/system/cpu/present"), "0,2\n").unwrap();
    fs::write(proc_root.join("cpuinfo"), "model name: Example CPU\n").unwrap();
    fs::write(freq.join("scaling_cur_freq"), "2100000\n").unwrap();
    fs::write(
        proc_root.join("stat"),
        "cpu  10 0 0 90 0 0 0 0\ncpu0 10 0 0 90 0 0 0 0\n",
    )
    .unwrap();
    fs::write(proc_root.join("meminfo"), "MemTotal: 1024 kB\nMemFree: 256 kB\nMemAvailable: 256 kB\nSwapTotal: 1024 kB\nSwapFree: 512 kB\n").unwrap();
    fs::write(proc_root.join("net/dev"), "").unwrap();
    fs::create_dir_all(proc_root.join("pressure")).unwrap();
    let pressure = proc_root.join("pressure/io");
    fs::write(&pressure, "some avg10=3.25 avg60=10\nfull avg10=0\n").unwrap();
    let mut sampler = ResourcesSampler::with_roots(&proc_root, &sys_root, 1);
    sampler.sample_cpu();
    sampler.sample_network();
    sampler.sample_memory();

    let window = gtk::OffscreenWindow::new();
    window.set_default_size(1320, 860);
    window.set_size_request(1320, 860);
    let ctx = Rc::new(AppContext::new(&window));
    ctx.sampler.replace(sampler);
    let top = gtk::Stack::new();
    ctx.add_stack(&top);
    let tab = ResourcesTab::with_hardware(ctx.clone(), HwInfo::with_roots(&sys_root, root));
    window.add(tab.widget());
    window.show_all();
    let root_widgets = tab.widget().children();
    let switcher = root_widgets[0]
        .downcast_ref::<gtk::StackSwitcher>()
        .unwrap();
    assert!(switcher.children()[0].can_focus());
    window.set_focus_visible(true);
    assert!(switcher.style_context().has_class("zt-keyboard"));
    window.set_focus_visible(false);
    assert!(!switcher.style_context().has_class("zt-keyboard"));
    let stack = root_widgets[1].downcast_ref::<gtk::Stack>().unwrap();
    let child = |name| stack.child_by_name(name).unwrap();
    let general = child("general").downcast::<gtk::ScrolledWindow>().unwrap();
    let viewport = general
        .child()
        .unwrap()
        .downcast::<gtk::Viewport>()
        .unwrap();
    let content = viewport
        .child()
        .unwrap()
        .downcast::<gtk::Box>()
        .unwrap()
        .children();
    let power = child("power").downcast::<gtk::Box>().unwrap();
    let temps = child("temps").downcast::<gtk::Box>().unwrap();
    assert!(power.children().is_empty() && temps.children().is_empty());

    fs::write(
        proc_root.join("stat"),
        "cpu  30 0 0 170 0 0 0 0\ncpu0 30 0 0 170 0 0 0 0\n",
    )
    .unwrap();
    assert!(tab.refresh());
    assert_eq!(row_text(&content[0]), ["CPU", "Example CPU", "20%"]);
    assert_eq!(
        row_text(&content[3]),
        ["MEMORY", "", "768.0KB / 1.0MB  ·  75%"]
    );
    assert_eq!(
        row_text(&content[5]),
        ["SWAP", "", "512.0KB / 1.0MB  ·  50%"]
    );
    let grid = content[2].downcast_ref::<gtk::Grid>().unwrap();
    let clock = grid
        .child_at(1, 0)
        .unwrap()
        .downcast::<gtk::Label>()
        .unwrap();
    assert_eq!(clock.label(), "2.10 GHz");
    assert!(clock.is_visible());
    assert_eq!(
        grid.child_at(4, 0)
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .label(),
        "CORE 2"
    );
    let sparse_value = grid
        .child_at(7, 0)
        .unwrap()
        .downcast::<gtk::Label>()
        .unwrap();
    assert_eq!(sparse_value.label(), "-");

    let sparse_freq = sys_root.join("devices/system/cpu/cpu2/cpufreq");
    fs::create_dir_all(&sparse_freq).unwrap();
    fs::write(sparse_freq.join("scaling_cur_freq"), "2800000\n").unwrap();
    fs::write(
        proc_root.join("stat"),
        "cpu 40 0 0 260 0 0 0 0\ncpu0 30 0 0 170 0 0 0 0\ncpu2 10 0 0 90 0 0 0 0\n",
    )
    .unwrap();
    assert!(tab.refresh());
    fs::write(
        proc_root.join("stat"),
        "cpu 60 0 0 260 0 0 0 0\ncpu0 30 0 0 170 0 0 0 0\ncpu2 30 0 0 90 0 0 0 0\n",
    )
    .unwrap();
    assert!(tab.refresh());
    assert_eq!(sparse_value.label(), "100%");
    assert_eq!(
        grid.child_at(5, 0)
            .unwrap()
            .downcast::<gtk::Label>()
            .unwrap()
            .label(),
        "2.80 GHz"
    );

    let expander = content
        .last()
        .unwrap()
        .downcast_ref::<gtk::Expander>()
        .unwrap();
    let fields = expander
        .child()
        .unwrap()
        .downcast::<gtk::Box>()
        .unwrap()
        .children();
    assert_eq!(row_text(&fields[1]), ["I/O", "—"]);
    expander.set_expanded(true);
    tab.refresh();
    assert_eq!(row_text(&fields[1]), ["I/O", "3.25%"]);
    fs::write(&pressure, "some avg10=1.05 avg60=10\n").unwrap();
    stack.set_visible_child_name("power");
    assert_eq!(power.children().len(), 1);
    assert!(temps.children().is_empty());
    fs::write(freq.join("scaling_cur_freq"), "3100000\n").unwrap();
    fs::write(proc_root.join("meminfo"), "MemTotal: 1024 kB\nMemFree: 512 kB\nMemAvailable: 512 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n").unwrap();
    assert!(tab.refresh());
    assert_eq!(ctx.sampler.borrow().mem.percent, 50.0);
    assert_eq!(ctx.sampler.borrow().core_mhz[0], 2100.0);
    assert_eq!(row_text(&content[3])[2], "768.0KB / 1.0MB  ·  75%");
    assert_eq!(row_text(&fields[1]), ["I/O", "3.25%"]);
    stack.set_visible_child_name("temps");
    assert_eq!(temps.children().len(), 1);
    stack.set_visible_child_name("general");
    assert_eq!(row_text(&fields[1]), ["I/O", "1.05%"]);
    assert_eq!(clock.label(), "3.10 GHz");
    assert_eq!(row_text(&content[3])[2], "512.0KB / 1.0MB  ·  50%");
    assert_eq!(row_text(&content[5])[2], "No swap");
    fs::write(proc_root.join("meminfo"), "").unwrap();
    tab.refresh();
    assert_eq!(row_text(&content[3])[2], "-");
    assert_eq!(row_text(&content[5])[2], "-");
    fs::write(
        proc_root.join("meminfo"),
        "MemTotal: 1024 kB\nMemFree: 256 kB\n",
    )
    .unwrap();
    tab.refresh();
    assert_eq!(row_text(&content[3])[2], "768.0KB / 1.0MB  ·  75%");
    assert_eq!(row_text(&content[5])[2], "No swap");
    ctx.theme.borrow_mut().upgraded = true;
    ctx.apply_motion_all();
    assert_eq!(
        stack.transition_type(),
        gtk::StackTransitionType::SlideLeftRight
    );
    assert_eq!(stack.transition_duration(), 220);
    // SAFETY: the local offscreen window and its children are not used again.
    unsafe { window.destroy() };
}

fn row_text(row: &gtk::Widget) -> Vec<String> {
    row.downcast_ref::<gtk::Box>()
        .unwrap()
        .children()
        .into_iter()
        .map(|label| label.downcast::<gtk::Label>().unwrap().label().into())
        .collect()
}
