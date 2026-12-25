use super::{COLUMNS, Col, Inner, Sort};
use gtk::prelude::*;
use serde_json::{Value, json};
use std::rc::Rc;

impl Inner {
    fn column(&self, kind: Col) -> &gtk::TreeViewColumn {
        &self.columns[COLUMNS.iter().position(|c| c.0 == kind).unwrap()]
    }

    pub(super) fn gpu_memory_enabled(&self) -> bool {
        self.column(Col::Vram).is_visible() || self.column(Col::GpuRam).is_visible()
    }

    fn fallback_sort(&self) -> Sort {
        if self.column(Col::Cpu).is_visible() {
            Sort::default()
        } else {
            Sort {
                column: Col::Process,
                reverse: false,
            }
        }
    }

    fn update_headers(&self) {
        let cpu = self.column(Col::Cpu);
        let (title, scale) = if self.system_cpu.get() {
            (
                "CPU SYS",
                "100% = all online logical CPUs. Affinity and quotas do not change this scale.",
            )
        } else {
            (
                "CPU",
                "100% = one logical CPU. Multithreaded processes can exceed 100%.",
            )
        };
        cpu.set_title(title);
        if let Some(button) = cpu.button() {
            button.set_tooltip_text(Some(scale));
        }
        if let Some(button) = self.column(Col::Memory).button() {
            button.set_tooltip_text(Some(
                "Resident memory (RSS). Shared pages can appear in multiple processes.",
            ));
        }
    }

    pub(super) fn load_columns(&self, settings: &Value) {
        self.restoring.set(true);
        let order = settings["order"].as_array();
        let visible = settings["visible"].as_array();
        let mut indices = std::array::from_fn::<_, { COLUMNS.len() }, _>(|i| i);
        indices.sort_by_key(|&i| {
            order
                .and_then(|ids| ids.iter().position(|id| id == COLUMNS[i].2))
                .unwrap_or(usize::MAX)
        });
        let mut previous = None;
        let mut sort = None;
        for i in indices {
            let (kind, _, id) = COLUMNS[i];
            let column = &self.columns[i];
            self.view.move_column_after(column, previous);
            previous = Some(column);
            let default_visible = !matches!(kind, Col::Pid | Col::Vram | Col::GpuRam)
                && !(cfg!(windows) && matches!(kind, Col::Core));
            let show = kind == Col::Process
                || visible.map_or(default_visible, |ids| ids.iter().any(|v| v == id));
            column.set_visible(show);
            if show && settings["sort"] == id {
                sort = Some(Sort {
                    column: kind,
                    reverse: settings["descending"].as_bool().unwrap_or(!kind.is_text()),
                });
            }
        }
        self.sort.set(sort.unwrap_or_else(|| self.fallback_sort()));
        self.system_cpu
            .set(settings["system_cpu"].as_bool().unwrap_or(false));
        self.indicators
            .set(settings["indicators"].as_bool().unwrap_or(false));
        self.update_headers();
        self.update_sort_indicators();
        self.restoring.set(false);
    }

    pub(super) fn save_columns(&self) {
        if self.restoring.get() {
            return;
        }
        let columns = self.view.columns();
        if columns.len() != COLUMNS.len() {
            return;
        }
        let sort = self.sort.get();
        let mut order = Vec::new();
        let mut visible = Vec::new();
        let mut sort_key = None;
        for column in columns {
            let Some(i) = self.columns.iter().position(|c| *c == column) else {
                return;
            };
            let (kind, _, id) = COLUMNS[i];
            order.push(id);
            if column.is_visible() {
                visible.push(id);
                if sort.column == kind {
                    sort_key = Some(id);
                }
            }
        }
        if let Err(error) = self.config.save_process_table(json!({
            "order": order, "visible": visible, "sort": sort_key,
            "indicators": self.indicators.get(), "descending": sort.reverse, "system_cpu": self.system_cpu.get(),
        })) {
            self.ctx.show_error(&format!("Could not save the table layout. Changes apply to this session only.\n\n{error}"));
        }
    }

