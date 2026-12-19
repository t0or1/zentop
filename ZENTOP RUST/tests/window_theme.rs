use gtk::{gio, prelude::*};
use std::fs;
use zentop::{config::AppConfig, window::ZentopWindow};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn malformed_saved_theme_uses_default_performance() {
    let app = gtk::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(None::<&gio::Cancellable>).unwrap();
    let config = tempfile::tempdir().unwrap();
    fs::write(
        config.path().join("app_config.json"),
        r#"{"theme":"default\u0000extra","theme_style":"upgraded"}"#,
    )
    .unwrap();

    let window = ZentopWindow::with_config(&app, AppConfig::in_dir(config.path()));
    let widget = window.widget();
    let root = widget.child().and_downcast::<gtk::Box>().unwrap();
    let stack = root.children()[1].clone().downcast::<gtk::Stack>().unwrap();
    assert_eq!(stack.transition_type(), gtk::StackTransitionType::None);
    stack.set_visible_child_name("themes");
    let holder = stack
        .child_by_name("themes")
        .and_downcast::<gtk::Box>()
        .unwrap();
    let theme_tab = holder.children()[0].clone().downcast::<gtk::Box>().unwrap();
    let pages = theme_tab.children()[1]
        .clone()
        .downcast::<gtk::Stack>()
        .unwrap();
    assert_eq!(pages.visible_child_name().as_deref(), Some("performance"));
    let page = pages
        .child_by_name("performance")
        .and_downcast::<gtk::Box>()
        .unwrap();
    let categories = page.children()[2].clone().downcast::<gtk::Stack>().unwrap();
    assert_eq!(categories.visible_child_name().as_deref(), Some("dark"));
    let dark = categories
        .child_by_name("dark")
        .and_downcast::<gtk::Box>()
        .unwrap();
    let hit = dark.children()[0]
        .downcast_ref::<gtk::EventBox>()
        .unwrap()
        .clone();
    let row = hit.child().and_downcast::<gtk::Box>().unwrap();
    assert!(
        row.children()[0]
            .downcast_ref::<gtk::RadioButton>()
            .unwrap()
            .is_active()
    );

    // SAFETY: the test is finished with the window and its widgets.
    unsafe { widget.destroy() };
}
