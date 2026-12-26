use gtk::{
    gdk,
    glib::translate::{ToGlibPtr, ToGlibPtrMut},
    prelude::*,
};
use std::{cell::Cell, rc::Rc};
use zentop::{
    config::{AppConfig, ProcessConfig},
    gpu_memory::ProcessGpuMemory,
    process_scan::ProcessRow,
    tab_processes::ProcessesTab,
    util::AppContext,
};

#[test]
#[ignore = "requires a GTK display with a pointer device"]
fn processes_tab_keeps_flat_slots_and_tree_interactions() {
    gtk::disable_setlocale();
    gtk::init().expect("GTK display");
    let config_dir = tempfile::tempdir().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(1520, 410);
    let mut ctx = AppContext::new(&window);
    ctx.current_user = "alice".into();
    ctx.total_mem = 104_857_600;
    let mut config = ProcessConfig::in_dir(config_dir.path());
    config.toggle_pin("Pin fixture").unwrap();
    config.set_highlight("Pin fixture", "#E0B648").unwrap();
    ctx.process_config.replace(config);
    let requests = Rc::new(Cell::new(0));
    let settings = AppConfig::in_dir(config_dir.path());
    settings.set_theme("eva01").unwrap();
    let ctx = Rc::new(ctx);
    let tab = ProcessesTab::with_config(ctx.clone(), settings.clone(), {
        let requests = requests.clone();
        move || requests.set(requests.get() + 1)
    });
    tab.widget().set_size_request(1520, 410);
    window.add(tab.widget());
    window.show_all();
    let root = tab.widget().children();
    let bar = root[0].downcast_ref::<gtk::Box>().unwrap().children();
    let combo = bar[0].downcast_ref::<gtk::ComboBoxText>().unwrap();
    let tree = bar[1].downcast_ref::<gtk::ToggleButton>().unwrap();
    let search = bar[2].downcast_ref::<gtk::SearchEntry>().unwrap();
    let count = bar[3].downcast_ref::<gtk::ToggleButton>().unwrap();
    let pause = bar[4].downcast_ref::<gtk::ToggleButton>().unwrap();
    let notice = root[1].downcast_ref::<gtk::Box>().unwrap();
    assert!(!notice.is_visible());
    let view = root[2]
        .downcast_ref::<gtk::ScrolledWindow>()
        .unwrap()
        .child()
        .unwrap()
        .downcast::<gtk::TreeView>()
        .unwrap();

    tab.apply(rows(19.9));
    drain();
    assert_eq!(
        view.columns()
            .iter()
            .filter(|column| column.is_visible())
            .count(),
        if cfg!(windows) { 12 } else { 13 }
    );
    assert_eq!(
        view.columns()
            .iter()
            .find(|c| c.title().as_deref() == Some("CORE"))
            .unwrap()
            .is_visible(),
        cfg!(unix)
    );
    assert!(
        !bar.iter()
            .filter_map(|w| w.downcast_ref::<gtk::Button>())
            .any(|b| b.label().as_deref() == Some("GPU MEMORY"))
    );
    let menu = bar
        .iter()
        .find(|w| w.is::<gtk::MenuButton>())
        .unwrap()
        .downcast_ref::<gtk::MenuButton>()
        .unwrap()
        .popup()
        .unwrap();
    let item = |label: &str| {
        menu.children()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::MenuItem>().ok())
            .find(|item| item.label().as_deref() == Some(label))
            .unwrap()
    };
    let gpu_check = |name: &str| item(name).downcast::<gtk::CheckMenuItem>().unwrap();
    let vram = gpu_check("VRAM");
    let shared = gpu_check("GPU RAM");
    assert!(!vram.is_active() && !shared.is_active());
    assert!(!tab.gpu_memory_enabled());
    for title in ["VRAM", "GPU RAM"] {
        let column = view
            .columns()
            .into_iter()
            .find(|column| column.title().as_deref() == Some(title))
            .expect("GPU memory column");
        assert!(!column.is_visible());
    }
    assert!(view.column(3).unwrap().is_sort_indicator());
    assert!(view.property::<bool>("fixed-height-mode"));
    assert_eq!(pids(&view), [44, 33, 11, 55, 22]);
    assert_eq!(count.label().as_deref(), Some("5 processes  ▸"));
    assert_eq!(text(&view, &[0], 14), "#E0B648");
    assert_eq!(text(&view, &[1], 3), "25.0%");
    assert_eq!(text(&view, &[4], 8), "-");

    let flat = view
        .model()
        .unwrap()
        .downcast::<gtk::TreeModelFilter>()
        .unwrap()
        .model()
        .unwrap();
    assert!(flat.flags().contains(gtk::TreeModelFlags::ITERS_PERSIST));
    for size in [2, 0, 4, 1, 5] {
        let mut sample = rows(19.9);
        sample.truncate(size);
        let mut expected: Vec<_> = sample.iter().map(|row| row.pid).collect();
        expected.sort_unstable();
        tab.apply(sample);
        let mut actual = pids(&view);
        actual.sort_unstable();
        assert_eq!(actual, expected);
    }
    let writes = Rc::new(Cell::new(0));
    flat.connect_row_changed({
        let writes = writes.clone();
        move |_, _, _| writes.set(writes.get() + 1)
    });
    tab.apply(rows(19.91));
    assert_eq!(writes.get(), 0);
    TreeViewExt::set_cursor(&view, &path(&[1]), None::<&gtk::TreeViewColumn>, false);
    tab.apply(rows(47.5));
    assert_eq!(pids(&view), [44, 11, 33, 55, 22]);
    assert_eq!(selected(&view), Some(33));
    assert_eq!(TreeViewExt::cursor(&view).0, Some(path(&[2])));
    assert_eq!(writes.get(), 2);

    tab.apply(rows(19.99));
    assert_eq!(text(&view, &[2], 3), "20.0%");
    assert_eq!(number(&view, &[2], 18), 0x40);
    writes.set(0);
    tab.apply(rows(20.0));
    assert_eq!(text(&view, &[2], 3), "20.0%");
    assert_eq!(number(&view, &[2], 18), 0x72);
    assert_eq!(writes.get(), 1);
    let mut renamed = rows(20.0);
    renamed[0].name = "Alpha renamed".into();
    renamed[0].name_key = "alpha renamed".into();
    tab.apply(renamed);
    assert_eq!(text(&view, &[2], 1), "Alpha renamed");
    assert_eq!(writes.get(), 2);

    tab.apply(rows(19.9));
    let before_controls = requests.get();
    let name = view.column(0).unwrap();
    name.clicked();
    assert_eq!(pids(&view), [44, 11, 22, 55, 33]);
    assert_eq!(selected(&view), Some(33));
    assert_eq!(name.sort_order(), gtk::SortType::Ascending);
    name.clicked();
    assert_eq!(pids(&view), [44, 33, 55, 22, 11]);
    assert_eq!(selected(&view), Some(33));
    assert_eq!(name.sort_order(), gtk::SortType::Descending);
    assert_eq!(requests.get(), before_controls);

    set_search(search, "  bRaVo ");
    assert_eq!(pids(&view), [22]);
    assert_eq!(count.label().as_deref(), Some("1 match  ▸"));
    count.set_active(true);
    assert_eq!(
        count.label().as_deref(),
        Some("1 match  ·  CPU 0.1%  ·  Σ RSS 1.0MB")
    );
    set_search(search, "USER:bob");
    assert_eq!(pids(&view), [33, 22]);
    assert_eq!(
        count.label().as_deref(),
        Some("2 matches  ·  CPU 25.1%  ·  Σ RSS 2.0MB")
    );
    combo.set_active_id(Some("mine"));
    assert!(pids(&view).is_empty());
    assert_eq!(
        count.label().as_deref(),
        Some("0 matches  ·  CPU 0.0%  ·  Σ RSS 0B")
    );
    combo.set_active_id(Some("all"));
    let mut updated = rows(19.9);
    updated[1].mem = 2 * 1024 * 1024;
    updated[1].cpu = 75.0;
    tab.apply(updated);
    assert_eq!(
        count.label().as_deref(),
        Some("2 matches  ·  CPU 100.0%  ·  Σ RSS 3.0MB")
    );
    tab.apply(rows(19.9));
    set_search(search, "pid:bad");
    assert!(pids(&view).is_empty());
    assert_eq!(
        count.label().as_deref(),
        Some("0 matches  ·  CPU 0.0%  ·  Σ RSS 0B")
    );
    assert!(notice.is_visible());
    notice.children()[1]
        .downcast_ref::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert!(search.text().is_empty());
    assert!(!notice.is_visible());
    set_search(search, "22");
    assert!(notice.is_visible());
    tab.widget().hide();
    assert!(pids(&view).is_empty());
    set_search(search, "pid:22");
    tab.widget().show();
    assert!(!notice.is_visible());
    assert_eq!(pids(&view), [22]);
    count.set_active(false);
    set_search(search, "  bRaVo ");
    TreeViewExt::set_cursor(&view, &path(&[0]), None::<&gtk::TreeViewColumn>, false);
    assert_eq!(selected(&view), Some(22));
    let mut filtered = rows(19.9);
    let bravo = filtered.iter_mut().find(|row| row.pid == 22).unwrap();
    bravo.name = "Other".into();
    bravo.name_key = "other".into();
    let replacement = filtered.iter_mut().find(|row| row.pid == 33).unwrap();
    replacement.name = "Bravo replacement".into();
    replacement.name_key = "bravo replacement".into();
    tab.apply(filtered);
    assert_eq!(pids(&view), [33]);
    assert_eq!(selected(&view), None);
    assert_eq!(count.label().as_deref(), Some("1 match  ▸"));
    tab.apply(Vec::new());
    assert_eq!(count.label().as_deref(), Some("0 matches  ▸"));
    set_search(search, "");
    tab.apply(rows(19.9));
    TreeViewExt::set_cursor(&view, &path(&[4]), None::<&gtk::TreeViewColumn>, false);
    combo.set_active_id(Some("mine"));
    assert_eq!(pids(&view), [44, 55, 11]);
    assert_eq!(selected(&view), Some(11));
    assert_eq!(count.label().as_deref(), Some("3 processes  ▸"));
    combo.set_active_id(Some("active"));
    assert_eq!(pids(&view), [44, 22, 11]);
    assert_eq!(selected(&view), Some(11));
    combo.set_active_id(Some("all"));
    assert_eq!(pids(&view), [44, 33, 55, 22, 11]);
    assert_eq!(selected(&view), Some(11));
    assert_eq!(count.label().as_deref(), Some("5 processes  ▸"));
    assert_eq!(requests.get(), before_controls);

    let before_pause = requests.get();
    pause.set_active(true);
    assert!(tab.paused());
    assert_eq!(requests.get(), before_pause);
    let icon = pause.child().unwrap().downcast::<gtk::Image>().unwrap();
    assert_eq!(
        icon.icon_name().as_deref(),
        Some("media-playback-start-symbolic")
    );
    let frozen = pids(&view);
    tab.apply(Vec::new());
    assert_eq!(pids(&view), frozen);
    combo.set_active_id(Some("mine"));
    assert_eq!(pids(&view), [44, 55, 11]);
    tree.set_active(true);
    assert_eq!(pids(&view), [44, 55, 11]);
    tree.set_active(false);
    name.clicked();
    assert_eq!(pids(&view), [44, 11, 55]);
    name.clicked();
    combo.set_active_id(Some("all"));
    assert_eq!(pids(&view), frozen);
    assert_eq!(requests.get(), before_pause);
    pause.set_active(false);
    assert!(!tab.paused());
    assert_eq!(requests.get(), before_pause + 1);

    set_search(search, "  bRaVo ");
    TreeViewExt::set_cursor(&view, &path(&[0]), None::<&gtk::TreeViewColumn>, false);
    assert_eq!(selected(&view), Some(22));
    tree.set_active(true);
    assert!(search.is_sensitive());
    assert_eq!(search.text(), "  bRaVo ");
    assert_eq!(pids(&view), [44, 33, 55, 11]);
    assert_eq!(number(&view, &[3, 0], 0), 22);
    assert_eq!(selected(&view), Some(22));
    assert_eq!(requests.get(), before_pause + 1);
    let branch = path(&[3]);
    assert!(view.row_expanded(&branch));
    assert!(view.collapse_row(&branch));
    set_search(search, "pid:bad");
    assert!(notice.is_visible());
    assert_eq!(
        notice.children()[0]
            .downcast_ref::<gtk::Label>()
            .unwrap()
            .text(),
        "No matches in tree"
    );
    assert_eq!(pids(&view), [44, 33, 55, 11]);
    set_search(search, "pid:22");
    assert!(!notice.is_visible());
    assert_eq!(selected(&view), Some(22));
    assert!(view.row_expanded(&branch));
    set_search(search, "user:bob");
    assert_eq!(selected(&view), Some(33));
    search.emit_activate();
    assert_eq!(selected(&view), Some(22));
    count.set_active(true);
    assert_eq!(
        count.label().as_deref(),
        Some("2 matches  ·  CPU 25.1%  ·  Σ RSS 2.0MB")
    );
    count.set_active(false);
    search.emit_stop_search();
    assert!(search.text().is_empty());
    let store = view
        .model()
        .unwrap()
        .downcast::<gtk::TreeModelFilter>()
        .unwrap()
        .model()
        .unwrap();
    let changed = Rc::new(Cell::new(0));
    let inserted = Rc::new(Cell::new(0));
    let deleted = Rc::new(Cell::new(0));
    store.connect_row_changed({
        let changed = changed.clone();
        move |_, _, _| changed.set(changed.get() + 1)
    });
    store.connect_row_inserted({
        let inserted = inserted.clone();
        move |_, _, _| inserted.set(inserted.get() + 1)
    });
    store.connect_row_deleted({
        let deleted = deleted.clone();
        move |_, _| deleted.set(deleted.get() + 1)
    });
    tab.apply(rows(19.9));
    assert_eq!((inserted.get(), deleted.get(), changed.get()), (0, 0, 0));
    assert!(view.row_expanded(&branch));
    assert_eq!(selected(&view), Some(22));
    assert_eq!(TreeViewExt::cursor(&view).0, Some(path(&[3, 0])));
    tab.apply(rows(19.8));
    assert_eq!((inserted.get(), deleted.get(), changed.get()), (0, 0, 1));
    assert_eq!(text(&view, &[3], 3), "19.8%");
    let mut reordered = rows(19.8);
    reordered[0].name = "Yankee".into();
    reordered[0].name_key = "yankee".into();
    tab.apply(reordered);
    assert_eq!(pids(&view), [44, 33, 11, 55]);
    assert_eq!((inserted.get(), deleted.get(), changed.get()), (0, 0, 2));
    assert!(view.row_expanded(&path(&[2])));
    assert_eq!(selected(&view), Some(22));
    assert_eq!(TreeViewExt::cursor(&view).0, Some(path(&[2, 0])));
    tab.apply(rows(19.8));
    let mut reused = rows(19.9);
    reused
        .iter_mut()
        .find(|row| row.pid == 22)
        .unwrap()
        .start_ticks = 1;
    tab.apply(reused);
    assert_eq!(selected(&view), None);
    assert!(view.collapse_row(&branch));
    tab.apply(rows(19.9));
    assert!(!view.row_expanded(&branch));
    let mut reparented = rows(19.9);
    reparented
        .iter_mut()
        .find(|row| row.pid == 22)
        .unwrap()
        .ppid = 33;
    tab.apply(reparented);
    assert_eq!(number(&view, &[1, 0], 0), 22);

    let mut siblings = rows(19.9);
    for row in siblings.iter_mut().filter(|row| matches!(row.pid, 22 | 55)) {
        row.ppid = 33;
    }
    tab.apply(siblings.clone());
    assert_eq!(number(&view, &[1, 0], 0), 55);
    assert!(view.expand_row(&path(&[1]), false));
    TreeViewExt::set_cursor(&view, &path(&[1, 1]), None::<&gtk::TreeViewColumn>, false);
    let structure_signals = (inserted.get(), deleted.get());
    let promoted = siblings.iter_mut().find(|row| row.pid == 22).unwrap();
    promoted.name = "Zulu".into();
    promoted.name_key = "zulu".into();
    tab.apply(siblings);
    assert_eq!((inserted.get(), deleted.get()), structure_signals);
    assert_eq!(number(&view, &[1, 0], 0), 22);
    assert_eq!(selected(&view), Some(22));
    assert_eq!(TreeViewExt::cursor(&view).0, Some(path(&[1, 0])));

    tree.set_active(false);
    drain();
    assert!(search.is_sensitive());
    assert_eq!(pids(&view), [44, 22, 33, 55, 11]);
    assert_eq!(selected(&view), Some(22));
    assert_eq!(requests.get(), before_pause + 1);
    tab.apply(rows(19.9));
    verify_context_menu(&view, &window);
    let before_gpu = requests.get();
    vram.set_active(true);
    assert!(tab.gpu_memory_enabled());
    assert!(!shared.is_active());
    assert!(!view.column(7).unwrap().is_visible());
    shared.set_active(true);
    assert!(tab.gpu_memory_enabled());
    assert_eq!(requests.get(), before_gpu + 1);
    for title in ["VRAM", "GPU RAM"] {
        let column = view
            .columns()
            .into_iter()
            .find(|column| column.title().as_deref() == Some(title))
            .unwrap();
        assert!(column.is_visible());
        assert!(column.fixed_width() > 50);
    }
    let mut readings = rows(19.9);
    readings[0].gpu_memory = ProcessGpuMemory {
        vram: Some(512 * 1024 * 1024),
        shared: Some(0),
    };
    readings[1].gpu_memory.shared = Some(10 * 1024 * 1024);
    readings[2].gpu_memory.vram = Some(1024 * 1024 * 1024);
    let model = view.model().unwrap();
    let gpu_values = |pid| {
        let position = pids(&view).iter().position(|&value| value == pid).unwrap();
        let iter = model.iter(&path(&[position as i32])).unwrap();
        [22, 23].map(|col| model.value(&iter, col).get::<String>().unwrap())
    };
    tab.apply(readings.clone());
    assert_eq!(gpu_values(11), ["512.0MB", "0B"]);
    assert_eq!(gpu_values(22), ["-", "10.0MB"]);
    assert_eq!(gpu_values(33), ["1.0GB", "-"]);
    let column = |title| {
        view.columns()
            .into_iter()
            .find(|column| column.title().as_deref() == Some(title))
            .unwrap()
    };
    column("VRAM").clicked();
    assert_eq!(pids(&view), [44, 33, 11, 22, 55]);
    column("GPU RAM").clicked();
    assert_eq!(pids(&view), [44, 22, 11, 33, 55]);
    assert_eq!(requests.get(), before_gpu + 1);
    vram.set_active(false);
    assert!(tab.gpu_memory_enabled());
    assert!(column("GPU RAM").is_sort_indicator());
    let restored = ProcessesTab::with_config(ctx.clone(), settings.clone(), || {
        panic!("unexpected scan during construction")
    });
    assert!(restored.gpu_memory_enabled());
    let restored_view = restored.widget().children()[2]
        .downcast_ref::<gtk::ScrolledWindow>()
        .unwrap()
        .child()
        .and_downcast::<gtk::TreeView>()
        .unwrap();
    assert!(!restored_view.column(6).unwrap().is_visible());
    assert!(restored_view.column(7).unwrap().is_visible());
    assert!(restored_view.column(7).unwrap().is_sort_indicator());
    shared.set_active(false);
    assert!(!tab.gpu_memory_enabled());
    assert!(view.column(3).unwrap().is_sort_indicator());
    assert!(!column("VRAM").is_visible() && !column("GPU RAM").is_visible());
    pause.set_active(true);
    let before_paused_gpu = requests.get();
    shared.set_active(true);
    assert_eq!(requests.get(), before_paused_gpu);
    assert_eq!(gpu_values(33), ["1.0GB", "-"]);
    pause.set_active(false);
    assert_eq!(requests.get(), before_paused_gpu + 1);
    shared.set_active(false);
    pause.set_active(true);
    let old_requests = requests.get();
    item("PID").emit_activate();
    item("USER").emit_activate();
    assert!(column("PID").is_visible());
    assert!(!column("USER").is_visible());
    view.move_column_after(&column("PID"), Some(&column("USER")));
    column("PID").clicked();
    assert_eq!(pids(&view), [44, 55, 33, 22, 11]);
    column("PID").clicked();
    assert_eq!(pids(&view), [44, 11, 22, 33, 55]);
    // CPU samples may still be unavailable before the first timer tick.
    #[cfg(windows)]
    let n = ctx.sampler.borrow().core_ids().len().max(1);
    #[cfg(unix)]
    let n = ctx
        .sampler
        .borrow()
        .cpu_cores
        .iter()
        .filter(|c| c.is_finite())
        .count()
        .max(1);
    item("CPU as % of system").emit_activate();
    assert!(column("CPU SYS").is_visible());
    let expected = format!("{:.1}%", 19.9 / n as f64);
    assert_eq!(text(&view, &[1], 3), expected);
    set_search(search, "pid:11");
    count.set_active(true);
    assert!(
        count
            .label()
            .unwrap()
            .contains(&format!("CPU SYS {expected}"))
    );
    set_search(search, "");
    assert_eq!(settings.get_theme(), "eva01");
    assert_eq!(requests.get(), old_requests);
    let reloaded = ProcessesTab::with_config(ctx, settings, || panic!("unexpected request"));
    let view2 = reloaded.widget().children()[2]
        .downcast_ref::<gtk::ScrolledWindow>()
        .unwrap()
        .child()
        .unwrap()
        .downcast::<gtk::TreeView>()
        .unwrap();
    assert_eq!(view2.column(2).unwrap().title().as_deref(), Some("PID"));
    assert!(view2.column(2).unwrap().is_sort_indicator());
    assert_eq!(
        view2.column(2).unwrap().sort_order(),
        gtk::SortType::Ascending
    );
    assert!(!view2.column(1).unwrap().is_visible());
    assert!(!reloaded.gpu_memory_enabled());
    reloaded.apply(rows(19.9));
    assert_eq!(pids(&view2), [44, 11, 22, 33, 55]);
    assert_eq!(text(&view2, &[1], 3), expected);
    vram.set_active(true);
    shared.set_active(true);
    item("Reset columns and sort").emit_activate();
    assert!(!tab.gpu_memory_enabled());
    assert!(!column("VRAM").is_visible() && !column("GPU RAM").is_visible());
    assert!(column("USER").is_visible());
    assert!(!column("PID").is_visible());
    assert!(view.column(3).unwrap().is_sort_indicator());
    assert_eq!(text(&view, &[2], 3), "19.9%");
    assert_eq!(requests.get(), old_requests);
    let bars = item("Usage bars on sorted CPU or memory");
    bars.emit_activate();
    assert_eq!(number(&view, &[1], 18) >> 8, 3);
    column("MEMORY").clicked();
    assert_eq!(number(&view, &[1], 18) >> 8, 0);
    assert_eq!(number(&view, &[1], 19) >> 8, 1);
    bars.emit_activate();
    assert_eq!(number(&view, &[1], 19) >> 8, 0);
    let history = bar
        .iter()
        .filter_map(|w| w.downcast_ref::<gtk::ToggleButton>())
        .find(|b| b.label().as_deref() == Some("HISTORY"))
        .unwrap();
    assert!(!root[3].is_visible());
    history.set_active(true);
    assert!(root[3].is_visible());
    pause.set_active(false);
    set_search(search, "pid:11");
    tab.apply(rows(19.9));
    let panel = root[3].downcast_ref::<gtk::Box>().unwrap().children();
    let detail = panel[1].downcast_ref::<gtk::Label>().unwrap();
    assert!(detail.text().contains("Zebra  #33"));
    assert!(detail.text().contains("Alpha  #11"));
    let mut replaced = rows(19.9);
    replaced[2].start_ticks += 1;
    tab.apply(replaced);
    assert!(detail.text().contains("(ended)"));
    history.set_active(false);
    assert!(!root[3].is_visible());
    set_search(search, "");
    tree.set_active(true);
    let mut pair = rows(1.);
    pair.truncate(2);
    tab.apply(pair.clone());
    assert!(view.expand_row(&path(&[0]), false));
    tab.apply(Vec::new());
    pair[0].start_ticks = 200;
    tab.apply(pair);
    assert_eq!(number(&view, &[0], 0), 11);
    assert!(!view.row_expanded(&path(&[0])));
    // A non-atomic sample can contain a parent cycle. No process may disappear.
    let mut cyclic = rows(1.);
    cyclic[0].ppid = 22;
    cyclic[2].ppid = 22;
    tab.apply(cyclic);
    let mut all = Vec::new();
    view.model().unwrap().foreach(|model, _, iter| {
        all.push(model.value(iter, 0).get::<i32>().unwrap());
        false
    });
    all.sort_unstable();
    assert_eq!(all, [11, 22, 33, 44, 55]);
    tab.apply(rows(1.));
    assert_eq!(pids(&view).len(), 4);
    // One CPU change moves a row across the whole filtered list. Keep
    // the cursor on the same process, including on the trip back.
    tree.set_active(false);
    column("CPU").clicked();
    let template = rows(0.).remove(0);
    let mut batch: Vec<_> = (0..32)
        .map(|i| ProcessRow {
            pid: 100 + i,
            cpu: f64::from(i),
            user: if i % 2 == 0 { "alice" } else { "bob" }.into(),
            ..template.clone()
        })
        .collect();
    tab.apply(batch.clone());
    set_search(search, "user:alice");
    let initial = pids(&view);
    assert_eq!(initial.len(), 16);
    let last = initial[15];
    TreeViewExt::set_cursor(&view, &path(&[15]), None::<&gtk::TreeViewColumn>, false);
    let index = (last - 100) as usize;
    let saved = batch[index].cpu;
    batch[index].cpu = if saved == 0. { 99. } else { -1. };
    writes.set(0);
    tab.apply(batch.clone());
    let mut expected = initial.clone();
    expected.rotate_right(1);
    assert_eq!(pids(&view), expected);
    assert_eq!(writes.get(), 1);
    assert_eq!(selected(&view), Some(last));
    assert_eq!(TreeViewExt::cursor(&view).0, Some(path(&[0])));
    batch[index].cpu = saved;
    batch.reverse();
    tab.apply(batch.clone());
    assert_eq!(pids(&view), initial);
    assert_eq!(writes.get(), 2);
    assert_eq!(selected(&view), Some(last));
    assert_eq!(TreeViewExt::cursor(&view).0, Some(path(&[15])));
    // One exit and one arrival shift the entire list. Input order may
    // change at the same time, and the current filter stays in effect.
    let first = initial[0];
    let entering = ProcessRow {
        pid: 900,
        cpu: if last == 100 { -2. } else { 100. },
        ..template.clone()
    };
    batch.retain(|row| row.pid != first);
    batch.push(entering);
    batch.rotate_left(7);
    writes.set(0);
    tab.apply(batch.clone());
    let mut expected = initial[1..].to_vec();
    expected.push(900);
    assert_eq!(pids(&view), expected);
    assert_eq!(selected(&view), Some(last));
    assert_eq!(writes.get(), 1);
    batch.retain(|row| row.pid != last);
    tab.apply(batch);
    assert_eq!(selected(&view), None);
    // SAFETY: the local window and its children are not used after destruction.
    unsafe { window.destroy() };
}

