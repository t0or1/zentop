use gtk::gdk;
use gtk::prelude::*;
use zentop::theme::{
    COLOR_ROLES, Ink, THEMES, ThemeColors, fonts_dir, register_app_fonts, theme_file,
};
use zentop::util::fmt::contrast;

#[test]
fn finds_both_variants_and_the_bundled_fonts() {
    assert_eq!(
        THEMES.map(|theme| theme.id),
        [
            "default",
            "eva01",
            "magi",
            "eva00",
            "eva02",
            "pastel",
            "dracula",
            "tokyo-night",
            "everforest",
            "solarized-light",
            "catppuccin-latte",
            "github-light",
        ]
    );

    assert_eq!(
        THEMES.map(|theme| theme.name),
        [
            "DEFAULT — GitHub Dark",
            "EVA-01",
            "MAGI",
            "EVA-00",
            "EVA-02",
            "PASTEL PINK",
            "Dracula",
            "Tokyo Night",
            "Everforest",
            "Solarized Light",
            "Catppuccin Latte",
            "GitHub Light",
        ]
    );
    for theme in THEMES {
        assert!(theme_file(theme.id, false).is_file(), "{}", theme.id);
        assert!(theme_file(theme.id, true).is_file(), "{}", theme.id);
    }

    let fonts = fonts_dir().expect("the Inter font directory");
    for weight in ["Regular", "SemiBold", "Bold", "ExtraBold"] {
        assert!(fonts.join(format!("Inter-{weight}.otf")).is_file());
    }
}

#[test]
fn uses_fallbacks_before_the_first_style_update() {
    let colors = ThemeColors::default();
    let gray = gdk::RGBA::new(0.5, 0.5, 0.5, 1.0);
    assert_eq!(colors.get_role("unknown"), gray);
    assert_eq!(colors.hex("unknown"), "#808080");
    assert_eq!(colors.ink(Ink::Idle), gray);
    assert_eq!(colors.ink(Ink::Hot), gray);
    assert_eq!(colors.ink(Ink::Black), gdk::RGBA::BLACK);
    assert_eq!(colors.ink(Ink::White), gdk::RGBA::WHITE);
    assert_eq!(colors.generation, 0);
    assert!(!colors.upgraded);
}

#[test]
#[ignore = "requires an X11 or Wayland display"]
fn gtk_loads_all_theme_palettes_and_detects_real_style_changes() {
    assert!(register_app_fonts());
    gtk::init().expect("GTK display");
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let provider = gtk::CssProvider::new();
    let screen = gdk::Screen::default().expect("default screen");
    gtk::StyleContext::add_provider_for_screen(
        &screen,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let pages = gtk::Stack::new();
    for name in ["general", "temps"] {
        pages.add_titled(&gtk::Label::new(None), name, name);
    }
    let tabs = gtk::StackSwitcher::new();
    tabs.set_stack(Some(&pages));
    tabs.style_context().add_class("zt-subtabs");
    window.add(&tabs);
    window.show_all();
    pages.set_visible_child_name("temps");
    let first = tabs.children()[0].clone();
    first.set_state_flags(gtk::StateFlags::FOCUSED, false);
    let check_subtab = || {
        let mut canvas =
            gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, 160, 32).unwrap();
        let cr = gtk::cairo::Context::new(&canvas).unwrap();
        gtk::render_focus(&first.style_context(), &cr, 3., 3., 154., 26.);
        drop(cr);
        assert!(
            canvas.data().unwrap().iter().all(|&v| v == 0),
            "inactive subtab drew a focus box"
        );
    };
    let context = window.style_context();
    let mut colors = ThemeColors::default();
    for (index, theme) in THEMES.into_iter().enumerate() {
        let base = gtk::gio::File::for_path(theme_file(theme.id, false));
        provider.load_from_file(&base).expect("performance CSS");
        assert!(colors.read_from(&context), "{}", theme.id);
        assert_eq!(colors.hex("bg"), theme.c1);
        assert_eq!(colors.hex("s0"), theme.c2);
        assert_eq!(colors.hex("s1"), theme.c3);
        check_palette(theme.id, &context, &colors);
        check_subtab();
        assert_eq!(colors.ink(Ink::Idle), colors.get_role("idle"));
        assert_eq!(colors.ink(Ink::Hot), colors.get_role("hot"));

        let upgraded = gtk::gio::File::for_path(theme_file(theme.id, true));
        provider.load_from_file(&upgraded).expect("upgraded CSS");
        assert!(!colors.read_from(&context), "{}", theme.id);
        check_palette(theme.id, &context, &colors);
        check_subtab();
        assert_eq!(colors.generation, (index as u32 + 1) * 2);
        assert!(COLOR_ROLES.iter().all(|role| colors.hex(role) != "#808080"));
    }
    gtk::StyleContext::remove_provider_for_screen(&screen, &provider);
}

