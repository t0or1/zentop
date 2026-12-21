// A read-only view of application scopes. A process name or a process tree
// alone cannot identify an application instance.
use super::{Inner, ProcessRow, ProcessesTab, fmt, process_identity, ui};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    rc::Rc,
    time::{Duration, Instant},
};

type Id = (i32, i64);
type Membership = HashMap<Id, Option<String>>;
const TTL: Duration = Duration::from_secs(12);

#[cfg(any(test, unix))]
fn scope(text: &str) -> Option<String> {
    let path = text.lines().find_map(|l| l.strip_prefix("0::"))?;
    let (parent, unit) = path.rsplit_once('/')?;
    if !parent.ends_with("/app.slice") {
        return None;
    }
    let unit = unit.strip_prefix("app-")?;
    let (app, instance) = if let Some(name) = unit.strip_suffix(".scope") {
        name.rsplit_once('-')?
    } else {
        unit.strip_suffix(".service")?.rsplit_once('@')?
    };
    if app.is_empty() || instance.is_empty() || !instance.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    // Programs started inside a terminal or game launcher often inherit its
    // scope. Keep them separate unless they have their own application unit.
    let lower = app.to_ascii_lowercase();
    if [
        "terminal",
        "konsole",
        "kitty",
        "alacritty",
        "wezterm",
        "tilix",
        "xterm",
        "foot",
        "steam",
        "lutris",
        "bottles",
        "heroic",
        "proton",
        "wine",
    ]
    .iter()
    .any(|key| lower.contains(key))
    {
        return None;
    }
    Some(path.into())
}

#[cfg(windows)]
fn lookup((pid, ticks): Id) -> Option<String> {
    let path = crate::native::get_exe_path(pid)?;
    let exe = path.file_name()?.to_str()?.to_ascii_lowercase();
    if matches!(
        exe.as_str(),
        "svchost.exe" | "conhost.exe" | "dllhost.exe" | "rundll32.exe" | "taskhostw.exe"
    ) {
        return None;
    }
    (crate::process_scan::start_ticks(pid) == Some(ticks))
        .then(|| path.to_string_lossy().to_lowercase())
}
#[cfg(unix)]
fn lookup((pid, ticks): Id) -> Option<String> {
    let path = format!("/proc/{pid}/cgroup");
    let group = scope(&std::fs::read_to_string(path).ok()?)?;
    (crate::process_scan::start_ticks(pid) == Some(ticks)).then_some(group)
}

struct Entry {
    name: String,
    pid: i32,
    ticks: i64,
    cpu: f64,
    rss: u64,
    parent: Option<usize>,
    key: String,
}

fn entries<'a>(rows: impl Iterator<Item = &'a ProcessRow>, membership: &Membership) -> Vec<Entry> {
    let mut groups: BTreeMap<&str, Vec<&ProcessRow>> = BTreeMap::new();
    let mut single = Vec::new();
    for row in rows {
        if let Some(Some(path)) = membership.get(&process_identity(row)) {
            groups.entry(path).or_default().push(row);
        } else {
            single.push(row);
        }
    }
    let leaf = |r: &ProcessRow, parent| Entry {
        name: r.name.to_string(),
        pid: r.pid,
        ticks: r.start_ticks,
        cpu: r.cpu,
        rss: r.mem,
        parent,
        key: format!("{}:{}", r.pid, r.start_ticks),
    };
    let mut result = Vec::new();
    for (path, mut members) in groups {
        members.sort_unstable_by_key(|r| r.pid);
        let unit = std::path::Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(path);
        let title = unit
            .trim_start_matches("app-")
            .trim_end_matches(".scope")
            .trim_end_matches(".service");
        let index = result.len();
        result.push(Entry {
            name: format!("{title}   ·   {}", members.len()),
            pid: 0,
            ticks: 0,
            cpu: members.iter().map(|r| r.cpu).sum(),
            rss: members.iter().map(|r| r.mem).fold(0, u64::saturating_add),
            parent: None,
            key: path.into(),
        });
        result.extend(members.into_iter().map(|r| leaf(r, Some(index))));
    }
    single.sort_unstable_by(|a, b| a.name_key.cmp(&b.name_key).then(a.pid.cmp(&b.pid)));
    result.extend(single.into_iter().map(|r| leaf(r, None)));
    result
}

pub(super) struct Applications {
    view: gtk::TreeView,
    store: gtk::TreeStore,
    note: gtk::Label,
    membership: RefCell<Membership>,
    refreshed: Cell<Option<Instant>>,
    pending: Cell<bool>,
    keys: RefCell<Vec<(Entry, gtk::TreeIter)>>,
    chosen: Cell<Option<Id>>,
}

