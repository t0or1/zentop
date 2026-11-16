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
    let performance = radios(pages, "performance");
    let upgraded = radios(pages, "upgraded");
    assert_eq!(performance.len(), THEMES.len());
    assert_eq!(upgraded.len(), THEMES.len());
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
    tab.redraw();

    // SAFETY: the test does not use the offscreen window after destroying it.
    unsafe { window.destroy() };
}

fn radios(pages: &gtk::Stack, variant: &str) -> Vec<gtk::RadioButton> {
    let page = pages
        .child_by_name(variant)
        .unwrap()
        .downcast::<gtk::Box>()
        .unwrap();
    page.children()
        .into_iter()
        .skip(2)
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
