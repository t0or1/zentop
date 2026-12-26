mod applications;
mod columns;
mod history;
mod search;

use crate::{
    config::AppConfig,
    process_actions::ProcessActions,
    process_scan::ProcessRow,
    table_text::{TableText, cell_style},
    theme::Ink,
    util::{AppContext, fmt, ui},
};
use gtk::{
    gdk,
    glib::{self, Value, translate::ToGlibPtr},
    prelude::*,
};
use search::{Query, Summary};
use std::{
    cell::{Cell, RefCell},
    cmp::Ordering,
    collections::HashMap,
    rc::{Rc, Weak},
};

const CPU_IDLE_BELOW: f64 = 0.5;
const CPU_HOT_FROM: f64 = 20.0;
const MEM_IDLE_BELOW: f64 = 0.5;
const MEM_HOT_FROM: f64 = 5.0;
const NORMAL: i32 = 400;
const SEMIBOLD: i32 = 600;
const BOLD: i32 = 700;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
enum Col {
    Pid,
    Process,
    User,
    Cpu,
    Core,
    Memory,
    ReadTotal,
    WriteTotal,
    ReadRate,
    WriteRate,
    Priority,
    Status,
    Started,
    CpuTime,
    Background,
    Pin,
    RowStyle,
    NameStyle,
    CpuStyle,
    MemStyle,
    ReadStyle,
    WriteStyle,
    Vram,
    GpuRam,
}

const N_COLUMNS: usize = Col::GpuRam as usize + 1;
const COLUMNS: [(Col, &str, &str); 16] = [
    (Col::Process, "PROCESS", "process"),
    (Col::Pid, "PID", "pid"),
    (Col::User, "USER", "user"),
    (Col::Cpu, "CPU", "cpu"),
    (Col::Core, "CORE", "core"),
    (Col::Memory, "MEMORY", "memory"),
    (Col::Vram, "VRAM", "vram"),
    (Col::GpuRam, "GPU RAM", "gpu_ram"),
    (Col::ReadTotal, "READ TOTAL", "read_total"),
    (Col::WriteTotal, "WRITE TOTAL", "write_total"),
    (Col::ReadRate, "READ /S", "read_rate"),
    (Col::WriteRate, "WRITE /S", "write_rate"),
    (Col::Priority, "PRIORITY", "priority"),
    (Col::Status, "STATUS", "status"),
    (Col::Started, "STARTED", "started"),
    (Col::CpuTime, "CPU TIME", "cpu_time"),
];

impl Col {
    fn is_text(self) -> bool {
        matches!(self, Self::Process | Self::User | Self::Status)
    }

    fn style(self) -> Self {
        match self {
            Self::Process => Self::NameStyle,
            Self::Cpu => Self::CpuStyle,
            Self::Memory => Self::MemStyle,
            Self::ReadRate => Self::ReadStyle,
            Self::WriteRate => Self::WriteStyle,
            _ => Self::RowStyle,
        }
    }

    fn gpu_tooltip(self) -> Option<&'static str> {
        match self {
            Self::Vram => Some("Dedicated graphics memory reported for this process"),
            Self::GpuRam => Some("Shared system RAM reported for this GPU process"),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
enum FilterMode {
    #[default]
    All,
    Mine,
    Active,
}

#[derive(Clone, Copy)]
struct Sort {
    column: Col,
    reverse: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Col::Cpu,
            reverse: true,
        }
    }
}

pub struct ProcessesTab {
    inner: Rc<Inner>,
}

struct TreeEntry<'a> {
    parent: Option<i32>,
    position: i32,
    previous: Option<i32>,
    row: &'a ProcessRow,
}

// ProcessFeed already owns a contiguous snapshot. Keep it in place and
// rebuild the small PID index only when membership or input order changes.
#[derive(Default)]
struct Snapshot {
    rows: Vec<ProcessRow>,
    positions: HashMap<i32, usize>,
}

impl Snapshot {
    fn replace(&mut self, mut rows: Vec<ProcessRow>) {
        if self.rows.len() != rows.len() || self.rows.iter().zip(&rows).any(|(a, b)| a.pid != b.pid)
        {
            self.positions.clear();
            self.positions
                .extend(rows.iter().enumerate().map(|(i, r)| (r.pid, i)));
            if self.positions.len() != rows.len() {
                // GTK needs a permutation of unique positions. Preserve the
                // old map's last-sample-wins behavior for a repeated PID.
                let mut index = 0;
                rows.retain(|row| {
                    let keep = self.positions[&row.pid] == index;
                    index += 1;
                    keep
                });
                for (i, row) in rows.iter().enumerate() {
                    self.positions.insert(row.pid, i);
                }
            }
        }
        self.rows = rows;
    }

    fn get(&self, pid: &i32) -> Option<&ProcessRow> {
        self.positions.get(pid).map(|&i| &self.rows[i])
    }

    // The feed usually preserves PID order. A cached position is only a
    // hint: revalidate it after insertions, removals and input permutations.
    fn locate(&self, pid: i32, hint: usize) -> Option<usize> {
        if self.rows.get(hint).is_some_and(|r| r.pid == pid) {
            Some(hint)
        } else {
            self.positions.get(&pid).copied()
        }
    }

    fn len(&self) -> usize {
        self.rows.len()
    }

    fn values(&self) -> std::slice::Iter<'_, ProcessRow> {
        self.rows.iter()
    }
}

struct FlatSlot {
    source: usize,
    row: ProcessRow,
    iter: gtk::TreeIter,
}

struct TreeSlot {
    parent: Option<i32>,
    position: i32,
    source: usize,
    previous: Option<(i32, usize)>,
    row: ProcessRow,
    iter: gtk::TreeIter,
}

struct Inner {
    ctx: Rc<AppContext>,
    refresh: Rc<dyn Fn()>,
    actions: ProcessActions,
    history: history::History,
    apps: RefCell<Weak<applications::Applications>>,
    root: gtk::Box,
    view: gtk::TreeView,
    columns: Vec<gtk::TreeViewColumn>,
    search: gtk::SearchEntry,
    no_matches: gtk::Box,
    match_hint: gtk::Label,
    count: gtk::ToggleButton,
    config: AppConfig,
    restoring: Cell<bool>,
    system_cpu: Cell<bool>,
    cpu_divisor: Cell<f64>,
    indicators: Cell<bool>,
    meter: Cell<Option<Col>>,
    filter_combo: gtk::ComboBoxText,
    flat_store: gtk::ListStore,
    tree_store: gtk::TreeStore,
    filter: RefCell<gtk::TreeModelFilter>,
    current: RefCell<Snapshot>,
    slots: RefCell<Vec<FlatSlot>>,
    tree_slots: RefCell<HashMap<i32, TreeSlot>>,
    expanded: RefCell<HashMap<i32, i64>>,
    selected: Cell<Option<(i32, i64)>>,
    query: RefCell<Query>,
    filter_mode: Cell<FilterMode>,
    sort: Cell<Sort>,
    tree_mode: Cell<bool>,
    paused: Cell<bool>,
    rebuilding: Cell<bool>,
    widths_locked: Cell<bool>,
    width_lock_pending: Cell<bool>,
    last_count: Cell<Option<(usize, bool, bool)>>,
}

