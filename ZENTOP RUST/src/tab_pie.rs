use crate::{
    graphs::{PieGraph, Slice},
    process_scan::ProcessRow,
    util::{AppContext, ui},
    widgets::Legend,
};
use gtk::prelude::*;
use std::{cell::RefCell, fmt::Write, rc::Rc};

const TOP_N: usize = 7;
const OTHERS_CUTOFF: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Mix,
    Cpu,
    Ram,
}

impl Mode {
    fn description(self) -> &'static str {
        match self {
            Self::Mix => "Share of the combined score (CPU % + RSS as % of system RAM).",
            Self::Cpu => "Share of CPU time used by sampled processes. Idle capacity is excluded.",
            Self::Ram => "Share of summed RSS. Shared pages may appear in multiple processes.",
        }
    }
}

type Identity = (i32, i64);
pub struct PieTab {
    widget: gtk::Box,
    chart: Rc<Chart>,
    rows: Rc<RefCell<Vec<ProcessRow>>>,
}
struct Chart {
    pie: PieGraph,
    legend: Legend,
    mode: gtk::ComboBoxText,
    note: gtk::Label,
    targets: Rc<RefCell<Vec<Identity>>>,
    total_mem: u64,
    last_key: RefCell<String>,
}

impl PieTab {
    pub fn new(ctx: &AppContext) -> Self {
        Self::with_jump(ctx, |_| {})
    }

    pub(crate) fn with_jump(ctx: &AppContext, jump: impl Fn(Identity) + 'static) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        ui::margins(&widget, 12, 12, 12, 12);
        let pie = PieGraph::new(ctx.theme.clone());
        pie.widget().set_hexpand(true);
        pie.widget().set_vexpand(true);
        let chart = gtk::Box::new(gtk::Orientation::Vertical, 0);
        chart.style_context().add_class("zt-island");
        chart.pack_start(pie.widget(), true, true, 0);
        widget.pack_start(&chart, true, true, 0);
        let side = gtk::Box::new(gtk::Orientation::Vertical, 10);
        side.style_context().add_class("zt-island");
        side.set_size_request(324, -1);
        side.pack_start(&ui::section_label("TOP CONSUMERS"), false, false, 0);
        let mode = gtk::ComboBoxText::new();
        for item in ["MIX", "CPU", "RAM"] {
            mode.append_text(item);
        }
        mode.set_active(Some(0));
        side.pack_start(&mode, false, false, 0);
        let note = ui::label(Mode::Mix.description(), "theme-desc", 0.0);
        note.set_line_wrap(true);
        note.set_max_width_chars(38);
        side.pack_start(&note, false, false, 0);
        let targets = Rc::new(RefCell::new(Vec::with_capacity(TOP_N)));
        let ids = targets.clone();
        let go: Rc<dyn Fn(usize)> = Rc::new(move |index| {
            let id = ids.borrow().get(index).copied();
            if let Some(id) = id {
                jump(id);
            }
        });
        pie.connect_slice(go.clone());
        let legend = Legend::build(ctx, TOP_N + 1, Some(go));
        let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_propagate_natural_height(true);
        scroll.add(legend.widget());
        side.pack_start(&scroll, false, true, 0);
        side.pack_start(
            &ui::label(
                "Select a slice or name to find its process.",
                "theme-desc",
                0.0,
            ),
            false,
            false,
            0,
        );
        widget.pack_start(&side, false, false, 0);
        let rows = Rc::new(RefCell::new(Vec::new()));
        let chart = Rc::new(Chart {
            pie,
            legend,
            mode,
            note,
            targets,
            total_mem: ctx.total_mem.max(1),
            last_key: RefCell::default(),
        });
        let weak = Rc::downgrade(&chart);
        let data = rows.clone();
        chart.mode.connect_changed(move |_| {
            if let Some(chart) = weak.upgrade() {
                chart.last_key.borrow_mut().clear();
                chart.render(&data.borrow());
            }
        });
        let data = rows.clone();
        widget.connect_unmap(move |_| {
            data.take();
        });
        Self {
            widget,
            chart,
            rows,
        }
    }
    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }
    pub fn apply(&self, rows: &[ProcessRow]) {
        self.apply_owned(rows.to_vec());
    }
    pub(crate) fn apply_owned(&self, rows: Vec<ProcessRow>) {
        self.chart.render(&rows);
        self.rows.replace(rows);
    }
    pub fn redraw(&self) {
        self.chart.last_key.borrow_mut().clear();
        self.chart.pie.widget().queue_draw();
        self.chart.legend.redraw_swatches();
    }
}

