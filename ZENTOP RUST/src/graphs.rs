use crate::{filesystems_data::ScanEntry, theme::ThemeColors, util::fmt};
use gtk::{cairo, gdk, glib, pango, prelude::*};
use std::{cell::RefCell, f64::consts::PI, rc::Rc};

pub const MOTION_FRAME_US: i64 = 33_000;
pub(crate) const TX_DASH: &[f64] = &[6.0, 5.0];
pub const HISTORY_LEN: usize = 60;
pub const SERIES: [&str; 8] = ["s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7"];

pub(crate) fn animations_enabled(widget: &impl IsA<gtk::Widget>) -> bool {
    widget
        .settings()
        .is_some_and(|s| s.is_gtk_enable_animations())
}

pub fn ease_out(t: f64) -> f64 {
    let remaining = 1.0 - t.clamp(0.0, 1.0);
    1.0 - remaining * remaining * remaining
}

#[derive(Default)]
struct MotionState {
    started: i64,
    drawn: i64,
    tick: Option<gtk::TickCallbackId>,
}

/// A finite transition driven by the widget's GTK frame clock.
pub struct Motion {
    widget: glib::WeakRef<gtk::Widget>,
    state: Rc<RefCell<MotionState>>,
    duration: i64,
    frame_interval: i64,
}

impl Motion {
    pub fn new(widget: &impl IsA<gtk::Widget>, duration_us: i64) -> Self {
        Self {
            widget: widget.as_ref().downgrade(),
            state: Rc::default(),
            duration: duration_us.max(1),
            frame_interval: MOTION_FRAME_US,
        }
    }

    /// Interactive controls can use every display frame for a short burst.
    /// Charts keep the lower cadence used for background sampling.
    pub(crate) fn interactive(widget: &impl IsA<gtk::Widget>, duration_us: i64) -> Self {
        Self {
            frame_interval: 0,
            ..Self::new(widget, duration_us)
        }
    }

    pub fn running(&self) -> bool {
        self.state.borrow().tick.is_some()
    }

    pub fn start(&self) {
        let Some(widget) = self.widget.upgrade() else {
            return;
        };
        let Some(clock) = widget
            .frame_clock()
            .filter(|_| widget.is_mapped() && animations_enabled(&widget))
        else {
            self.stop();
            widget.queue_draw();
            return;
        };
        let mut state = self.state.borrow_mut();
        state.started = clock.frame_time();
        state.drawn = 0;
        if state.tick.is_none() {
            let shared = Rc::clone(&self.state);
            let duration = self.duration;
            let interval = self.frame_interval;
            state.tick = Some(widget.add_tick_callback(move |widget, clock| {
                let mut state = shared.borrow_mut();
                let now = clock.frame_time();
                if now - state.started >= duration {
                    state.tick.take();
                    widget.queue_draw();
                    return glib::ControlFlow::Break;
                }
                if now - state.drawn >= interval {
                    state.drawn = now;
                    widget.queue_draw();
                }
                glib::ControlFlow::Continue
            }));
        }
    }

    pub fn progress(&self) -> f64 {
        ease_out(self.linear_progress())
    }

    pub(crate) fn linear_progress(&self) -> f64 {
        let state = self.state.borrow();
        if state.tick.is_none() {
            return 1.0;
        }
        self.widget
            .upgrade()
            .filter(WidgetExt::is_mapped)
            .and_then(|widget| widget.frame_clock())
            .map_or(1.0, |clock| {
                ((clock.frame_time() - state.started) as f64 / self.duration as f64).clamp(0., 1.)
            })
    }

    pub(crate) fn stop(&self) {
        let tick = self.state.borrow_mut().tick.take();
        if let Some(tick) = tick {
            tick.remove();
        }
    }
}

pub fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    let r = radius.min(w.min(h) / 2.0);
    if r <= 0.0 {
        cr.rectangle(x, y, w, h);
        return;
    }
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

fn set_rgb(cr: &cairo::Context, color: gdk::RGBA, alpha: f64) {
    cr.set_source_rgba(color.red(), color.green(), color.blue(), alpha);
}

type ScaleText = Box<dyn Fn(f64) -> String>;

pub struct HistoryGraph {
    widget: gtk::DrawingArea,
    theme: Rc<RefCell<ThemeColors>>,
    state: Rc<RefCell<HistoryState>>,
}

struct HistoryState {
    roles: Vec<String>,
    data: Vec<[f64; HISTORY_LEN]>,
    count: usize,
    head: usize,
    last_second: Option<i64>,
    y_max: f64,
    auto_scale: bool,
    min_top: f64,
    fill: bool,
    float_bottom: bool,
    scale_text: Option<ScaleText>,
    scale_labels: [Option<(pango::Layout, f64, String)>; 2],
    limits: Option<(f64, f64)>,
    slide: Motion,
    shown: (f64, f64),
    from: (f64, f64),
    curve_x: [f64; HISTORY_LEN],
    curve_y: [f64; HISTORY_LEN],
}