    pub(super) fn column_menu(self: &Rc<Self>) -> gtk::MenuButton {
        let button = gtk::MenuButton::new();
        button.set_label("COLUMNS");
        button.set_tooltip_text(Some(
            "Choose columns and CPU scale. Drag headers to reorder.",
        ));
        button.style_context().add_class("tree-toggle");
        let menu = gtk::Menu::new();
        let mut checks = Vec::new();
        for (&(kind, title, _), column) in COLUMNS.iter().zip(&self.columns) {
            if let Some(header) = column.button() {
                let popup = menu.downgrade();
                header.connect_button_press_event(move |_, event| {
                    if event.button() == 3
                        && let Some(menu) = popup.upgrade()
                    {
                        menu.popup_at_pointer(Some(event));
                        return gtk::glib::Propagation::Stop;
                    }
                    gtk::glib::Propagation::Proceed
                });
            }
            if kind == Col::Process {
                continue;
            }
            let check = gtk::CheckMenuItem::with_label(title);
            check.set_tooltip_text(kind.gpu_tooltip());
            check.set_active(column.is_visible());
            let tab = Rc::downgrade(self);
            check.connect_toggled(move |check| {
                let Some(tab) = tab.upgrade() else {
                    return;
                };
                let column = tab.column(kind);
                if column.is_visible() == check.is_active() {
                    return;
                }
                // A single scan supplies both GPU columns.
                let start_gpu = check.is_active()
                    && matches!(kind, Col::Vram | Col::GpuRam)
                    && !tab.gpu_memory_enabled();
                column.set_visible(check.is_active());
                if start_gpu {
                    tab.refresh_display();
                }
                if !check.is_active() && tab.sort.get().column == kind {
                    tab.sort.set(tab.fallback_sort());
                    tab.update_sort_indicators();
                    tab.render_snapshot();
                }
                tab.save_columns();
            });
            menu.append(&check);
            checks.push((kind, check));
        }
        menu.append(&gtk::SeparatorMenuItem::new());
        let system = gtk::CheckMenuItem::with_label("CPU as % of system");
        system.set_active(self.system_cpu.get());
        let tab = Rc::downgrade(self);
        system.connect_toggled(move |check| {
            if let Some(tab) = tab.upgrade()
                && tab.system_cpu.replace(check.is_active()) != check.is_active()
            {
                tab.update_headers();
                tab.render_snapshot();
                tab.save_columns();
            }
        });
        menu.append(&system);
        let bars = gtk::CheckMenuItem::with_label("Usage bars on sorted CPU or memory");
        bars.set_tooltip_text(Some(
            "10 steps · Full bar = 100% on the selected CPU scale or 100% of physical RAM",
        ));
        bars.set_active(self.indicators.get());
        let tab = Rc::downgrade(self);
        bars.connect_toggled(move |item| {
            if let Some(tab) = tab.upgrade()
                && tab.indicators.replace(item.is_active()) != item.is_active()
            {
                tab.render_snapshot();
                tab.save_columns();
            }
        });
        menu.append(&bars);
        let reset = gtk::MenuItem::with_label("Reset columns and sort");
        let tab = Rc::downgrade(self);
        reset.connect_activate(move |_| {
            if let Some(tab) = tab.upgrade() {
                tab.load_columns(&Value::Null);
                tab.render_snapshot();
                tab.save_columns();
            }
        });
        menu.append(&reset);
        let tab = Rc::downgrade(self);
        menu.connect_show(move |_| {
            if let Some(tab) = tab.upgrade() {
                for (kind, check) in &checks {
                    check.set_active(tab.column(*kind).is_visible());
                }
                system.set_active(tab.system_cpu.get());
                bars.set_active(tab.indicators.get());
            }
        });
        menu.show_all();
        button.set_popup(Some(&menu));
        let tab = Rc::downgrade(self);
        self.view.connect_columns_changed(move |_| {
            if let Some(tab) = tab.upgrade() {
                tab.save_columns();
            }
        });
        button
    }
}
