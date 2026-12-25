use crate::{
    counters::Query,
    util::{fmt, ui},
};
use gtk::prelude::*;
use std::{cell::RefCell, path::Path};
pub(super) struct Pressure {
    expander: gtk::Expander,
    fields: Vec<gtk::Label>,
    query: RefCell<Option<Query>>,
}
impl Pressure {
    pub(super) fn new(parent: &gtk::Box, _: &Path) -> Option<Self> {
        let expander = gtk::Expander::new(Some("WINDOWS  ·  RESOURCE QUEUES"));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        let mut fields = vec![];
        for name in ["CPU QUEUE", "PAGES IN / S", "DISK QUEUE"] {
            line.pack_start(&ui::section_label(name), false, false, 0);
            let field = ui::label("—", "props-value", 0.);
            line.pack_start(&field, true, true, 0);
            fields.push(field);
        }
        expander.style_context().add_class("zt-island");
        expander.add(&line);
        parent.pack_start(&expander, false, false, 0);
        Some(Self {
            expander,
            fields,
            query: RefCell::new(None),
        })
    }
    pub(super) fn refresh(&self) {
        if !self.expander.is_expanded() {
            self.query.take();
            return;
        }
        let mut slot = self.query.borrow_mut();
        let query = slot.get_or_insert_with(|| {
            Query::new(&[
                r"\System\Processor Queue Length",
                r"\Memory\Pages Input/sec",
                r"\PhysicalDisk(_Total)\Current Disk Queue Length",
            ])
        });
        let ok = query.collect();
        for (i, label) in self.fields.iter().enumerate() {
            let value = if ok { query.single(i) } else { None };
            ui::set_text(
                label,
                &value.map_or_else(|| "—".into(), |v| fmt::one_decimal(v, "")),
            );
        }
    }
}
