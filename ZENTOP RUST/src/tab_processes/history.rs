use super::{Inner, ProcessRow, process_identity};
use crate::{
    trace::{self, CAPACITY, WINDOW},
    util::ui,
};
use gtk::{
    gdk::{EventMask, keys::constants as key},
    glib::Propagation,
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fmt::Write,
    rc::Rc,
    sync::Arc,
    time::Instant,
};

struct Leader {
    id: (i32, i64),
    name: Arc<str>,
    cpu: f64,
}
struct Sample {
    at: Instant,
    peak: f64,
    leaders: [Option<Leader>; 3],
    gap: bool,
}

impl Sample {
    fn collect(at: Instant, rows: &[ProcessRow], gap: bool) -> Self {
        let mut top: [Option<&ProcessRow>; 3] = [None; 3];
        for row in rows.iter().filter(|r| r.cpu > 0.0 && r.cpu.is_finite()) {
            if let Some(i) = top.iter().position(|s| {
                s.is_none_or(|prev| {
                    row.cpu > prev.cpu || (row.cpu == prev.cpu && row.pid < prev.pid)
                })
            }) {
                top[i..].rotate_right(1);
                top[i] = Some(row);
            }
        }
        Self {
            at,
            gap,
            peak: top[0].map_or(0.0, |r| r.cpu),
            leaders: top.map(|row| {
                row.map(|r| Leader {
                    id: process_identity(r),
                    name: r.name.clone(),
                    cpu: r.cpu,
                })
            }),
        }
    }
}

pub(super) struct History {
    pub widget: gtk::Box,
    graph: gtk::DrawingArea,
    detail: gtk::Label,
    data: RefCell<VecDeque<Sample>>,
    cursor: Cell<Option<Instant>>,
    gap: Cell<bool>,
}
impl History {
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 4);
        ui::margins(&widget, 20, 20, 4, 10);
        let graph = gtk::DrawingArea::new();
        graph.set_can_focus(true);
        graph.set_height_request(42);
        graph.add_events(
            EventMask::POINTER_MOTION_MASK
                | EventMask::LEAVE_NOTIFY_MASK
                | EventMask::BUTTON_PRESS_MASK,
        );
        graph.set_tooltip_text(Some("Highest observed CPU per sample · 100% = one logical CPU\nAll processes before filtering · Point or use ← / → · End for live"));
        let detail = ui::label("CPU HISTORY  ·  Waiting for a sample…", "props-value", 0.0);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        widget.pack_start(&graph, false, false, 0);
        widget.pack_start(&detail, false, false, 0);
        widget.show_all();
        widget.set_no_show_all(true);
        widget.hide();
        Self {
            widget,
            graph,
            detail,
            data: RefCell::default(),
            cursor: Cell::default(),
            gap: Cell::new(false),
        }
    }

    pub fn interrupt(&self) {
        self.gap.set(true);
    }

    pub fn record(&self, rows: &[ProcessRow]) {
        Self::record_at(&mut self.data.borrow_mut(), &self.gap, Instant::now(), rows);
    }

    fn record_at(data: &mut VecDeque<Sample>, gap: &Cell<bool>, now: Instant, rows: &[ProcessRow]) {
        while data
            .front()
            .is_some_and(|s| now.duration_since(s.at).as_secs_f64() > WINDOW)
        {
            data.pop_front();
        }

        if data
            .back()
            .is_some_and(|s| now.duration_since(s.at).as_secs_f64() < 1.0)
        {
            return;
        }
        if data.len() >= CAPACITY {
            data.pop_front();
        }
        data.push_back(Sample::collect(now, rows, gap.replace(false)));
    }

    pub(super) fn refresh(&self, tab: &Inner) {
        let data = self.data.borrow();
        let Some(last) = data.back() else { return };
        let sample = self
            .cursor
            .get()
            .and_then(|at| data.iter().find(|s| s.at == at))
            .unwrap_or_else(|| {
                self.cursor.set(None);
                last
            });
        let age = last.at.duration_since(sample.at).as_secs_f64();
        let mut text = if age == 0.0 {
            "CPU  ·  60 s    LATEST".to_string()
        } else {
            format!("CPU  ·  60 s    −{age:.0}s")
        };
        let rows = tab.current.borrow();
        for leader in sample.leaders.iter().flatten() {
            let ended = rows
                .get(&leader.id.0)
                .is_none_or(|r| process_identity(r) != leader.id);
            let _ = write!(
                text,
                "     {}  #{}  {:.1}%{}",
                leader.name,
                leader.id.0,
                leader.cpu,
                if ended { " (ended)" } else { "" }
            );
        }
        if sample.peak == 0.0 {
            text.push_str("     No CPU activity sampled");
        }
        ui::set_text(&self.detail, &text);
        self.graph.queue_draw();
    }
}

