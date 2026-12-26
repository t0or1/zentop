use super::{Inner, ProcessRow, fmt};
use gtk::{
    gdk::{ModifierType, keys::constants as key},
    glib::Propagation,
    prelude::*,
};
use std::rc::Rc;

#[derive(Default, PartialEq, Debug)]
pub(super) enum Query {
    #[default]
    All,
    Name(String),
    Pid(Option<i32>),
    User(String),
}

impl Query {
    fn parse(input: &str) -> Self {
        let input = input.trim();
        if input.is_empty() {
            return Self::All;
        }
        if let Some((field, value)) = input.split_once(':') {
            if field.eq_ignore_ascii_case("pid") {
                return Self::Pid(value.trim().parse().ok().filter(|pid| *pid > 0));
            }
            if field.eq_ignore_ascii_case("user") {
                return Self::User(value.trim().to_owned());
            }
        }
        Self::Name(input.to_lowercase())
    }

    pub(super) fn is_empty(&self) -> bool {
        matches!(self, Self::All)
    }

    pub(super) fn matches(&self, row: &ProcessRow) -> bool {
        match self {
            Self::All => true,
            Self::Name(term) => row.name_key.contains(term),
            Self::Pid(pid) => *pid == Some(row.pid),
            Self::User(user) => row.user.as_ref() == user,
        }
    }
}

#[derive(Default)]
pub(super) struct Summary {
    matches: usize,
    cpu: f64,
    rss: u64,
}

impl Summary {
    pub(super) fn include(&mut self, row: &ProcessRow, query: &Query, expanded: bool) {
        if query.matches(row) {
            self.matches += 1;
            if expanded {
                self.cpu += row.cpu;
                self.rss = self.rss.saturating_add(row.mem);
            }
        }
    }
}

