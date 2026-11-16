use gtk::gdk;
use gtk::prelude::*;
use zentop::theme::{
    COLOR_ROLES, Ink, THEMES, ThemeColors, fonts_dir, register_app_fonts, theme_file,
};

#[test]
fn finds_both_variants_and_the_bundled_fonts() {
    assert_eq!(
        THEMES.map(|theme| theme.id),
        ["default", "eva01", "magi", "eva00", "eva02", "pastel"]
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
    let context = window.style_context();
    let mut colors = ThemeColors::default();
    let expected_ink = [
        "#E6EDF3", "#ECE6F7", "#FFB000", "#E3F0F8", "#F7EADF", "#3D1428",
    ];

    for (index, (theme, ink)) in THEMES.into_iter().zip(expected_ink).enumerate() {
        let base = gtk::gio::File::for_path(theme_file(theme.id, false));
        provider.load_from_file(&base).expect("performance CSS");
        assert!(colors.read_from(&context), "{}", theme.id);
        assert_eq!(colors.hex("ink"), ink);
        assert_eq!(colors.ink(Ink::Idle), colors.get_role("idle"));
        assert_eq!(colors.ink(Ink::Hot), colors.get_role("hot"));

        let upgraded = gtk::gio::File::for_path(theme_file(theme.id, true));
        provider.load_from_file(&upgraded).expect("upgraded CSS");
        assert!(!colors.read_from(&context), "{}", theme.id);
        assert_eq!(colors.generation, (index as u32 + 1) * 2);
        assert!(COLOR_ROLES.iter().all(|role| colors.hex(role) != "#808080"));
    }
    gtk::StyleContext::remove_provider_for_screen(&screen, &provider);
}
