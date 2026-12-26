use gtk::{gio, glib, prelude::*};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use zentop::{
    config::AppConfig,
    theme::{THEMES, register_app_fonts},
    window::ZentopWindow,
};

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn window_loads_tabs_on_demand_and_applies_themes_in_place() {
    register_app_fonts();
    let app = gtk::Application::new(None, gio::ApplicationFlags::NON_UNIQUE);
    app.register(None::<&gio::Cancellable>).unwrap();

    let settings = gtk::Settings::default().unwrap();
    settings.set_gtk_enable_animations(true);
    let fixture = tempfile::tempdir().unwrap();
    let config_path = fixture.path().join("app_config.json");
    fs::write(
        &config_path,
        r#"{"theme":"default","theme_style":"performance","keep":{"nested":"value"}}"#,
    )
    .unwrap();
    let window = ZentopWindow::with_config(&app, AppConfig::in_dir(fixture.path()));
    let widget = window.widget();
    widget.present();
    assert_eq!(widget.title().as_deref(), Some("zentop"));
    assert_eq!(widget.default_size(), (1440, 900));
    let root = widget.child().and_downcast::<gtk::Box>().unwrap();
    let stack = root.children()[1].clone().downcast::<gtk::Stack>().unwrap();
    assert_eq!(stack.visible_child_name().as_deref(), Some("processes"));
    assert_eq!(stack.transition_type(), gtk::StackTransitionType::None);
    assert!(!settings.is_gtk_enable_animations());

    let processes = stack
        .child_by_name("processes")
        .and_downcast::<gtk::Box>()
        .unwrap();
    let scroller = processes.children()[2]
        .clone()
        .downcast::<gtk::ScrolledWindow>()
        .unwrap();
    assert!(!scroller.is_overlay_scrolling());
    assert!(!stack.is_vhomogeneous());
    let table = scroller.child().and_downcast::<gtk::TreeView>().unwrap();
    let model = table.model().unwrap();
    let toolbar = processes.children()[0]
        .clone()
        .downcast::<gtk::Box>()
        .unwrap();
    let pause = toolbar
        .children()
        .into_iter()
        .find(|child| child.tooltip_text().as_deref() == Some("Pause table updates"))
        .and_downcast::<gtk::ToggleButton>()
        .unwrap();
    assert_eq!(model.iter_n_children(None), 0);
    pause.set_active(true);
    let deadline = Instant::now() + Duration::from_millis(350);
    let context = glib::MainContext::default();
    while Instant::now() < deadline {
        context.iteration(false);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        model.iter_n_children(None),
        0,
        "a pending scan updated the paused table"
    );
    pause.set_active(false);
    wait_until(|| model.iter_n_children(None) > 0);

    let children = root.children();
    let header = children[0].downcast_ref::<gtk::Box>().unwrap();
    assert!(header.style_context().has_class("zt-header"));
    assert!(toolbar.style_context().has_class("zt-toolbar"));
    assert!(scroller.style_context().has_class("zt-table"));
    let tabs = header
        .children()
        .into_iter()
        .find_map(|child| child.downcast::<gtk::StackSwitcher>().ok())
        .unwrap();
    assert!(
        tabs.children()
            .iter()
            .all(|child| child.can_focus() && !child.gets_focus_on_click())
    );
    assert_eq!(
        header
            .children()
            .iter()
            .filter(|c| c.style_context().has_class("zt-meter"))
            .count(),
        2
    );
    for name in ["HUD", "COMPACT"] {
        let button = header
            .children()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Button>().ok())
            .find(|b| b.label().as_deref() == Some(name))
            .unwrap();
        assert!(button.can_focus());
        assert!(!gtk::prelude::WidgetExt::gets_focus_on_click(&button));
    }
    let panel = children[2].downcast_ref::<gtk::Box>().unwrap();
    let click = |bar: &gtk::Box, label: &str| {
        bar.children()
            .into_iter()
            .filter_map(|c| c.downcast::<gtk::Button>().ok())
            .find(|button| button.label().as_deref() == Some(label))
            .unwrap()
            .clicked();
    };
    let check_credits = |bar: &gtk::Box| {
        let credits = || {
            gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| w.is_visible() && w.transient_for().as_ref() == Some(widget.upcast_ref()))
        };
        for _ in 0..4 {
            click(bar, "ZENTOP");
            assert!(credits().is_none());
        }
        click(bar, "ZENTOP");
        let popup = credits().expect("the fifth click opens the credits");
        assert!(popup.is_modal());
        let contents = popup.child().and_downcast::<gtk::Box>().unwrap().children();
        assert_eq!(
            contents[0].downcast_ref::<gtk::Label>().unwrap().text(),
            "Made by Tor1"
        );
        let sprite = contents[1]
            .downcast_ref::<gtk::Image>()
            .unwrap()
            .pixbuf()
            .unwrap();
        assert_eq!((sprite.width(), sprite.height()), (192, 208));
        let link = contents[2].downcast_ref::<gtk::LinkButton>().unwrap();
        assert_eq!(link.uri().unwrap(), "https://steamcommunity.com/id/Tor11_/");
        assert_eq!(link.label(), link.uri());
        let background = popup
            .style_context()
            .style_property_for_state("background-color", gtk::StateFlags::NORMAL)
            .get::<gtk::gdk::RGBA>()
            .unwrap();
        let pastel = THEMES.iter().find(|t| t.id == "pastel").unwrap();
        assert_eq!(background, pastel.c1.parse().unwrap());
        popup.close();
        wait_until(|| credits().is_none());
    };
    check_credits(header);
    click(header, "COMPACT");
    assert!(panel.is_visible());
    assert!(!stack.is_visible());
    let compact_bar = panel.children()[0].clone().downcast::<gtk::Box>().unwrap();
    check_credits(&compact_bar);
    click(&compact_bar, "PIN");
    click(&compact_bar, "RESTORE");
    assert!(!panel.is_visible());
    assert!(stack.is_visible());
    assert_eq!(stack.visible_child_name().as_deref(), Some("processes"));
    let holder = |name| {
        stack
            .child_by_name(name)
            .and_downcast::<gtk::Box>()
            .unwrap()
    };
    for (id, title) in [
        ("resources", "RESOURCES"),
        ("piegraph", "PIE GRAPH"),
        ("filesystems", "FILE SYSTEMS"),
        ("themes", "THEMES"),
    ] {
        let placeholder = holder(id);
        assert_eq!(stack.child_property::<String>(&placeholder, "title"), title);
        assert!(placeholder.children().is_empty());
        stack.set_visible_child_name(id);
        assert_eq!(placeholder.children().len(), 1);
        assert!(
            widget.preferred_height().0 <= 540,
            "{id} needs too much height"
        );
    }

    stack.set_visible_child_name("resources");
    let resource_tab = holder("resources").children()[0]
        .clone()
        .downcast::<gtk::Box>()
        .unwrap();
    let resource_pages = resource_tab.children()[1]
        .clone()
        .downcast::<gtk::Stack>()
        .unwrap();
    let gpu = resource_pages
        .child_by_name("gpu")
        .and_downcast::<gtk::Box>()
        .unwrap();
    assert!(gpu.children().is_empty());
    resource_pages.set_visible_child_name("gpu");
    assert_eq!(gpu.children().len(), 1);
    wait_until(|| gpu_readings_arrived(gpu.upcast_ref()));
    stack.set_visible_child_name("themes");

    let theme_tab = holder("themes").children()[0]
        .clone()
        .downcast::<gtk::Box>()
        .unwrap();
    let themes = theme_tab.children()[1]
        .clone()
        .downcast::<gtk::Stack>()
        .unwrap();
    themes.set_visible_child_name("upgraded");
    // Browsing the other mode must not change the active rendering policy.
    assert!(!settings.is_gtk_enable_animations());
    let select_eva01 = |mode: &str| {
        let page = themes
            .child_by_name(mode)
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
        let row = dark.children()[1]
            .downcast_ref::<gtk::EventBox>()
            .unwrap()
            .child()
            .and_downcast::<gtk::Box>()
            .unwrap();
        row.children()[0]
            .downcast_ref::<gtk::RadioButton>()
            .unwrap()
            .set_active(true);
    };
    select_eva01("upgraded");
    assert_eq!(stack.transition_type(), gtk::StackTransitionType::Crossfade);
    assert!(settings.is_gtk_enable_animations());
    assert_eq!(stack.transition_duration(), 280);
    assert_eq!(
        themes.transition_type(),
        gtk::StackTransitionType::SlideLeftRight
    );
    assert_eq!(themes.transition_duration(), 320);
    check_credits(header);
    let persisted: serde_json::Value =
        serde_json::from_slice(&fs::read(config_path).unwrap()).unwrap();
    assert_eq!(persisted["theme"], THEMES[1].id);
    assert_eq!(persisted["theme_style"], "upgraded");
    assert_eq!(persisted["keep"]["nested"], "value");

    themes.set_visible_child_name("performance");
    assert!(settings.is_gtk_enable_animations());
    select_eva01("performance");
    assert!(!settings.is_gtk_enable_animations());
    assert_eq!(stack.transition_type(), gtk::StackTransitionType::None);
    assert_eq!(themes.transition_type(), gtk::StackTransitionType::None);

    // SAFETY: the test doesn't use the window after destroying it.
    unsafe { widget.destroy() };
    assert!(app.windows().is_empty());
}

fn wait_until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let context = glib::MainContext::default();
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "waiting for a worker result timed out"
        );
        context.iteration(false);
        thread::sleep(Duration::from_millis(5));
    }
}

fn gpu_readings_arrived(widget: &gtk::Widget) -> bool {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        return matches!(
            label.label().as_str(),
            "GPU" | "No GPU memory readings are available."
        );
    }
    widget
        .downcast_ref::<gtk::Container>()
        .is_some_and(|container| container.children().iter().any(gpu_readings_arrived))
}
