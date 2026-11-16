use crate::{
    graphs::{PieGraph, Slice},
    process_scan::ProcessRow,
    util::{AppContext, ui},
    widgets::Legend,
};
use gtk::prelude::*;
use std::{cell::RefCell, fmt::Write};

const TOP_N: usize = 7;

pub struct PieTab {
    widget: gtk::Box,
    pie: PieGraph,
    legend: Legend,
    total_mem: u64,
    last_key: RefCell<String>,
}

impl PieTab {
    pub fn new(ctx: &AppContext) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 32);
        ui::margins(&widget, 20, 20, 20, 20);
        let pie = PieGraph::new(ctx.theme.clone());
        pie.widget().set_hexpand(true);
        pie.widget().set_vexpand(true);
        widget.pack_start(pie.widget(), true, true, 0);
        let side = gtk::Box::new(gtk::Orientation::Vertical, 10);
        side.set_size_request(320, -1);
        side.pack_start(
            &ui::section_label("TOP CONSUMERS  ·  CPU% + MEM%"),
            false,
            false,
            0,
        );
        let legend = Legend::new(ctx, TOP_N + 1);
        side.pack_start(legend.widget(), false, false, 0);
        widget.pack_start(&side, false, false, 0);
        Self {
            widget,
            pie,
            legend,
            total_mem: ctx.total_mem.max(1),
            last_key: RefCell::default(),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    pub fn apply(&self, rows: &[ProcessRow]) {
        let slices = ranked(rows, self.total_mem);
        let key = slices_key(&slices);
        {
            let mut last = self.last_key.borrow_mut();
            if *last == key {
                return;
            }
            *last = key;
        }
        self.legend.update(&slices, false);
        self.pie.set_slices(slices);
    }

    pub fn redraw(&self) {
        self.last_key.borrow_mut().clear();
        self.pie.widget().queue_draw();
        self.legend.redraw_swatches();
    }
}

fn ranked(rows: &[ProcessRow], total_mem: u64) -> Vec<Slice> {
    let mut scored: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            let score = row.cpu + row.mem as f64 * 100.0 / total_mem as f64;
            (score > 0.0).then_some((row, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let top = scored.len().min(TOP_N);
    let (leaders, tail) = scored.split_at(top);
    let mut slices = Vec::with_capacity(top + 1);
    for &(row, value) in leaders {
        let slice = if leaders
            .iter()
            .any(|(other, _)| other.pid != row.pid && other.name == row.name)
        {
            Slice::new(format!("{} · {}", row.name, row.pid), value)
        } else {
            Slice::new(row.name.as_ref(), value)
        };
        slices.push(slice);
    }
    let others = tail.iter().map(|(_, value)| value).sum::<f64>();
    if others > 0.05 {
        let mut slice = Slice::new(format!("Others ({})", tail.len()), others);
        slice.other = true;
        slices.push(slice);
    }
    slices
}

fn slices_key(slices: &[Slice]) -> String {
    let total = slices.iter().map(|slice| slice.value).sum::<f64>();
    let mut key = String::new();
    for slice in slices {
        let share = if total > 0.0 {
            slice.value / total * 1000.0
        } else {
            0.0
        };
        let _ = write!(key, "{}\x1f{share:.0}\x1e", slice.label);
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: i32, name: &str, cpu: f64, mem: u64) -> ProcessRow {
        ProcessRow {
            pid,
            start_ticks: 0,
            ppid: 0,
            name: name.into(),
            name_key: name.into(),
            user: "test".into(),
            cpu,
            cpuid: 0,
            mem,
            gpu_memory: Default::default(),
            read_total: -1,
            write_total: -1,
            read_rate: -1.0,
            write_rate: -1.0,
            priority: 0,
            status: "sleeping",
            create_time: 0,
            started: "-".into(),
            cputime: 0.0,
            pinned: false,
            highlight_color: None,
        }
    }

    #[test]
    fn ranks_cpu_plus_ram_and_disambiguates_leaders() {
        let mut rows = vec![row(1, "same", 120.0, 0), row(2, "same", 15.0, 500)];
        rows.extend((3..=9).map(|pid| row(pid, "other process", f64::from(12 - pid), 0)));
        rows.push(row(10, "idle", 0.0, 0));
        let slices = ranked(&rows, 1000);
        assert_eq!(slices.len(), 8);
        assert_eq!(
            (slices[0].label.as_str(), slices[0].value),
            ("same · 1", 120.0)
        );
        assert_eq!(
            (slices[1].label.as_str(), slices[1].value),
            ("same · 2", 65.0)
        );
        assert_eq!(
            (slices[7].label.as_str(), slices[7].value),
            ("Others (2)", 7.0)
        );
        assert!(slices[7].other);
    }

    #[test]
    fn leaves_out_a_remainder_below_the_display_threshold() {
        let mut rows: Vec<_> = (1..=7).map(|pid| row(pid, "leader", 1.0, 0)).collect();
        rows.push(row(8, "tiny", 0.05, 0));
        assert_eq!(ranked(&rows, 1000).len(), 7);
        rows[7].cpu = 0.051;
        assert_eq!(ranked(&rows, 1000).last().unwrap().label, "Others (1)");
    }

    #[test]
    fn redraw_key_uses_displayed_shares_and_labels() {
        let before = [Slice::new("a", 50.0), Slice::new("b", 50.0)];
        let jitter = [Slice::new("a", 50.01), Slice::new("b", 49.99)];
        let changed = [Slice::new("a", 50.1), Slice::new("b", 49.9)];
        let renamed = [Slice::new("renamed", 50.0), Slice::new("b", 50.0)];
        assert_eq!(slices_key(&before), slices_key(&jitter));
        assert_ne!(slices_key(&before), slices_key(&changed));
        assert_ne!(slices_key(&before), slices_key(&renamed));
    }
}
