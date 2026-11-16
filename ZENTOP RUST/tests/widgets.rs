use gtk::{glib, pango, prelude::*};
use std::{
    cell::RefCell,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use zentop::{
    graphs::Slice,
    util::AppContext,
    widgets::{EasedBar, Legend},
};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn legend_reuses_its_rows_and_progress_bars_follow_the_theme() {
    gtk::disable_setlocale();
    gtk::init().expect("GTK display");
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let ctx = AppContext::new(&window);
    verify_legend(&ctx);
    verify_progress(&ctx);
    // SAFETY: this local window is never accessed after destruction.
    unsafe { window.destroy() };
}

fn verify_legend(ctx: &AppContext) {
    let legend = Legend::new(ctx, 4);
    legend.widget().show_all();
    let rows = legend.widget().children();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .all(|row| row.is_no_show_all() && !row.is_visible())
    );

    let mut other = Slice::new("Others", 0.05);
    other.other = true;
    legend.update(
        &[Slice::new("First", 0.3), Slice::new("Second", 0.15), other],
        false,
    );
    assert_eq!(label_text(&rows[0], 1), "First");
    assert_eq!(label_text(&rows[0], 2), "60.0%");
    assert_eq!(label_text(&rows[1], 2), "30.0%");
    assert_eq!(label_text(&rows[2], 2), "10.0%");
    assert!(rows[..3].iter().all(WidgetExt::is_visible));
    assert!(!rows[3].is_visible());
    let name = row_label(&rows[0], 1);
    let value = row_label(&rows[0], 2);
    assert_eq!(name.ellipsize(), pango::EllipsizeMode::End);
    assert_eq!(value.xalign(), 1.0);
    let features = value
        .attributes()
        .unwrap()
        .iterator()
        .get(pango::AttrType::FontFeatures)
        .unwrap()
        .downcast::<pango::AttrFontFeatures>()
        .unwrap();
    assert_eq!(features.features(), "tnum 1");

    legend.update(&[Slice::new("File", 2048.0)], true);
    legend.redraw_swatches();
    legend.widget().show_all();
    assert_eq!(legend.widget().children(), rows);
    assert_eq!(label_text(&rows[0], 1), "File");
    assert_eq!(label_text(&rows[0], 2), "2.0KB");
    assert!(rows[1..].iter().all(|row| !row.is_visible()));
    legend.update(&[Slice::new("Empty", 0.0)], false);
    assert_eq!(label_text(&rows[0], 2), "0.0%");
    legend.update(&[], false);
    assert!(rows.iter().all(|row| !row.is_visible()));
}

fn row_label(row: &gtk::Widget, index: usize) -> gtk::Label {
    row.downcast_ref::<gtk::Box>().unwrap().children()[index]
        .clone()
        .downcast()
        .unwrap()
}

fn label_text(row: &gtk::Widget, index: usize) -> glib::GString {
    row_label(row, index).label()
}

fn verify_progress(ctx: &AppContext) {
    let bar = EasedBar::new(ctx.theme.clone(), "ram-bar");
    assert!(bar.bar.style_context().has_class("ram-bar"));
    let window = gtk::OffscreenWindow::new();
    window.set_default_size(360, 25);
    window.add(&bar.bar);
    window.show_all();
    assert!(bar.bar.is_mapped());

    bar.set_value(1.2);
    assert_eq!(bar.bar.fraction(), 1.0);
    bar.set_value(-0.25);
    assert_eq!(bar.bar.fraction(), 0.0);
    bar.set_value(0.2);
    bar.set_value(0.2005);
    bar.set_value(f64::NAN);
    assert_eq!(bar.bar.fraction(), 0.2);

    let samples = Rc::new(RefCell::new(Vec::new()));
    bar.bar.connect_notify_local(Some("fraction"), {
        let samples = samples.clone();
        move |bar, _| samples.borrow_mut().push(bar.fraction())
    });
    ctx.theme.borrow_mut().upgraded = true;
    bar.set_value(0.9);
    assert_eq!(bar.bar.fraction(), 0.2);
    wait_for(|| bar.bar.fraction() == 0.9);
    {
        let samples = samples.borrow();
        assert!(samples.iter().any(|&sample| sample > 0.2 && sample < 0.9));
        assert!(samples.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(samples.last(), Some(&0.9));
    }

    bar.set_value(0.3);
    wait_for(|| bar.bar.fraction() < 0.9);
    let displayed = bar.bar.fraction();
    bar.set_value(0.8);
    assert_eq!(bar.bar.fraction(), displayed);
    bar.bar.hide();
    bar.set_value(0.5);
    assert_eq!(bar.bar.fraction(), 0.5);
    // SAFETY: the offscreen window and its child are not used after destruction.
    unsafe { window.destroy() };
}

fn wait_for(done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(4);
    let context = glib::MainContext::default();
    while !done() {
        assert!(
            Instant::now() < deadline,
            "progress bar did not reach the expected fraction"
        );
        if !context.iteration(false) {
            thread::sleep(Duration::from_millis(1));
        }
    }
}
