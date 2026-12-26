use gtk::{glib, prelude::*};
use std::{
    cell::Cell,
    fs,
    path::Path,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use zentop::{
    filesystems_data::{Partition, ScanEntry},
    scan_cache::ScanCache,
    tab_filesystems::FilesystemsTab,
    util::AppContext,
};

const MIB: u64 = 1024 * 1024;

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn restores_cache_keeps_selection_and_finishes_scans_on_the_gtk_thread() {
    gtk::disable_setlocale();
    gtk::init().expect("GTK display");
    let dir = tempfile::tempdir().unwrap();
    let disk = dir.path().join("disk with spaces");
    let missing = dir.path().join("missing");
    fs::create_dir(&disk).unwrap();
    fs::write(disk.join("payload.bin"), vec![1_u8; 49_152]).unwrap();
    let cache_path = dir.path().join("cache.json");
    let mut cache = ScanCache::from_path(&cache_path);
    let entries: Vec<_> = (1..=3000)
        .map(|item| ScanEntry::new(format!("Cached {item}"), MIB, true))
        .collect();
    cache.put(&disk, &entries, 1.25, 300 * MIB).unwrap();
    let baseline = fs::read(&cache_path).unwrap();
    let cache = ScanCache::from_path(&cache_path);
    let used = Rc::new(Cell::new(400 * MIB));
    let remounted = Rc::new(Cell::new(false));
    let window = gtk::OffscreenWindow::new();
    let tab = FilesystemsTab::with_sources(
        Rc::new(AppContext::new(&window)),
        {
            let disk = disk.clone();
            let missing = missing.clone();
            let used = used.clone();
            let remounted = remounted.clone();
            move || {
                let mut part = partition(&disk, used.get());
                if remounted.get() {
                    part.device = "/dev/replacement".into();
                    part.fstype = "btrfs".into();
                    part.total = 2048 * MIB;
                }
                vec![part, partition(&missing, 0)]
            }
        },
        cache,
    );
    window.add(tab.widget());
    window.show_all();
    let scroll: gtk::ScrolledWindow = child(tab.widget(), 0);
    let view: gtk::TreeView = child(&scroll, 0);
    let toolbar: gtk::Box = child(tab.widget(), 2);
    let analyze: gtk::Button = child(&toolbar, 0);
    let cancel: gtk::Button = child(&toolbar, 1);
    let toggle: gtk::ToggleButton = child(&toolbar, 2);
    let spinner: gtk::Spinner = child(&toolbar, 3);
    let status: gtk::Label = child(&toolbar, 4);
    let charts: gtk::Box = child(tab.widget(), 3);
    let treemap: gtk::DrawingArea = child(&charts, 0);
    let pie: gtk::Box = child(&charts, 1);
    let legend_scroll: gtk::ScrolledWindow = child(&pie, 1);
    let viewport: gtk::Viewport = child(&legend_scroll, 0);
    let legend: gtk::Box = child(&viewport, 0);
    assert!(!treemap.is_visible() && !pie.is_visible() && !cancel.is_visible());
    assert!(!charts.is_visible());

    tab.refresh();
    assert!(charts.is_visible());
    assert!(treemap.is_visible() && !pie.is_visible());
    assert!(treemap.height_request() <= 150);
    let selection = view.selection();
    let first = gtk::TreePath::from_indicesv(&[0]);
    assert!(selection.path_is_selected(&first));
    assert!(
        status.label().contains("3000 top-level items"),
        "{}",
        status.label()
    );
    assert!(status.label().contains("Usage changed by +100.0MB"));
    toggle.set_active(true);
    assert!(!treemap.is_visible() && pie.is_visible());
    let legend_rows: Vec<_> = legend
        .children()
        .into_iter()
        .filter(WidgetExt::is_visible)
        .collect();
    assert_eq!(legend_rows.len(), 21);
    let other_row = legend_rows
        .last()
        .unwrap()
        .downcast_ref::<gtk::Box>()
        .unwrap();
    assert_eq!(
        child::<gtk::Label>(other_row, 1).label(),
        "Others (2980 items)"
    );
    assert_eq!(child::<gtk::Label>(other_row, 2).label(), "2.9GB");
    toggle.set_active(false);
    assert!(treemap.is_visible() && !pie.is_visible());

    let model = view.model().unwrap();
    let changes = Rc::new(Cell::new(0));
    model.connect_row_changed({
        let changes = changes.clone();
        move |_, _, _| changes.set(changes.get() + 1)
    });
    tab.refresh();
    assert_eq!(changes.get(), 0);
    used.set(400 * MIB + 1);
    tab.refresh();
    assert_eq!(
        changes.get(),
        0,
        "one byte did not change the displayed values"
    );
    used.set(420 * MIB);
    tab.refresh();
    assert_eq!(changes.get(), 1);
    assert!(status.label().contains("Usage changed by +120.0MB"));
    let (_, iter) = selection.selected().unwrap();
    assert_eq!(model.value(&iter, 6).get::<i32>().unwrap(), 42);
    assert!(selection.path_is_selected(&first));

    analyze.clicked();
    assert!(spinner.is_active() && cancel.is_visible() && !analyze.is_sensitive());
    cancel.clicked();
    await_scan(&cancel);
    assert!(
        status
            .label()
            .starts_with("Cancelled, partial results for ")
    );
    assert_eq!(fs::read(&cache_path).unwrap(), baseline);
    assert!(!spinner.is_active() && analyze.is_sensitive());

    analyze.clicked();
    await_scan(&cancel);
    assert!(status.label().contains("1 top-level item scanned in "));
    let cache = ScanCache::from_path(&cache_path);
    let saved = cache.get_scan(&disk).unwrap();
    assert_eq!(saved.used_then, 420 * MIB);
    assert_eq!(saved.entries[0].name, "payload.bin");

    let complete = fs::read(&cache_path).unwrap();
    selection.select_path(&gtk::TreePath::from_indicesv(&[1]));
    assert!(status.label().contains("hasn't been analysed yet"));
    assert!(legend.children().iter().all(|row| !row.is_visible()));
    analyze.clicked();
    await_scan(&cancel);
    assert!(status.label().starts_with("Couldn't read "));
    assert_eq!(fs::read(&cache_path).unwrap(), complete);

    selection.select_path(&first);
    analyze.clicked();
    selection.select_path(&gtk::TreePath::from_indicesv(&[1]));
    await_scan(&cancel);
    assert!(status.label().contains("missing hasn't been analysed yet"));
    assert!(legend.children().iter().all(|row| !row.is_visible()));

    selection.select_path(&first);
    let complete = fs::read(&cache_path).unwrap();
    analyze.clicked();
    remounted.set(true);
    tab.refresh();
    let (_, iter) = selection.selected().unwrap();
    assert_eq!(
        model.value(&iter, 0).get::<String>().unwrap(),
        "/dev/replacement"
    );
    assert_eq!(model.value(&iter, 2).get::<String>().unwrap(), "btrfs");
    assert_eq!(model.value(&iter, 3).get::<String>().unwrap(), "2.0GB");
    await_scan(&cancel);
    assert!(status.label().contains("hasn't been analysed yet"));
    assert_eq!(fs::read(&cache_path).unwrap(), complete);

    fs::remove_file(&cache_path).unwrap();
    fs::create_dir(&cache_path).unwrap();
    analyze.clicked();
    await_scan(&cancel);
    assert!(status.label().contains("Could not save"));
    assert!(!status.label().contains("Saved for next time."));
    selection.select_path(&gtk::TreePath::from_indicesv(&[1]));
    selection.select_path(&first);
    assert!(status.label().contains("Could not save"));
    fs::remove_dir(&cache_path).unwrap();
    analyze.clicked();
    await_scan(&cancel);
    assert!(status.label().contains("Saved for next time."));
    assert_eq!(
        ScanCache::from_path(&cache_path)
            .get_scan(&disk)
            .unwrap()
            .entries[0]
            .name,
        "payload.bin"
    );
}

fn partition(path: &Path, used: u64) -> Partition {
    let total = 1000 * MIB;
    Partition {
        device: "/dev/fixture".into(),
        mountpoint: path.to_owned(),
        fstype: "ext4".into(),
        total,
        used,
        free: total - used,
        percent: used as f64 / total as f64 * 100.0,
        mount_id: None,
    }
}

fn child<T: IsA<gtk::Widget>>(parent: &impl IsA<gtk::Container>, index: usize) -> T {
    parent.children()[index].clone().downcast::<T>().unwrap()
}

fn await_scan(cancel: &gtk::Button) {
    let context = glib::MainContext::default();
    let timeout = Instant::now() + Duration::from_secs(5);
    while cancel.is_visible() && Instant::now() < timeout {
        while context.pending() {
            context.iteration(false);
        }
        if cancel.is_visible() {
            thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(!cancel.is_visible(), "scan completion was not dispatched");
}