impl HistoryGraph {
    pub fn new(
        theme: Rc<RefCell<ThemeColors>>,
        roles: impl IntoIterator<Item = impl AsRef<str>>,
        y_max: f64,
        auto_scale: bool,
        height: i32,
    ) -> Self {
        let widget = gtk::DrawingArea::new();
        widget.set_size_request(-1, height);
        let roles: Vec<_> = roles
            .into_iter()
            .map(|role| role.as_ref().to_owned())
            .collect();
        let state = Rc::new(RefCell::new(HistoryState {
            data: vec![[0.0; HISTORY_LEN]; roles.len()],
            roles,
            count: 0,
            head: 0,
            last_second: None,
            y_max,
            auto_scale,
            min_top: 1.0,
            fill: true,
            float_bottom: false,
            scale_text: None,
            scale_labels: [None, None],
            limits: None,
            slide: Motion::new(&widget, 360_000),
            shown: (f64::NAN, f64::NAN),
            from: (f64::NAN, f64::NAN),
            curve_x: [0.0; HISTORY_LEN],
            curve_y: [0.0; HISTORY_LEN],
        }));
        widget.connect_draw({
            let state = Rc::clone(&state);
            let theme = Rc::clone(&theme);
            move |widget, cr| {
                state.borrow_mut().draw(widget, cr, &theme.borrow());
                glib::Propagation::Proceed
            }
        });
        Self {
            widget,
            theme,
            state,
        }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.widget
    }

    pub fn set_min_top(&self, value: f64) {
        self.state.borrow_mut().min_top = value;
    }

    pub fn set_fill(&self, fill: bool) {
        self.state.borrow_mut().fill = fill;
    }

    pub fn set_float_bottom(&self, float_bottom: bool) {
        self.state.borrow_mut().float_bottom = float_bottom;
    }

    pub fn set_scale_text(&self, format: impl Fn(f64) -> String + 'static) {
        let mut state = self.state.borrow_mut();
        state.scale_text = Some(Box::new(format));
        state.scale_labels = [None, None];
    }

    pub fn push(&self, values: &[f64]) {
        self.push_steps(values, 1);
    }

    pub(crate) fn reset(&self) {
        let mut state = self.state.borrow_mut();
        state.slide.stop();
        state.count = 0;
        state.head = 0;
        state.last_second = None;
        state.limits = None;
        state.shown = (f64::NAN, f64::NAN);
        state.from = state.shown;
        self.widget.queue_draw();
    }

    pub(crate) fn push_second(&self, values: &[f64], second: i64) {
        let previous = self.state.borrow_mut().last_second.replace(second);
        let steps = previous.map_or(1, |old| {
            (second - old).clamp(0, HISTORY_LEN as i64) as usize
        });
        self.push_steps(values, steps);
    }

    fn push_steps(&self, values: &[f64], steps: usize) {
        let mut state = self.state.borrow_mut();
        // Repeated page switches within one second replace that point.
        // A hidden page leaves gaps instead of joining unrelated readings.
        for offset in 0..steps.saturating_sub(1) {
            let slot = (state.head + offset) % HISTORY_LEN;
            for series in &mut state.data {
                series[slot] = f64::NAN;
            }
        }
        state.head = (state.head + steps) % HISTORY_LEN;
        state.count = (state.count + steps).min(HISTORY_LEN);
        let head = (state.head + HISTORY_LEN - 1) % HISTORY_LEN;
        for (i, series) in state.data.iter_mut().enumerate() {
            series[head] = values.get(i).copied().unwrap_or(f64::NAN);
        }
        state.limits = None;
        if steps == 1 && self.theme.borrow().upgraded {
            state.from = state.shown;
            state.slide.start();
        } else {
            state.slide.stop();
            self.widget.queue_draw();
        }
    }
}

impl HistoryState {
    fn at(&self, series: usize, index: usize) -> f64 {
        self.data[series][(self.head + HISTORY_LEN - self.count + index) % HISTORY_LEN]
    }

    fn range(&mut self) -> Option<(f64, f64)> {
        if !self.auto_scale {
            return Some((self.y_max, 0.0));
        }
        // Frames of the same animation share the extrema. The occupied
        // prefix is contiguous until the ring fills, then all slots are live.
        let (high, low) = *self.limits.get_or_insert_with(|| {
            let mut high = f64::NEG_INFINITY;
            let mut low = f64::INFINITY;
            for series in &self.data {
                for &value in &series[..self.count] {
                    if !value.is_nan() {
                        high = high.max(value);
                        low = low.min(value);
                    }
                }
            }
            (high, low)
        });
        if high == f64::NEG_INFINITY {
            return None;
        }
        if self.float_bottom {
            let bottom = (low - 5.0).floor();
            Some(((high + 5.0).ceil().max(bottom + 10.0), bottom))
        } else {
            Some(((high * 1.25).max(self.min_top), 0.0))
        }
    }

