use gtk::{
    cairo,
    gdk::{RGBA, prelude::GdkContextExt},
};
use std::time::Instant;

pub(crate) const WINDOW: f64 = 60.0;
pub(crate) const CAPACITY: usize = 31;

// Use timestamps, not point indices. Leave space for missed intervals.
pub(crate) fn trace(
    cr: &cairo::Context,
    size: (i32, i32),
    color: RGBA,
    now: Instant,
    points: impl Iterator<Item = (Instant, f64, bool)>,
) {
    ages(
        cr,
        size,
        color,
        WINDOW,
        3.5,
        points.map(|(time, value, gap)| (now.duration_since(time).as_secs_f64(), value, gap)),
    );
}

// Samples are oldest first. The age and both limits use seconds.
pub(crate) fn ages(
    cr: &cairo::Context,
    size: (i32, i32),
    color: RGBA,
    window: f64,
    max_gap: f64,
    points: impl Iterator<Item = (f64, f64, bool)>,
) {
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    cr.set_source_rgba(color.red(), color.green(), color.blue(), 0.08);
    let _ = cr.paint();
    GdkContextExt::set_source_rgba(cr, &color);
    cr.set_line_width(1.5);
    cr.set_line_cap(cairo::LineCap::Round);
    let mut prev = None;
    for (age, ratio, gap) in points {
        if !ratio.is_finite() {
            prev = None;
            continue;
        }
        let x = (1.0 - age / window) * (w - 2.0) + 1.0;
        let y = 2.0 + (1.0 - ratio.clamp(0.0, 1.0)) * (h - 4.0);
        if gap || prev.is_none_or(|p| p - age > max_gap) {
            cr.move_to(x, y);
        }
        cr.line_to(x, y);
        prev = Some(age);
    }
    let _ = cr.stroke();
}
