use crate::theme::THEMES;
use gtk::{gdk, gdk_pixbuf::Pixbuf, glib, prelude::*};
use std::cell::Cell;

const PROFILE: &str = "https://steamcommunity.com/id/Tor11_/";

pub(super) fn logo() -> gtk::Button {
    let logo = gtk::Button::with_label("ZENTOP");
    logo.style_context().add_class("title-label");
    logo.set_halign(gtk::Align::Start);
    logo.set_can_focus(false);
    let clicks = Cell::new(0);
    logo.connect_clicked(move |button| {
        clicks.set((clicks.get() + 1) % 5);
        if clicks.get() == 0
            && let Some(parent) = button.toplevel().and_downcast::<gtk::Window>()
        {
            show(&parent);
        }
    });
    logo
}

fn show(parent: &gtk::Window) {
    let popup = gtk::Window::builder()
        .title("ZENTOP")
        .transient_for(parent)
        .destroy_with_parent(true)
        .modal(true)
        .resizable(false)
        .window_position(gtk::WindowPosition::CenterOnParent)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_border_width(28);
    let title = gtk::Label::new(Some("Made by Tor1"));
    let sprite = Pixbuf::from_read(&include_bytes!("../../assets/nube-thinking.png")[..])
        .expect("embedded Nube sprite");
    let link = gtk::LinkButton::with_label(PROFILE, PROFILE);
    content.add(&title);
    content.add(&gtk::Image::from_pixbuf(Some(&sprite)));
    content.add(&link);
    popup.add(&content);

    let pastel = THEMES.iter().find(|t| t.id == "pastel").unwrap();
    let css = gtk::CssProvider::new();
    let rules = format!(
        "window {{ background: {bg}; color: {accent}; }}
         box > label {{ color: {accent}; font-size: 22px; font-weight: 800; }}
         button {{ background: transparent; border: none; box-shadow: none; }}
         button label {{ color: {violet}; }}
         button:hover label {{ color: {accent}; }}",
        bg = pastel.c1,
        accent = pastel.c2,
        violet = pastel.c3
    );
    css.load_from_data(rules.as_bytes()).expect("credits CSS");
    for widget in [
        popup.upcast_ref(),
        title.upcast_ref(),
        link.upcast_ref(),
        &link.child().unwrap(),
    ] {
        widget
            .style_context()
            .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    }
    popup.connect_key_press_event(|window, event| {
        if event.keyval() == gdk::keys::constants::Escape {
            window.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    popup.show_all();
}