impl Inner {
    pub(super) fn connect_search(self: &Rc<Self>) {
        self.search
            .set_placeholder_text(Some("Filter by name, pid: or user:"));
        self.search.set_tooltip_text(Some("Ctrl+F · Name, pid:123 or user:alice\nTree view: Enter / Shift+Enter to cycle matches\nEsc clears search · Space pauses the focused table"));
        self.search.style_context().add_class("search-entry");
        let tab = Rc::downgrade(self);
        self.search.connect_changed(move |search| {
            let Some(tab) = tab.upgrade() else {
                return;
            };
            let query = Query::parse(&search.text());
            if query == *tab.query.borrow() {
                return;
            }
            tab.query.replace(query);
            if tab.tree_mode.get() {
                tab.find_in_tree(false);
            } else {
                tab.filter.borrow().refilter();
            }
            tab.update_count();
        });
        let tab = Rc::downgrade(self);
        self.search.connect_stop_search(move |search| {
            search.set_text("");
            if let Some(tab) = tab.upgrade() {
                tab.view.grab_focus();
            }
        });
        let tab = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            if let Some(tab) = tab.upgrade() {
                if tab.tree_mode.get() {
                    tab.find_in_tree(false);
                } else {
                    tab.view.grab_focus();
                }
            }
        });
        let tab = Rc::downgrade(self);
        self.search.connect_key_press_event(move |_, event| {
            if matches!(event.keyval(), key::Return | key::KP_Enter)
                && event.state().contains(ModifierType::SHIFT_MASK)
                && let Some(tab) = tab.upgrade()
                && tab.tree_mode.get()
            {
                tab.find_in_tree(true);
                return Propagation::Stop;
            }
            Propagation::Proceed
        });
    }

    pub(super) fn connect_keys(self: &Rc<Self>, pause: &gtk::ToggleButton) {
        if let Some(window) = self.ctx.window() {
            let tab = Rc::downgrade(self);
            window.connect_key_press_event(move |_, event| {
                if matches!(event.keyval(), key::f | key::F)
                    && event.state() & gtk::accelerator_get_default_mod_mask()
                        == ModifierType::CONTROL_MASK
                    && let Some(tab) = tab.upgrade()
                    && tab.root.is_mapped()
                {
                    tab.search.grab_focus();
                    tab.search.select_region(0, -1);
                    return Propagation::Stop;
                }
                Propagation::Proceed
            });
        }
        let pause = pause.downgrade();
        let tab = Rc::downgrade(self);
        self.view.connect_key_press_event(move |_, event| {
            let Some(tab) = tab.upgrade() else {
                return Propagation::Proceed;
            };
            let modifiers = event.state() & gtk::accelerator_get_default_mod_mask();
            match event.keyval() {
                key::space if modifiers.is_empty() => {
                    if let Some(button) = pause.upgrade() {
                        button.set_active(!button.is_active());
                    }
                }
                key::Escape if !tab.query.borrow().is_empty() => tab.search.set_text(""),
                key::Return | key::KP_Enter
                    if tab.tree_mode.get() && !tab.query.borrow().is_empty() =>
                {
                    tab.find_in_tree(modifiers.contains(ModifierType::SHIFT_MASK));
                }
                k if (modifiers - ModifierType::SHIFT_MASK).is_empty()
                    && k.to_unicode().is_some_and(|c| !c.is_control()) =>
                {
                    tab.search.grab_focus();
                    tab.search.set_position(-1);
                    if !tab.search.handle_event(event) {
                        return Propagation::Proceed;
                    }
                }
                _ => return Propagation::Proceed,
            }
            Propagation::Stop
        });
    }

    // Keep the tree intact. Search in display order, including collapsed
    // branches, only on a user action. Refreshes never jump to a reused PID.
    pub(super) fn find_in_tree(&self, backwards: bool) {
        let query = self.query.borrow();
        if query.is_empty() {
            return;
        }
        let slots = self.tree_slots.borrow();
        let selected = self.selected.get().and_then(|(pid, start)| {
            let slot = slots
                .get(&pid)
                .filter(|slot| slot.row.start_ticks == start)?;
            self.tree_store.path(&slot.iter)
        });
        // Use the next path in display order, wrapping once. No list of
        // matches to sort or retain between snapshots.
        let path = slots
            .values()
            .filter(|slot| query.matches(&slot.row))
            .filter_map(|slot| self.tree_store.path(&slot.iter))
            .min_by(|a, b| {
                let wraps = |p: &gtk::TreePath| {
                    selected
                        .as_ref()
                        .is_some_and(|sel| if backwards { p >= sel } else { p <= sel })
                };
                wraps(a)
                    .cmp(&wraps(b))
                    .then_with(|| if backwards { b.cmp(a) } else { a.cmp(b) })
            });
        drop(slots);
        let Some(path) = path.as_ref() else {
            self.view.selection().unselect_all();
            return;
        };
        let mut parent = path.clone();
        if path.depth() > 1 {
            parent.up();
            self.view.expand_to_path(&parent);
        }
        TreeViewExt::set_cursor(&self.view, path, None::<&gtk::TreeViewColumn>, false);
        self.view
            .scroll_to_cell(Some(path), None::<&gtk::TreeViewColumn>, false, 0.0, 0.0);
    }

    pub(super) fn update_count(&self) {
        let rows = self.current.borrow();
        let count = if self.tree_mode.get() {
            self.tree_slots.borrow().len()
        } else {
            self.slots.borrow().len()
        };
        let query = self.query.borrow();
        let expanded = self.count.is_active();
        let mut summary = Summary::default();
        if expanded || (self.tree_mode.get() && !query.is_empty()) {
            for row in rows.values().filter(|row| self.includes(row)) {
                summary.include(row, &query, expanded);
            }
        }
        self.show_count(summary, count);
    }

    pub(super) fn show_count(&self, summary: Summary, count: usize) {
        let expanded = self.count.is_active();
        let searching = !self.query.borrow().is_empty();
        let Summary { cpu, rss, .. } = summary;
        let matches = if !searching {
            count
        } else if !expanded && !self.tree_mode.get() {
            // The flat filter has already evaluated all changes in this snapshot.
            self.filter.borrow().iter_n_children(None) as usize
        } else {
            summary.matches
        };
        let empty = searching && matches == 0;
        if empty {
            super::ui::set_text(
                &self.match_hint,
                if self.tree_mode.get() {
                    "No matches in tree"
                } else {
                    "No matching processes"
                },
            );
        }
        if self.no_matches.get_visible() != empty {
            self.no_matches.set_visible(empty);
        }
        let key = (matches, searching, expanded);
        if self.last_count.replace(Some(key)) == Some(key) && !expanded {
            return;
        }
        let noun = match (searching, matches) {
            (true, 1) => "match",
            (true, _) => "matches",
            (false, 1) => "process",
            (false, _) => "processes",
        };
        let label = if expanded {
            let scale = if self.system_cpu.get() {
                "CPU SYS"
            } else {
                "CPU"
            };
            format!(
                "{matches} {noun}  ·  {scale} {}  ·  Σ RSS {}",
                fmt::one_decimal(cpu / self.cpu_divisor.get(), "%"),
                fmt::optional_bytes(Some(rss))
            )
        } else {
            format!("{matches} {noun}  ▸")
        };
        if self.count.label().as_deref() != Some(&label) {
            self.count.set_label(&label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Query;

    #[test]
    fn parse_once_and_keep_numeric_names_distinct_from_pids() {
        assert_eq!(Query::parse("  "), Query::All);
        assert_eq!(Query::parse(" 22 "), Query::Name("22".into()));
        assert_eq!(Query::parse("Foo:BAR"), Query::Name("foo:bar".into()));
        assert_eq!(Query::parse("PiD: 22"), Query::Pid(Some(22)));
        assert_eq!(Query::parse("USER:Alice "), Query::User("Alice".into()));
        for invalid in ["pid:", "pid:-1", "pid:0", "pid:22x", "pid:2147483648"] {
            assert_eq!(Query::parse(invalid), Query::Pid(None));
        }
    }
}