    fn draw_scale(
        &mut self,
        widget: &gtk::DrawingArea,
        cr: &cairo::Context,
        idle: gdk::RGBA,
        range: (f64, f64),
    ) {
        let Some(format) = &self.scale_text else {
            return;
        };
        set_rgb(cr, idle, 1.0);
        let labels = [(range.0, 4), (range.1, widget.allocated_height() - 16)];
        let count = if self.float_bottom { 2 } else { 1 };
        for ((value, y), label) in labels.into_iter().zip(&mut self.scale_labels).take(count) {
            let (layout, last_value, shown) = label.get_or_insert_with(|| {
                let layout = widget.create_pango_layout(Some(""));
                let attrs = pango::AttrList::new();
                attrs.insert(pango::AttrFontFeatures::new("tnum 1"));
                attrs.insert(pango::AttrSize::new_size_absolute(10 * pango::SCALE));
                layout.set_attributes(Some(&attrs));
                (layout, f64::NAN, String::new())
            });
            if last_value.to_bits() != value.to_bits() {
                let text = format(value);
                if *shown != text {
                    layout.set_text(&text);
                    *shown = text;
                }
                *last_value = value;
            }
            cr.move_to(6.0, f64::from(y));
            pangocairo::functions::show_layout(cr, layout);
        }
    }

    fn draw(&mut self, widget: &gtk::DrawingArea, cr: &cairo::Context, theme: &ThemeColors) {
        let w = f64::from(widget.allocated_width());
        let h = f64::from(widget.allocated_height());
        rounded_rect(cr, 0., 0., w, h, 10.);
        cr.clip();
        set_rgb(cr, theme.get_role("g-bg"), 1.0);
        let _ = cr.paint();
        set_rgb(cr, theme.get_role("g-grid"), 1.0);
        cr.set_line_width(1.0);
        for i in 1..4 {
            let y = (h * f64::from(i) / 4.0).floor() + 0.5;
            cr.move_to(0.0, y);
            cr.line_to(w, y);
        }
        let _ = cr.stroke();
        if self.count == 0 {
            return;
        }
        let Some((mut top, mut bottom)) = self.range() else {
            return;
        };
        if !top.is_finite() || !bottom.is_finite() || top <= bottom {
            return;
        }
        let mut eased = 1.0;
        if theme.upgraded {
            eased = self.slide.progress();
            if !self.from.0.is_nan() && self.slide.running() {
                top = self.from.0 + (top - self.from.0) * eased;
                bottom = self.from.1 + (bottom - self.from.1) * eased;
            }
            self.shown = (top, bottom);
        }
        self.draw_scale(widget, cr, theme.get_role("idle"), (top, bottom));
        let step = w / (HISTORY_LEN - 1) as f64;
        let x0 = w - (self.count - 1) as f64 * step + step * (1.0 - eased);
        let scale = h / (top - bottom);
        let points = Plot {
            x0,
            step,
            h,
            top,
            bottom,
            scale,
        };
        if theme.upgraded {
            self.draw_curves(cr, theme, &points);
        } else {
            self.draw_lines(cr, theme, &points);
        }
    }

    fn draw_lines(&self, cr: &cairo::Context, theme: &ThemeColors, points: &Plot) {
        for (series, role) in self.roles.iter().enumerate() {
            let color = theme.get_role(role);
            if role == "g-tx" {
                cr.set_dash(TX_DASH, 0.0);
            }
            cr.set_line_width(1.5);
            let mut first = None;
            for i in 0..=self.count {
                let value = if i < self.count {
                    self.at(series, i)
                } else {
                    f64::NAN
                };
                if value.is_finite() {
                    let (x, y) = (points.x(i), points.y(value));
                    if first.is_some() {
                        cr.line_to(x, y);
                    } else {
                        cr.new_path();
                        cr.move_to(x, y);
                        first = Some((i, x, y));
                    }
                } else if let Some((index, start, y)) = first.take() {
                    if i == index + 1 {
                        draw_sample(cr, color, start, y);
                        continue;
                    }
                    set_rgb(cr, color, 1.0);
                    if self.fill {
                        let _ = cr.stroke_preserve();
                        cr.line_to(points.x(i - 1), points.h);
                        cr.line_to(start, points.h);
                        cr.close_path();
                        set_rgb(cr, color, 0.16);
                        let _ = cr.fill();
                    } else {
                        let _ = cr.stroke();
                    }
                }
            }
            if role == "g-tx" {
                cr.set_dash(&[], 0.0);
            }
        }
    }

