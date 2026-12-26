use crate::{
    filesystems_data::{self, Partition, PartitionReader, ScanEntry, ScanReport},
    graphs::{PieGraph, Slice, TreemapGraph},
    scan_cache::{CachedScan, ScanCache},
    table_text::TableText,
    util::{AppContext, fmt, ui},
    widgets::Legend,
};
use futures_channel::oneshot;
use gtk::{glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    cmp::Reverse,
    io,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

const TOP_N: usize = 20;
const HEADINGS: [&str; 6] = ["DEVICE", "MOUNTPOINT", "TYPE", "TOTAL", "USED", "FREE"];
const SELECT_DISK: &str = "Select a partition above, then ANALYZE SELECTED DISK.";

pub struct FilesystemsTab {
    inner: Rc<Inner>,
}

struct Inner {
    ctx: Rc<AppContext>,
    root: gtk::Box,
    view: gtk::TreeView,
    store: gtk::ListStore,
    analyze: gtk::Button,
    cancel: gtk::Button,
    spinner: gtk::Spinner,
    status: gtk::Label,
    charts: gtk::Box,
    treemap: TreemapGraph,
    pie_box: gtk::Box,
    pie: PieGraph,
    legend: Legend,
    context: glib::MainContext,
    read_partitions: RefCell<Box<dyn FnMut() -> Vec<Partition>>>,
    partitions: RefCell<Vec<Partition>>,
    cache: RefCell<ScanCache>,
    restored: Cell<bool>,
    showing_cache: Cell<bool>,
    refreshing: Cell<bool>,
    active_scan: RefCell<Option<ActiveScan>>,
}

struct ActiveScan {
    partition: Partition,
    cancel: Arc<AtomicBool>,
    invalidated: bool,
}

impl FilesystemsTab {
    pub fn new(ctx: Rc<AppContext>) -> Self {
        let mut reader = PartitionReader::default();
        Self::with_sources(ctx, move || reader.partitions(), ScanCache::new())
    }

    pub fn with_sources(
        ctx: Rc<AppContext>,
        read_partitions: impl FnMut() -> Vec<Partition> + 'static,
        cache: ScanCache,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        ui::margins(&root, 12, 12, 12, 12);
        let (store, view) = partition_table(&root, &ctx);
        let heading = ui::section_label("DISK USAGE BREAKDOWN");
        heading.set_margin_start(12);
        root.pack_start(&heading, false, false, 0);

        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let analyze = ui::text_button("ANALYZE SELECTED DISK");
        bar.style_context().add_class("zt-toolbar");
        bar.pack_start(&analyze, false, false, 0);
        let cancel = ui::text_button("CANCEL");
        cancel.set_no_show_all(true);
        bar.pack_start(&cancel, false, false, 0);
        let toggle = gtk::ToggleButton::with_label("PIE VIEW");
        toggle.style_context().add_class("tree-toggle");
        bar.pack_start(&toggle, false, false, 0);
        let spinner = gtk::Spinner::new();
        bar.pack_start(&spinner, false, false, 0);
        let status = ui::label(SELECT_DISK, "bar-label", 0.0);
        status.set_ellipsize(pango::EllipsizeMode::End);
        bar.pack_start(&status, true, true, 0);
        root.pack_start(&bar, false, false, 4);

        let charts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        charts.style_context().add_class("zt-island");
        charts.set_vexpand(true);
        let treemap = TreemapGraph::new(ctx.theme.clone());
        treemap.widget().set_height_request(132);
        treemap.widget().set_vexpand(true);
        charts.pack_start(treemap.widget(), true, true, 0);
        let pie_box = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        pie_box.set_vexpand(true);
        let pie = PieGraph::new(ctx.theme.clone());
        pie.widget().set_height_request(132);
        pie.widget().set_hexpand(true);
        pie.widget().set_vexpand(true);
        pie_box.pack_start(pie.widget(), true, true, 0);
        let scroll = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroll.set_size_request(320, -1);
        scroll.set_vexpand(true);
        let legend = Legend::new(&ctx, TOP_N + 1);
        scroll.add(legend.widget());
        pie_box.pack_start(&scroll, false, false, 0);
        pie_box.show_all();
        pie_box.set_no_show_all(true);
        pie_box.hide();
        charts.pack_start(&pie_box, true, true, 0);
        charts.show_all();
        charts.set_no_show_all(true);
        charts.hide();
        root.pack_start(&charts, true, true, 0);

        let inner = Rc::new(Inner {
            ctx,
            root,
            view,
            store,
            analyze,
            cancel,
            spinner,
            status,
            charts,
            treemap,
            pie_box,
            pie,
            legend,
            context: glib::MainContext::ref_thread_default(),
            read_partitions: RefCell::new(Box::new(read_partitions)),
            partitions: RefCell::default(),
            cache: RefCell::new(cache),
            restored: Cell::default(),
            showing_cache: Cell::default(),
            refreshing: Cell::default(),
            active_scan: RefCell::default(),
        });
        let weak = Rc::downgrade(&inner);
        inner.view.selection().connect_changed(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.on_selection_changed();
            }
        });
        let weak = Rc::downgrade(&inner);
        inner.analyze.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.start_scan();
            }
        });
        let weak = Rc::downgrade(&inner);
        inner.cancel.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.cancel_scan();
            }
        });
        let weak = Rc::downgrade(&inner);
        toggle.connect_toggled(move |toggle| {
            if let Some(inner) = weak.upgrade() {
                inner.treemap.widget().set_visible(!toggle.is_active());
                inner.pie_box.set_visible(toggle.is_active());
            }
        });
        Self { inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    pub fn refresh(&self) {
        self.inner.refresh();
    }

    pub fn redraw(&self) {
        self.inner.treemap.widget().queue_draw();
        self.inner.pie.widget().queue_draw();
        self.inner.legend.redraw_swatches();
    }

    pub fn cancel_scan(&self) {
        self.inner.cancel_scan();
    }
}

