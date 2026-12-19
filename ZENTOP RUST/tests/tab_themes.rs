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
    assert_eq!(performance.len(), 5);
    assert_eq!(upgraded.len(), 5);
    assert_eq!(light.len(), 1);
    assert_eq!(light_upgraded.len(), 1);
    assert_eq!(upgraded[1].group().len(), THEMES.len() * 2);
    assert!(upgraded[1].is_active());
    assert!(performance.iter().all(|radio| !radio.is_active()));
    assert!(changes.borrow().is_empty());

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
    tab.redraw();

    for (upgraded, variant) in [(false, "performance"), (true, "upgraded")] {
        let restored = ThemesTab::new(&ctx, "pastel", upgraded, |_, _| {
            panic!("opening Themes must not change preferences")
        });
        let children = restored.widget().children();
        let pages = children[1].downcast_ref::<gtk::Stack>().unwrap();
        assert_eq!(pages.visible_child_name().as_deref(), Some(variant));
        let page = pages.visible_child().and_downcast::<gtk::Box>().unwrap();
        let groups = page.children()[2].clone().downcast::<gtk::Stack>().unwrap();
        assert_eq!(groups.visible_child_name().as_deref(), Some("light"));
        assert!(radios(pages, variant, "light")[0].is_active());
    }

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