fn rows(alpha_cpu: f64) -> Vec<ProcessRow> {
    [
        (11, 0, "Alpha", "alice", "running", alpha_cpu),
        (22, 11, "bravo", "bob", "sleeping", 0.1),
        (33, 0, "Zebra", "bob", "stopped", 25.0),
        (44, 0, "Pin fixture", "alice", "sleeping", 0.2),
        (55, 999, "daemon gamma", "alice", "stopped", 5.0),
    ]
    .into_iter()
    .map(|(pid, ppid, name, user, status, cpu)| ProcessRow {
        pid,
        start_ticks: 0,
        ppid,
        name: name.into(),
        name_key: name.to_lowercase().into(),
        user: user.into(),
        cpu,
        cpuid: if pid == 22 { -1 } else { pid % 4 },
        mem: 1_048_576,
        gpu_memory: Default::default(),
        read_total: -1,
        write_total: -1,
        read_rate: -1.0,
        write_rate: -1.0,
        priority: 0,
        status,
        create_time: 1_700_000_000 + i64::from(pid),
        started: "10:20:00".into(),
        cputime: 2.5,
        pinned: false,
        highlight_color: None,
    })
    .collect()
}

fn path(indices: &[i32]) -> gtk::TreePath {
    gtk::TreePath::from_indicesv(indices)
}