    fn draw_curves(&mut self, cr: &cairo::Context, theme: &ThemeColors, points: &Plot) {
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_cap(cairo::LineCap::Round);
        for (series, role) in self.roles.iter().enumerate() {
            let color = theme.get_role(role);
            if role == "g-tx" {
                cr.set_dash(TX_DASH, 0.0);
            }
            let mut i = 0;
            let mut last = None;
            while i < self.count {
                let mut n = 0;
                while i < self.count {
                    let value = self.at(series, i);
                    let index = i;
                    i += 1;
                    if !value.is_finite() {
                        if n > 0 {
                            break;
                        }
                    } else {
                        self.curve_x[n] = points.x(index);
                        self.curve_y[n] = points.y(value);
                        n += 1;
                    }
                }
                if n == 0 {
                    continue;
                }
                let xs = &self.curve_x[..n];
                let ys = &self.curve_y[..n];
                last = Some((xs[n - 1], ys[n - 1]));
                if n == 1 {
                    draw_sample(cr, color, xs[0], ys[0]);
                    continue;
                }
                if self.fill {
                    curve(cr, xs, ys, points.h);
                    cr.line_to(xs[n - 1], points.h);
                    cr.line_to(xs[0], points.h);
                    cr.close_path();
                    let gradient = cairo::LinearGradient::new(0.0, 0.0, 0.0, points.h);
                    gradient.add_color_stop_rgba(
                        0.0,
                        color.red(),
                        color.green(),
                        color.blue(),
                        0.38,
                    );
                    gradient.add_color_stop_rgba(
                        1.0,
                        color.red(),
                        color.green(),
                        color.blue(),
                        0.02,
                    );
                    let _ = cr.set_source(gradient);
                    let _ = cr.fill();
                }
                curve(cr, xs, ys, points.h);
                set_rgb(cr, color, 0.18);
                cr.set_line_width(5.0);
                let _ = cr.stroke_preserve();
                set_rgb(cr, color, 1.0);
                cr.set_line_width(1.75);
                let _ = cr.stroke();
            }
            if let Some((x, y)) = last.filter(|(x, _)| *x >= 0.0) {
                set_rgb(cr, theme.get_role("g-bg"), 1.0);
                cr.arc(x, y, 4.5, 0.0, 2.0 * PI);
                let _ = cr.fill();
                set_rgb(cr, color, 1.0);
                cr.arc(x, y, 3.0, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
            if role == "g-tx" {
                cr.set_dash(&[], 0.0);
            }
        }
    }
}

// A segment without a neighbour has no stroke or area. Keep the
// reading visible without drawing a line across a sampling gap.
fn draw_sample(cr: &cairo::Context, color: gdk::RGBA, x: f64, y: f64) {
    cr.new_path();
    set_rgb(cr, color, 1.);
    cr.arc(x, y, 2., 0., 2. * PI);
    let _ = cr.fill();
}

struct Plot {
    x0: f64,
    step: f64,
    h: f64,
    top: f64,
    bottom: f64,
    scale: f64,
}

impl Plot {
    fn x(&self, i: usize) -> f64 {
        self.x0 + i as f64 * self.step
    }

    fn y(&self, value: f64) -> f64 {
        self.h - (value.clamp(self.bottom, self.top) - self.bottom) * self.scale
    }
}

// Catmull–Rom through the samples as cubic Béziers, kept inside the plot.
fn curve(cr: &cairo::Context, xs: &[f64], ys: &[f64], h: f64) {
    cr.move_to(xs[0], ys[0]);
    for k in 0..xs.len() - 1 {
        let previous = k.saturating_sub(1);
        let next = (k + 2).min(xs.len() - 1);
        let c1x = xs[k] + (xs[k + 1] - xs[previous]) / 6.0;
        let c1y = ys[k] + (ys[k + 1] - ys[previous]) / 6.0;
        let c2x = xs[k + 1] - (xs[next] - xs[k]) / 6.0;
        let c2y = ys[k + 1] - (ys[next] - ys[k]) / 6.0;
        cr.curve_to(
            c1x,
            c1y.clamp(0.0, h),
            c2x,
            c2y.clamp(0.0, h),
            xs[k + 1],
            ys[k + 1],
        );
    }
}

#[derive(Clone, Debug)]
pub struct Slice {
    pub label: String,
    pub value: f64,
    pub other: bool,
}

impl Slice {
    pub fn new(label: impl Into<String>, value: f64) -> Self {
        Self {
            label: label.into(),
            value,
            other: false,
        }
    }

    pub fn role_for(slices: &[Self], index: usize) -> &'static str {
        if slices[index].other {
            "idle"
        } else {
            SERIES[index % SERIES.len()]
        }
    }
}

pub struct PieGraph {
    area: gtk::DrawingArea,
    state: Rc<RefCell<PieState>>,
}

struct PieState {
    theme: Rc<RefCell<ThemeColors>>,
    morph: Motion,
    slices: Vec<Slice>,
    share_from: Vec<f64>,
    share_to: Vec<f64>,
    total: f64,
    center: Option<PieCenter>,
}

impl PieGraph {
    pub fn new(theme: Rc<RefCell<ThemeColors>>) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(-1, 320);
        let state = Rc::new(RefCell::new(PieState {
            theme,
            morph: Motion::new(&area, 480_000),
            slices: Vec::new(),
            share_from: Vec::new(),
            share_to: Vec::new(),
            total: 0.0,
            center: None,
        }));
        let draw_state = state.clone();
        area.connect_draw(move |area, cr| {
            draw_state.borrow_mut().draw(area, cr);
            glib::Propagation::Proceed
        });
        Self { area, state }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    pub(crate) fn connect_slice(&self, jump: Rc<dyn Fn(usize)>) {
        self.area.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        let state = self.state.clone();
        self.area.connect_button_press_event(move |area, event| {
            if event.button() != 1 {
                return glib::Propagation::Proceed;
            }
            let index = state.borrow().hit(area, event.position());
            if let Some(i) = index {
                jump(i);
            }
            glib::Propagation::Stop
        });
    }

