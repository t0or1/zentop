use crate::{
    graphs::{ColorChip, MOTION_FRAME_US, SERIES, Slice, ease_out},
    theme::ThemeColors,
    util::{AppContext, fmt, ui},
};
use gtk::{glib, pango, prelude::*};
use std::{cell::RefCell, rc::Rc};

pub struct Legend {
    widget: gtk::Box,
    rows: Vec<LegendRow>,
}

struct LegendRow {
    widget: gtk::Widget,
    name: gtk::Label,
    value: gtk::Label,
    chip: ColorChip,
}

impl Legend {
    pub fn new(ctx: &AppContext, count: usize) -> Self {
        Self::build(ctx, count, None)
    }

    pub(crate) fn build(
        ctx: &AppContext,
        count: usize,
        on_click: Option<Rc<dyn Fn(usize)>>,
    ) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let mut rows = Vec::with_capacity(count);
        for i in 0..count {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            row.style_context().add_class("zt-legend-row");
            let chip = ColorChip::for_role(ctx.theme.clone(), SERIES[i % SERIES.len()], 10);
            let name = ui::label("", "props-value", 0.0);
            name.set_ellipsize(pango::EllipsizeMode::End);
            let value = ui::label("", "props-value", 1.0);
            value.set_attributes(Some(&ctx.tnum));
            row.pack_start(chip.widget(), false, false, 0);
            row.pack_start(&name, true, true, 0);
            row.pack_start(&value, false, false, 0);
            let row: gtk::Widget = if let Some(jump) = on_click.clone() {
                let button = gtk::Button::new();
                button.style_context().add_class("zt-icon-btn");
                button.add(&row);
                button.connect_clicked(move |_| jump(i));
                button.upcast()
            } else {
                row.upcast()
            };
            row.show_all();
            row.set_no_show_all(true);
            row.hide();
            widget.pack_start(&row, false, false, 0);
            rows.push(LegendRow {
                widget: row,
                name,
                value,
                chip,
            });
        }
        Self { widget, rows }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    /// Update the fixed set of rows with percentages of the whole or disk sizes.
    pub fn update(&self, slices: &[Slice], as_bytes: bool) {
        let total: f64 = slices.iter().map(|slice| slice.value).sum();
        let total = if total <= 0.0 { 1.0 } else { total };
        for (i, row) in self.rows.iter().enumerate() {
            if let Some(slice) = slices.get(i) {
                if row.widget.is::<gtk::Button>() {
                    row.widget.set_sensitive(!slice.other);
                }
                row.chip.set_role(Slice::role_for(slices, i));
                ui::set_text(&row.name, &slice.label);
                let value = if as_bytes {
                    fmt::bytes(slice.value as i64)
                } else {
                    fmt::one_decimal(slice.value / total * 100.0, "%")
                };
                ui::set_text(&row.value, &value);
                if !row.widget.is_visible() {
                    row.widget.show();
                }
            } else if row.widget.is_visible() {
                row.widget.hide();
            }
        }
    }

    pub fn redraw_swatches(&self) {
        for row in &self.rows {
            row.chip.widget().queue_draw();
        }
    }
}

const BAR_DURATION_US: i64 = 380_000;
const FRACTION_TOLERANCE: f64 = 0.001;

pub struct EasedBar {
    pub bar: gtk::ProgressBar,
    theme: Rc<RefCell<ThemeColors>>,
    state: Rc<RefCell<BarState>>,
}

#[derive(Default)]
struct BarState {
    from: f64,
    to: f64,
    started: i64,
    drawn: i64,
    tick: Option<gtk::TickCallbackId>,
}

impl EasedBar {
    pub fn new(theme: Rc<RefCell<ThemeColors>>, css_class: &str) -> Self {
        let bar = gtk::ProgressBar::new();
        bar.style_context().add_class(css_class);
        Self {
            bar,
            theme,
            state: Rc::default(),
        }
    }

    pub fn set_value(&self, value: f64) {
        if value.is_nan() {
            return;
        }
        let value = value.clamp(0.0, 1.0);
        let displayed = self.bar.fraction();
        let mut state = self.state.borrow_mut();
        if (state.to - value).abs() < FRACTION_TOLERANCE
            && (state.tick.is_some() || (displayed - value).abs() < FRACTION_TOLERANCE)
        {
            return;
        }
        state.to = value;

        let clock = if self.theme.borrow().upgraded
            && self.bar.is_mapped()
            && crate::graphs::animations_enabled(&self.bar)
        {
            self.bar.frame_clock()
        } else {
            None
        };
        let Some(clock) = clock else {
            let tick = state.tick.take();
            drop(state);
            if let Some(tick) = tick {
                tick.remove();
            }
            self.bar.set_fraction(value);
            return;
        };

        state.from = displayed;
        state.started = clock.frame_time();
        state.drawn = 0;
        if state.tick.is_none() {
            let shared = Rc::clone(&self.state);
            state.tick = Some(self.bar.add_tick_callback(move |bar, clock| {
                let now = clock.frame_time();
                let (fraction, flow) = {
                    let mut state = shared.borrow_mut();
                    let elapsed = now - state.started;
                    if elapsed >= BAR_DURATION_US {
                        state.tick.take();
                        (state.to, glib::ControlFlow::Break)
                    } else if now - state.drawn < MOTION_FRAME_US {
                        return glib::ControlFlow::Continue;
                    } else {
                        state.drawn = now;
                        let progress = ease_out(elapsed as f64 / BAR_DURATION_US as f64);
                        let fraction = state.from + (state.to - state.from) * progress;
                        (fraction, glib::ControlFlow::Continue)
                    }
                };
                bar.set_fraction(fraction);
                flow
            }));
        }
    }
}