fn check_palette(id: &str, context: &gtk::StyleContext, colors: &ThemeColors) {
    let named = |key: &str| {
        context
            .lookup_color(key)
            .unwrap_or_else(|| panic!("{id}: missing {key}"))
    };
    let check = |label: &str, ink: gdk::RGBA, background: gdk::RGBA, min: f64| {
        let ratio = contrast(ink, background);
        assert!(
            ratio >= min,
            "{id} {label}: {ink} on {background} gives {ratio:.3}"
        );
    };
    let bg = colors.get_role("bg");
    assert_eq!(named("placeholder_text_color"), named("zt_dim"));
    let graph = colors.get_role("g-bg");
    for (name, role) in [
        ("zt_bg", "bg"),
        ("zt_accent", "s0"),
        ("zt_signal", "s1"),
        ("zt_ink", "ink"),
    ] {
        assert_eq!(named(name), colors.get_role(role), "{id}: {role}");
    }
    for key in ["ink", "idle", "hot", "g-rx", "g-tx"] {
        check(key, colors.get_role(key), bg, 4.5);
    }
    check("selected pill text", bg, named("zt_accent"), 4.5);
    let blend = |a: gdk::RGBA, b: gdk::RGBA, amount: f64| {
        let mix = |x: f64, y: f64| x + (y - x) * amount;
        gdk::RGBA::new(
            mix(a.red(), b.red()),
            mix(a.green(), b.green()),
            mix(a.blue(), b.blue()),
            1.,
        )
    };
    // Upgraded combines a 22% signal gradient with the moving white highlight.
    for step in 0..=10 {
        let pill = blend(
            named("zt_accent"),
            named("zt_signal"),
            0.022 * f64::from(step),
        );
        check("pill gradient", bg, pill, 4.5);
        check(
            "pill reflection",
            bg,
            blend(pill, gdk::RGBA::WHITE, 0.14),
            4.5,
        );
    }
    for key in ["zt_accent", "zt_signal"] {
        let tint = named(key);
        let surface = blend(named("zt_panel"), tint, 0.1);
        check("meter label", tint, surface, 4.5);
        check("meter value", named("zt_ink"), surface, 4.5);
    }
    for surface in ["zt_bg", "zt_panel", "zt_raised", "zt_surface", "zt_tint"] {
        check("labels", named("zt_dim"), named(surface), 4.5);
        check("text", named("zt_ink"), named(surface), 4.5);
        check("focus", named("zt_accent"), named(surface), 3.0);
    }
    check("scale", colors.get_role("idle"), graph, 4.5);
    check(
        "idle row on hover",
        colors.get_role("idle"),
        named("zt_surface"),
        4.5,
    );
    check("selection background", named("zt_selected"), bg, 3.0);
    check("selection", named("zt_ink"), named("zt_selected"), 4.5);
    check("radio", named("zt_strong"), named("zt_surface"), 3.0);
    for role in ["g-cpu", "g-mem", "g-swap", "g-rx", "g-tx"] {
        check(role, colors.get_role(role), graph, 3.0);
    }
    for (a, b) in [("g-mem", "g-swap"), ("g-rx", "g-tx")] {
        assert_ne!(colors.hex(a), colors.hex(b), "{id}: {a} vs {b}");
    }
    let mut seen = std::collections::HashSet::new();
    for role in zentop::graphs::SERIES {
        check(role, colors.get_role(role), graph, 3.0);
        assert!(seen.insert(colors.hex(role)), "{id}: duplicate {role}");
    }
}

#[test]
fn only_base_palettes_declare_literal_colors() {
    for theme in THEMES {
        let base = std::fs::read_to_string(theme_file(theme.id, false)).unwrap();
        let swatches = [theme.c1, theme.c2, theme.c3];
        assert_eq!(base.matches('#').count(), swatches.len(), "{}", theme.id);
        for chip in swatches {
            assert!(base.contains(chip), "{}: {chip}", theme.id);
        }
        let upgraded = std::fs::read_to_string(theme_file(theme.id, true)).unwrap();
        assert!(!upgraded.contains('#'), "{}", theme.id);
    }
    let common = theme_file("default", false)
        .parent()
        .unwrap()
        .join("common");
    for path in std::fs::read_dir(common).unwrap() {
        let path = path.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "css") {
            assert!(
                !std::fs::read_to_string(&path).unwrap().contains('#'),
                "{path:?}"
            );
        }
    }
}