    pub fn set_slices(&self, data: Vec<Slice>) {
        let mut state = self.state.borrow_mut();
        let progress = state.morph.progress();
        let count = data.len();
        state.share_from.resize(count, 0.0);
        for i in 0..count {
            state.share_from[i] = state.share_to.get(i).map_or(0.0, |&target| {
                let from = state.share_from[i];
                from + (target - from) * progress
            });
        }
        let total = data.iter().map(|sl| sl.value).sum::<f64>();
        state.total = total;
        state.share_to.clear();
        state.share_to.extend(
            data.iter()
                .map(|sl| if total > 0.0 { sl.value / total } else { 0.0 }),
        );
        state.slices = data;
        let upgraded = state.theme.borrow().upgraded;
        if upgraded {
            state.morph.start();
        } else {
            state.morph.stop();
            self.area.queue_draw();
        }
    }
}

impl PieState {
    fn shares<'a>(
        motion: &Motion,
        from: &'a [f64],
        to: &'a [f64],
        upgraded: bool,
    ) -> impl Fn(usize) -> f64 + 'a {
        let progress = upgraded.then(|| motion.progress());
        move |i: usize| {
            let target = to[i];
            progress.map_or(target, |progress| {
                let from = from[i];
                from + (target - from) * progress
            })
        }
    }

    fn hit(&self, area: &gtk::DrawingArea, (x, y): (f64, f64)) -> Option<usize> {
        let w = f64::from(area.allocated_width());
        let h = f64::from(area.allocated_height());
        let (x, y) = (x - w / 2.0, y - h / 2.0);
        let r = (w.min(h) / 2.0 - 12.0).max(1.0);
        if !(r * 0.58..=r).contains(&x.hypot(y)) {
            return None;
        }
        let share = Self::shares(
            &self.morph,
            &self.share_from,
            &self.share_to,
            self.theme.borrow().upgraded,
        );
        let mut turn = (y.atan2(x) / (2.0 * PI) + 0.25).rem_euclid(1.0);
        for (i, slice) in self.slices.iter().enumerate() {
            turn -= share(i);
            if turn < 0.0 {
                return (!slice.other).then_some(i);
            }
        }
        None
    }

    fn draw(&mut self, area: &gtk::DrawingArea, cr: &cairo::Context) {
        if self.slices.is_empty() {
            return;
        }
        let theme = self.theme.borrow();
        let width = f64::from(area.allocated_width());
        let height = f64::from(area.allocated_height());
        let (cx, cy) = (width / 2.0, height / 2.0);
        let radius = (width.min(height) / 2.0 - 12.0).max(1.0);
        let inner = radius * 0.58;

        let share = Self::shares(
            &self.morph,
            &self.share_from,
            &self.share_to,
            theme.upgraded,
        );
        let mut a = -PI / 2.0;
        for i in 0..self.slices.len() {
            let b = a + share(i) * 2.0 * PI;
            let color = theme.get_role(Slice::role_for(&self.slices, i));
            if theme.upgraded {
                let grad = cairo::RadialGradient::new(cx, cy, inner, cx, cy, radius);
                grad.add_color_stop_rgb(
                    0.0,
                    color.red() * 0.72,
                    color.green() * 0.72,
                    color.blue() * 0.72,
                );
                grad.add_color_stop_rgb(1.0, color.red(), color.green(), color.blue());
                let _ = cr.set_source(&grad);
            } else {
                set_rgb(cr, color, 1.0);
            }
            cr.move_to(cx, cy);
            cr.arc(cx, cy, radius, a, b);
            cr.close_path();
            let _ = cr.fill();
            a = b;
        }

        let ground = theme.get_role("bg");
        set_rgb(cr, ground, 1.0);
        if self.slices.len() > 1 {
            cr.set_line_width(if theme.upgraded { 3.0 } else { 2.0 });
            a = -PI / 2.0;
            for i in 0..self.slices.len() {
                cr.move_to(cx, cy);
                cr.line_to(cx + radius * a.cos(), cy + radius * a.sin());
                a += share(i) * 2.0 * PI;
            }
            let _ = cr.stroke();
        }
        cr.arc(cx, cy, inner, 0.0, 2.0 * PI);
        let _ = cr.fill();

        if theme.upgraded {
            let shade = cairo::RadialGradient::new(cx, cy, inner * 0.82, cx, cy, inner);
            shade.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.0);
            let alpha = if fmt::luminance(ground) > 0.4 {
                0.08
            } else {
                0.28
            };
            shade.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, alpha);
            let _ = cr.set_source(&shade);
            cr.arc(cx, cy, inner, 0.0, 2.0 * PI);
            let _ = cr.fill();

            if self.total > 0.0 {
                let first = &self.slices[0];
                let percent = (first.value / self.total * 100.0).round_ties_even() as i32;
                let center = self.center.get_or_insert_with(|| PieCenter::new(area));
                center.update(percent, &first.label, inner);
                center.draw(cr, &theme, cx, cy);
            }
        }
    }
}

