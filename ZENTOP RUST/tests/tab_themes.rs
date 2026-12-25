use gtk::prelude::*;
use std::{cell::RefCell, rc::Rc};
use zentop::{tab_themes::ThemesTab, theme::THEMES, util::AppContext};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn theme_variants_share_one_selection_and_only_notify_on_change() {
    gtk::init().expect("GTK display");
    let window = gtk::OffscreenWindow::new();
    let ctx = AppContext::new(&window);
    let changes = Rc::new(RefCell::new(Vec::new()));
    let notified = changes.clone();
    let tab = ThemesTab::new(&ctx, THEMES[1].id, true, move |id, upgraded| {
        notified.borrow_mut().push((id.to_owned(), upgraded));
    });
    window.set_default_size(900, 250);
    window.add(tab.widget());
    window.show_all();

    let children = tab.widget().children();
    let pages = children[1].downcast_ref::<gtk::Stack>().unwrap();
    assert_eq!(pages.visible_child_name().as_deref(), Some("upgraded"));
    let filters = children[0].downcast_ref::<gtk::Box>().unwrap().children();
    let categories = filters[0]
        .downcast_ref::<gtk::StackSwitcher>()
        .unwrap()
        .stack()
        .unwrap();
    let effects = filters[1]
        .downcast_ref::<gtk::StackSwitcher>()
        .unwrap()
        .stack()
        .unwrap();
    assert_eq!(&effects, pages);
    assert_eq!(categories.visible_child_name().as_deref(), Some("dark"));
    let performance = radios(pages, "performance", "dark");
    let upgraded = radios(pages, "upgraded", "dark");
    let light = radios(pages, "performance", "light");
    let light_upgraded = radios(pages, "upgraded", "light");
    assert_eq!(performance.len(), 8);
    assert_eq!(upgraded.len(), 8);
    assert_eq!(light.len(), 4);
    assert_eq!(light_upgraded.len(), 4);
    assert_eq!(upgraded[1].group().len(), THEMES.len() * 2);
    assert!(upgraded[1].is_active());
    assert!(performance.iter().all(|radio| !radio.is_active()));
    assert!(changes.borrow().is_empty());
    let page = pages.visible_child().and_downcast::<gtk::Box>().unwrap();
    let list = page.children()[2]
        .downcast_ref::<gtk::Stack>()
        .unwrap()
        .visible_child()
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap();
    assert_eq!(list.hscrollbar_policy(), gtk::PolicyType::Never);
    assert_eq!(list.vscrollbar_policy(), gtk::PolicyType::Automatic);
    let scroll = list.vadjustment();
    assert!(
        scroll.page_size() > 0.0 && scroll.upper() > scroll.page_size(),
        "scrollable area {} vs page {}",
        scroll.upper(),
        scroll.page_size()
    );
    scroll.set_value(scroll.upper());
    assert!(scroll.value() > 0.0);

    pages.set_visible_child_name("performance");
    assert!(changes.borrow().is_empty());
    performance[3].set_active(true);
    performance[3].set_active(true);
    assert!(performance[3].is_active());
    assert!(!upgraded[1].is_active());
    pages.set_visible_child_name("upgraded");
    upgraded[3].set_active(true);
    assert!(!performance[3].is_active());
    assert_eq!(
        *changes.borrow(),
        [(THEMES[3].id.into(), false), (THEMES[3].id.into(), true)]
    );
    categories.set_visible_child_name("light");
    assert!(light_upgraded[0].is_mapped());
    assert!(!upgraded[3].is_mapped());
    assert!(upgraded[3].is_active());
    pages.set_visible_child_name("performance");
    assert!(light[0].is_mapped());
    assert_eq!(changes.borrow().len(), 2);
    light[0].set_active(true);
    pages.set_visible_child_name("upgraded");
    light_upgraded[0].set_active(true);
    assert!(!light[0].is_active());
    assert!(!upgraded[3].is_active());
    assert_eq!(
        &changes.borrow()[2..],
        [("pastel".into(), false), ("pastel".into(), true)]
    );
    // Every palette, including the last row in each list, can be selected in either style.
    for (group, normal, enhanced) in [
        ("dark", performance, upgraded),
        ("light", light, light_upgraded),
    ] {
        categories.set_visible_child_name(group);
        for (mode, rows) in [("performance", normal), ("upgraded", enhanced)] {
            pages.set_visible_child_name(mode);
            let enhanced = mode == "upgraded";
            changes.borrow_mut().clear();
            for radio in &rows {
                radio.set_active(true);
            }
            let expected: Vec<_> = THEMES
                .iter()
                .filter(|t| {
                    (zentop::util::fmt::contrast_ink(t.c1) == zentop::theme::Ink::Black)
                        == (group == "light")
                })
                .map(|t| (t.id.to_owned(), enhanced))
                .collect();
            assert_eq!(*changes.borrow(), expected);
        }
    }
    tab.redraw();

    for (upgraded, variant) in [(false, "performance"), (true, "upgraded")] {
        for (index, id) in [
            "pastel",
            "solarized-light",
            "catppuccin-latte",
            "github-light",
        ]
        .iter()
        .enumerate()
        {
            let restored = ThemesTab::new(&ctx, id, upgraded, |_, _| {
                panic!("opening Themes must not change preferences")
            });
            let children = restored.widget().children();
            let pages = children[1].downcast_ref::<gtk::Stack>().unwrap();
            assert_eq!(pages.visible_child_name().as_deref(), Some(variant));
            let page = pages.visible_child().and_downcast::<gtk::Box>().unwrap();
            let groups = page.children()[2].clone().downcast::<gtk::Stack>().unwrap();
            assert_eq!(groups.visible_child_name().as_deref(), Some("light"));
            assert!(radios(pages, variant, "light")[index].is_active());
        }
    }

    check_restored_scroll_and_pointer(&ctx);
    // SAFETY: the test does not use the offscreen window after destroying it.
    unsafe { window.destroy() };
}