impl Inner {
    pub(super) fn history_button(self: &Rc<Self>) -> gtk::ToggleButton {
        let button = gtk::ToggleButton::with_label("HISTORY");
        button.style_context().add_class("tree-toggle");
        button.set_tooltip_text(Some(
            "Show the last minute of CPU leaders while Processes is visible",
        ));
        let weak = Rc::downgrade(self);
        button.connect_toggled(move |b| {
            if let Some(tab) = weak.upgrade() {
                let h = &tab.history;
                h.widget.set_visible(b.is_active());
                if !b.is_active() {
                    h.data.borrow_mut().clear();
                    h.cursor.set(None);
                    h.detail.set_label("CPU HISTORY  ·  Waiting for a sample…");
                }
            }
        });
        let graph = &self.history.graph;
        let weak = Rc::downgrade(self);
        graph.connect_draw(move |area, cr| {
            if let Some(tab) = weak.upgrade() {
                let h = &tab.history;
                let data = h.data.borrow();
                if let Some(last) = data.back() {
                    let theme = tab.ctx.theme.borrow();
                    let w = area.allocated_width();
                    let max = data.iter().map(|s| s.peak).fold(1.0, f64::max);
                    trace::trace(
                        cr,
                        (w, area.allocated_height()),
                        theme.get_role("g-cpu"),
                        last.at,
                        data.iter().map(|s| (s.at, s.peak / max, s.gap)),
                    );
                    if let Some(at) = h.cursor.get() {
                        let x = (1.0 - last.at.duration_since(at).as_secs_f64() / WINDOW)
                            * f64::from(w - 2)
                            + 1.0;
                        let c = theme.get_role("hot");
                        cr.set_source_rgb(c.red(), c.green(), c.blue());
                        cr.rectangle(x - 1.0, 0.0, 2.0, f64::from(area.allocated_height()));
                        let _ = cr.fill();
                    }
                }
            }
            Propagation::Proceed
        });
        graph.connect_button_press_event(|area, _| {
            area.grab_focus();
            Propagation::Stop
        });
        let weak = Rc::downgrade(self);
        graph.connect_motion_notify_event(move |area, event| {
            if let Some(tab) = weak.upgrade() {
                let h = &tab.history;
                let age =
                    (1.0 - event.position().0 / f64::from(area.allocated_width().max(1))) * WINDOW;
                let data = h.data.borrow();
                if let Some(last) = data.back() {
                    let at = data
                        .iter()
                        .min_by_key(|s| {
                            ((last.at.duration_since(s.at).as_secs_f64() - age).abs() * 1000.0)
                                as u64
                        })
                        .map(|s| s.at);
                    if h.cursor.replace(at) != at {
                        h.refresh(&tab);
                    }
                }
            }
            Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        graph.connect_leave_notify_event(move |_, _| {
            if let Some(tab) = weak.upgrade() {
                tab.history.cursor.set(None);
                tab.history.refresh(&tab);
            }
            Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        graph.connect_key_press_event(move |_, event| {
            let Some(tab) = weak.upgrade() else {
                return Propagation::Proceed;
            };
            let h = &tab.history;
            let data = h.data.borrow();
            let last = data.len().saturating_sub(1);
            let i = data
                .iter()
                .position(|s| Some(s.at) == h.cursor.get())
                .unwrap_or(last);
            h.cursor.set(match event.keyval() {
                key::Left => data.get(i.saturating_sub(1)).map(|s| s.at),
                key::Right => data.get(i + 1).map(|s| s.at),
                key::Home => data.front().map(|s| s.at),
                key::End | key::Escape => None,
                _ => return Propagation::Proceed,
            });
            h.refresh(&tab);
            Propagation::Stop
        });
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tab_processes::tests::row;
    use std::time::Duration;
    #[test]
    fn ranks_busy_processes_with_stable_ties() {
        let rows: Vec<_> = [(4, 13.0), (2, 12.0), (1, 13.0), (3, 21.0), (5, f64::NAN)]
            .map(|(pid, cpu)| ProcessRow { pid, cpu, ..row() })
            .into();
        let sample = Sample::collect(Instant::now(), &rows, false);
        assert_eq!(sample.leaders.map(|l| l.unwrap().id.0), [3, 1, 4]);
        assert_eq!(sample.peak, 21.);
        assert!(Sample::collect(Instant::now(), &[], true).leaders[0].is_none());
    }

    #[test]
    fn ring_limits_memory_and_preserves_interruptions() {
        let mut data = VecDeque::new();
        let gap = Cell::new(false);
        let now = Instant::now();
        for i in 0..100 {
            History::record_at(&mut data, &gap, now + Duration::from_secs(2 * i), &[row()]);
        }
        assert_eq!(data.len(), 31);
        gap.set(true);
        History::record_at(&mut data, &gap, now + Duration::from_secs(198), &[]);
        History::record_at(&mut data, &gap, now + Duration::from_secs(200), &[]);
        assert!(data.back().unwrap().gap);
        History::record_at(&mut data, &gap, now + Duration::from_secs(300), &[]);
        assert_eq!(data.len(), 1);
    }
}
