use gtk::{gdk::RGBA, glib, pango, prelude::*};
use std::{cell::Cell, rc::Rc};
use zentop::{
    theme::Ink,
    util::{AppContext, fmt, ui},
};

#[test]
fn formats_bytes_rates_and_durations_like_vala() {
    for (size, formatted) in [
        (-1, "-"),
        (0, "0B"),
        (1023, "1023B"),
        (1024, "1.0KB"),
        (1280, "1.2KB"),
        (1048575, "1024.0KB"),
        (1048576, "1.0MB"),
        (1 << 30, "1.0GB"),
        (1 << 40, "1.0TB"),
        (1 << 50, "1.0PB"),
    ] {
        assert_eq!(fmt::bytes(size), formatted);
    }
    assert_eq!(fmt::rate(-1.0), "-");
    assert_eq!(fmt::rate(1536.9), "1.5KB/s");
    assert_eq!(fmt::duration(59.9), "0:59");
    assert_eq!(fmt::duration(3600.0), "1:00:00");
    assert_eq!(fmt::duration(3661.9), "1:01:01");
}

#[test]
fn uses_local_time_today_and_a_local_date_for_older_processes() {
    let epoch = 1_700_000_000;
    let local = glib::DateTime::from_unix_local(epoch).unwrap();
    let day = local.year() * 1000 + local.day_of_year();
    assert_eq!(fmt::started(epoch, day), local.format("%H:%M:%S").unwrap());
    assert_eq!(fmt::started(epoch, day + 1), local.format("%b %d").unwrap());
    assert_eq!(fmt::started(0, day), "-");
}

#[test]
fn highlight_ink_favors_the_higher_contrast() {
    assert_eq!(fmt::contrast_ink("#121212"), Ink::White);
    assert_eq!(fmt::contrast_ink("#fcfcfc"), Ink::Black);
    assert_eq!(fmt::contrast_ink("unknown-color"), Ink::White);
    assert_eq!(fmt::contrast_ink("#121212"), Ink::White);
    assert!((fmt::contrast(RGBA::BLACK, RGBA::WHITE) - 21.0).abs() < 1e-12);
}

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn gtk_helpers_keep_the_layout_typography_and_transitions() {
    gtk::disable_setlocale();
    gtk::init().expect("GTK display");
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let ctx = AppContext::new(&window);
    assert_eq!(ctx.window().as_ref(), Some(&window));
    assert!(ctx.total_mem > 0);

    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let (row, value) = ui::section_header(&parent, "CPU", 7, &ctx.tnum, true);
    let value = value.unwrap();
    let heading = row.children()[0].clone().downcast::<gtk::Label>().unwrap();
    assert_eq!(heading.label(), "CPU");
    assert!(heading.style_context().has_class("section-label"));
    assert!(value.style_context().has_class("zt-stat-value"));
    assert_eq!(row.spacing(), 12);
    assert_eq!(row.margin_top(), 7);
    assert_eq!(value.xalign(), 1.0);
    assert_eq!(
        row.query_child_packing(&value),
        (false, false, 0, gtk::PackType::End)
    );
    assert_eq!(
        parent.query_child_packing(&row),
        (false, false, 0, gtk::PackType::Start)
    );
    let features = value
        .attributes()
        .unwrap()
        .iterator()
        .get(pango::AttrType::FontFeatures)
        .unwrap()
        .downcast::<pango::AttrFontFeatures>()
        .unwrap();
    assert_eq!(features.features(), "tnum 1");

    let (without_value, value_none) = ui::section_header(&parent, "RAM", 0, &ctx.tnum, false);
    assert!(value_none.is_none());
    assert_eq!(without_value.children().len(), 1);

    let changes = Rc::new(Cell::new(0));
    value.connect_notify_local(Some("label"), {
        let changes = changes.clone();
        move |_, _| changes.set(changes.get() + 1)
    });
    ui::set_text(&value, "-");
    ui::set_text(&value, "15%");
    ui::set_text(&value, "15%");
    assert_eq!(changes.get(), 1);

    let button = ui::text_button("Scan");
    ui::margins(&button, 1, 2, 3, 4);
    assert!(button.style_context().has_class("tree-toggle"));
    assert_eq!(button.margin_start(), 1);
    assert_eq!(button.margin_end(), 2);
    assert_eq!(button.margin_top(), 3);
    assert_eq!(button.margin_bottom(), 4);

    use gtk::StackTransitionType::{Crossfade, None, SlideLeftRight};
    let top = gtk::Stack::new();
    let sub = gtk::Stack::new();
    ctx.add_stack(&top);
    ctx.add_stack(&sub);
    assert_eq!(top.transition_type(), None);
    assert_eq!(sub.transition_type(), None);
    ctx.theme.borrow_mut().upgraded = true;
    ctx.apply_motion_all();
    assert_eq!(
        (top.transition_type(), top.transition_duration()),
        (Crossfade, 160)
    );
    assert_eq!(
        (sub.transition_type(), sub.transition_duration()),
        (SlideLeftRight, 220)
    );
    ctx.theme.borrow_mut().upgraded = false;
    ctx.apply_motion_all();
    assert_eq!(top.transition_type(), None);
    assert_eq!(sub.transition_type(), None);
    // SAFETY: the window is local and no code accesses it after destruction.
    unsafe { window.destroy() };
}
