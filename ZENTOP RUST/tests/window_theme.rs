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
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap()
        .child()
        .and_downcast::<gtk::Viewport>()
        .unwrap()
        .child()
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

    // A directory in place of the file makes persistence fail on every platform.
    let path = config.path().join("app_config.json");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let second = dark.children()[1]
        .clone()
        .downcast::<gtk::EventBox>()
        .unwrap()
        .child()
        .and_downcast::<gtk::Box>()
        .unwrap()
        .children()[0]
        .clone()
        .downcast::<gtk::RadioButton>()
        .unwrap();
    let notified = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = notified.clone();
    gtk::glib::idle_add_local_once(move || {
        for window in gtk::Window::list_toplevels() {
            if let Ok(dialog) = window.downcast::<gtk::MessageDialog>()
                && dialog.is_visible()
            {
                seen.set(true);
                dialog.response(gtk::ResponseType::Ok);
            }
        }
    });
    second.set_active(true);
    while gtk::events_pending() {
        gtk::main_iteration();
    }
    assert!(notified.get(), "save failure must be reported in the UI");
    assert!(
        row.children()[0]
            .downcast_ref::<gtk::RadioButton>()
            .unwrap()
            .is_active()
    );
    assert!(!second.is_active());
    fs::remove_dir(&path).unwrap();
    second.set_active(true);
    assert_eq!(AppConfig::in_dir(config.path()).get_theme(), "eva01");

    // SAFETY: the test is finished with the window and its widgets.
    unsafe { widget.destroy() };

    // Reproduce a session with disabled desktop effects and a saved light theme.
    let settings = gtk::Settings::default().unwrap();
    settings.set_gtk_enable_animations(false);
    fs::write(
        config.path().join("app_config.json"),
        r#"{"theme":"pastel","theme_style":"upgraded"}"#,
    )
    .unwrap();
    let pink = ZentopWindow::with_config(&app, AppConfig::in_dir(config.path()));
    assert!(pink.widget().settings().unwrap().is_gtk_enable_animations());
    // SAFETY: no further accesses to this window.
    unsafe { pink.widget().destroy() };
}