impl Applications {
    pub(super) fn update(self: &Rc<Self>, tab: &Rc<Inner>) {
        if self.pending.get() {
            return;
        }
        let rows = tab.current.borrow();
        let now = Instant::now();
        let mut cache = self.membership.borrow_mut();
        let full = self
            .refreshed
            .get()
            .is_none_or(|last| now.duration_since(last) >= TTL);
        cache.retain(|id, _| rows.get(&id.0).is_some_and(|r| process_identity(r) == *id));
        let missing: Vec<_> = rows
            .values()
            .map(process_identity)
            .filter(|id| full || !cache.contains_key(id))
            .collect();
        drop(cache);
        drop(rows);
        if missing.is_empty() {
            self.draw(tab);
            return;
        }
        if full {
            self.refreshed.set(Some(now));
        }
        self.pending.set(true);
        let weak = Rc::downgrade(self);
        let owner = Rc::downgrade(tab);
        glib::MainContext::ref_thread_default().spawn_local(async move {
            let groups = gio::spawn_blocking(move || {
                missing
                    .into_iter()
                    .map(|id| (id, lookup(id)))
                    .collect::<Membership>()
            })
            .await;
            if let (Some(state), Some(tab)) = (weak.upgrade(), owner.upgrade()) {
                state.pending.set(false);
                match groups {
                    Ok(groups) => state.membership.borrow_mut().extend(groups),
                    Err(_) => state.membership.borrow_mut().clear(),
                }
                state.draw(&tab);
            }
        });
    }

    fn draw(&self, tab: &Inner) {
        let rows = tab.current.borrow();
        let data = entries(rows.values(), &self.membership.borrow());
        let count = data.iter().filter(|e| e.pid == 0).count();
        ui::set_text(
            &self.note,
            &format!(
                "App groups  {count}   ·   Processes  {}   ·   Double-click a process to locate it",
                rows.len()
            ),
        );
        let mut keys = self.keys.borrow_mut();
        let changed = keys.len() != data.len()
            || keys
                .iter()
                .zip(&data)
                .any(|((old, _), e)| old.key != e.key || old.parent != e.parent);
        let selected = self
            .view
            .selection()
            .selected()
            .and_then(|(m, i)| m.value(&i, 5).get::<String>().ok());
        let mut expanded = std::collections::HashSet::new();
        if changed {
            for (old, iter) in keys.iter() {
                if old.pid == 0
                    && self
                        .store
                        .path(iter)
                        .is_some_and(|path| self.view.row_expanded(&path))
                {
                    expanded.insert(old.key.clone());
                }
            }
            self.store.clear();
            keys.clear();
        }
        // Cache the displayed value. Hotplug can change the system scale
        // while a process or an entire application keeps the same raw CPU.
        let divisor = tab.cpu_divisor.get();
        for (index, mut e) in data.into_iter().enumerate() {
            e.cpu /= divisor;
            if !changed {
                let old = &keys[index].0;
                if old.cpu == e.cpu && old.rss == e.rss && old.name == e.name {
                    continue;
                }
            }
            let cpu = fmt::one_decimal(e.cpu, "%");
            let mem = fmt::optional_bytes(Some(e.rss));
            if changed {
                let iter = self.store.append(e.parent.map(|i| &keys[i].1));
                let pid = if e.pid == 0 {
                    String::new()
                } else {
                    e.pid.to_string()
                };
                self.store.set(
                    &iter,
                    &[
                        (0, &e.name),
                        (1, &pid),
                        (2, &cpu),
                        (3, &mem),
                        (4, &e.ticks),
                        (5, &e.key),
                    ],
                );
                keys.push((e, iter));
            } else {
                let (old, iter) = &mut keys[index];
                self.store.set(iter, &[(0, &e.name), (2, &cpu), (3, &mem)]);
                *old = e;
            }
        }
        if changed {
            for (entry, iter) in keys.iter() {
                let key = &entry.key;
                if expanded.contains(key)
                    && let Some(path) = self.store.path(iter)
                {
                    self.view.expand_row(&path, false);
                }
                if Some(key) == selected.as_ref() {
                    self.view.selection().select_iter(iter);
                }
            }
        }
    }
}

