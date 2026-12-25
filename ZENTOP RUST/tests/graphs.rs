use gtk::{cairo, gdk, glib, prelude::*};
use std::{
    cell::RefCell,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use zentop::{
    filesystems_data::ScanEntry,
    graphs::{HISTORY_LEN, HistoryGraph, Motion, PieGraph, Slice, TreemapGraph},
    theme::ThemeColors,
};

// GTK3 initialization is tied to one thread, so this runs in its own test binary.
#[test]
#[ignore = "requires an X11 or Wayland display"]
fn graphs_render_recent_samples_and_run_transitions_only_while_mapped() {
    gtk::init().expect("GTK display");
    verify_fill_gaps();
    let theme = Rc::new(RefCell::new(ThemeColors::default()));
    // When the ring wraps, a missing series must not inherit an old spike.
    let partial = HistoryGraph::new(theme.clone(), ["s0", "s1"], 100., true, 120);
    partial.push(&[2., 900.]);
    for _ in 0..HISTORY_LEN {
        partial.push(&[2.]);
    }
    let peaks = Rc::new(RefCell::new(Vec::new()));
    partial.set_scale_text({
        let peaks = peaks.clone();
        move |v| {
            peaks.borrow_mut().push(v);
            v.to_string()
        }
    });
    capture(partial.widget(), 240, 120);
    assert_eq!(peaks.borrow().last(), Some(&2.5));
    let history = HistoryGraph::new(theme.clone(), ["s0", "s1"], 100.0, true, 120);
    let recent = HistoryGraph::new(theme.clone(), ["s0", "s1"], 100.0, true, 120);
    let sample_count = HISTORY_LEN + 5;
    for i in 0..sample_count {
        let sample = [i as f64, f64::NAN];
        history.push(&sample);
        if i >= 5 {
            recent.push(&sample);
        }
    }
    let labels = Rc::new(RefCell::new(Vec::new()));
    history.set_scale_text({
        let labels = labels.clone();
        move |value| {
            labels.borrow_mut().push(value);
            format!("{value:.1}")
        }
    });
    recent.set_scale_text(|value| format!("{value:.1}"));
    history.set_float_bottom(true);
    recent.set_float_bottom(true);
    let window = offscreen(history.widget(), 240, 120);
    let pixels = || draw(history.widget(), 240, 120);
    assert_eq!(pixels(), capture(recent.widget(), 240, 120));
    assert!(labels.borrow().ends_with(&[69.0, 0.0]));
    let displayed = labels.borrow().len();
    pixels();
    assert_eq!(labels.borrow().len(), displayed);
    history.set_float_bottom(false);
    history.set_min_top(120.0);
    pixels();
    assert_eq!(labels.borrow().last(), Some(&120.0));
    labels.borrow_mut().clear();
    history.set_scale_text({
        let labels = labels.clone();
        move |value| {
            labels.borrow_mut().push(value);
            format!("changed {value}")
        }
    });
    pixels();
    assert_eq!(&*labels.borrow(), &[120.0]);
    history.push(&[200.0]);
    pixels();
    assert_eq!(labels.borrow().last(), Some(&250.0));
    // SAFETY: history is not drawn after its offscreen window is destroyed.
    unsafe { window.destroy() };

    theme.borrow_mut().upgraded = true;
    let pie = PieGraph::new(theme.clone());
    let target = PieGraph::new(theme);
    pie.set_slices(vec![Slice::new("Previous", 1.0)]);
    let slices = vec![Slice::new("First", 3.0), Slice::new("Second", 1.0)];
    pie.set_slices(slices.clone());
    target.set_slices(slices);
    assert_eq!(
        capture(pie.widget(), 320, 320),
        capture(target.widget(), 320, 320)
    );

    let area = gtk::DrawingArea::new();
    let motion = Motion::new(&area, 80_000);
    motion.start();
    assert!(!motion.running());
    assert_eq!(motion.progress(), 1.0);
    let window = offscreen(&area, 120, 60);
    let settings = area.settings().unwrap();
    let enabled = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(false);
    motion.start();
    assert!(!motion.running());
    assert_eq!(motion.progress(), 1.);
    settings.set_gtk_enable_animations(true);
    motion.start();
    assert!(motion.running());
    assert!(motion.progress() < 1.0);
    let deadline = Instant::now() + Duration::from_secs(4);
    let context = glib::MainContext::default();
    while motion.running() {
        assert!(
            Instant::now() < deadline,
            "frame clock did not finish the transition"
        );
        if !context.iteration(false) {
            thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(motion.progress(), 1.0);
    motion.start();
    assert!(motion.running());
    area.hide();
    motion.start();
    assert!(!motion.running());
    assert_eq!(motion.progress(), 1.0);
    settings.set_gtk_enable_animations(enabled);
    // SAFETY: the local offscreen window is never used after destruction.
    unsafe { window.destroy() };

    verify_treemap_labels();
}

fn verify_treemap_labels() {
    let theme = Rc::new(RefCell::new(ThemeColors::default()));
    let chart = TreemapGraph::new(theme.clone());
    let first = vec![
        ScanEntry::new("A label long enough to elide after resizing", 32_000, true),
        ScanEntry::new("Second directory", 20_000, true),
    ];
    chart.set_entries(first.clone());
    let window = offscreen(chart.widget(), 540, 380);
    let initial = draw(chart.widget(), 540, 380);
    assert_eq!(initial, draw(chart.widget(), 540, 380));

    chart
        .widget()
        .size_allocate(&gdk::Rectangle::new(0, 0, 220, 380));
    let fresh = TreemapGraph::new(theme.clone());
    fresh.set_entries(first);
    assert_eq!(
        draw(chart.widget(), 220, 380),
        capture(fresh.widget(), 220, 380)
    );

    let updated = vec![
        ScanEntry::new("Renamed directory", 30_000, true),
        ScanEntry::new("A different file", 14_000, false),
    ];
    chart.set_entries(updated.clone());
    let fresh = TreemapGraph::new(theme);
    fresh.set_entries(updated);
    assert_eq!(
        draw(chart.widget(), 220, 380),
        capture(fresh.widget(), 220, 380)
    );
    // SAFETY: the local offscreen window is never used after destruction.
    unsafe { window.destroy() };
}

fn offscreen(widget: &gtk::DrawingArea, width: i32, height: i32) -> gtk::OffscreenWindow {
    let window = gtk::OffscreenWindow::new();
    window.set_default_size(width, height);
    window.add(widget);
    window.show_all();
    while gtk::events_pending() {
        gtk::main_iteration();
    }
    widget.size_allocate(&gdk::Rectangle::new(0, 0, width, height));
    window
}

fn capture(widget: &gtk::DrawingArea, width: i32, height: i32) -> Vec<u8> {
    let window = offscreen(widget, width, height);
    let pixels = draw(widget, width, height);
    // SAFETY: the local offscreen window and its child are not used again.
    unsafe { window.destroy() };
    pixels
}

fn draw(widget: &gtk::DrawingArea, width: i32, height: i32) -> Vec<u8> {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, width, height).unwrap();
    let cr = cairo::Context::new(&surface).unwrap();
    widget.draw(&cr);
    let mut pixels = Vec::new();
    surface
        .with_data(|data| pixels.extend_from_slice(data))
        .unwrap();
    pixels
}

fn verify_fill_gaps() {
    let theme = Rc::new(RefCell::new(ThemeColors::default()));
    let window = gtk::OffscreenWindow::new();
    let style = window.style_context();
    let provider = gtk::CssProvider::new();
    provider
        .load_from_data(
            b".zt-c-g-bg {color: #000;} .zt-c-g-grid {color: #000;} .zt-c-s0 {color: #fff;}",
        )
        .unwrap();
    gtk::StyleContext::add_provider_for_screen(
        &gdk::Screen::default().unwrap(),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    theme.borrow_mut().read_from(&style);
    assert_eq!(theme.borrow().hex("g-bg"), "#000000");
    assert_eq!(theme.borrow().hex("s0"), "#FFFFFF");
    // A single valid value between gaps must still leave a point, even
    // after the ring wraps. Later values keep it distinct from the end dot.
    for upgraded in [false, true] {
        theme.borrow_mut().upgraded = upgraded;
        for fill in [false, true] {
            let graph = HistoryGraph::new(theme.clone(), ["s0"], 100., false, 100);
            graph.set_fill(fill);
            for n in -5..60 {
                graph.push(&[match n {
                    30 => 90.,
                    4 | 5 | 51 | 52 => 20.,
                    _ => f64::NAN,
                }]);
            }
            let pixels = capture(graph.widget(), 590, 100);
            let pixel = |x: usize, y: usize| pixels[(y * 590 + x) * 4];
            assert!(
                pixel(300, 10) > 0,
                "invisible spike, upgraded={upgraded} fill={fill}"
            );
            assert_eq!(pixel(300, 70), 0, "isolated sample filled down to zero");
            assert_eq!(pixel(290, 10), 0, "gap was bridged");
        }
    }
    theme.borrow_mut().upgraded = false;
    let graph = HistoryGraph::new(theme, ["s0"], 100., false, 100);
    for n in 0..60 {
        graph.push(&[if (15..45).contains(&n) { f64::NAN } else { 80. }]);
    }
    let data = capture(graph.widget(), 590, 100);
    let pixel = |x, y| data[(y * 590 + x) * 4usize];
    let (left, missing, right) = (pixel(70usize, 80usize), pixel(295, 80), pixel(520, 80));
    gtk::StyleContext::remove_provider_for_screen(&gdk::Screen::default().unwrap(), &provider);
    assert!(right > 0);
    assert_eq!((left, missing), (right, 0));
}