struct PieCenter {
    big: pango::Layout,
    small: pango::Layout,
    percent: Option<i32>,
    label: String,
    radius: i32,
}

impl PieCenter {
    fn new(area: &gtk::DrawingArea) -> Self {
        let big = area.create_pango_layout(Some(""));
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrFontFeatures::new("tnum 1"));
        attrs.insert(pango::AttrSize::new_size_absolute(34 * pango::SCALE));
        attrs.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
        big.set_attributes(Some(&attrs));

        let small = area.create_pango_layout(Some(""));
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrSize::new_size_absolute(12 * pango::SCALE));
        small.set_attributes(Some(&attrs));
        small.set_ellipsize(pango::EllipsizeMode::End);
        Self {
            big,
            small,
            percent: None,
            label: String::new(),
            radius: 0,
        }
    }

    fn update(&mut self, percent: i32, label: &str, radius: f64) {
        if self.percent == Some(percent) && self.label == label && self.radius == radius as i32 {
            return;
        }
        if self.percent != Some(percent) {
            self.big.set_text(&format!("{percent}%"));
            self.percent = Some(percent);
        }
        if self.label != label {
            self.small.set_text(label);
            self.label.clear();
            self.label.push_str(label);
        }
        self.small
            .set_width((radius * 1.4 * f64::from(pango::SCALE)) as i32);
        self.radius = radius as i32;
    }

    fn draw(&self, cr: &cairo::Context, theme: &ThemeColors, cx: f64, cy: f64) {
        let (bw, bh) = self.big.pixel_size();
        let (sw, sh) = self.small.pixel_size();
        let y = cy - f64::from(bh + sh) / 2.0;
        set_rgb(cr, theme.get_role("ink"), 1.0);
        cr.move_to(cx - f64::from(bw) / 2.0, y);
        pangocairo::functions::show_layout(cr, &self.big);
        set_rgb(cr, theme.get_role("idle"), 1.0);
        cr.move_to(cx - f64::from(sw) / 2.0, y + f64::from(bh));
        pangocairo::functions::show_layout(cr, &self.small);
    }
}

pub struct ColorChip {
    area: gtk::DrawingArea,
    role: Rc<RefCell<String>>,
}

impl ColorChip {
    pub fn for_role(theme: Rc<RefCell<ThemeColors>>, role: &str, size: i32) -> Self {
        Self::new(theme, role, gdk::RGBA::BLACK, size, false)
    }