impl Chart {
    fn render(&self, rows: &[ProcessRow]) {
        let mode = match self.mode.active() {
            Some(1) => Mode::Cpu,
            Some(2) => Mode::Ram,
            _ => Mode::Mix,
        };
        let slices = rank_by(rows, self.total_mem, mode, &mut self.targets.borrow_mut());
        ui::set_text(
            &self.note,
            if slices.is_empty() {
                "No activity in this sample."
            } else {
                mode.description()
            },
        );
        let key = slices_key(&slices);
        if *self.last_key.borrow() == key {
            return;
        }
        self.last_key.replace(key);
        self.legend.update(&slices, false);
        self.pie.set_slices(slices);
    }
}

#[cfg(test)]
fn ranked(rows: &[ProcessRow], total_mem: u64) -> Vec<Slice> {
    rank_by(rows, total_mem, Mode::Mix, &mut Vec::new())
}
fn rank_by(
    rows: &[ProcessRow],
    total_mem: u64,
    mode: Mode,
    targets: &mut Vec<Identity>,
) -> Vec<Slice> {
    targets.clear();
    // Keep only the displayed leaders, inserting after ties to preserve
    // input order. Count both rejected candidates and displaced leaders.
    let mut leaders: Vec<(&ProcessRow, f64)> = Vec::with_capacity(TOP_N);
    let mut others = 0.0;
    let mut remaining = 0;
    let score_of = |row: &ProcessRow| match mode {
        Mode::Mix => row.cpu + row.mem as f64 * 100.0 / total_mem as f64,
        Mode::Cpu => row.cpu,
        Mode::Ram => row.mem as f64,
    };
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
        targets.push((row.pid, row.start_ticks));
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
    if mode == Mode::Mix
        && remaining > 1
        && (others - OTHERS_CUTOFF).abs() <= f64::EPSILON * remaining as f64
    {
        let mut scores: Vec<_> = rows
            .iter()
            .map(score_of)
            .filter(|&value| value > 0.0)
            .collect();
        scores.sort_unstable_by(|a, b| b.total_cmp(a));
        others = scores[TOP_N..].iter().sum();
    }
    if others
        > (if mode == Mode::Mix {
            OTHERS_CUTOFF
        } else {
            0.0
        })
    {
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
    fn modes_have_distinct_denominators_and_identity_survives_identical_labels() {
        let mut targets = Vec::new();
        let mut rows = [row(1, "renderer", 180., 100), row(2, "editor", 20., 900)];
        let cpu = rank_by(&rows, 1000, Mode::Cpu, &mut targets);
        assert_eq!(targets, [(1, 0), (2, 0)]);
        assert_eq!(cpu[0].value, 180.);
        let mem = rank_by(&rows, 1000, Mode::Ram, &mut targets);
        assert_eq!(targets, [(2, 0), (1, 0)]);
        assert_eq!(mem[0].value, 900.);
        rows[1].start_ticks = 999;
        let same = rank_by(&rows, 1000, Mode::Ram, &mut targets);
        assert_eq!(slices_key(&mem), slices_key(&same));
        assert_eq!(targets[0], (2, 999));
        assert!(rank_by(&[], 1000, Mode::Ram, &mut targets).is_empty());
        assert!(targets.is_empty());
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