fn radios(pages: &gtk::Stack, variant: &str, category: &str) -> Vec<gtk::RadioButton> {
    let page = pages
        .child_by_name(variant)
        .unwrap()
        .downcast::<gtk::Box>()
        .unwrap();
    page.children()[2]
        .downcast_ref::<gtk::Stack>()
        .unwrap()
        .child_by_name(category)
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap()
        .child()
        .and_downcast::<gtk::Viewport>()
        .unwrap()
        .child()
        .and_downcast::<gtk::Box>()
        .unwrap()
        .children()
        .into_iter()
        .map(|hit| {
            let row = hit
                .downcast::<gtk::EventBox>()
                .unwrap()
                .child()
                .unwrap()
                .downcast::<gtk::Box>()
                .unwrap();
            row.children()[0].clone().downcast().unwrap()
        })
        .collect()
}

fn check_restored_scroll_and_pointer(ctx: &AppContext) {
    use gtk::{gdk, glib::translate::ToGlibPtrMut};
    for (upgraded, mode) in [(false, "performance"), (true, "upgraded")] {
        let window = gtk::OffscreenWindow::new();
        window.set_default_size(900, 250);
        let tab = ThemesTab::new(ctx, "everforest", upgraded, |_, _| {});
        window.add(tab.widget());
        window.show_all();
        while gtk::events_pending() {
            gtk::main_iteration();
        }
        let pages = tab.widget().children()[1]
            .clone()
            .downcast::<gtk::Stack>()
            .unwrap();
        let buttons = radios(&pages, mode, "dark");
        let hit = |n: usize| buttons[n].parent().unwrap().parent().unwrap();
        let active = hit(7);
        let scroll = active
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .unwrap();
        let adj = scroll.vadjustment();
        let row = active.allocation();
        let in_view = f64::from(row.y()) >= adj.value()
            && f64::from(row.y() + row.height()) <= adj.value() + adj.page_size() + 1.;
        adj.set_value(0.);
        let target = hit(0);
        let press = |number| {
            let mut event = gdk::Event::new(gdk::EventType::ButtonPress);
            // SAFETY: the event was created with the ButtonPress union arm.
            unsafe {
                let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
                (*raw).button.button = number;
            }
            target.emit_by_name::<bool>("button-press-event", &[&event]);
        };
        press(3);
        press(2);
        assert!(
            in_view && buttons[7].is_active(),
            "{mode}: restored row visible={in_view}, secondary buttons kept selection={}",
            buttons[7].is_active()
        );
        press(1);
        assert!(buttons[0].is_active());
        // SAFETY: this offscreen window is no longer used.
        unsafe { window.destroy() };
    }
}