impl Inner {
    pub(super) fn apps_button(self: &Rc<Self>) -> gtk::Button {
        let button = gtk::Button::with_label("APPS");
        button.style_context().add_class("tree-toggle");
        button.set_tooltip_text(Some(if cfg!(windows) {
            "Applications · Group by executable path"
        } else {
            "Applications · Group all processes with a dedicated app scope"
        }));
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(tab) = weak.upgrade() {
                tab.show_apps();
            }
        });
        button
    }
    fn show_apps(self: &Rc<Self>) {
        let dialog = gtk::Dialog::with_buttons(
            Some("ZENTOP · Applications"),
            self.ctx.window().as_ref(),
            gtk::DialogFlags::MODAL,
            &[("Close", gtk::ResponseType::Close)],
        );
        dialog.set_default_size(740, 520);
        let body = dialog.content_area();
        body.set_border_width(14);
        body.set_spacing(8);
        let note = ui::label(
            if cfg!(windows) {
                "Reading application groups…"
            } else {
                "Reading application scopes…"
            },
            "theme-name",
            0.,
        );
        body.pack_start(&note, false, false, 0);
        let store = gtk::TreeStore::new(&[
            String::static_type(),
            String::static_type(),
            String::static_type(),
            String::static_type(),
            i64::static_type(),
            String::static_type(),
        ]);
        let view = gtk::TreeView::with_model(&store);
        view.style_context().add_class("data-table");
        let cpu = if self.system_cpu.get() {
            "CPU SYS"
        } else {
            "CPU"
        };
        for (i, title) in ["APPLICATION / PROCESS", "PID", cpu, "Σ RSS"]
            .into_iter()
            .enumerate()
        {
            let col = gtk::TreeViewColumn::new();
            col.set_title(title);
            col.set_expand(i == 0);
            let renderer = gtk::CellRendererText::new();
            renderer.set_xalign(if i == 0 { 0. } else { 1. });
            if i == 0 {
                renderer.set_ellipsize(gtk::pango::EllipsizeMode::End);
                col.set_min_width(280);
            }
            gtk::prelude::TreeViewColumnExt::pack_start(&col, &renderer, true);
            gtk::prelude::TreeViewColumnExt::add_attribute(&col, &renderer, "text", i as i32);
            view.append_column(&col);
        }
        let scroll = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroll.add(&view);
        body.pack_start(&scroll, true, true, 0);
        body.pack_start(&ui::label(if self.paused.get(){"Paused snapshot   ·   Shared pages may count more than once."}else{"Ungrouped processes are listed individually. Shared pages may count more than once."},"theme-desc",0.),false,false,0);
        let state = Rc::new(Applications {
            store,
            view,
            note,
            membership: RefCell::default(),
            refreshed: Cell::default(),
            pending: Cell::default(),
            keys: RefCell::default(),
            chosen: Cell::default(),
        });
        let weak = Rc::downgrade(&state);
        let win = dialog.downgrade();
        state.view.connect_row_activated(move |view, path, _| {
            if let (Some(state), Some(win)) = (weak.upgrade(), win.upgrade())
                && let Some(iter) = state.store.iter(path)
            {
                if let Ok(pid) = state.store.value(&iter, 1).get::<String>().unwrap().parse() {
                    state.chosen.set(Some((
                        pid,
                        state.store.value(&iter, 4).get::<i64>().unwrap(),
                    )));
                    win.response(gtk::ResponseType::Accept);
                } else if !view.collapse_row(path) {
                    view.expand_row(path, false);
                }
            }
        });
        self.apps.replace(Rc::downgrade(&state));
        state.update(self);
        dialog.show_all();
        dialog.run();
        let chosen = state.chosen.get();
        drop(state);
        // SAFETY: all references used by the async update are weak.
        unsafe {
            dialog.destroy();
        }
        if let Some(id) = chosen {
            let tab = ProcessesTab {
                inner: self.clone(),
            };
            if !tab.reveal(id) {
                self.ctx.show_error("Process ended or no longer visible.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes_keep_instances_separate_and_skip_ambiguous_launchers() {
        let parse = |s: &str| scope(&format!("0::/user.slice/app.slice/{s}\n"));
        let a = parse("app-org.mozilla.firefox-44.scope").unwrap();
        let b = parse("app-org.mozilla.firefox-45.scope").unwrap();
        assert_ne!(a, b);
        assert!(parse("app-flatpak-org.mozilla.firefox-100.scope").is_some());
        assert!(parse("app-browser@abcdef.service").is_some());
        for s in [
            "app-kitty-13.scope",
            "app-Steam-11.scope",
            "app-proton-3.scope",
            "app-org.gnome.Terminal-2.scope",
            "app-browser.service",
            "session-3.scope",
            "app-X-3.scope/sub",
        ] {
            assert!(parse(s).is_none());
        }
        assert!(scope("0::/system.slice/app-a-3.scope").is_none());
        let rows = [1, 2, 3, 4].map(|pid| ProcessRow {
            pid,
            cpu: 2.,
            mem: 80,
            ..super::super::tests::row()
        });
        let map = HashMap::from([
            ((1, 1), Some(a.clone())),
            ((2, 1), Some(a)),
            ((3, 1), Some(b.clone())),
            ((4, 2), Some(b)),
        ]);
        let view = entries(rows.iter(), &map);
        assert_eq!(view.len(), 6);
        assert_eq!((view[0].rss, view[0].cpu), (160, 4.));
        assert_eq!(view[5].parent, None);
    }
}