fn partition_table(root: &gtk::Box, ctx: &AppContext) -> (gtk::ListStore, gtk::TreeView) {
    let mut types = [String::static_type(); 7];
    types[6] = i32::static_type();
    let store = gtk::ListStore::new(&types);
    let view = gtk::TreeView::with_model(&store);
    view.style_context().add_class("data-table");
    for (i, title) in HEADINGS.iter().enumerate() {
        let numeric = i >= 3;
        let text = TableText::new(
            ctx.theme.clone(),
            if numeric { 1.0 } else { 0.0 },
            numeric.then_some(&ctx.tnum),
            8,
            4,
        );
        let column = gtk::TreeViewColumn::new();
        column.set_title(title);
        TreeViewColumnExt::pack_start(&column, &text, true);
        text.bind(&column, i as i32, None, None);
        column.set_resizable(true);
        column.set_expand(i == 1);
        view.append_column(&column);
    }

    let percent = gtk::TreeViewColumn::new();
    percent.set_title("USED %");
    let text = TableText::new(ctx.theme.clone(), 1.0, Some(&ctx.tnum), 8, 3);
    TreeViewColumnExt::pack_start(&percent, &text, false);
    TreeViewColumnExt::set_cell_data_func(
        &percent,
        &text,
        Some(Box::new(|_, renderer, model, iter| {
            if let Some(renderer) = renderer.downcast_ref::<TableText>() {
                let value = model.value(iter, 6).get::<i32>().unwrap_or_default();
                renderer.set_text(Some(&format!("{value}%")));
            }
        })),
    );
    let progress = gtk::CellRendererProgress::new();
    progress.set_text(Some(""));
    progress.set_fixed_size(-1, 4);
    progress.set_padding(4, 8);
    TreeViewColumnExt::pack_start(&percent, &progress, true);
    TreeViewColumnExt::add_attribute(&percent, &progress, "value", 6);
    percent.set_min_width(160);
    view.append_column(&percent);
    let scroll = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    scroll.style_context().add_class("zt-table");
    scroll.set_size_request(-1, 170);
    scroll.add(&view);
    root.pack_start(&scroll, false, false, 0);
    (store, view)
}

fn same_row(old: &Partition, part: &Partition) -> bool {
    old.device.as_os_str() == part.device.as_os_str()
        && old.mountpoint.as_os_str() == part.mountpoint.as_os_str()
        && old.fstype == part.fstype
        && old.percent as i32 == part.percent as i32
        && fmt::same_bytes(old.total as i64, part.total as i64)
        && fmt::same_bytes(old.used as i64, part.used as i64)
        && fmt::same_bytes(old.free as i64, part.free as i64)
}

