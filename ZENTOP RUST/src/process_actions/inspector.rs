use super::*;
use crate::trace::{self, CAPACITY, WINDOW};
use std::{cell::RefCell, collections::VecDeque, time::Instant};

type Samples = Rc<RefCell<VecDeque<(Instant, [f64; 2])>>>;

pub(super) struct Inspector {
    target: Target,
    samples: Samples,
    labels: [gtk::Label; 2],
    graphs: [gtk::DrawingArea; 2],
    state: gtk::Label,
    read: gtk::Button,
    ended: bool,
}

impl Inspector {
    pub(super) fn new(
        ctx: &AppContext,
        target: Target,
        content: &gtk::Box,
        path: Option<&Path>,
    ) -> Self {
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        for (name, value) in [
            ("Copy PID", Some(target.pid.as_raw_pid().to_string())),
            ("Copy path", path.map(|p| p.to_string_lossy().into_owned())),
        ] {
            let button = gtk::Button::with_label(name);
            button.style_context().add_class("tree-toggle");
            if let Some(value) = value {
                button.connect_clicked(move |_| {
                    let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                    clipboard.set_text(&value);
                    clipboard.store();
                });
            } else {
                button.set_sensitive(false);
            }
            buttons.pack_start(&button, false, false, 0);
        }
        let read = gtk::Button::with_label(if cfg!(windows) {
            "Estimate PSS"
        } else {
            "Read PSS"
        });
        read.style_context().add_class("tree-toggle");
        read.set_tooltip_text(Some(
            "Read proportional memory once, splitting shared pages between processes",
        ));
        let pss = ui::label("", "props-value", 0.0);
        buttons.pack_start(&read, false, false, 0);
        buttons.pack_start(&pss, true, true, 0);
        content.pack_start(&buttons, false, false, 0);
        read.connect_clicked(move |button| {
            button.set_sensitive(false);
            pss.set_text("Reading…");
            let weak = button.downgrade();
            let label = pss.downgrade();
            glib::MainContext::ref_thread_default().spawn_local(async move {
                let result = gio::spawn_blocking(move || read_pss(target)).await;
                if let (Some(btn), Some(label)) = (weak.upgrade(), label.upgrade()) {
                    let msg = match result {
                        Ok(Ok(bytes)) => format!("PSS  {}", fmt::optional_bytes(Some(bytes))),
                        Ok(Err(reason)) => reason.to_owned(),
                        Err(_) => "Unavailable".into(),
                    };
                    label.set_text(&msg);
                    btn.set_sensitive(true);
                }
            });
        });
        let state = ui::label("LAST 60 S   ·   100% = one logical CPU", "theme-desc", 0.);
        content.pack_start(&state, false, false, 0);
        let samples: Samples = Rc::default();
        let labels = std::array::from_fn(|_| ui::label("", "props-value", 0.));
        let graphs = std::array::from_fn(|i| {
            let graph = gtk::DrawingArea::new();
            graph.set_size_request(380, 38);
            let data = samples.clone();
            let theme = ctx.theme.clone();
            graph.connect_draw(move |w, cr| {
                let data = data.borrow();
                if let Some((at, _)) = data.back() {
                    let max = data.iter().map(|(_, values)| values[i]).fold(1., f64::max);
                    trace::trace(
                        cr,
                        (w.allocated_width(), w.allocated_height()),
                        theme.borrow().get_role(["g-cpu", "g-mem"][i]),
                        *at,
                        data.iter().map(|(time, v)| (*time, v[i] / max, false)),
                    );
                }
                glib::Propagation::Proceed
            });
            content.pack_start(&labels[i], false, false, 0);
            content.pack_start(&graph, false, false, 0);
            graph
        });
        Self {
            target,
            samples,
            labels,
            graphs,
            state,
            read,
            ended: false,
        }
    }

    pub(super) fn update(&mut self, rows: &[ProcessRow]) {
        if self.ended {
            return;
        }
        let Some(row) = rows.iter().find(|r| {
            r.pid == self.target.pid.as_raw_pid() && r.start_ticks == self.target.start_ticks
        }) else {
            self.ended = true;
            self.state
                .set_text("Process ended or no longer visible  ·  Last readings");
            self.read.hide();
            return;
        };
        let now = Instant::now();
        let mut data = self.samples.borrow_mut();
        while data
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at).as_secs_f64() > WINDOW)
            || data.len() >= CAPACITY
        {
            data.pop_front();
        }
        let values = [row.cpu, row.mem as f64];
        data.push_back((now, values));
        for (i, value) in values.into_iter().enumerate() {
            let (lo, hi) = data.iter().fold((value, value), |(lo, hi), (_, v)| {
                (lo.min(v[i]), hi.max(v[i]))
            });
            let [low, current, peak] = [lo, value, hi].map(|v| {
                if i == 0 {
                    fmt::one_decimal(v, "%")
                } else {
                    fmt::optional_bytes(Some(v as u64))
                }
            });
            ui::set_text(
                &self.labels[i],
                &format!(
                    "{}     Min {low}     Now {current}     Peak {peak}",
                    ["CPU", "RSS"][i]
                ),
            );
            self.graphs[i].queue_draw();
        }
    }
}

#[cfg(windows)]
fn read_pss(target: Target) -> Result<u64, &'static str> {
    native::working_set(target.pid.as_raw_pid(), target.start_ticks)
        .map(|r| r.0)
        .ok_or("Working set unavailable")
}
#[cfg(unix)]
fn read_pss(target: Target) -> Result<u64, &'static str> {
    if !target.matches() {
        return Err("Process unavailable");
    }
    let path = format!("/proc/{}/smaps_rollup", target.pid.as_raw_pid());
    let text = fs::read_to_string(path).map_err(|error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Permission denied",
        _ => "PSS unavailable",
    })?;
    if !target.matches() {
        return Err("Process unavailable");
    }
    parse_pss(&text).ok_or("PSS unavailable")
}

#[cfg(any(unix, test))]
fn parse_pss(text: &str) -> Option<u64> {
    let mut fields = text
        .lines()
        .find_map(|line| line.strip_prefix("Pss:"))?
        .split_ascii_whitespace();
    let kb = fields.next()?.parse::<u64>().ok()?;
    (fields.next() == Some("kB")).then_some(())?;
    kb.checked_mul(1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pss_distinguishes_zero_missing_and_reused_pid() {
        assert_eq!(
            parse_pss("Rss: 10 kB\nPss: 3 kB\nPss_Dirty: 2 kB"),
            Some(3072)
        );
        assert_eq!(parse_pss("Pss: 0 kB"), Some(0));
        for bad in [
            "Pss_Anon: 4 kB",
            "Pss: 3 MB",
            "Pss: 18446744073709551615 kB",
        ] {
            assert_eq!(parse_pss(bad), None);
        }
        assert!(
            read_pss(Target {
                pid: Pid::from_raw(std::process::id() as i32).unwrap(),
                start_ticks: -1
            })
            .is_err()
        );
    }
}