    pub fn fixed(theme: Rc<RefCell<ThemeColors>>, hex: &str, size: i32, outline: bool) -> Self {
        let color = gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK);
        Self::new(theme, "", color, size, outline)
    }

    fn new(
        theme: Rc<RefCell<ThemeColors>>,
        role: &str,
        fixed: gdk::RGBA,
        size: i32,
        outline: bool,
    ) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(size, size);
        area.set_valign(gtk::Align::Center);
        let role = Rc::new(RefCell::new(role.to_owned()));
        let draw_role = role.clone();
        area.connect_draw(move |area, cr| {
            let theme = theme.borrow();
            let role = draw_role.borrow();
            let color = if role.is_empty() {
                fixed
            } else {
                theme.get_role(&role)
            };
            let width = f64::from(area.allocated_width());
            let height = f64::from(area.allocated_height());
            let radius = width.min(height) * 0.5;
            set_rgb(cr, color, 1.0);
            rounded_rect(cr, 0.0, 0.0, width, height, radius);
            let _ = cr.fill();
            if outline {
                set_rgb(cr, theme.get_role("ink"), 0.35);
                cr.set_line_width(1.0);
                rounded_rect(cr, 0.5, 0.5, width - 1.0, height - 1.0, radius);
                let _ = cr.stroke();
            }
            glib::Propagation::Proceed
        });
        Self { area, role }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    pub fn set_role(&self, role: &str) {
        let mut current = self.role.borrow_mut();
        if *current != role {
            current.clear();
            current.push_str(role);
            self.area.queue_draw();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

fn band_extent(area: f64, span: f64) -> f64 {
    if span > 0.0 { area / span } else { 0.0 }
}

fn worst_aspect_ratio(sizes: &[f64], extent: f64) -> f64 {
    if extent <= 0.0 {
        return f64::INFINITY;
    }
    let mut worst: f64 = 0.0;
    for size in sizes {
        let side = size / extent;
        if side <= 0.0 {
            return f64::INFINITY;
        }
        let ratio = if extent > side {
            extent / side
        } else {
            side / extent
        };
        worst = worst.max(ratio);
    }
    worst
}

/// Lay out descending sizes already scaled to the available area.
/// Zero-sized entries keep their place in the output.
pub fn squarify(sizes: &[f64], mut x: f64, mut y: f64, mut dx: f64, mut dy: f64) -> Vec<Rect> {
    let mut rects = Vec::with_capacity(sizes.len());
    let mut start = 0;
    while start < sizes.len() {
        let horizontal = dx >= dy;
        let span = if horizontal { dy } else { dx };
        let mut end = start + 1;
        let mut covered = sizes[start];
        let mut worst = worst_aspect_ratio(&sizes[start..end], band_extent(covered, span));
        while end < sizes.len() {
            let next_area = covered + sizes[end];
            let next = worst_aspect_ratio(&sizes[start..=end], band_extent(next_area, span));
            if next <= worst {
                covered = next_area;
                worst = next;
                end += 1;
            } else {
                break;
            }
        }

        let extent = band_extent(covered, span);
        let mut cursor = if horizontal { y } else { x };
        for &size in &sizes[start..end] {
            let side = band_extent(size, extent);
            rects.push(if horizontal {
                Rect {
                    x,
                    y: cursor,
                    w: extent,
                    h: side,
                }
            } else {
                Rect {
                    x: cursor,
                    y,
                    w: side,
                    h: extent,
                }
            });
            cursor += side;
        }
        if horizontal {
            x += extent;
            dx -= extent;
        } else {
            y += extent;
            dy -= extent;
        }
        start = end;
    }
    rects
}

#[derive(Default)]
struct TreemapState {
    entries: Vec<ScanEntry>,
    rects: Vec<Rect>,
    labels: Vec<[Option<pango::Layout>; 2]>,
    laid_size: Option<(i32, i32)>,
}

#[derive(Clone)]
pub struct TreemapGraph {
    area: gtk::DrawingArea,
    state: Rc<RefCell<TreemapState>>,
}

impl TreemapGraph {
    pub fn new(theme: Rc<RefCell<ThemeColors>>) -> Self {
        let area = gtk::DrawingArea::new();
        area.set_size_request(-1, 380);
        let state = Rc::new(RefCell::new(TreemapState::default()));
        let draw_state = state.clone();
        let name_font = pango::FontDescription::from_string("Inter 9");
        area.connect_draw(move |widget, cr| {
            draw_state
                .borrow_mut()
                .draw(widget, cr, &theme.borrow(), &name_font);
            glib::Propagation::Proceed
        });
        Self { area, state }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    pub fn set_entries(&self, entries: Vec<ScanEntry>) {
        {
            let mut state = self.state.borrow_mut();
            state.labels.clear();
            state.labels.resize_with(entries.len(), Default::default);
            state.entries = entries;
            state.laid_size = None;
        }
        self.area.queue_draw();
    }
}

impl TreemapState {
    fn draw(
        &mut self,
        widget: &gtk::DrawingArea,
        cr: &cairo::Context,
        theme: &ThemeColors,
        name_font: &pango::FontDescription,
    ) {
        let (width, height) = (widget.allocated_width(), widget.allocated_height());
        let background = theme.get_role("g-bg");
        set_rgb(cr, background, 1.0);
        let _ = cr.paint();
        if self.entries.is_empty() || width <= 0 || height <= 0 {
            return;
        }

        if self.laid_size != Some((width, height)) {
            let total: f64 = self.entries.iter().map(|entry| entry.size as f64).sum();
            if total <= 0.0 {
                return;
            }
            let (w, h) = (f64::from(width), f64::from(height));
            let sizes: Vec<_> = self
                .entries
                .iter()
                .map(|entry| entry.size as f64 * w * h / total)
                .collect();
            self.rects = squarify(&sizes, 0.0, 0.0, w, h);
            self.laid_size = Some((width, height));
        }

        for (index, (&rect, entry)) in self.rects.iter().zip(&self.entries).enumerate() {
            let mut tile = theme.get_role(SERIES[index % SERIES.len()]);
            if !entry.is_dir {
                tile.set_red(tile.red() * 0.7 + background.red() * 0.3);
                tile.set_green(tile.green() * 0.7 + background.green() * 0.3);
                tile.set_blue(tile.blue() * 0.7 + background.blue() * 0.3);
            }
            if theme.upgraded {
                let gradient = cairo::LinearGradient::new(0.0, rect.y, 0.0, rect.y + rect.h);
                gradient.add_color_stop_rgb(
                    0.0,
                    (tile.red() * 1.12).min(1.0),
                    (tile.green() * 1.12).min(1.0),
                    (tile.blue() * 1.12).min(1.0),
                );
                gradient.add_color_stop_rgb(
                    1.0,
                    tile.red() * 0.86,
                    tile.green() * 0.86,
                    tile.blue() * 0.86,
                );
                let _ = cr.set_source(&gradient);
                rounded_rect(
                    cr,
                    rect.x + 1.0,
                    rect.y + 1.0,
                    (rect.w - 2.0).max(0.0),
                    (rect.h - 2.0).max(0.0),
                    5.0,
                );
            } else {
                set_rgb(cr, tile, 1.0);
                cr.rectangle(
                    rect.x + 0.5,
                    rect.y + 0.5,
                    (rect.w - 1.0).max(0.0),
                    (rect.h - 1.0).max(0.0),
                );
            }
            let _ = cr.fill();

            if rect.w > 42.0 && rect.h > 20.0 {
                let ink = treemap_label_ink(theme, tile);
                let width = ((rect.w - 12.0) * f64::from(pango::SCALE)) as i32;
                let _ = cr.save();
                cr.rectangle(rect.x, rect.y, rect.w, rect.h);
                cr.clip();
                let lines = if rect.h > 38.0 { 2 } else { 1 };
                for (line, slot) in self.labels[index].iter_mut().take(lines).enumerate() {
                    let layout = slot.get_or_insert_with(|| {
                        let layout = widget.create_pango_layout(None);
                        layout.set_font_description(Some(name_font));
                        layout.set_ellipsize(pango::EllipsizeMode::End);
                        if line == 0 {
                            layout.set_text(&entry.name);
                        } else {
                            layout.set_text(&fmt::bytes(entry.size as i64));
                        }
                        layout
                    });
                    if layout.width() != width {
                        layout.set_width(width);
                    }
                    let (offset, alpha) = if line == 0 { (4.0, 1.0) } else { (19.0, 0.78) };
                    set_rgb(cr, ink, alpha);
                    cr.move_to(rect.x + 6.0, rect.y + offset);
                    pangocairo::functions::show_layout(cr, layout);
                }
                let _ = cr.restore();
            }
        }
    }
}

fn treemap_label_ink(theme: &ThemeColors, tile: gdk::RGBA) -> gdk::RGBA {
    let candidates = [
        gdk::RGBA::WHITE,
        gdk::RGBA::BLACK,
        theme.get_role("ink"),
        theme.get_role("bg"),
    ];
    let mut best = (0.0, candidates[0]);
    for ink in candidates {
        let contrast = fmt::contrast(ink, tile);
        if contrast > best.0 {
            best = (contrast, ink);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_clamps_and_lands_on_the_target() {
        assert_eq!(ease_out(-0.1), 0.0);
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(0.5), 0.875);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(1.1), 1.0);
    }

    #[test]
    fn squarify_preserves_areas_and_entry_order_without_overlap() {
        let sizes = [30.0, 25.0, 20.0, 15.0, 10.0, 0.0];
        for (width, height) in [(10.0, 10.0), (5.0, 20.0), (20.0, 5.0)] {
            let rects = squarify(&sizes, 3.0, 4.0, width, height);
            assert_eq!(rects.len(), sizes.len());
            for (i, (rect, size)) in rects.iter().zip(sizes).enumerate() {
                let eps = 1e-9;
                assert!((rect.w * rect.h - size).abs() < eps);
                assert!(rect.x >= 3.0 - eps && rect.y >= 4.0 - eps);
                assert!(rect.x + rect.w <= 3.0 + width + eps);
                assert!(rect.y + rect.h <= 4.0 + height + eps);
                for previous in &rects[..i] {
                    let overlap_x =
                        (previous.x + previous.w).min(rect.x + rect.w) - previous.x.max(rect.x);
                    let overlap_y =
                        (previous.y + previous.h).min(rect.y + rect.h) - previous.y.max(rect.y);
                    assert!(overlap_x <= eps || overlap_y <= eps);
                }
            }
        }
        assert!(squarify(&[], 0.0, 0.0, 0.0, 0.0).is_empty());
    }

    #[test]
    fn others_uses_the_neutral_color_and_series_roles_wrap() {
        let mut slices = vec![Slice::new("Process", 1.0); 10];
        slices[9].other = true;
        assert_eq!(Slice::role_for(&slices, 0), "s0");
        assert_eq!(Slice::role_for(&slices, 7), "s7");
        assert_eq!(Slice::role_for(&slices, 8), "s0");
        assert_eq!(Slice::role_for(&slices, 9), "idle");
    }
}