impl Inner {
    fn refresh(&self) {
        let selected_before = self.selected_partition();
        let partitions = (self.read_partitions.borrow_mut())();
        let previous = self.partitions.borrow();
        let same = previous
            .iter()
            .map(|part| &part.mountpoint)
            .eq(partitions.iter().map(|part| &part.mountpoint));
        if !same
            || previous
                .iter()
                .zip(&partitions)
                .any(|(old, part)| !old.same_mount(part))
        {
            let mut cache = self.cache.borrow_mut();
            for part in &partitions {
                if previous
                    .iter()
                    .any(|old| old.mountpoint == part.mountpoint && !old.same_mount(part))
                {
                    cache.forget(&part.mountpoint);
                }
            }
        }

        if let Some(scan) = self.active_scan.borrow_mut().as_mut()
            && !partitions
                .iter()
                .any(|part| scan.partition.same_mount(part))
        {
            scan.invalidated = true;
            scan.cancel.store(true, Ordering::Relaxed);
        }

        self.refreshing.set(true);
        if !same {
            self.store.clear();
            for _ in &partitions {
                self.store.append();
            }
        }
        for (index, part) in partitions.iter().enumerate() {
            if same && same_row(&previous[index], part) {
                continue;
            }
            if let Some(iter) = self.store.iter_nth_child(None, index as i32) {
                self.write_row(&iter, part);
            }
        }
        drop(previous);
        let has_partitions = !partitions.is_empty();
        self.partitions.replace(partitions);
        if !same {
            if let Some(part) = selected_before.as_ref() {
                self.select_mountpoint(&part.mountpoint);
            } else if has_partitions && !self.restored.replace(true) {
                let last = self.cache.borrow().last.clone();
                if let Some(last) = last {
                    self.select_mountpoint(&last);
                }
            }
        }
        self.refreshing.set(false);
        let selected_after = self.selected_partition();
        let selection_changed = match (&selected_before, &selected_after) {
            (Some(before), Some(after)) => !before.same_mount(after),
            (None, None) => false,
            _ => true,
        };
        if selection_changed {
            self.on_selection_changed();
        } else if self.showing_cache.get()
            && let Some(part) = selected_after
            && let Some(cached) = self.cache.borrow().get_for_partition(&part)
        {
            self.show_cached_status(&part, cached);
        }
    }

    fn write_row(&self, iter: &gtk::TreeIter, part: &Partition) {
        let device = part.device.to_string_lossy();
        let mountpoint = part.mountpoint.to_string_lossy();
        let total = fmt::bytes(part.total as i64);
        let used = fmt::bytes(part.used as i64);
        let free = fmt::bytes(part.free as i64);
        let percent = part.percent as i32;
        self.store.set(
            iter,
            &[
                (0, &device.as_ref()),
                (1, &mountpoint.as_ref()),
                (2, &part.fstype),
                (3, &total),
                (4, &used),
                (5, &free),
                (6, &percent),
            ],
        );
    }

    fn select_mountpoint(&self, mountpoint: &Path) {
        let index = self
            .partitions
            .borrow()
            .iter()
            .position(|part| part.mountpoint == mountpoint);
        if let Some(index) = index {
            self.view
                .selection()
                .select_path(&gtk::TreePath::from_indicesv(&[index as i32]));
        }
    }

    fn selected_partition(&self) -> Option<Partition> {
        let (model, iter) = self.view.selection().selected()?;
        let path = model.path(&iter)?;
        let index = usize::try_from(*path.indices().first()?).ok()?;
        self.partitions.borrow().get(index).cloned()
    }

    fn on_selection_changed(&self) {
        if self.refreshing.get() {
            return;
        }
        self.showing_cache.set(false);
        let Some(part) = self.selected_partition() else {
            self.show_entries(&[], 0);
            self.status.set_label(SELECT_DISK);
            return;
        };
        let mountpoint = part.mountpoint.display();
        let cache = self.cache.borrow();
        let cached = cache.get_for_partition(&part);
        let (entries, count) = cached.map_or((&[][..], 0), |scan| {
            (scan.entries.as_slice(), scan.item_count())
        });
        self.show_entries(entries, count);
        if self
            .active_scan
            .borrow()
            .as_ref()
            .is_some_and(|scan| !scan.invalidated && scan.partition.same_mount(&part))
        {
            self.show_scanning(&part.mountpoint);
            return;
        }
        let Some(cached) = cached else {
            self.status.set_label(&format!(
                "{mountpoint} hasn't been analysed yet: press ANALYZE SELECTED DISK."
            ));
            return;
        };
        self.showing_cache.set(true);
        self.show_cached_status(&part, cached);
    }

    fn show_cached_status(&self, part: &Partition, cached: &CachedScan) {
        let mountpoint = part.mountpoint.display();
        let age = ScanCache::age(cached.scanned_at);
        let seconds = fmt::one_decimal(cached.seconds, "s");
        let mut text = format!(
            "{mountpoint}: {}, analysed {age} (took {seconds}).",
            items(cached.item_count()),
        );
        if !cached.saved {
            text.push_str(" Could not save the analysis.");
        }
        let delta = part.used.abs_diff(cached.used_then);
        if delta >= (part.total / 100).max(50 * 1024 * 1024) {
            let sign = if part.used > cached.used_then {
                '+'
            } else {
                '-'
            };
            let usage = fmt::bytes(delta as i64);
            text.push_str(&format!(
                " Usage changed by {sign}{usage} since; analyse again for current sizes."
            ));
        }
        ui::set_text(&self.status, &text);
    }

