use crate::{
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
use std::{
    cell::{Cell, RefCell},
    cmp::Ordering,
    collections::{HashMap, HashSet},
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
const COLUMNS: [(Col, &str); 15] = [
    (Col::Process, "PROCESS"),
    (Col::User, "USER"),
    (Col::Cpu, "CPU"),
    (Col::Core, "CORE"),
    (Col::Memory, "MEMORY"),
    (Col::Vram, "VRAM"),
    (Col::GpuRam, "GPU RAM"),
    (Col::ReadTotal, "READ TOTAL"),
    (Col::WriteTotal, "WRITE TOTAL"),
    (Col::ReadRate, "READ /S"),
    (Col::WriteRate, "WRITE /S"),
    (Col::Priority, "PRIORITY"),
    (Col::Status, "STATUS"),
    (Col::Started, "STARTED"),
    (Col::CpuTime, "CPU TIME"),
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

struct FlatSlot {
    row: ProcessRow,
    iter: gtk::TreeIter,
}

struct TreeSlot {
    parent: Option<i32>,
    position: i32,
    previous: Option<i32>,
    row: ProcessRow,
    iter: gtk::TreeIter,
}

struct Inner {
    ctx: Rc<AppContext>,
    refresh: Rc<dyn Fn()>,
    actions: ProcessActions,
    root: gtk::Box,
    view: gtk::TreeView,
    columns: Vec<gtk::TreeViewColumn>,
    search: gtk::SearchEntry,
    count: gtk::Label,
    flat_store: gtk::ListStore,
    tree_store: gtk::TreeStore,
    filter: RefCell<gtk::TreeModelFilter>,
    current: RefCell<HashMap<i32, ProcessRow>>,
    slots: RefCell<Vec<FlatSlot>>,
    tree_slots: RefCell<HashMap<i32, TreeSlot>>,
    expanded: RefCell<HashSet<i32>>,
    selected: Cell<Option<(i32, i64)>>,
    search_text: RefCell<String>,
    filter_mode: Cell<FilterMode>,
    sort: Cell<Sort>,
    tree_mode: Cell<bool>,
    paused: Cell<bool>,
    gpu_memory_enabled: Cell<bool>,
    rebuilding: Cell<bool>,
    widths_locked: Cell<bool>,
    width_lock_pending: Cell<bool>,
    last_count: Cell<Option<usize>>,
}

impl ProcessesTab {
    pub fn new(ctx: Rc<AppContext>, refresh: impl Fn() + 'static) -> Self {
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
        let columns = COLUMNS
            .iter()
            .map(|&(kind, title)| {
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
                column.set_expand(kind == Col::Process);
                column.set_clickable(true);
                view.append_column(&column);
                if let Some(tooltip) = kind.gpu_tooltip() {
                    column.set_sizing(gtk::TreeViewColumnSizing::Fixed);
                    column.set_fixed_width(94);
                    column.set_visible(false);
                    if let Some(button) = column.button() {
                        button.set_tooltip_text(Some(tooltip));
                    }
                }
                column
            })
            .collect();
        let search = gtk::SearchEntry::new();
        let count = ui::label("", "zt-count", 0.0);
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
                root,
                view,
                columns,
                search,
                count,
                flat_store,
                tree_store,
                filter: RefCell::new(filter),
                current: RefCell::default(),
                slots: RefCell::default(),
                tree_slots: RefCell::default(),
                expanded: RefCell::default(),
                selected: Cell::new(None),
                search_text: RefCell::default(),
                filter_mode: Cell::default(),
                sort: Cell::default(),
                tree_mode: Cell::default(),
                paused: Cell::default(),
                gpu_memory_enabled: Cell::default(),
                rebuilding: Cell::default(),
                widths_locked: Cell::default(),
                width_lock_pending: Cell::default(),
                last_count: Cell::new(None),
            }
        });
        inner.bind_filter(&inner.filter.borrow());
        inner.build_toolbar();
        inner.connect_table();
        let scroller = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroller.set_vexpand(true);
        scroller.set_margin_start(12);
        scroller.set_margin_end(12);
        scroller.add(&inner.view);
        inner.root.pack_start(&scroller, true, true, 0);
        Self { inner }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    pub fn paused(&self) -> bool {
        self.inner.paused.get()
    }

    pub fn gpu_memory_enabled(&self) -> bool {
        self.inner.gpu_memory_enabled.get()
    }

    pub fn apply(&self, rows: Vec<ProcessRow>) {
        if !self.paused() {
            self.inner.apply(rows);
        }
    }

    pub fn invalidate(&self) {
        self.inner.view.queue_draw();
    }
}

impl Inner {
    fn build_toolbar(self: &Rc<Self>) {
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        ui::margins(&bar, 20, 20, 12, 10);
        let combo = gtk::ComboBoxText::new();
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
        bar.pack_start(&combo, false, false, 0);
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
        self.search
            .set_placeholder_text(Some("Filter by process name..."));
        self.search.style_context().add_class("search-entry");
        self.search.connect_search_changed({
            let tab = Rc::downgrade(self);
            move |search| {
                if let Some(tab) = tab.upgrade() {
                    tab.search_text.replace(search.text().trim().to_lowercase());
                    let filter = tab.filter.borrow().clone();
                    filter.refilter();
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
        bar.pack_start(&pause, false, false, 0);
        let gpu_memory = gtk::ToggleButton::with_label("GPU MEMORY");
        gpu_memory.style_context().add_class("tree-toggle");
        gpu_memory.set_tooltip_text(Some(
            "Show VRAM and shared GPU RAM per process when reported by the driver",
        ));
        gpu_memory.connect_toggled({
            let tab = Rc::downgrade(self);
            move |button| {
                if let Some(tab) = tab.upgrade() {
                    tab.set_gpu_memory_enabled(button.is_active());
                }
            }
        });
        bar.pack_start(&gpu_memory, false, false, 0);
        self.root.pack_start(&bar, false, false, 0);
    }

    fn set_gpu_memory_enabled(self: &Rc<Self>, enabled: bool) {
        self.gpu_memory_enabled.set(enabled);
        for (&(kind, _), column) in COLUMNS.iter().zip(&self.columns) {
            if kind.gpu_tooltip().is_some() {
                column.set_visible(enabled);
            }
        }
        if enabled {
            self.refresh_display();
        } else if self.sort.get().column.gpu_tooltip().is_some() {
            self.sort.set(Sort::default());
            self.update_sort_indicators();
            self.render_snapshot();
        }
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
                {
                    tab.expanded.borrow_mut().insert(pid_at(&model, iter));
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
        for (&(kind, _), column) in COLUMNS.iter().zip(&self.columns) {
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
                        tab.update_sort_indicators();
                        tab.render_snapshot();
                    }
                }
            });
        }
        self.update_sort_indicators();
    }

    fn bind_filter(self: &Rc<Self>, filter: &gtk::TreeModelFilter) {
        let tab = Rc::downgrade(self);
        filter.set_visible_func(move |model, iter| {
            let Some(tab) = tab.upgrade() else {
                return false;
            };
            let query = tab.search_text.borrow();
            query.is_empty()
                || tab
                    .current
                    .borrow()
                    .get(&pid_at(model, iter))
                    .is_some_and(|row| row.name_key.contains(query.as_str()))
        });
    }

    fn set_tree_mode(self: &Rc<Self>, on: bool) {
        // Detaching the old model clears GTK's selection. Keep its process identity.
        self.rebuilding.set(true);
        self.tree_mode.set(on);
        self.search.set_sensitive(!on);
        if on {
            self.search_text.borrow_mut().clear();
            self.search.set_text("");
        }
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
        for (&(kind, _), column) in COLUMNS.iter().zip(&self.columns) {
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
            FilterMode::Active => matches!(row.status, "running" | "sleeping"),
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
            current.clear();
            current.extend(all.into_iter().map(|row| (row.pid, row)));
        }
        self.render_snapshot();
    }

    fn render_snapshot(self: &Rc<Self>) {
        let mut count = 0;
        {
            let config = self.ctx.process_config.borrow();
            let mut current = self.current.borrow_mut();
            for row in current.values_mut().filter(|row| self.includes(row)) {
                count += 1;
                let (pinned, highlight) = config.style(&row.name);
                row.pinned = pinned;
                if row.highlight_color.as_deref() != highlight {
                    row.highlight_color = highlight.map(str::to_owned);
                }
            }
        }
        let rows = self.current.borrow();
        if self.last_count.replace(Some(count)) != Some(count) {
            self.count.set_label(&format!("{count} processes"));
        }
        self.rebuilding.set(true);
        if self.tree_mode.get() {
            self.apply_tree(&rows, count);
        } else {
            self.apply_flat(&rows, count);
        }
        self.rebuilding.set(false);
    }

    fn apply_flat(self: &Rc<Self>, rows: &HashMap<i32, ProcessRow>, count: usize) {
        let mut slots = self.slots.borrow_mut();
        // Start from the last display order when membership is unchanged.
        // Rust's sort handles an already ordered slice in linear time.
        let mut order = Vec::with_capacity(count);
        if slots.len() == count {
            for slot in slots.iter() {
                let Some(row) = rows.get(&slot.row.pid).filter(|row| self.includes(row)) else {
                    break;
                };
                order.push(row);
            }
        }
        if order.len() != count {
            order.clear();
            order.extend(rows.values().filter(|row| self.includes(row)));
        }
        self.sort.get().sort(&mut order);
        // ListStore keeps each iterator valid until its own row is removed.
        let keep = order.len().min(slots.len());
        for slot in slots.drain(keep..).rev() {
            self.flat_store.remove(&slot.iter);
        }
        let mut selected_path = None;
        for (i, row) in order.into_iter().enumerate() {
            if let Some(slot) = slots.get_mut(i) {
                if slot.row.pid != row.pid || !same_display(&slot.row, row, self.ctx.total_mem) {
                    Store::List(&self.flat_store).write(&slot.iter, values_for(&self.ctx, row));
                    slot.row = row.clone();
                }
            } else {
                let iter = self.flat_store.append();
                Store::List(&self.flat_store).write(&iter, values_for(&self.ctx, row));
                slots.push(FlatSlot {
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
        for (&(kind, _), column) in COLUMNS.iter().zip(&self.columns) {
            if kind.gpu_tooltip().is_some() {
                continue;
            }
            let width = column.width();
            column.set_sizing(gtk::TreeViewColumnSizing::Fixed);
            column.set_fixed_width(if kind == Col::Process { 200 } else { width + 8 });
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

    fn tree_parent(&self, row: &ProcessRow, rows: &HashMap<i32, ProcessRow>) -> Option<i32> {
        (row.ppid != row.pid
            && rows
                .get(&row.ppid)
                .is_some_and(|parent| self.includes(parent)))
        .then_some(row.ppid)
    }

    fn apply_tree(&self, rows: &HashMap<i32, ProcessRow>, count: usize) {
        let mut slots = self.tree_slots.borrow_mut();
        let sort = self.sort.get();
        if slots.len() == count && self.update_tree(rows, &mut slots) {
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

        slots.clear();
        self.tree_store.clear();
        let selected = self.selected.get();
        let mut selected_path = None;
        let mut reopen = Vec::new();
        let expanded = self.expanded.borrow();
        for (index, entry) in order.iter().enumerate() {
            let row = entry.row;
            let parent = entry.parent.map(|pid| &slots[&pid].iter);
            let iter = self.tree_store.append(parent);
            Store::Tree(&self.tree_store).write(&iter, values_for(&self.ctx, row));
            if expanded.contains(&row.pid)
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
                    previous: entry.previous,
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
        rows: &HashMap<i32, ProcessRow>,
        slots: &mut HashMap<i32, TreeSlot>,
    ) -> bool {
        let sort = self.sort.get();
        let mut changed: HashMap<Option<i32>, Vec<&ProcessRow>> = HashMap::new();
        for slot in slots.values() {
            let Some(row) = rows.get(&slot.row.pid) else {
                return false;
            };
            if !self.includes(row)
                || row.start_ticks != slot.row.start_ticks
                || (row.ppid != slot.row.ppid && self.tree_parent(row, rows) != slot.parent)
            {
                return false;
            }
            if let Some(prev) = slot.previous
                && let Some(prev) = rows.get(&prev)
                && sort.order(prev, row).is_gt()
            {
                changed.entry(slot.parent).or_default();
            }
        }
        for slot in slots.values_mut() {
            let row = &rows[&slot.row.pid];
            if let Some(group) = changed.get_mut(&slot.parent) {
                group.push(row);
            }
            if !same_display(&slot.row, row, self.ctx.total_mem) {
                Store::Tree(&self.tree_store).write(&slot.iter, values_for(&self.ctx, row));
                slot.row = row.clone();
            }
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
                previous = Some(row.pid);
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
            Col::Process => a.name_key.cmp(&b.name_key),
            Col::User => a.user.cmp(&b.user),
            Col::Status => a.status.cmp(b.status),
            Col::Started => a.create_time.cmp(&b.create_time),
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

fn same_display(a: &ProcessRow, b: &ProcessRow, total_mem: u64) -> bool {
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
        && fmt::same_one_decimal(a.cpu, b.cpu)
        && band(a.cpu, CPU_IDLE_BELOW, CPU_HOT_FROM) == band(b.cpu, CPU_IDLE_BELOW, CPU_HOT_FROM)
        && (a.cputime as i32) == (b.cputime as i32)
        && (a.mem == b.mem
            || (fmt::same_bytes(a.mem as i64, b.mem as i64)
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

fn values_for(ctx: &AppContext, row: &ProcessRow) -> [Value; N_COLUMNS] {
    let bg = row.highlight_color.as_deref();
    let mem_percent = row.mem as f64 * 100.0 / ctx.total_mem as f64;
    let cpu_band = band(row.cpu, CPU_IDLE_BELOW, CPU_HOT_FROM);
    let mem_band = band(mem_percent, MEM_IDLE_BELOW, MEM_HOT_FROM);
    let highlight = bg.map(fmt::contrast_ink);
    let plain = highlight.unwrap_or(Ink::Default);
    let rate_ink = |rate| highlight.unwrap_or(if rate > 0.0 { Ink::Default } else { Ink::Idle });
    let core = if row.cpuid >= 0 {
        row.cpuid.to_string()
    } else {
        "-".into()
    };
    let pin = if row.pinned { ctx.pin_icon } else { None };
    let gpu_bytes = |value: Option<u64>| {
        value.map_or_else(
            || Value::from_static_str(glib::gstr!("-")),
            |bytes| fmt::optional_bytes(Some(bytes)).to_value(),
        )
    };
    [
        row.pid.to_value(),
        row.name.as_ref().to_value(),
        row.user.as_ref().to_value(),
        fmt::one_decimal(row.cpu, "%").to_value(),
        core.to_value(),
        fmt::bytes(row.mem as i64).to_value(),
        fmt::bytes(row.read_total).to_value(),
        fmt::bytes(row.write_total).to_value(),
        fmt::rate(row.read_rate).to_value(),
        fmt::rate(row.write_rate).to_value(),
        row.priority.to_string().to_value(),
        row.status.to_value(),
        row.started.as_ref().to_value(),
        fmt::duration(row.cputime).to_value(),
        bg.to_value(),
        pin.to_value(),
        cell_style(plain, NORMAL).to_value(),
        cell_style(plain, if row.pinned { SEMIBOLD } else { NORMAL }).to_value(),
        cell_style(
            highlight.unwrap_or(cpu_band),
            if cpu_band == Ink::Hot { BOLD } else { NORMAL },
        )
        .to_value(),
        cell_style(
            highlight.unwrap_or(mem_band),
            if mem_band == Ink::Hot { BOLD } else { NORMAL },
        )
        .to_value(),
        cell_style(rate_ink(row.read_rate), NORMAL).to_value(),
        cell_style(rate_ink(row.write_rate), NORMAL).to_value(),
        gpu_bytes(row.gpu_memory.vram),
        gpu_bytes(row.gpu_memory.shared),
    ]
}

enum Store<'a> {
    List(&'a gtk::ListStore),
    Tree(&'a gtk::TreeStore),
}

impl Store<'_> {
    fn write(self, iter: &gtk::TreeIter, mut values: [Value; N_COLUMNS]) {
        let mut columns: [i32; N_COLUMNS] = std::array::from_fn(|i| i as i32);
        // SAFETY: both stores are built with the exact schema of values_for.
        // Value is a transparent GValue wrapper. GTK copies the values in one
        // call and leaves the iterator, column indices and input values intact.
        unsafe {
            let iter: *const gtk::ffi::GtkTreeIter = iter.to_glib_none().0;
            let values = values.as_mut_ptr().cast::<glib::gobject_ffi::GValue>();
            match self {
                Self::List(store) => gtk::ffi::gtk_list_store_set_valuesv(
                    store.to_glib_none().0,
                    iter.cast_mut(),
                    columns.as_mut_ptr(),
                    values,
                    N_COLUMNS as i32,
                ),
                Self::Tree(store) => gtk::ffi::gtk_tree_store_set_valuesv(
                    store.to_glib_none().0,
                    iter.cast_mut(),
                    columns.as_mut_ptr(),
                    values,
                    N_COLUMNS as i32,
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> ProcessRow {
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
    fn refreshes_cpu_text_across_a_decimal_boundary() {
        let original = row();
        let mut updated = original.clone();
        updated.cpu = 1.16;
        assert!(!same_display(&original, &updated, 1 << 30));

        updated.cpu = 1.14;
        assert!(same_display(&original, &updated, 1 << 30));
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
            assert!(!same_display(&original, &updated, 1 << 30));
        }

        let mut updated = original.clone();
        updated.mem = 1_279;
        assert!(same_display(&original, &updated, 1 << 30));
    }
}
