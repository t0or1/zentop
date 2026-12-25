#![cfg(unix)]
use gtk::prelude::*;
use std::{rc::Rc, time::Duration};
use zentop::{
    hw_info::HwInfo, resources_data::ResourcesSampler, tab_resources::ResourcesTab,
    util::AppContext,
};
#[test]
#[ignore = "requires a display"]
fn sixteen_threads_fit_narrow_and_wide_windows() {
    gtk::init().unwrap();
    let root = tempfile::tempdir().unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(950, 800);
    let ctx = Rc::new(AppContext::new(&window));
    ctx.sampler
        .replace(ResourcesSampler::with_roots(root.path(), root.path(), 16));
    let tab = ResourcesTab::with_hardware(ctx, HwInfo::with_roots(root.path(), root.path()));
    window.add(tab.widget());
    window.show_all();
    let pages = tab.widget().children()[1]
        .clone()
        .downcast::<gtk::Stack>()
        .unwrap();
    let general = pages
        .child_by_name("general")
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let grid = general
        .child()
        .and_downcast::<gtk::Viewport>()
        .unwrap()
        .child()
        .and_downcast::<gtk::Box>()
        .unwrap()
        .children()[0]
        .downcast_ref::<gtk::Box>()
        .unwrap()
        .children()[2]
        .clone()
        .downcast::<gtk::FlowBox>()
        .unwrap();
    for width in [950, 1440, 1850, 950] {
        window.resize(width, 800);
        for _ in 0..40 {
            let context = gtk::glib::MainContext::default();
            while context.pending() {
                context.iteration(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let h = general.hadjustment();
        assert!(
            h.upper() <= h.page_size() + 1.,
            "{width} needs {} px but has {}",
            h.upper(),
            h.page_size()
        );
        assert_eq!(grid.children().len(), 16);
        let y = |i| grid.child_at_index(i).unwrap().allocation().y();
        if width == 1850 {
            assert_eq!(y(3), y(0));
        }
        if width == 950 {
            assert!(y(3) > y(0));
        }
    }
}
