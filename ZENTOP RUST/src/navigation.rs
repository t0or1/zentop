//! GTK owns focus, input and the resting state. During travel a single
//! moving selection is painted over the existing label layouts.
use crate::{
    graphs::{Motion, rounded_rect},
    theme::ThemeColors,
    util::AppContext,
};
use gtk::{cairo, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Pill {
    x: f64,
    width: f64,
}

impl Pill {
    fn at(button: &gtk::ToggleButton, tabs: &gtk::StackSwitcher) -> Option<Self> {
        let (x, _) = button.translate_coordinates(tabs, 0, 0)?;
        Some(Self {
            x: x.into(),
            width: button.allocated_width().into(),
        })
    }

    fn travel(self, target: Self, t: f64) -> Self {
        // Accelerate briefly, then settle without overshooting adjacent tabs.
        let t = 1. - (1. - t).powi(3) * (1. + 3. * t);
        let dx = target.x - self.x;
        let stretch = (dx.abs() * 0.13).min(24.) * 4. * t * (1. - t);
        Self {
            x: self.x + dx * t - stretch * 0.5,
            width: self.width + (target.width - self.width) * t + stretch,
        }
    }
}

pub(crate) fn attach(tabs: &gtk::StackSwitcher, ctx: &AppContext) {
    // Subpages are added after their switcher. Bind just once when complete.
    let theme = RefCell::new(Some(ctx.theme.clone()));
    tabs.connect_realize(move |tabs| {
        if let Some(theme) = theme.take() {
            bind(tabs, theme);
        }
    });
}

fn bind(tabs: &gtk::StackSwitcher, theme: Rc<RefCell<ThemeColors>>) {
    let motion = Rc::new(Motion::interactive(tabs, 380_000));
    let previous = Rc::new(glib::WeakRef::<gtk::ToggleButton>::new());
    let path = Rc::new(Cell::new((Pill::default(), Pill::default())));
    for child in tabs.children() {
        AppContext::pointer_button(&child);
        let Ok(button) = child.downcast::<gtk::ToggleButton>() else {
            continue;
        };
        if button.is_active() {
            previous.set(Some(&button));
        }
        let previous = previous.clone();
        let path = path.clone();
        let motion = motion.clone();
        let theme = theme.clone();
        let weak = tabs.downgrade();
        button.connect_toggled(move |button| {
            if !button.is_active() {
                return;
            }
            let old = previous.upgrade();
            previous.set(Some(button));
            if !button.is_mapped() || !theme.borrow().upgraded {
                motion.stop();
                return;
            }
            let Some(tabs) = weak.upgrade() else { return };
            let Some(to) = Pill::at(button, &tabs) else {
                return;
            };
            let from = if motion.running() {
                let (start, end) = path.get();
                start.travel(end, motion.linear_progress())
            } else if let Some(start) = old.and_then(|b| Pill::at(&b, &tabs)) {
                start
            } else {
                return;
            };
            path.set((from, to));
            motion.start();
        });
    }
    let cancel = motion.clone();
    tabs.connect_unmap(move |_| cancel.stop());
    tabs.connect_draw(move |tabs, cr| {
        if !motion.running() || !theme.borrow().upgraded {
            return glib::Propagation::Proceed;
        }
        let Some(button) = previous.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let (start, end) = path.get();
        let t = motion.linear_progress();
        let pill = start.travel(end, t);
        draw(tabs, cr, &button, pill, t);
        glib::Propagation::Stop
    });
}

fn draw(
    tabs: &gtk::StackSwitcher,
    cr: &cairo::Context,
    button: &gtk::ToggleButton,
    pill: Pill,
    t: f64,
) {
    let style = tabs.style_context();
    let w = f64::from(tabs.allocated_width());
    let h = f64::from(tabs.allocated_height());
    gtk::render_background(&style, cr, 0., 0., w, h);
    gtk::render_frame(&style, cr, 0., 0., w, h);
    let height = f64::from(button.allocated_height());
    let y = (h - height) * 0.5;
    gtk::render_background(&button.style_context(), cr, pill.x, y, pill.width, height);
    let _ = cr.save();
    rounded_rect(cr, pill.x, y, pill.width, height, height / 2.);
    cr.clip();
    let peak = pill.x + (t * 1.8 - 0.4) * pill.width;
    let spread = 0.29 * pill.width;
    let shine = cairo::LinearGradient::new(peak - spread, y, peak + spread, y + height * 0.5);
    for (offset, alpha) in [(0., 0.), (0.5, 0.14), (1., 0.)] {
        shine.add_color_stop_rgba(offset, 1., 1., 1., alpha);
    }
    let _ = cr.set_source(shine);
    let _ = cr.paint();
    let _ = cr.restore();

    // Change the ink precisely at the moving edge so even the tabs that
    // the pill crosses remain readable. Reuse Pango's shaped glyphs.
    let Some(dim) = style.lookup_color("zt_dim") else {
        return;
    };
    let Some(bg) = style.lookup_color("zt_bg") else {
        return;
    };
    for child in tabs.children() {
        let Some(label) = child
            .downcast::<gtk::ToggleButton>()
            .ok()
            .and_then(|b| b.child())
            .and_downcast::<gtk::Label>()
        else {
            continue;
        };
        let Some(layout) = label.layout() else {
            continue;
        };
        // GTK3 reports layout offsets in the backing window's coordinates.
        let (lx, ly) = label.layout_offsets();
        let allocation = label.allocation();
        let Some((x, y0)) =
            label.translate_coordinates(tabs, lx - allocation.x(), ly - allocation.y())
        else {
            continue;
        };
        let paint = |color: &gtk::gdk::RGBA| {
            cr.set_source_rgb(color.red(), color.green(), color.blue());
            cr.move_to(x.into(), y0.into());
            pangocairo::functions::show_layout(cr, &layout);
        };
        paint(&dim);
        if f64::from(x) < pill.x + pill.width && f64::from(x + label.allocated_width()) > pill.x {
            let _ = cr.save();
            rounded_rect(cr, pill.x, y, pill.width, height, height / 2.);
            cr.clip();
            paint(&bg);
            let _ = cr.restore();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Pill;
    #[test]
    fn travel_is_bounded_and_interruptible_in_both_directions() {
        let a = Pill { x: 2., width: 170. };
        let b = Pill {
            x: 430.,
            width: 82.,
        };
        for (start, end) in [(a, b), (b, a)] {
            assert_eq!(start.travel(end, 0.), start);
            assert_eq!(start.travel(end, 1.), end);
            for i in 0..=100 {
                let mid = start.travel(end, i as f64 / 100.);
                assert!(mid.x >= a.x && mid.x + mid.width <= b.x + b.width);
                assert!(mid.width >= b.width && mid.width <= a.width + 24.);
                assert_eq!(mid.travel(start, 0.), mid);
            }
        }
    }
}
