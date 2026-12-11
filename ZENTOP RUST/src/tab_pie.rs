use crate::{
    graphs::{PieGraph, Slice},
    process_scan::ProcessRow,
    util::{AppContext, ui},
    widgets::Legend,
};
use gtk::prelude::*;
use std::{cell::RefCell, fmt::Write};

const TOP_N: usize = 7;
const OTHERS_CUTOFF: f64 = 0.05;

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
    // Keep only the displayed leaders, inserting after ties to preserve
    // input order. Count both rejected candidates and displaced leaders.
    let mut leaders: Vec<(&ProcessRow, f64)> = Vec::with_capacity(TOP_N);
    let mut others = 0.0;
    let mut remaining = 0;
    let score_of = |row: &ProcessRow| row.cpu + row.mem as f64 * 100.0 / total_mem as f64;
    for row in rows {
        let score = score_of(row);
        if score <= 0.0 || score.is_nan() {
            continue;
        }
        if leaders.len() == TOP_N {
            remaining += 1;
            if score <= leaders[TOP_N - 1].1 {
                others += score;
                continue;
            }
            others += leaders.pop().unwrap().1;
        }
        let position = leaders.partition_point(|&(_, value)| value >= score);
        leaders.insert(position, (row, score));
    }
    let mut slices = Vec::with_capacity(leaders.len() + 1);
    for &(row, value) in &leaders {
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
    // Summation order can flip the strict cutoff. Only redo the legacy
    // descending sum when accumulated rounding can affect visibility.
    if remaining > 1 && (others - OTHERS_CUTOFF).abs() <= f64::EPSILON * remaining as f64 {
        let mut scores: Vec<_> = rows
            .iter()
            .map(score_of)
            .filter(|&value| value > 0.0)
            .collect();
        scores.sort_unstable_by(|a, b| b.total_cmp(a));
        others = scores[TOP_N..].iter().sum();
    }
    if others > OTHERS_CUTOFF {
        let mut slice = Slice::new(format!("Others ({remaining})"), others);
        slice.other = true;
        slices.push(slice);
    }
    slices
}

fn slices_key(slices: &[Slice]) -> String {
    let total = slices.iter().map(|slice| slice.value).sum::<f64>();
    let mut key = String::with_capacity(slices.len() * 24);
    for slice in slices {
        let share = if total > 0.0 {
            slice.value / total * 1000.0
        } else {
            0.0
        };
        // Match the previous {:.0} formatting at exact half-way values.
        let rounded = share.round_ties_even() as u16;
        let _ = write!(key, "{}\x1f{rounded}\x1e", slice.label);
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
    fn late_leaders_preserve_input_order_for_ties_and_count_displaced_rows() {
        let mut rows: Vec<_> = (1..=10).map(|pid| row(pid, "same", 2.0, 0)).collect();
        rows.push(row(11, "first", 5.0, 0));
        rows.push(row(12, "second", 5.0, 0));
        let slices = ranked(&rows, 1000);
        assert_eq!(
            slices
                .iter()
                .map(|slice| slice.label.as_str())
                .collect::<Vec<_>>(),
            [
                "first",
                "second",
                "same · 1",
                "same · 2",
                "same · 3",
                "same · 4",
                "same · 5",
                "Others (5)"
            ]
        );
        assert_eq!(slices[7].value, 10.0);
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
    fn remainder_at_the_cutoff_matches_descending_summation() {
        let mut rows: Vec<_> = (1..=7).map(|pid| row(pid, "leader", 1.0, 0)).collect();
        let small = [
            0.00018, 0.00215, 0.02961, 0.00352, 0.00103, 0.01328, 0.00023,
        ];
        rows.extend(
            small
                .into_iter()
                .enumerate()
                .map(|(i, score)| row(8 + i as i32, "tiny", score, 0)),
        );
        assert_eq!(ranked(&rows, 1000).len(), 7);
    }

    #[test]
    fn redraw_key_uses_displayed_shares_and_labels() {
        let before = [Slice::new("a", 50.0), Slice::new("b", 50.0)];
        let jitter = [Slice::new("a", 50.01), Slice::new("b", 49.99)];
        let changed = [Slice::new("a", 50.1), Slice::new("b", 49.9)];
        let renamed = [Slice::new("renamed", 50.0), Slice::new("b", 50.0)];
        let halfway = [Slice::new("a", 1.0), Slice::new("b", 15.0)];
        assert_eq!(slices_key(&halfway), "a\x1f62\x1eb\x1f938\x1e");
        assert_eq!(slices_key(&before), slices_key(&jitter));
        assert_ne!(slices_key(&before), slices_key(&changed));
        assert_ne!(slices_key(&before), slices_key(&renamed));
    }
}
