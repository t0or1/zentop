use crate::{
    graphs::ColorChip,
    theme::{Ink, THEMES},
    util::{AppContext, fmt, ui},
};
use gtk::{glib, prelude::*};
use std::{cell::Cell, rc::Rc};

const PERFORMANCE_NOTE: &str = "Flat surfaces and instant updates for minimal overhead.";
const UPGRADED_NOTE: &str = "Soft lighting, sliding controls and fluid charts. Animations stay on even when desktop effects are off.";

pub struct ThemesTab {
    widget: gtk::Box,
    chips: Vec<ColorChip>,
    radios: Vec<(gtk::RadioButton, &'static str, bool)>,
    restoring_selection: Rc<Cell<bool>>,
}

impl ThemesTab {
    pub fn new(
        ctx: &AppContext,
        current: &str,
        current_upgraded: bool,
        chosen: impl Fn(&str, bool) + 'static,
    ) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let pages = gtk::Stack::new();
        let groups = [gtk::Stack::new(), gtk::Stack::new()];
        let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        ui::margins(&toolbar, 12, 12, 12, 0);
        toolbar.pack_start(&ctx.subtabs(&groups[0]), false, false, 0);
        toolbar.pack_end(&ctx.subtabs(&pages), false, false, 0);
        widget.pack_start(&toolbar, false, false, 0);

        let mut initial_group = "dark";
        let mut chips = Vec::with_capacity(THEMES.len() * 6);
        let mut radios: Vec<(gtk::RadioButton, &'static str, bool)> =
            Vec::with_capacity(THEMES.len() * 2);
        for (upgraded, name, title, heading, note) in [
            (
                false,
                "performance",
                "PERFORMANCE",
                "PERFORMANCE  ·  SELECT A THEME",
                PERFORMANCE_NOTE,
            ),
            (
                true,
                "upgraded",
                "UPGRADED",
                "UPGRADED  ·  SELECT A THEME",
                UPGRADED_NOTE,
            ),
        ] {
            let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
            ui::margins(&page, 12, 12, 16, 0);
            let heading = ui::section_label(heading);
            heading.set_margin_start(12);
            page.pack_start(&heading, false, false, 0);
            let note = ui::label(note, "theme-desc", 0.0);
            note.set_line_wrap(true);
            note.set_max_width_chars(110);
            note.set_margin_start(12);
            note.set_margin_top(4);
            note.set_margin_bottom(16);
            page.pack_start(&note, false, false, 0);

            let categories = &groups[usize::from(upgraded)];
            let dark = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let light = gtk::Box::new(gtk::Orientation::Vertical, 0);
            // Keep filters fixed and remember each list's scroll position independently.
            for (list, id, label) in [(&dark, "dark", "DARK"), (&light, "light", "LIGHT")] {
                let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
                scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
                scroll.add(list);
                categories.add_titled(&scroll, id, label);
            }
            page.pack_start(categories, true, true, 0);
            for theme in THEMES {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
                row.style_context().add_class("zt-theme-row");
                let radio = radios
                    .last()
                    .map_or_else(gtk::RadioButton::new, |(member, _, _)| {
                        gtk::RadioButton::from_widget(member)
                    });
                radio.set_active(theme.id == current && upgraded == current_upgraded);
                row.pack_start(&radio, false, false, 0);

                let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
                text.pack_start(&ui::label(theme.name, "theme-name", 0.0), false, false, 0);
                text.pack_start(&ui::label(theme.desc, "theme-desc", 0.0), false, false, 0);
                row.pack_start(&text, true, true, 0);

                let swatches = gtk::Box::new(gtk::Orientation::Horizontal, 4);
                for hex in [theme.c1, theme.c2, theme.c3] {
                    let chip = ColorChip::fixed(ctx.theme.clone(), hex, 24, true);
                    swatches.pack_start(chip.widget(), false, false, 0);
                    chips.push(chip);
                }
                row.pack_start(&swatches, false, false, 0);

                let style = row.style_context();
                if radio.is_active() {
                    style.add_class("zt-current");
                }
                radio.connect_toggled(move |r| {
                    if r.is_active() {
                        style.add_class("zt-current");
                    } else {
                        style.remove_class("zt-current");
                    }
                });
                let hit = gtk::EventBox::new();
                hit.set_visible_window(false);
                hit.add(&row);
                let target = radio.clone();
                hit.connect_button_press_event(move |_, event| {
                    if event.button() != 1 {
                        return glib::Propagation::Proceed;
                    }
                    target.set_active(true);
                    glib::Propagation::Stop
                });
                // The first swatch is the actual background of both variants.
                let group = if fmt::contrast_ink(theme.c1) == Ink::Black {
                    if theme.id == current {
                        initial_group = "light";
                    }
                    &light
                } else {
                    &dark
                };
                group.pack_start(&hit, false, false, 0);
                if theme.id == current && upgraded == current_upgraded {
                    // Only reveal the saved choice on first layout. Respect manual
                    // scrolling when returning to the page or resizing the window.
                    let revealed = Cell::new(false);
                    hit.connect_size_allocate(move |row, rect| {
                        if revealed.get() {
                            return;
                        }
                        if let Some(scroll) = row
                            .ancestor(gtk::ScrolledWindow::static_type())
                            .and_downcast::<gtk::ScrolledWindow>()
                        {
                            let adj = scroll.vadjustment();
                            if adj.page_size() > 0. {
                                revealed.set(true);
                                adj.clamp_page(
                                    f64::from(rect.y()),
                                    f64::from(rect.y() + rect.height()),
                                );
                            }
                        }
                    });
                }
                radios.push((radio, theme.id, upgraded));
            }
            pages.add_titled(&page, name, title);
        }

        ctx.add_stack(&pages);
        widget.pack_start(&pages, true, true, 0);
        pages.show_all();
        for group in &groups {
            ctx.add_stack(group);
        }
        // Browsing categories never changes the active palette or its style.
        groups[0]
            .bind_property("visible-child-name", &groups[1], "visible-child-name")
            .sync_create()
            .build();
        groups[0].set_visible_child_name(initial_group);
        pages.set_visible_child_name(if current_upgraded {
            "upgraded"
        } else {
            "performance"
        });

        // Both pages share a radio group. Setting its initial selection
        // must not reload the window's stylesheet or write preferences.
        let chosen = Rc::new(chosen);
        let restoring_selection = Rc::new(Cell::new(false));
        for &(ref radio, id, upgraded) in &radios {
            let chosen = chosen.clone();
            let restoring_selection = restoring_selection.clone();
            radio.connect_toggled(move |radio| {
                if radio.is_active() && !restoring_selection.get() {
                    chosen(id, upgraded);
                }
            });
        }
        Self {
            widget,
            chips,
            radios,
            restoring_selection,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    pub(crate) fn restore_selection(&self, id: &str, upgraded: bool) {
        if let Some((radio, _, _)) = self
            .radios
            .iter()
            .find(|(_, name, style)| *name == id && *style == upgraded)
        {
            self.restoring_selection.set(true);
            radio.set_active(true);
            self.restoring_selection.set(false);
        }
    }

    pub fn redraw(&self) {
        for chip in &self.chips {
            chip.widget().queue_draw();
        }
    }
}
