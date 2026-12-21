#![cfg(unix)]

use gtk::{glib, prelude::*};
use std::{
    cell::RefCell,
    fs,
    rc::Rc,
    time::{Duration, Instant},
};
use zentop::{
    config::AppConfig, process_scan::ProcessRow, resources_data::ResourcesSampler,
    tab_processes::ProcessesTab, util::AppContext,
};

#[test]
#[ignore = "requires a GTK display"]
fn applications_refresh_system_cpu_on_hotplug() {
    gtk::disable_setlocale();
    gtk::init().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::write(
        root.join("stat"),
        "cpu 10 0 0 90\ncpu0 5 0 0 45\ncpu1 5 0 0 45\n",
    )
    .unwrap();
    fs::write(
        root.join("app_config.json"),
        r#"{"process_table":{"system_cpu":true}}"#,
    )
    .unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let ctx = Rc::new(AppContext::new(&window));
    let mut sampler = ResourcesSampler::with_roots(root, root, 2);
    sampler.sample_cpu();
    ctx.sampler.replace(sampler);
    let tab = Rc::new(ProcessesTab::with_config(
        ctx.clone(),
        AppConfig::in_dir(root),
        || {},
    ));
    window.add(tab.widget());
    window.show_all();
    let row = ProcessRow {
        pid: 1234567,
        ppid: 0,
        name: "worker".into(),
        name_key: "worker".into(),
        cpu: 80.,
        start_ticks: 1,
        user: "x".into(),
        cpuid: 0,
        mem: 1234,
        gpu_memory: Default::default(),
        read_total: 0,
        write_total: 0,
        read_rate: 0.,
        write_rate: 0.,
        priority: 0,
        status: "running",
        create_time: 0,
        started: "now".into(),
        cputime: 1.,
        pinned: false,
        highlight_color: None,
    };
    tab.apply(vec![row.clone()]);
    fs::write(root.join("stat"), "cpu 20 0 0 180\ncpu0 20 0 0 180\n").unwrap();
    let bar = tab.widget().children()[0]
        .clone()
        .downcast::<gtk::Box>()
        .unwrap();
    let apps = bar
        .children()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .find(|b| b.label().as_deref() == Some("APPS"))
        .unwrap();
    let result = Rc::new(RefCell::new(Vec::new()));
    let out = result.clone();
    let start = Instant::now();
    glib::timeout_add_local(Duration::from_millis(10), move || {
        let Some(dialog) = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Dialog>().ok())
            .find(|w| w.is_visible())
        else {
            return glib::ControlFlow::Continue;
        };
        if let Some(view) = dialog
            .content_area()
            .children()
            .into_iter()
            .find_map(|w| w.downcast::<gtk::ScrolledWindow>().ok())
            .and_then(|w| w.child())
            .and_downcast::<gtk::TreeView>()
            && let Some(model) = view.model()
            && model.iter_first().is_some()
        {
            let value = || {
                model
                    .value(&model.iter_first().unwrap(), 2)
                    .get::<String>()
                    .unwrap()
            };
            out.borrow_mut().push(value());
            ctx.sampler.borrow_mut().sample_cpu();
            tab.apply(vec![row.clone()]);
            out.borrow_mut().push(value());
        } else if start.elapsed() < Duration::from_secs(5) {
            return glib::ControlFlow::Continue;
        }
        dialog.response(gtk::ResponseType::Close);
        glib::ControlFlow::Break
    });
    apps.emit_clicked();
    assert_eq!(*result.borrow(), ["40.0%", "80.0%"]);
    // SAFETY: the test no longer uses the window or its children.
    unsafe { window.destroy() };
}