fn number(view: &gtk::TreeView, indices: &[i32], column: i32) -> i32 {
    let model = view.model().unwrap();
    model
        .value(&model.iter(&path(indices)).unwrap(), column)
        .get()
        .unwrap()
}

fn text(view: &gtk::TreeView, indices: &[i32], column: i32) -> String {
    let model = view.model().unwrap();
    model
        .value(&model.iter(&path(indices)).unwrap(), column)
        .get()
        .unwrap()
}

fn pids(view: &gtk::TreeView) -> Vec<i32> {
    (0..view.model().unwrap().iter_n_children(None))
        .map(|index| number(view, &[index], 0))
        .collect()
}

fn selected(view: &gtk::TreeView) -> Option<i32> {
    view.selection()
        .selected()
        .map(|(model, iter)| model.value(&iter, 0).get().unwrap())
}

fn set_search(search: &gtk::SearchEntry, text: &str) {
    search.set_text(text);
    search.emit_by_name::<()>("search-changed", &[]);
}

fn drain() {
    while gtk::events_pending() {
        gtk::main_iteration();
    }
}

fn verify_context_menu(view: &gtk::TreeView, window: &gtk::Window) {
    let row = path(&[1]);
    let area = view.cell_area(Some(&row), view.column(0).as_ref());
    let bin = view.bin_window().expect("mapped tree view");
    let pointer = bin.display().default_seat().unwrap().pointer().unwrap();
    let mut event = gdk::Event::new(gdk::EventType::ButtonPress);
    // SAFETY: this GdkEvent has the matching ButtonPress union arm. Its
    // window field gets an owned reference, which GDK releases with the event.
    unsafe {
        let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
        let button = &mut (*raw).button;
        button.window = bin.to_glib_full();
        button.button = 3;
        button.x = f64::from(area.x() + 12);
        button.y = f64::from(area.y() + area.height() / 2);
        button.x_root = 60.0;
        button.y_root = 65.0;
    }
    event.set_device(Some(&pointer));
    assert!(view.emit_by_name::<bool>("button-press-event", &[&event]));
    assert_eq!(selected(view), Some(33));
    let popup = gtk::Menu::for_attach_widget(window)
        .pop()
        .unwrap()
        .downcast::<gtk::Menu>()
        .unwrap();
    assert!(popup.is_mapped());
    assert_eq!(
        popup.children()[0]
            .downcast_ref::<gtk::MenuItem>()
            .unwrap()
            .label()
            .as_deref(),
        Some("Pin to Top"),
    );
    popup.popdown();
    drain();
    assert!(gtk::Menu::for_attach_widget(window).is_empty());
}