    fn show_entries(&self, entries: &[ScanEntry], item_count: usize) {
        self.charts.set_visible(!entries.is_empty());
        let (top, tail) = entries.split_at(entries.len().min(TOP_N));
        let mut shown = top.to_vec();
        let others = tail
            .iter()
            .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
        if others > 0 {
            shown.push(ScanEntry::new(
                format!("Others ({} items)", item_count - top.len()),
                others,
                false,
            ));
        }
        let mut slices: Vec<_> = shown
            .iter()
            .map(|entry| Slice::new(&entry.name, entry.size as f64))
            .collect();
        if others > 0
            && let Some(last) = slices.last_mut()
        {
            last.other = true;
        }
        self.treemap.set_entries(shown);
        self.legend.update(&slices, true);
        self.pie.set_slices(slices);
    }

    fn start_scan(self: &Rc<Self>) {
        if self.active_scan.borrow().is_some() {
            return;
        }
        let Some(partition) = self.selected_partition() else {
            self.ctx
                .show_error("Select a partition from the table above first.");
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.show_scanning(&partition.mountpoint);
        self.active_scan.replace(Some(ActiveScan {
            partition: partition.clone(),
            cancel: cancel.clone(),
            invalidated: false,
        }));
        self.analyze.set_sensitive(false);
        self.cancel.show();
        self.spinner.start();
        let (send, receive) = oneshot::channel();
        let worker_cancel = cancel;
        if let Err(error) = thread::Builder::new()
            .name("fs-scan".into())
            .spawn(move || {
                let start = Instant::now();
                let mut result = filesystems_data::scan_partition(&partition, &worker_cancel);
                let elapsed = start.elapsed().as_secs_f64();
                if let Ok(report) = &mut result {
                    report.entries.sort_by_key(|entry| Reverse(entry.size));
                }
                let _ = send.send((result, elapsed));
            })
        {
            self.scan_done(Err(error), 0.0);
            return;
        }
        let weak = Rc::downgrade(self);
        self.context
            .spawn_local_with_priority(glib::Priority::DEFAULT_IDLE, async move {
                let outcome = receive.await;
                if let Some(inner) = weak.upgrade() {
                    let (result, seconds) =
                        outcome.unwrap_or_else(|error| (Err(io::Error::other(error)), 0.0));
                    inner.scan_done(result, seconds);
                }
            });
    }

    fn show_scanning(&self, path: &Path) {
        self.showing_cache.set(false);
        self.status.set_label(&format!(
            "Scanning {}... this can take a while on a big disk.",
            path.display()
        ));
    }

    fn scan_done(&self, report: io::Result<ScanReport>, elapsed: f64) {
        // The mount can change before the next scheduled partition refresh.
        self.refresh();
        let Some(scan) = self.active_scan.take() else {
            return;
        };
        self.analyze.set_sensitive(true);
        self.cancel.hide();
        self.spinner.stop();
        if scan.invalidated {
            self.on_selection_changed();
            return;
        }
        let partition = self
            .partitions
            .borrow()
            .iter()
            .find(|part| part.same_mount(&scan.partition))
            .cloned()
            .unwrap_or(scan.partition);
        let mountpoint = partition.mountpoint.display();
        let selected = self
            .selected_partition()
            .is_some_and(|part| partition.same_mount(&part));
        let report = match report {
            Ok(report) => report,
            Err(error) => {
                if selected {
                    self.status
                        .set_label(&format!("Couldn't read {mountpoint}: {error}."));
                }
                return;
            }
        };
        if selected {
            self.show_entries(&report.entries, report.entries.len());
        }
        let message = if scan.cancel.load(Ordering::Relaxed) {
            format!("Cancelled, partial results for {mountpoint} (not saved).")
        } else if let Some(error) = report.error {
            if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied {
                format!("{mountpoint} · Accessible files only · {error} · Not cached")
            } else {
                format!("Incomplete scan for {mountpoint}: {error}. Results were not saved.")
            }
        } else {
            let persistence = match self.cache.borrow_mut().put_for_partition(
                &partition,
                &report.entries,
                elapsed,
            ) {
                Ok(()) => {
                    if selected {
                        self.showing_cache.set(true);
                    }
                    "Saved for next time.".into()
                }
                Err(error) => format!("Could not save the analysis: {error}."),
            };
            format!(
                "{mountpoint}: {} scanned in {}. {persistence}",
                items(report.entries.len()),
                fmt::one_decimal(elapsed, "s"),
            )
        };
        if selected {
            self.status.set_label(&message);
        }
    }

    fn cancel_scan(&self) {
        if let Some(scan) = self.active_scan.borrow().as_ref() {
            scan.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.cancel_scan();
    }
}

fn items(count: usize) -> String {
    if count == 1 {
        "1 top-level item".into()
    } else {
        format!("{count} top-level items")
    }
}