impl ProcessesTab {
    pub fn new(ctx: Rc<AppContext>, refresh: impl Fn() + 'static) -> Self {
        Self::with_config(ctx, AppConfig::new(), refresh)
    }

    pub fn with_config(
        ctx: Rc<AppContext>,
        config: AppConfig,
        refresh: impl Fn() + 'static,
    ) -> Self {
        let refresh: Rc<dyn Fn()> = Rc::new(refresh);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let mut types = [String::static_type(); N_COLUMNS];
        types[Col::Pid as usize] = i32::static_type();
        types[Col::RowStyle as usize..=Col::WriteStyle as usize].fill(i32::static_type());
        let flat_store = gtk::ListStore::new(&types);
        let tree_store = gtk::TreeStore::new(&types);
        let filter = gtk::TreeModelFilter::new(&flat_store, None);
        let view = gtk::TreeView::with_model(&filter);
        view.style_context().add_class("data-table");
        view.set_enable_search(false);
        let columns = COLUMNS
            .iter()
            .map(|&(kind, title, _)| {
                let text = kind.is_text();
                let renderer = TableText::new(
                    ctx.theme.clone(),
                    if text { 0.0 } else { 1.0 },
                    (!text).then_some(&ctx.tnum),
                    8,
                    3,
                );
                let column = gtk::TreeViewColumn::new();
                column.set_title(title);
                TreeViewColumnExt::pack_start(&column, &renderer, true);
                if kind == Col::Process {
                    renderer.bind_with_icon(
                        &column,
                        kind as i32,
                        Some(kind.style() as i32),
                        Some(Col::Background as i32),
                        ctx.pin_icon.map(|icon| (Col::Pin as i32, icon)),
                    );
                } else {
                    renderer.bind(
                        &column,
                        kind as i32,
                        Some(kind.style() as i32),
                        Some(Col::Background as i32),
                    );
                }
                column.set_resizable(true);
                column.set_reorderable(true);
                column.set_expand(kind == Col::Process);
                column.set_clickable(true);
                view.append_column(&column);
                if kind == Col::Process {
                    view.set_expander_column(Some(&column));
                }
                if let Some(tooltip) = kind.gpu_tooltip() {
                    column.set_sizing(gtk::TreeViewColumnSizing::Fixed);
                    column.set_fixed_width(94);
                    if let Some(button) = column.button() {
                        button.set_tooltip_text(Some(tooltip));
                    }
                }
                column
            })
            .collect();
        let search = gtk::SearchEntry::new();
        let count = gtk::ToggleButton::new();
        count.style_context().add_class("zt-icon-btn");
        count.style_context().add_class("zt-count");
        let inner = Rc::new_cyclic(|weak: &Weak<Inner>| {
            let tab = weak.clone();
            let actions = ProcessActions::new(ctx.clone(), move || {
                if let Some(tab) = tab.upgrade() {
                    tab.refresh_display();
                }
            });
            Inner {
                ctx,
                refresh,
                actions,
                history: history::History::new(),
                apps: RefCell::default(),
                root,
                view,
                columns,
                search,
                no_matches: gtk::Box::new(gtk::Orientation::Horizontal, 12),
                match_hint: ui::label("", "bar-label", 0.0),
                count,
                config,
                restoring: Cell::default(),
                system_cpu: Cell::default(),
                cpu_divisor: Cell::new(1.0),
                indicators: Cell::default(),
                meter: Cell::default(),
                filter_combo: gtk::ComboBoxText::new(),
                flat_store,
                tree_store,
                filter: RefCell::new(filter),
                current: RefCell::default(),
                slots: RefCell::default(),
                tree_slots: RefCell::default(),
                expanded: RefCell::default(),
                selected: Cell::new(None),
                query: RefCell::default(),
                filter_mode: Cell::default(),
                sort: Cell::default(),
                tree_mode: Cell::default(),
                paused: Cell::default(),
                rebuilding: Cell::default(),
                widths_locked: Cell::default(),
                width_lock_pending: Cell::default(),
                last_count: Cell::new(None),
            }
        });
        inner.load_columns(&inner.config.process_table());
        inner.bind_filter(&inner.filter.borrow());
        inner.build_toolbar();
        let notice = &inner.no_matches;
        ui::margins(notice, 24, 24, 0, 10);
        notice.pack_start(&inner.match_hint, false, false, 0);
        let clear = ui::text_button("Clear search");
        let search = inner.search.downgrade();
        clear.connect_clicked(move |_| {
            if let Some(search) = search.upgrade() {
                search.set_text("");
                search.grab_focus();
            }
        });
        notice.pack_start(&clear, false, false, 0);
        notice.show_all();
        notice.set_no_show_all(true);
        notice.hide();
        inner.root.pack_start(notice, false, false, 0);
        inner.connect_table();
        let scroller = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        // Keep the horizontal scrollbar discoverable even without pointer motion.
        scroller.set_overlay_scrolling(false);
        scroller.set_vexpand(true);
        scroller.style_context().add_class("zt-table");
        ui::margins(&scroller, 12, 12, 0, 12);
        scroller.add(&inner.view);
        inner.root.pack_start(&scroller, true, true, 0);
        inner
            .root
            .pack_start(&inner.history.widget, false, false, 0);
        let weak = Rc::downgrade(&inner);
        inner.root.connect_unmap(move |_| {
            if let Some(tab) = weak.upgrade() {
                tab.history.interrupt();
            }
        });
        Self { inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    pub fn paused(&self) -> bool {
        self.inner.paused.get()
    }

    pub fn gpu_memory_enabled(&self) -> bool {
        self.inner.gpu_memory_enabled()
    }

    pub fn apply(&self, rows: Vec<ProcessRow>) {
        if !self.paused() {
            self.inner.actions.observe(&rows);
            let recording = self.inner.history.widget.is_visible();
            if recording {
                self.inner.history.record(&rows);
            }
            self.inner.apply(rows);
            if let Some(apps) = self.inner.apps.borrow().upgrade() {
                apps.update(&self.inner);
            }
            if recording {
                self.inner.history.refresh(&self.inner);
            }
        }
    }

    pub(crate) fn interrupt_history(&self) {
        self.inner.history.interrupt();
    }

    /// Resolve a legend target only against a fresh full sample, never the
    /// old table or an unrelated process that has inherited its PID.
    pub(crate) fn reveal(&self, id: (i32, i64)) -> bool {
        let t = &self.inner;
        if t.current.borrow().get(&id.0).map(process_identity) != Some(id) {
            return false;
        }
        t.filter_combo.set_active_id(Some("all"));
        t.search.set_text("");
        t.selected.set(Some(id));
        t.render_snapshot();
        if t.tree_mode.get() {
            t.reveal_tree_selection();
        }
        t.view.grab_focus();
        if let Some(path) = TreeViewExt::cursor(&t.view).0 {
            t.view
                .scroll_to_cell(Some(&path), None::<&gtk::TreeViewColumn>, true, 0.5, 0.0);
        }
        true
    }

    pub fn invalidate(&self) {
        self.inner.view.queue_draw();
    }
}

impl Inner {
    fn build_toolbar(self: &Rc<Self>) {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.style_context().add_class("zt-toolbar");
        ui::margins(&bar, 12, 12, 12, 12);
        let combo = &self.filter_combo;
        for (id, label) in [
            ("all", "All Processes"),
            ("mine", "My Processes"),
            ("active", "Active Processes"),
        ] {
            combo.append(Some(id), label);
        }
        combo.set_active_id(Some("all"));
        combo.connect_changed({
            let tab = Rc::downgrade(self);
            move |combo| {
                if let Some(tab) = tab.upgrade() {
                    tab.filter_mode.set(match combo.active_id().as_deref() {
                        Some("mine") => FilterMode::Mine,
                        Some("active") => FilterMode::Active,
                        _ => FilterMode::All,
                    });
                    tab.render_snapshot();
                }
            }
        });
        bar.pack_start(combo, false, false, 0);
        let tree = gtk::ToggleButton::with_label("TREE VIEW");
        tree.style_context().add_class("tree-toggle");
        tree.connect_toggled({
            let tab = Rc::downgrade(self);
            move |button| {
                if let Some(tab) = tab.upgrade() {
                    tab.set_tree_mode(button.is_active());
                }
            }
        });
        bar.pack_start(&tree, false, false, 0);
        self.connect_search();
        self.count.set_tooltip_text(Some("Toggle CPU and summed RSS for matches, including collapsed rows. Shared pages can be counted more than once."));
        self.count.connect_toggled({
            let tab = Rc::downgrade(self);
            move |_| {
                if let Some(tab) = tab.upgrade() {
                    tab.update_count();
                }
            }
        });
        bar.pack_start(&self.search, true, true, 0);
        self.count.set_margin_start(6);
        bar.pack_start(&self.count, false, false, 0);

        const PAUSE: &str = "media-playback-pause-symbolic";
        const RESUME: &str = "media-playback-start-symbolic";
        let pause = gtk::ToggleButton::new();
        pause.style_context().add_class("zt-icon-btn");
        pause.set_tooltip_text(Some("Pause table updates"));
        let icon = gtk::Image::from_icon_name(Some(PAUSE), gtk::IconSize::SmallToolbar);
        pause.add(&icon);
        pause.connect_toggled({
            let tab = Rc::downgrade(self);
            move |button| {
                if let Some(tab) = tab.upgrade() {
                    let paused = button.is_active();
                    tab.paused.set(paused);
                    tab.history.interrupt();
                    button.set_tooltip_text(Some(if paused {
                        "Resume table updates"
                    } else {
                        "Pause table updates"
                    }));
                    icon.set_from_icon_name(
                        Some(if paused { RESUME } else { PAUSE }),
                        gtk::IconSize::SmallToolbar,
                    );
                    if !paused {
                        tab.refresh_display();
                    }
                }
            }
        });
        self.connect_keys(&pause);
        bar.pack_start(&pause, false, false, 0);
        bar.pack_start(&self.column_menu(), false, false, 0);
        bar.pack_start(&self.history_button(), false, false, 0);
        bar.pack_start(&self.apps_button(), false, false, 0);
        self.root.pack_start(&bar, false, false, 0);
    }

    fn connect_table(self: &Rc<Self>) {
        self.view.selection().connect_changed({
            let tab = Rc::downgrade(self);
            move |selection| {
                if let Some(tab) = tab.upgrade()
                    && !tab.rebuilding.get()
                {
                    tab.selected
                        .set(selection.selected().and_then(|(model, iter)| {
                            let pid = pid_at(&model, &iter);
                            tab.current.borrow().get(&pid).map(process_identity)
                        }));
                }
            }
        });
        self.view.connect_row_expanded({
            let tab = Rc::downgrade(self);
            move |view, iter, _| {
                if let Some(tab) = tab.upgrade()
                    && !tab.rebuilding.get()
                    && let Some(model) = view.model()
                    && let Some(row) = tab.current.borrow().get(&pid_at(&model, iter))
                {
                    tab.expanded.borrow_mut().insert(row.pid, row.start_ticks);
                }
            }
        });
        self.view.connect_row_collapsed({
            let tab = Rc::downgrade(self);
            move |view, iter, _| {
                if let Some(tab) = tab.upgrade()
                    && !tab.rebuilding.get()
                    && let Some(model) = view.model()
                {
                    tab.expanded.borrow_mut().remove(&pid_at(&model, iter));
                }
            }
        });
        self.view.connect_button_press_event({
            let tab = Rc::downgrade(self);
            move |view, event| {
                if let Some(tab) = tab.upgrade()
                    && event.button() == 3
                {
                    tab.open_menu(view, event);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        });
        for (&(kind, _, _), column) in COLUMNS.iter().zip(&self.columns) {
            column.connect_clicked({
                let tab = Rc::downgrade(self);
                move |_| {
                    if let Some(tab) = tab.upgrade() {
                        let old = tab.sort.get();
                        let reverse = if old.column == kind {
                            !old.reverse
                        } else {
                            !kind.is_text()
                        };
                        tab.sort.set(Sort {
                            column: kind,
                            reverse,
                        });
                        tab.save_columns();
                        tab.update_sort_indicators();
                        tab.render_snapshot();
                    }
                }
            });
        }
    }

    fn bind_filter(self: &Rc<Self>, filter: &gtk::TreeModelFilter) {
        let tab = Rc::downgrade(self);
        filter.set_visible_func(move |model, iter| {
            let Some(tab) = tab.upgrade() else {
                return false;
            };
            let query = tab.query.borrow();
            tab.tree_mode.get()
                || query.is_empty()
                || tab
                    .current
                    .borrow()
                    .get(&pid_at(model, iter))
                    .is_some_and(|row| query.matches(row))
        });
    }

    fn set_tree_mode(self: &Rc<Self>, on: bool) {
        // Detaching the old model clears GTK's selection. Keep its process identity.
        self.rebuilding.set(true);
        self.tree_mode.set(on);
        self.search.set_placeholder_text(Some(if on {
            "Find in tree · Enter for next"
        } else {
            "Filter by name, pid: or user:"
        }));
        self.flat_store.clear();
        self.slots.borrow_mut().clear();
        let model = if on {
            self.tree_store.upcast_ref::<gtk::TreeModel>()
        } else {
            self.flat_store.upcast_ref()
        };
        let filter = gtk::TreeModelFilter::new(model, None);
        self.bind_filter(&filter);
        self.filter.replace(filter.clone());
        self.view.set_model(Some(&filter));
        if !on {
            self.tree_slots.borrow_mut().clear();
            self.tree_store.clear();
        }
        self.render_snapshot();
        if on {
            self.reveal_tree_selection();
            if self.selected.get().is_none() {
                self.find_in_tree(false);
            }
        }
    }

    fn reveal_tree_selection(&self) {
        let path = self.selected.get().and_then(|(pid, _)| {
            let slots = self.tree_slots.borrow();
            self.tree_store.path(&slots.get(&pid)?.iter)
        });
        if let Some(path) = path.filter(|path| path.depth() > 1) {
            let mut parent = path.clone();
            parent.up();
            if let Some(parent) = self.filter.borrow().convert_child_path_to_path(&parent) {
                self.view.expand_to_path(&parent);
                self.follow_selection(Some(&path));
            }
        }
    }

    fn update_sort_indicators(&self) {
        let sort = self.sort.get();
        for (&(kind, _, _), column) in COLUMNS.iter().zip(&self.columns) {
            let active = kind == sort.column;
            column.set_sort_indicator(active);
            if active {
                column.set_sort_order(if sort.reverse {
                    gtk::SortType::Descending
                } else {
                    gtk::SortType::Ascending
                });
            }
        }
    }

    fn includes(&self, row: &ProcessRow) -> bool {
        match self.filter_mode.get() {
            FilterMode::All => true,
            FilterMode::Mine => row.user.as_ref() == self.ctx.current_user.as_str(),
            FilterMode::Active => matches!(row.status, "running" | "sleeping" | "waiting"),
        }
    }

    fn refresh_display(self: &Rc<Self>) {
        if self.paused.get() {
            self.render_snapshot();
        } else {
            (self.refresh)();
        }
    }

    fn apply(self: &Rc<Self>, all: Vec<ProcessRow>) {
        {
            let mut current = self.current.borrow_mut();
            current.replace(all);
            self.expanded.borrow_mut().retain(|pid, start| {
                current
                    .get(pid)
                    .is_some_and(|row| row.start_ticks == *start)
            });
        }
        self.render_snapshot();
    }

    fn render_snapshot(self: &Rc<Self>) {
        let mut count = 0;
        let mut summary = Summary::default();
        {
            let query = self.query.borrow();
            let expanded = self.count.is_active();
            let aggregate = expanded || (self.tree_mode.get() && !query.is_empty());
            let config = self.ctx.process_config.borrow();
            let mut current = self.current.borrow_mut();
            for row in current.rows.iter_mut().filter(|row| self.includes(row)) {
                count += 1;
                if aggregate {
                    summary.include(row, &query, expanded);
                }
                let (pinned, highlight) = config.style(&row.name);
                row.pinned = pinned;
                if row.highlight_color.as_deref() != highlight {
                    row.highlight_color = highlight.map(str::to_owned);
                }
            }
        }
        let divisor = if self.system_cpu.get() {
            self.ctx.sampler.borrow().online_cpus() as f64
        } else {
            1.0
        };
        let meter = match self.sort.get().column {
            col @ (Col::Cpu | Col::Memory) if self.indicators.get() => Some(col),
            _ => None,
        };
        let scale_changed =
            (self.cpu_divisor.replace(divisor) != divisor) | (self.meter.replace(meter) != meter);
        let rows = self.current.borrow();
        self.rebuilding.set(true);
        if self.tree_mode.get() {
            self.apply_tree(&rows, count, scale_changed);
        } else {
            self.apply_flat(&rows, count, scale_changed);
        }
        self.rebuilding.set(false);
        self.show_count(summary, count);
    }

    // Starting or exiting one process can shift nearly the entire list.
    // Keep persistent GTK rows for the survivors. Limit Vec insert/remove
    // work on large filter changes, where reusing positional slots is cheaper.
    fn reconcile_members(
        &self,
        rows: &Snapshot,
        slots: &mut Vec<FlatSlot>,
        order: &[usize],
    ) -> bool {
        const MAX_CHANGES: usize = 8;
        if slots.len().abs_diff(order.len()) > MAX_CHANGES {
            return false;
        }
        let mut present = vec![false; rows.len()];
        let mut removed = Vec::new();
        for (i, slot) in slots.iter().enumerate() {
            if let Some(source) = rows
                .locate(slot.row.pid, slot.source)
                .filter(|&i| self.includes(&rows.rows[i]))
            {
                present[source] = true;
            } else {
                removed.push(i);
                if removed.len() > MAX_CHANGES {
                    return false;
                }
            }
        }
        if order.len() - (slots.len() - removed.len()) > MAX_CHANGES {
            return false;
        }
        for index in removed.into_iter().rev() {
            self.flat_store.remove(&slots.remove(index).iter);
        }
        let mut writer = RowWriter::new(self, Store::List(&self.flat_store));
        for (i, &source) in order.iter().enumerate() {
            if !present[source] {
                let iter = self.flat_store.insert(i as i32);
                let row = &rows.rows[source];
                writer.write(&iter, row, None);
                slots.insert(
                    i,
                    FlatSlot {
                        row: row.clone(),
                        source,
                        iter,
                    },
                );
            }
        }
        true
    }

    // A single process jumping in the sort order is common with CPU
    // sorting. Inserting just that row avoids remapping the whole filter.
    fn move_one(&self, input: &[ProcessRow], slots: &mut [FlatSlot], order: &[usize]) -> bool {
        let differs = |i: &usize| input[order[*i]].pid != slots[*i].row.pid;
        let Some(first) = (0..order.len()).find(differs) else {
            return true;
        };
        let last = (first..order.len())
            .rfind(differs)
            .expect("first mismatch exists");
        let matches = |i: usize, j: usize| input[order[i]].pid == slots[j].row.pid;
        let to = if matches(first, last) && (first..last).all(|i| matches(i + 1, i)) {
            slots[first..=last].rotate_right(1);
            first
        } else if matches(last, first) && (first..last).all(|i| matches(i, i + 1)) {
            slots[first..=last].rotate_left(1);
            last
        } else {
            return false;
        };
        let slot = &mut slots[to];
        self.flat_store.remove(&slot.iter);
        slot.iter = self.flat_store.insert(to as i32);
        let row = &input[order[to]];
        RowWriter::new(self, Store::List(&self.flat_store)).write(&slot.iter, row, None);
        slot.row.clone_from(row);
        true
    }

    // Revalidate membership and sort order in one pass. If still sorted,
    // the slots themselves already carry the new source indices.
    fn flat_order(
        &self,
        rows: &Snapshot,
        slots: &mut Vec<FlatSlot>,
        count: usize,
    ) -> Option<Vec<usize>> {
        let input = &rows.rows;
        let sort = self.sort.get();
        let mut ordered = true;
        let mut previous = None;
        let same_members = slots.len() == count
            && slots.iter_mut().all(|slot| {
                let Some(index) = rows.locate(slot.row.pid, slot.source) else {
                    return false;
                };
                let row = &input[index];
                if !self.includes(row) {
                    return false;
                }
                slot.source = index;
                ordered = ordered && previous.is_none_or(|prev| !sort.order(prev, row).is_gt());
                previous = Some(row);
                true
            });
        if same_members && ordered {
            return None;
        }
        let mut order = Vec::with_capacity(count);
        if same_members {
            order.extend(slots.iter().map(|slot| slot.source));
        } else {
            order.extend((0..input.len()).filter(|&i| self.includes(&input[i])));
        }
        order.sort_unstable_by(|&a, &b| sort.order(&input[a], &input[b]));
        // GTK reorders the entire store, so keep sparse moves local.
        let large_move = order
            .iter()
            .zip(slots.iter())
            .filter(|&(&source, slot)| input[source].pid != slot.row.pid)
            .nth((order.len() / 4).max(7))
            .is_some();
        if large_move
            && (same_members || self.reconcile_members(rows, slots, &order))
            && !self.move_one(input, slots, &order)
        {
            // Input positions are unique and dense, even for sparse PIDs.
            let mut positions = vec![0; input.len()];
            for (i, slot) in slots.iter_mut().enumerate() {
                slot.source = rows
                    .locate(slot.row.pid, slot.source)
                    .expect("validated membership");
                positions[slot.source] = i;
            }
            let permutation: Vec<_> = order
                .iter()
                .map(|&source| positions[source] as u32)
                .collect();
            self.flat_store.reorder(&permutation);
            for (i, &source) in order.iter().enumerate() {
                let from = positions[source];
                if from != i {
                    slots.swap(i, from);
                    positions[slots[from].source] = from;
                }
            }
        }
        Some(order)
    }

    fn apply_flat(self: &Rc<Self>, rows: &Snapshot, count: usize, scale_changed: bool) {
        let mut slots = self.slots.borrow_mut();
        let input = &rows.rows;
        let order = self.flat_order(rows, &mut slots, count);
        // ListStore keeps each iterator valid until its own row is removed.
        let keep = count.min(slots.len());
        for slot in slots.drain(keep..).rev() {
            self.flat_store.remove(&slot.iter);
        }
        let mut selected_path = None;
        let mut writer = RowWriter::new(self, Store::List(&self.flat_store));
        for i in 0..count {
            let source = order
                .as_ref()
                .map_or_else(|| slots[i].source, |order| order[i]);
            let row = &input[source];
            if let Some(slot) = slots.get_mut(i) {
                slot.source = source;
                writer.update(&slot.iter, &mut slot.row, row, scale_changed);
            } else {
                let iter = self.flat_store.append();
                writer.write(&iter, row, None);
                slots.push(FlatSlot {
                    source,
                    row: row.clone(),
                    iter,
                });
            }
            if self.selected.get() == Some(process_identity(row)) {
                selected_path = Some(gtk::TreePath::from_indicesv(&[i as i32]));
            }
        }
        self.follow_selection(selected_path.as_ref());
        if !self.widths_locked.get() && !self.width_lock_pending.replace(true) {
            let tab = Rc::downgrade(self);
            glib::idle_add_local_once(move || {
                if let Some(tab) = tab.upgrade() {
                    tab.width_lock_pending.set(false);
                    tab.lock_widths();
                }
            });
        }
    }

    fn lock_widths(&self) {
        if self.widths_locked.get() || !self.view.is_realized() {
            return;
        }
        self.widths_locked.set(true);
        for (&(kind, _, _), column) in COLUMNS.iter().zip(&self.columns) {
            if kind.gpu_tooltip().is_some() {
                continue;
            }
            let width = column.width();
            column.set_sizing(gtk::TreeViewColumnSizing::Fixed);
            column.set_fixed_width(match kind {
                Col::Process => 200,
                Col::Pid => 80,
                Col::Cpu => (width + 8).max(88),
                _ if width <= 0 => 110,
                _ => width + 8,
            });
        }
        self.view.set_fixed_height_mode(true);
        self.columns[0].queue_resize();
    }

    fn follow_selection(&self, source_path: Option<&gtk::TreePath>) {
        let selection = self.view.selection();
        let path =
            source_path.and_then(|path| self.filter.borrow().convert_child_path_to_path(path));
        if let Some(path) = path {
            let (cursor, column) = TreeViewExt::cursor(&self.view);
            if cursor.as_ref() != Some(&path) || !selection.path_is_selected(&path) {
                let visible_column = column.as_ref().filter(|column| column.is_visible());
                TreeViewExt::set_cursor(&self.view, &path, visible_column, false);
            }
        } else if self.selected.take().is_some() {
            selection.unselect_all();
        }
    }

    fn tree_parent(&self, row: &ProcessRow, rows: &Snapshot) -> Option<i32> {
        (row.ppid != row.pid
            && rows
                .get(&row.ppid)
                .is_some_and(|parent| self.includes(parent)))
        .then_some(row.ppid)
    }

    fn apply_tree(&self, rows: &Snapshot, count: usize, scale_changed: bool) {
        let mut slots = self.tree_slots.borrow_mut();
        let sort = self.sort.get();
        if slots.len() == count && self.update_tree(rows, &mut slots, scale_changed) {
            let path = self.selected.get().and_then(|(pid, start)| {
                let slot = slots
                    .get(&pid)
                    .filter(|slot| slot.row.start_ticks == start)?;
                self.tree_store.path(&slot.iter)
            });
            self.follow_selection(path.as_ref());
            return;
        }
        let mut children: HashMap<i32, Vec<&ProcessRow>> = HashMap::new();
        let mut roots = Vec::new();
        for row in rows.values().filter(|row| self.includes(row)) {
            if let Some(parent) = self.tree_parent(row, rows) {
                children.entry(parent).or_default().push(row);
            } else {
                roots.push(row);
            }
        }
        let mut order = Vec::with_capacity(count);
        sort.append_tree_order(None, roots, &mut children, &mut order);
        if !children.is_empty() {
            // /proc isn't an atomic snapshot. A cycle has no root, so the
            // normal traversal misses it and every descendant attached to it.
            // Promote just these unreachable rows until the next valid sample.
            let mut roots: Vec<_> = children.drain().flat_map(|(_, group)| group).collect();
            for entry in order.drain(..) {
                if let Some(parent) = entry.parent {
                    children.entry(parent).or_default().push(entry.row);
                } else {
                    roots.push(entry.row);
                }
            }
            sort.append_tree_order(None, roots, &mut children, &mut order);
        }

        slots.clear();
        self.tree_store.clear();
        let selected = self.selected.get();
        let mut selected_path = None;
        let mut reopen = Vec::new();
        let expanded = self.expanded.borrow();
        let mut writer = RowWriter::new(self, Store::Tree(&self.tree_store));
        for (index, entry) in order.iter().enumerate() {
            let row = entry.row;
            let parent = entry.parent.map(|pid| &slots[&pid].iter);
            let iter = self.tree_store.append(parent);
            writer.write(&iter, row, None);
            if expanded.get(&row.pid) == Some(&row.start_ticks)
                && order
                    .get(index + 1)
                    .is_some_and(|child| child.parent == Some(row.pid))
            {
                reopen.push(self.tree_store.path(&iter).expect("new tree row"));
            }
            slots.insert(
                row.pid,
                TreeSlot {
                    parent: entry.parent,
                    position: entry.position,
                    source: rows.positions[&row.pid],
                    previous: entry.previous.map(|pid| (pid, rows.positions[&pid])),
                    row: row.clone(),
                    iter,
                },
            );
            if selected == Some(process_identity(row)) {
                selected_path = self.tree_store.path(&slots[&row.pid].iter);
            }
        }
        for child_path in reopen {
            if let Some(path) = self.filter.borrow().convert_child_path_to_path(&child_path) {
                self.view.expand_row(&path, false);
            }
        }
        self.follow_selection(selected_path.as_ref());
    }

    // TreeStore iterators survive sibling reordering. If the processes and
    // parent links are unchanged, only sort groups with an inverted pair.
    fn update_tree(
        &self,
        rows: &Snapshot,
        slots: &mut HashMap<i32, TreeSlot>,
        scale_changed: bool,
    ) -> bool {
        let sort = self.sort.get();
        let mut changed: HashMap<Option<i32>, Vec<&ProcessRow>> = HashMap::new();
        for slot in slots.values_mut() {
            let Some(index) = rows.locate(slot.row.pid, slot.source) else {
                return false;
            };
            slot.source = index;
            let row = &rows.rows[index];
            if !self.includes(row)
                || row.start_ticks != slot.row.start_ticks
                || row.ppid != slot.row.ppid
            {
                return false;
            }
            if let Some((pid, hint)) = &mut slot.previous {
                let Some(index) = rows.locate(*pid, *hint) else {
                    return false;
                };
                *hint = index;
                if sort.order(&rows.rows[index], row).is_gt() {
                    changed.entry(slot.parent).or_default();
                }
            }
        }
        let mut writer = RowWriter::new(self, Store::Tree(&self.tree_store));
        for slot in slots.values_mut() {
            let row = &rows.rows[slot.source];
            if let Some(group) = changed.get_mut(&slot.parent) {
                group.push(row);
            }
            writer.update(&slot.iter, &mut slot.row, row, scale_changed);
        }
        for (parent, mut group) in changed {
            sort.sort(&mut group);
            let mut siblings = Vec::with_capacity(group.len());
            let mut previous = None;
            for row in group {
                let slot = slots.get_mut(&row.pid).expect("existing sibling");
                siblings.push(slot.position);
                slot.position = siblings.len() as i32 - 1;
                slot.previous = previous;
                previous = Some((row.pid, slot.source));
            }
            let parent = parent.map(|pid| &slots[&pid].iter);
            // SAFETY: a matching topology gives one old position for each
            // sibling. The GTK API also accepts NULL for the root siblings.
            unsafe {
                let parent: *const gtk::ffi::GtkTreeIter = parent.to_glib_none().0;
                gtk::ffi::gtk_tree_store_reorder(
                    self.tree_store.to_glib_none().0,
                    parent.cast_mut(),
                    siblings.as_mut_ptr(),
                );
            }
        }
        true
    }

    fn open_menu(&self, view: &gtk::TreeView, event: &gdk::EventButton) {
        let (x, y) = event.position();
        let Some((Some(path), _, _, _)) = view.path_at_pos(x as i32, y as i32) else {
            return;
        };
        TreeViewExt::set_cursor(view, &path, None::<&gtk::TreeViewColumn>, false);
        let filter = self.filter.borrow();
        if let Some(iter) = filter.iter(&path) {
            let row = self
                .current
                .borrow()
                .get(&pid_at(filter.upcast_ref(), &iter))
                .cloned();
            if let Some(row) = row {
                self.actions.popup(&row, event);
            }
        }
    }
}

fn pid_at(model: &gtk::TreeModel, iter: &gtk::TreeIter) -> i32 {
    model
        .value(iter, Col::Pid as i32)
        .get::<i32>()
        .expect("PID column")
}

fn process_identity(row: &ProcessRow) -> (i32, i64) {
    (row.pid, row.start_ticks)
}

impl Sort {
    fn append_tree_order<'a>(
        self,
        parent: Option<i32>,
        mut siblings: Vec<&'a ProcessRow>,
        children: &mut HashMap<i32, Vec<&'a ProcessRow>>,
        order: &mut Vec<TreeEntry<'a>>,
    ) {
        self.sort(&mut siblings);
        let mut previous = None;
        for (position, row) in siblings.into_iter().enumerate() {
            order.push(TreeEntry {
                parent,
                position: position as i32,
                previous,
                row,
            });
            previous = Some(row.pid);
            if let Some(children_of_row) = children.remove(&row.pid) {
                self.append_tree_order(Some(row.pid), children_of_row, children, order);
            }
        }
    }

    fn sort(self, rows: &mut [&ProcessRow]) {
        rows.sort_unstable_by(|a, b| self.order(a, b));
    }

    fn order(self, a: &ProcessRow, b: &ProcessRow) -> Ordering {
        b.pinned.cmp(&a.pinned).then_with(|| {
            let order = self.compare(a, b);
            let order = if self.reverse { order.reverse() } else { order };
            order.then_with(|| a.pid.cmp(&b.pid))
        })
    }

    fn compare(self, a: &ProcessRow, b: &ProcessRow) -> Ordering {
        match self.column {
            Col::Pid => a.pid.cmp(&b.pid),
            Col::Process => a.name_key.cmp(&b.name_key),
            Col::User => a.user.cmp(&b.user),
            Col::Status => a.status.cmp(b.status),
            Col::Started => a.create_time.cmp(&b.create_time),
            Col::Cpu if a.cpu == b.cpu => Ordering::Equal,
            Col::Cpu => cpu_key(a.cpu).cmp(&cpu_key(b.cpu)),
            Col::Core => a.cpuid.cmp(&b.cpuid),
            Col::Memory => bytes_key(a.mem as i64).cmp(&bytes_key(b.mem as i64)),
            Col::Vram => a.gpu_memory.vram.cmp(&b.gpu_memory.vram),
            Col::GpuRam => a.gpu_memory.shared.cmp(&b.gpu_memory.shared),
            Col::ReadTotal => bytes_key(a.read_total).cmp(&bytes_key(b.read_total)),
            Col::WriteTotal => bytes_key(a.write_total).cmp(&bytes_key(b.write_total)),
            Col::ReadRate => bytes_key(a.read_rate as i64).cmp(&bytes_key(b.read_rate as i64)),
            Col::WriteRate => bytes_key(a.write_rate as i64).cmp(&bytes_key(b.write_rate as i64)),
            Col::Priority => a.priority.cmp(&b.priority),
            Col::CpuTime => (a.cputime as i32).cmp(&(b.cputime as i32)),
            _ => Ordering::Equal,
        }
    }
}

fn cpu_key(cpu: f64) -> i64 {
    (cpu * 10.0).round() as i64
}

fn bytes_key(bytes: i64) -> i64 {
    if bytes < 0 {
        return -1;
    }
    let (unit, value) = fmt::scale_bytes(bytes);
    unit as i64 * 100_000_000 + (value * 10.0).round() as i64
}

fn same_rate(a: f64, b: f64) -> bool {
    a == b || ((a > 0.0) == (b > 0.0) && fmt::same_bytes(fmt::rate_bytes(a), fmt::rate_bytes(b)))
}

fn same_display(
    a: &ProcessRow,
    b: &ProcessRow,
    total_mem: u64,
    divisor: f64,
    meter: Option<Col>,
) -> bool {
    let mem_percent = |row: &ProcessRow| row.mem as f64 * 100.0 / total_mem as f64;
    a.name == b.name
        && a.ppid == b.ppid
        && a.cpuid == b.cpuid
        && a.priority == b.priority
        && a.pinned == b.pinned
        && a.status == b.status
        && a.user == b.user
        && a.highlight_color == b.highlight_color
        && a.gpu_memory == b.gpu_memory
        && (a.cpu == b.cpu
            || (fmt::same_one_decimal(a.cpu / divisor, b.cpu / divisor)
                && (meter != Some(Col::Cpu)
                    || meter_bits(a.cpu / divisor) == meter_bits(b.cpu / divisor))
                && band(a.cpu, CPU_IDLE_BELOW, CPU_HOT_FROM)
                    == band(b.cpu, CPU_IDLE_BELOW, CPU_HOT_FROM)))
        && (a.cputime as i32) == (b.cputime as i32)
        && (a.mem == b.mem
            || (fmt::same_bytes(a.mem as i64, b.mem as i64)
                && (meter != Some(Col::Memory)
                    || meter_bits(mem_percent(a)) == meter_bits(mem_percent(b)))
                && band(mem_percent(a), MEM_IDLE_BELOW, MEM_HOT_FROM)
                    == band(mem_percent(b), MEM_IDLE_BELOW, MEM_HOT_FROM)))
        && fmt::same_bytes(a.read_total, b.read_total)
        && fmt::same_bytes(a.write_total, b.write_total)
        && same_rate(a.read_rate, b.read_rate)
        && same_rate(a.write_rate, b.write_rate)
        && a.started == b.started
}

fn band(value: f64, idle_below: f64, hot_from: f64) -> Ink {
    if value < idle_below {
        Ink::Idle
    } else if value >= hot_from {
        Ink::Hot
    } else {
        Ink::Default
    }
}

// The low byte of the style contains ink and weight. The next byte
// stores the number of tenths to draw under this value.
fn meter_bits(percent: f64) -> i32 {
    (((percent * 10.0).round() / 100.0).ceil().clamp(0.0, 10.0) as i32) << 8
}

enum Store<'a> {
    List(&'a gtk::ListStore),
    Tree(&'a gtk::TreeStore),
}

// Reuse both buffers for a batch. Each changed row still emits a single
// notification, even when its text, color and usage bars all change.
struct RowWriter<'a> {
    tab: &'a Inner,
    store: Store<'a>,
    columns: Vec<i32>,
    values: Vec<Value>,
}

impl<'a> RowWriter<'a> {
    fn new(tab: &'a Inner, store: Store<'a>) -> Self {
        Self {
            tab,
            store,
            columns: Vec::new(),
            values: Vec::new(),
        }
    }

    fn update(
        &mut self,
        iter: &gtk::TreeIter,
        old: &mut ProcessRow,
        row: &ProcessRow,
        scale_changed: bool,
    ) {
        let full =
            scale_changed || old.highlight_color != row.highlight_color || old.pinned != row.pinned;
        if !full
            && old.pid == row.pid
            && same_display(
                old,
                row,
                self.tab.ctx.total_mem,
                self.tab.cpu_divisor.get(),
                self.tab.meter.get(),
            )
        {
            return;
        }
        self.write(iter, row, (!full).then_some(&*old));
        old.clone_from(row);
    }

    fn write(&mut self, iter: &gtk::TreeIter, row: &ProcessRow, old: Option<&ProcessRow>) {
        self.columns.clear();
        self.values.clear();
        let mut set = |col: Col, value: Value| {
            self.columns.push(col as i32);
            self.values.push(value);
        };
        let divisor = self.tab.cpu_divisor.get();
        let meter = self.tab.meter.get();
        let bg = row.highlight_color.as_deref();
        let highlight = bg.map(fmt::contrast_ink);
        if old.is_none_or(|a| a.pid != row.pid) {
            set(Col::Pid, row.pid.to_value());
        }
        if old.is_none() {
            let plain = highlight.unwrap_or(Ink::Default);
            let pin = if row.pinned {
                self.tab.ctx.pin_icon
            } else {
                None
            };
            set(Col::Background, bg.to_value());
            set(Col::Pin, pin.to_value());
            set(Col::RowStyle, cell_style(plain, NORMAL).to_value());
            set(
                Col::NameStyle,
                cell_style(plain, if row.pinned { SEMIBOLD } else { NORMAL }).to_value(),
            );
        }
        if old.is_none_or(|a| a.name != row.name || a.ppid != row.ppid) {
            set(Col::Process, row.name.as_ref().to_value());
        }
        if old.is_none_or(|a| a.user != row.user) {
            set(Col::User, row.user.as_ref().to_value());
        }
        let style = |col, ink, percent| {
            let weight = if ink == Ink::Hot { BOLD } else { NORMAL };
            let bar = if meter == Some(col) {
                meter_bits(percent)
            } else {
                0
            };
            (cell_style(highlight.unwrap_or(ink), weight) | bar).to_value()
        };
        if old.is_none_or(|a| a.cpu != row.cpu) {
            let percent = row.cpu / divisor;
            set(Col::Cpu, fmt::one_decimal(percent, "%").to_value());
            set(
                Col::CpuStyle,
                style(
                    Col::Cpu,
                    band(row.cpu, CPU_IDLE_BELOW, CPU_HOT_FROM),
                    percent,
                ),
            );
        }
        if old.is_none_or(|a| a.cpuid != row.cpuid) {
            let core = if row.cpuid >= 0 {
                row.cpuid.to_string()
            } else {
                "-".into()
            };
            set(Col::Core, core.to_value());
        }
        if old.is_none_or(|a| a.mem != row.mem) {
            let percent = row.mem as f64 * 100. / self.tab.ctx.total_mem as f64;
            set(Col::Memory, fmt::bytes(row.mem as i64).to_value());
            set(
                Col::MemStyle,
                style(
                    Col::Memory,
                    band(percent, MEM_IDLE_BELOW, MEM_HOT_FROM),
                    percent,
                ),
            );
        }
        if old.is_none_or(|a| a.read_total != row.read_total) {
            set(Col::ReadTotal, fmt::bytes(row.read_total).to_value());
        }
        if old.is_none_or(|a| a.write_total != row.write_total) {
            set(Col::WriteTotal, fmt::bytes(row.write_total).to_value());
        }
        let rate_style = |rate| {
            cell_style(
                highlight.unwrap_or(if rate > 0.0 { Ink::Default } else { Ink::Idle }),
                NORMAL,
            )
            .to_value()
        };
        if old.is_none_or(|a| a.read_rate != row.read_rate) {
            set(Col::ReadRate, fmt::rate(row.read_rate).to_value());
            set(Col::ReadStyle, rate_style(row.read_rate));
        }
        if old.is_none_or(|a| a.write_rate != row.write_rate) {
            set(Col::WriteRate, fmt::rate(row.write_rate).to_value());
            set(Col::WriteStyle, rate_style(row.write_rate));
        }
        if old.is_none_or(|a| a.priority != row.priority) {
            set(Col::Priority, row.priority.to_string().to_value());
        }
        if old.is_none_or(|a| a.status != row.status) {
            set(Col::Status, row.status.to_value());
        }
        if old.is_none_or(|a| a.started != row.started) {
            set(Col::Started, row.started.as_ref().to_value());
        }
        if old.is_none_or(|a| a.cputime as i32 != row.cputime as i32) {
            set(Col::CpuTime, fmt::duration(row.cputime).to_value());
        }
        let gpu_bytes = |value: Option<u64>| {
            value.map_or_else(
                || Value::from_static_str(glib::gstr!("-")),
                |bytes| fmt::optional_bytes(Some(bytes)).to_value(),
            )
        };
        if old.is_none_or(|a| a.gpu_memory.vram != row.gpu_memory.vram) {
            set(Col::Vram, gpu_bytes(row.gpu_memory.vram));
        }
        if old.is_none_or(|a| a.gpu_memory.shared != row.gpu_memory.shared) {
            set(Col::GpuRam, gpu_bytes(row.gpu_memory.shared));
        }
        let count = self.columns.len() as i32;
        debug_assert!(count > 0 && self.columns.len() == self.values.len());
        // SAFETY: set always appends a column and matching typed value together.
        // Value is a transparent GValue wrapper. GTK copies the values in one
        // call and leaves the iterator, column indices and input values intact.
        unsafe {
            let iter: *const gtk::ffi::GtkTreeIter = iter.to_glib_none().0;
            let values = self.values.as_mut_ptr().cast::<glib::gobject_ffi::GValue>();
            match &self.store {
                Store::List(store) => gtk::ffi::gtk_list_store_set_valuesv(
                    store.to_glib_none().0,
                    iter.cast_mut(),
                    self.columns.as_mut_ptr(),
                    values,
                    count,
                ),
                Store::Tree(store) => gtk::ffi::gtk_tree_store_set_valuesv(
                    store.to_glib_none().0,
                    iter.cast_mut(),
                    self.columns.as_mut_ptr(),
                    values,
                    count,
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn row() -> ProcessRow {
        ProcessRow {
            pid: 1,
            start_ticks: 1,
            ppid: 0,
            name: "process".into(),
            name_key: "process".into(),
            user: "user".into(),
            cpu: 1.15,
            cpuid: 0,
            mem: 1_280,
            gpu_memory: Default::default(),
            read_total: 1_280,
            write_total: 1_280,
            read_rate: 1_280.0,
            write_rate: 1_280.0,
            priority: 0,
            status: "sleeping",
            create_time: 0,
            started: "12:00:00".into(),
            cputime: 0.0,
            pinned: false,
            highlight_color: None,
        }
    }

    #[test]
    fn snapshot_tracks_reordered_replaced_and_reused_pids() {
        let mut snapshot = Snapshot::default();
        let a = row();
        let b = ProcessRow { pid: 2, ..row() };
        snapshot.replace(vec![a.clone(), b.clone()]);
        snapshot.replace(vec![b.clone(), a.clone()]);
        assert_eq!(snapshot.get(&1).unwrap().pid, 1);
        snapshot.replace(vec![
            b,
            ProcessRow {
                start_ticks: 99,
                ..a.clone()
            },
        ]);
        assert_eq!(snapshot.get(&1).unwrap().start_ticks, 99);
        snapshot.replace(vec![a, ProcessRow { pid: 3, ..row() }]);
        assert!(snapshot.get(&2).is_none());
        assert_eq!(snapshot.get(&3).unwrap().pid, 3);
        // Even malformed input must produce one GTK row per PID.
        snapshot.replace(vec![
            row(),
            ProcessRow { pid: 2, ..row() },
            ProcessRow {
                start_ticks: 55,
                ..row()
            },
        ]);
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot.get(&1).unwrap().start_ticks, 55);
        assert_eq!(snapshot.get(&2).unwrap().pid, 2);
        snapshot.replace(Vec::new());
        assert!(snapshot.get(&3).is_none());
    }

    #[test]
    fn meters_follow_display_precision_and_refresh_at_memory_boundaries() {
        assert_eq!(meter_bits(0.04), 0);
        assert_eq!(meter_bits(10.01), 1 << 8);
        assert_eq!(meter_bits(10.1), 2 << 8);
        assert_eq!(meter_bits(300.0), 10 << 8);
        let total = 10 * 1024 * 1024;
        let a = ProcessRow {
            mem: total / 10,
            ..row()
        };
        let b = ProcessRow {
            mem: a.mem + 8192,
            ..a.clone()
        };
        assert!(same_display(&a, &b, total, 1.0, None));
        assert!(!same_display(&a, &b, total, 1.0, Some(Col::Memory)));
    }

    #[test]
    fn equal_cpu_values_preserve_pins_and_tie_breaks_and_bands_still_refresh() {
        let sort = Sort::default();
        let a = row();
        let mut b = ProcessRow {
            pid: a.pid + 1,
            ..a.clone()
        };
        assert!(sort.order(&a, &b).is_lt());
        b.pinned = true;
        assert!(sort.order(&a, &b).is_gt());

        for boundary in [CPU_IDLE_BELOW, CPU_HOT_FROM] {
            let before = ProcessRow {
                cpu: boundary - 0.01,
                ..a.clone()
            };
            let after = ProcessRow {
                cpu: boundary,
                ..a.clone()
            };
            assert_eq!(cpu_key(before.cpu), cpu_key(after.cpu));
            assert!(!same_display(&before, &after, 1 << 30, 1., None));
        }
    }

    #[test]
    fn scaled_cpu_refreshes_when_only_the_system_percentage_changes() {
        let mut a = row();
        a.cpu = 200.39;
        let mut b = a.clone();
        b.cpu = 200.41;
        assert!(same_display(&a, &b, 1 << 30, 1.0, None));
        assert!(!same_display(&a, &b, 1 << 30, 8.0, None));
    }

    #[test]
    fn refreshes_cpu_text_across_a_decimal_boundary() {
        let original = row();
        let mut updated = original.clone();
        updated.cpu = 1.16;
        assert!(!same_display(&original, &updated, 1 << 30, 1.0, None));

        updated.cpu = 1.14;
        assert!(same_display(&original, &updated, 1 << 30, 1.0, None));
    }

    #[test]
    fn refreshes_byte_columns_across_a_decimal_boundary() {
        let original = row();
        for updated in [
            ProcessRow {
                mem: 1_281,
                ..original.clone()
            },
            ProcessRow {
                read_total: 1_281,
                ..original.clone()
            },
            ProcessRow {
                write_total: 1_281,
                ..original.clone()
            },
            ProcessRow {
                read_rate: 1_281.0,
                ..original.clone()
            },
            ProcessRow {
                write_rate: 1_281.0,
                ..original.clone()
            },
        ] {
            assert!(!same_display(&original, &updated, 1 << 30, 1.0, None));
        }

        let mut updated = original.clone();
        updated.mem = 1_279;
        assert!(same_display(&original, &updated, 1 << 30, 1.0, None));
    }
}
