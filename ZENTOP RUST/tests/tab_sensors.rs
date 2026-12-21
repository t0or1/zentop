#![cfg(unix)]

use gtk::{gdk_pixbuf::Pixbuf, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    fs,
    path::Path,
    rc::Rc,
};
use zentop::{
    sensors_data::{SensorHub, SensorKind},
    tab_sensors::SensorsPage,
    table_text::cell_style,
    theme::Ink,
    util::AppContext,
};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn sensor_pages_preserve_grouping_readings_warnings_and_empty_state() {
    gtk::disable_setlocale();
    gtk::init().expect("GTK display");
    let fixture = tempfile::tempdir().unwrap();
    let sys = fixture.path().join("sys");
    let cpu = sys.join("class/hwmon/hwmon0");
    let battery = sys.join("class/power_supply/BAT0");
    let rapl = sys.join("class/powercap/intel-rapl:0");
    write(
        &fixture.path().join("proc/cpuinfo"),
        "model name: Example CPU\n",
    );
    for (file, value) in [
        ("name", "k10temp"),
        ("temp1_label", "Tctl"),
        ("temp1_input", "68125"),
        ("temp1_max", "72000"),
        ("temp1_crit", "90000"),
        ("temp2_label", "Tccd1"),
        ("temp2_input", "87000"),
    ] {
        write(&cpu.join(file), value);
    }
    for (file, value) in [
        ("type", "Battery"),
        ("manufacturer", "Example"),
        ("model_name", "Pack-5"),
        ("power_now", "-2500000"),
        ("status", "Discharging"),
    ] {
        write(&battery.join(file), value);
    }
    write(&rapl.join("name"), "package-0");
    write(&rapl.join("energy_uj"), "123456");

    let mut hub = SensorHub::with_roots(&sys, fixture.path());
    hub.discover();
    // The widget test exercises fixture rows independently of a host NVIDIA driver
    // and without depending on the runner's privileges to make RAPL unreadable.
    hub.power.retain(|sensor| sensor.source != "NVML");
    hub.temps.retain(|sensor| sensor.source != "NVML");
    hub.power
        .iter_mut()
        .find(|sensor| sensor.source == "RAPL")
        .unwrap()
        .locked = true;
    hub.rapl_locked = true;
    let hub = Rc::new(RefCell::new(hub));

    let reference = gtk::Window::new(gtk::WindowType::Toplevel);
    let provider = gtk::CssProvider::new();
    provider
        .load_from_data(b".zt-c-s0 { color: #112233; }")
        .unwrap();
    reference
        .style_context()
        .add_provider(&provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let ctx = Rc::new(AppContext::new(&reference));
    ctx.theme.borrow_mut().read_from(&reference.style_context());
    let power = SensorsPage::new(ctx.clone(), hub.clone(), SensorKind::Power);
    let temp = SensorsPage::new(ctx.clone(), hub.clone(), SensorKind::Temp);
    let power_window = map(&power);
    let temp_window = map(&temp);
    for page in [&power, &temp] {
        page.rebuild();
        page.refresh();
    }

    let power_view = view(&power);
    let power_model = power_view.model().unwrap();
    assert_eq!(
        columns(&power_view),
        [
            "",
            "SENSOR",
            "WHAT IT MEASURES",
            "SOURCE",
            "NOW",
            "MIN",
            "AVG",
            "PEAK"
        ]
    );
    assert_eq!(text(&power_model, "0", 2).as_deref(), Some("Example CPU"));
    assert_eq!(text(&power_model, "0:0", 4).as_deref(), Some("no access"));
    assert!(swatch(&power_model, "0:0").is_none());
    assert_eq!(
        text(&power_model, "1", 2).as_deref(),
        Some("Example Pack-5")
    );
    assert_eq!(
        text(&power_model, "1:0", 1).as_deref(),
        Some("BAT0 (discharging)")
    );
    assert_eq!(text(&power_model, "1:0", 4).as_deref(), Some("2.50 W"));
    assert_eq!(swatch(&power_model, "1:0").unwrap(), [0x11, 0x22, 0x33]);
    let note = label(&power, 4);
    assert!(note.is_visible() && note.is_selectable());
    assert!(note.text().to_ascii_lowercase().contains("rapl"));

    let temp_view = view(&temp);
    let temp_model = temp_view.model().unwrap();
    assert_eq!(
        columns(&temp_view),
        [
            "",
            "SENSOR",
            "WHAT IT MEASURES",
            "SOURCE",
            "NOW",
            "MIN",
            "PEAK",
            "HIGH",
            "CRIT"
        ]
    );
    assert!(temp_view.is_fixed_height_mode());
    assert!(!temp_view.shows_expanders());
    assert_eq!(temp_view.selection().mode(), gtk::SelectionMode::None);
    assert_eq!(text(&temp_model, "0:0", 4).as_deref(), Some("68.1°C"));
    assert_eq!(text(&temp_model, "0:0", 7).as_deref(), Some("72.0°C"));
    assert_eq!(number(&temp_model, "0:0", 10), 0);
    assert_eq!(number(&temp_model, "0:1", 10), cell_style(Ink::Hot, 700));
    assert!(swatch(&temp_model, "0:0").is_some());
    assert!(swatch(&temp_model, "0:1").is_none());
    assert_eq!(graph_count(&temp), 1);
    assert!(!label(&temp, 4).is_visible());

    let changed = Rc::new(Cell::new(0));
    temp_model.connect_row_changed({
        let changed = changed.clone();
        move |_, _, _| changed.set(changed.get() + 1)
    });
    temp.refresh();
    assert_eq!(
        changed.get(),
        0,
        "unchanged values must not invalidate table rows"
    );
    write(&cpu.join("temp1_input"), "79625");
    write(&cpu.join("temp2_input"), "unavailable");
    write(&battery.join("power_now"), "-4000000");
    write(&battery.join("status"), "Charging");
    power.refresh();
    temp.refresh();
    assert_eq!(changed.get(), 2, "one notification per updated row");
    assert_eq!(text(&temp_model, "0:0", 4).as_deref(), Some("79.6°C"));
    assert_eq!(number(&temp_model, "0:0", 10), cell_style(Ink::Hot, 700));
    assert_eq!(text(&temp_model, "0:1", 4).as_deref(), Some("-"));
    assert_eq!(text(&temp_model, "0:1", 5).as_deref(), Some("87.0°C"));
    assert_eq!(
        text(&power_model, "1:0", 1).as_deref(),
        Some("BAT0 (charging)")
    );
    assert_eq!(text(&power_model, "1:0", 6).as_deref(), Some("3.25 W"));

    // An identical instantaneous reading must still update the rolling
    // average. A changed battery note alone also needs to reach the model.
    power.refresh();
    assert_eq!(text(&power_model, "1:0", 6).as_deref(), Some("3.50 W"));
    write(&battery.join("status"), "Discharging");
    power.refresh();
    assert_eq!(
        text(&power_model, "1:0", 1).as_deref(),
        Some("BAT0 (discharging)")
    );
    temp.refresh();
    assert_eq!(changed.get(), 2, "an unavailable value stays unchanged");
    write(&cpu.join("temp2_input"), "68000");
    temp.refresh();
    assert_eq!(changed.get(), 3);
    assert_eq!(text(&temp_model, "0:1", 4).as_deref(), Some("68.0°C"));

    provider
        .load_from_data(b".zt-c-s0 { color: #ABCDEF; }")
        .unwrap();
    ctx.theme.borrow_mut().read_from(&reference.style_context());
    temp.redraw();
    assert_eq!(swatch(&temp_model, "0:0").unwrap(), [0xAB, 0xCD, 0xEF]);

    drain();
    let tooltip = glib::Object::new::<gtk::Tooltip>();
    for (path, expected) in [("0", false), ("0:0", true)] {
        temp_view.set_cursor(
            &gtk::TreePath::from_string(path),
            None::<&gtk::TreeViewColumn>,
            false,
        );
        assert_eq!(
            temp_view.emit_by_name::<bool>("query-tooltip", &[&0_i32, &0_i32, &true, &tooltip]),
            expected,
        );
    }

    hub.borrow_mut().temps.clear();
    temp.rebuild();
    temp.refresh();
    assert_eq!(temp_model.iter_n_children(None), 0);
    assert_eq!(graph_count(&temp), 0);
    assert!(label(&temp, 3).is_visible());
    assert!(
        label(&temp, 3)
            .text()
            .starts_with("No temperature sensors found.")
    );
    write(&battery.join("capacity"), "67");
    let other = sys.join("class/power_supply/BAT1");
    write(&other.join("type"), "Battery");
    write(&other.join("capacity"), "42");
    hub.borrow_mut().discover();
    power.rebuild();
    power.refresh();
    let summaries: Vec<_> = power
        .widget()
        .children()
        .iter()
        .filter_map(|w| w.downcast_ref::<gtk::Box>())
        .filter_map(|line| {
            line.children()
                .first()?
                .downcast_ref::<gtk::Label>()
                .map(|l| l.text().to_string())
        })
        .collect();
    assert!(
        summaries
            .iter()
            .any(|s| s.contains("BAT0") && s.contains("67%") && s.contains("charging"))
    );
    assert!(
        summaries
            .iter()
            .any(|s| s.contains("BAT1") && s.contains("42%"))
    );
    // SAFETY: the test never accesses these local windows after destruction.
    unsafe {
        temp_window.destroy();
        power_window.destroy();
        reference.destroy();
    }
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn drain() {
    while gtk::events_pending() {
        gtk::main_iteration();
    }
}

fn map(page: &SensorsPage) -> gtk::OffscreenWindow {
    let window = gtk::OffscreenWindow::new();
    window.set_size_request(1320, 560);
    window.add(page.widget());
    window.show_all();
    drain();
    window
}

fn view(page: &SensorsPage) -> gtk::TreeView {
    page.widget().children()[2]
        .downcast_ref::<gtk::ScrolledWindow>()
        .unwrap()
        .child()
        .unwrap()
        .downcast()
        .unwrap()
}

fn label(page: &SensorsPage, index: usize) -> gtk::Label {
    page.widget().children()[index].clone().downcast().unwrap()
}

fn graph_count(page: &SensorsPage) -> usize {
    page.widget().children()[1]
        .downcast_ref::<gtk::Box>()
        .unwrap()
        .children()
        .len()
}

fn columns(view: &gtk::TreeView) -> Vec<String> {
    view.columns()
        .iter()
        .map(|column| column.title().unwrap_or_default().to_string())
        .collect()
}

fn value(model: &gtk::TreeModel, path: &str, column: i32) -> glib::Value {
    model.value(
        &model.iter(&gtk::TreePath::from_string(path)).unwrap(),
        column,
    )
}

fn text(model: &gtk::TreeModel, path: &str, column: i32) -> Option<String> {
    value(model, path, column).get().unwrap()
}

fn number(model: &gtk::TreeModel, path: &str, column: i32) -> i32 {
    value(model, path, column).get().unwrap()
}

fn swatch(model: &gtk::TreeModel, path: &str) -> Option<[u8; 3]> {
    let chip = value(model, path, 12).get::<Option<Pixbuf>>().unwrap()?;
    Some(chip.read_pixel_bytes()[..3].try_into().unwrap())
}
