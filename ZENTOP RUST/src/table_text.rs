use crate::theme::{Ink, ThemeColors};
use gtk::{
    cairo, gdk,
    gdk::prelude::{GdkContextExt, GdkPixbufExt},
    glib, pango,
    prelude::*,
    subclass::prelude::*,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

const MAX_LAYOUTS: usize = 600;
const ICON_SIZE: i32 = 16;
const ICON_GAP: i32 = 6;

/// Pack the text ink and the font weight into the model's style column.
pub fn cell_style(ink: Ink, weight: i32) -> i32 {
    ink as i32 | ((weight / 100) << 4)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TableText {
        pub(super) state: RefCell<State>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TableText {
        const NAME: &'static str = "ZentopTableText";
        type Type = super::TableText;
        type ParentType = gtk::CellRenderer;
    }

    impl ObjectImpl for TableText {}

    impl CellRendererImpl for TableText {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn preferred_width<P: IsA<gtk::Widget>>(&self, widget: &P) -> (i32, i32) {
            let mut state = self.state.borrow_mut();
            let extra = 2 * state.pad_x
                + if state.has_icon {
                    ICON_GAP + ICON_SIZE
                } else {
                    0
                };
            let width = state.with_shape(widget.as_ref(), |shape| shape.width) + extra;
            (width, width)
        }

        fn preferred_height<P: IsA<gtk::Widget>>(&self, widget: &P) -> (i32, i32) {
            let mut state = self.state.borrow_mut();
            let minimum_icon = if state.icon_name.is_some() {
                ICON_SIZE
            } else {
                0
            };
            let height = state.with_shape(widget.as_ref(), |shape| shape.height) + 2 * state.pad_y;
            let height = height.max(minimum_icon);
            (height, height)
        }

        fn preferred_width_for_height<P: IsA<gtk::Widget>>(
            &self,
            widget: &P,
            _height: i32,
        ) -> (i32, i32) {
            self.preferred_width(widget)
        }

        fn preferred_height_for_width<P: IsA<gtk::Widget>>(
            &self,
            widget: &P,
            _width: i32,
        ) -> (i32, i32) {
            self.preferred_height(widget)
        }

        fn render<P: IsA<gtk::Widget>>(
            &self,
            cr: &cairo::Context,
            widget: &P,
            background_area: &gdk::Rectangle,
            cell_area: &gdk::Rectangle,
            flags: gtk::CellRendererState,
        ) {
            self.state
                .borrow_mut()
                .render(cr, widget.as_ref(), background_area, cell_area, flags);
        }
    }
}

glib::wrapper! {
    pub struct TableText(ObjectSubclass<imp::TableText>) @extends gtk::CellRenderer;
}

impl TableText {
    pub fn new(
        theme: Rc<RefCell<ThemeColors>>,
        align: f32,
        attrs: Option<&pango::AttrList>,
        pad_x: i32,
        pad_y: i32,
    ) -> Self {
        let renderer: Self = glib::Object::new();
        *renderer.imp().state.borrow_mut() = State {
            theme: Some(theme),
            attrs: attrs.and_then(pango::AttrList::copy),
            align,
            pad_x,
            pad_y,
            ..State::default()
        };
        renderer.set_padding(pad_x, pad_y);
        renderer
    }

    pub fn bind(
        &self,
        column: &gtk::TreeViewColumn,
        text: i32,
        style: Option<i32>,
        background: Option<i32>,
    ) {
        self.bind_with_icon(column, text, style, background, None);
    }

    /// The icon column is a nullable string. Any non-null value marks a pin.
    pub fn bind_with_icon(
        &self,
        column: &gtk::TreeViewColumn,
        text: i32,
        style: Option<i32>,
        background: Option<i32>,
        icon: Option<(i32, &str)>,
    ) {
        {
            let mut state = self.imp().state.borrow_mut();
            state.icon_name = icon.map(|(_, name)| name.to_owned());
            state.icon_surfaces.clear();
        }
        let icon_column = icon.map(|(index, _)| index);
        TreeViewColumnExt::set_cell_data_func(
            column,
            self,
            Some(Box::new(move |_, cell, model, iter| {
                let Some(renderer) = cell.downcast_ref::<Self>() else {
                    return;
                };
                let mut state = renderer.imp().state.borrow_mut();
                let value = model.value(iter, text);
                // PID remains numeric in the model, even when displayed.
                state.text = if value.type_() == i32::static_type() {
                    value.transform::<String>().ok()
                } else {
                    Some(value)
                };
                state.style = style
                    .and_then(|index| model.value(iter, index).get::<i32>().ok())
                    .unwrap_or(0);
                state.background = background.and_then(|index| {
                    let value = model.value(iter, index);
                    gdk::RGBA::parse(value.get::<Option<&str>>().ok()??).ok()
                });
                state.has_icon = icon_column.is_some_and(|index| {
                    model
                        .value(iter, index)
                        .get::<Option<&str>>()
                        .is_ok_and(|value| value.is_some())
                });
            })),
        );
    }

    /// Set formatted text supplied by a cell data callback.
    pub fn set_text(&self, text: Option<&str>) {
        self.imp().state.borrow_mut().text = Some(text.to_value());
    }
}

struct Shaped {
    layout: pango::Layout,
    width: i32,
    height: i32,
}

type IconKey = ([u64; 4], i32);

#[derive(Default)]
struct State {
    theme: Option<Rc<RefCell<ThemeColors>>>,
    attrs: Option<pango::AttrList>,
    align: f32,
    pad_x: i32,
    pad_y: i32,
    text: Option<glib::Value>,
    style: i32,
    background: Option<gdk::RGBA>,
    has_icon: bool,
    shaped: [HashMap<String, Shaped>; 9],
    shaped_count: usize,
    weights: [Option<pango::AttrList>; 9],
    pango_context: Option<pango::Context>,
    pango_serial: u32,
    ink_cache: [Option<(gtk::StateFlags, gdk::RGBA)>; 4],
    ink_count: usize,
    ink_generation: u32,
    icon_name: Option<String>,
    icon_surfaces: HashMap<IconKey, cairo::Surface>,
}

impl State {
    fn with_shape<T>(&mut self, widget: &gtk::Widget, use_shape: impl FnOnce(&Shaped) -> T) -> T {
        let context = widget.pango_context();
        let serial = context.serial();
        let same_context =
            self.pango_context.as_ref() == Some(&context) && self.pango_serial == serial;

        use pango::Weight::*;
        const WEIGHTS: [pango::Weight; 9] = [
            Thin, Ultralight, Light, Normal, Medium, Semibold, Bold, Ultrabold, Heavy,
        ];
        let slot = match ((self.style >> 4) & 0xF) as usize {
            weight @ 1..=9 => weight - 1,
            _ => 3,
        };
        let text = self
            .text
            .as_ref()
            .and_then(|value| value.get::<Option<&str>>().ok().flatten())
            .unwrap_or_default();
        if same_context && let Some(hit) = self.shaped[slot].get(text) {
            return use_shape(hit);
        }
        if !same_context || self.shaped_count >= MAX_LAYOUTS {
            for table in &mut self.shaped {
                table.clear();
            }
            self.shaped_count = 0;
        }
        if !same_context {
            self.pango_context = Some(context);
            self.pango_serial = serial;
        }
        let layout = widget.create_pango_layout(Some(text));
        // A layout holds a reference to its attributes. Build an immutable
        // list once per weight instead of copying the same features per cell.
        let weight = WEIGHTS[slot];
        if weight == Normal {
            layout.set_attributes(self.attrs.as_ref());
        } else {
            let attributes = self.weights[slot].get_or_insert_with(|| {
                let attributes = self
                    .attrs
                    .as_ref()
                    .and_then(pango::AttrList::copy)
                    .unwrap_or_default();
                attributes.insert(pango::AttrInt::new_weight(weight));
                attributes
            });
            layout.set_attributes(Some(attributes));
        }
        let (_, logical) = layout.pixel_extents();
        let shaped = Shaped {
            layout,
            width: logical.width(),
            height: logical.height(),
        };
        let output = use_shape(&shaped);
        self.shaped[slot].insert(text.to_owned(), shaped);
        self.shaped_count += 1;
        output
    }

    fn ink(&mut self, widget: &gtk::Widget, selected: bool) -> gdk::RGBA {
        if let Some(theme) = &self.theme {
            let theme = theme.borrow();
            let explicit = match self.style & 0xF {
                1 => Some(Ink::Idle),
                2 => Some(Ink::Hot),
                3 => Some(Ink::Black),
                4 => Some(Ink::White),
                _ => None,
            };
            if !selected && let Some(ink) = explicit {
                return theme.ink(ink);
            }
            if self.ink_generation != theme.generation {
                self.ink_count = 0;
                self.ink_generation = theme.generation;
            }
        }
        let context = widget.style_context();
        let state = context.state();
        for (cached_state, color) in self.ink_cache[..self.ink_count].iter().flatten() {
            if *cached_state == state {
                return *color;
            }
        }
        let color = context.color(state);
        let slot = if self.ink_count < self.ink_cache.len() {
            let index = self.ink_count;
            self.ink_count += 1;
            index
        } else {
            0
        };
        self.ink_cache[slot] = Some((state, color));
        color
    }

    fn render(
        &mut self,
        cr: &cairo::Context,
        widget: &gtk::Widget,
        background: &gdk::Rectangle,
        cell: &gdk::Rectangle,
        flags: gtk::CellRendererState,
    ) {
        let selected = flags.contains(gtk::CellRendererState::SELECTED);
        if !selected && let Some(color) = self.background {
            GdkContextExt::rectangle(cr, background);
            GdkContextExt::set_source_rgba(cr, &color);
            let _ = cr.fill();
        }

        let level = (self.style >> 8) & 0xff;
        if level > 0
            && !selected
            && self.background.is_none()
            && let Some(theme) = &self.theme
        {
            let color = theme.borrow().get_role("g-cpu");
            let width =
                f64::from((cell.width() - 2 * self.pad_x).max(0)) * f64::from(level.min(10)) / 10.0;
            GdkContextExt::set_source_rgba(cr, &color);
            cr.rectangle(
                f64::from(cell.x() + self.pad_x),
                f64::from(cell.y() + cell.height() - 2),
                width,
                2.0,
            );
            let _ = cr.fill();
        }
        let (pad_x, pad_y, align) = (self.pad_x, self.pad_y, self.align);
        let ink = self.ink(widget, selected);
        let icon_x = self.with_shape(widget, |shape| {
            let free_width = cell.width() - shape.width - 2 * pad_x;
            let free_height = cell.height() - shape.height - 2 * pad_y;
            let align = if widget.direction() == gtk::TextDirection::Rtl {
                1.0 - align
            } else {
                align
            };
            let x = cell.x() + pad_x + (align * free_width.max(0) as f32) as i32;
            let y = cell.y() + pad_y + free_height.max(0) / 2;
            let clip = free_width < 0;
            if clip {
                let _ = cr.save();
                GdkContextExt::rectangle(cr, cell);
                cr.clip();
            }
            GdkContextExt::set_source_rgba(cr, &ink);
            cr.move_to(f64::from(x), f64::from(y));
            pangocairo::functions::show_layout(cr, &shape.layout);
            if clip {
                let _ = cr.restore();
            }
            x + shape.width + ICON_GAP
        });
        if self.has_icon {
            self.draw_icon(cr, widget, ink, icon_x, cell);
        }
    }

    fn draw_icon(
        &mut self,
        cr: &cairo::Context,
        widget: &gtk::Widget,
        ink: gdk::RGBA,
        x: i32,
        area: &gdk::Rectangle,
    ) {
        if x + ICON_SIZE > area.x() + area.width() {
            return;
        }
        let scale = widget.scale_factor();
        let key = (
            [ink.red(), ink.green(), ink.blue(), ink.alpha()].map(f64::to_bits),
            scale,
        );
        let surface = match self.icon_surfaces.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let Some(info) = self.icon_name.as_deref().and_then(|name| {
                    gtk::IconTheme::default()?.lookup_icon_for_scale(
                        name,
                        ICON_SIZE,
                        scale,
                        gtk::IconLookupFlags::FORCE_SYMBOLIC | gtk::IconLookupFlags::FORCE_SIZE,
                    )
                }) else {
                    return;
                };
                let Ok((pixbuf, _)) = info.load_symbolic(&ink, None, None, None) else {
                    return;
                };
                let Some(surface) = pixbuf.create_surface(scale, None::<&gdk::Window>) else {
                    return;
                };
                entry.insert(surface)
            }
        };
        let y = area.y() + (area.height() - ICON_SIZE) / 2;
        if cr
            .set_source_surface(surface, f64::from(x), f64::from(y))
            .is_ok()
        {
            let _ = cr.paint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_ink_and_weight_like_vala() {
        assert_eq!(cell_style(Ink::Default, 400), 0x40);
        assert_eq!(cell_style(Ink::Hot, 700), 0x72);
        assert_eq!(cell_style(Ink::White, 600), 0x64);
    }

    #[test]
    #[ignore = "requires a display and the Adwaita icon theme"]
    fn gtk_binding_drawing_and_caches_match_the_cell_contract() {
        gtk::init().expect("GTK display");
        gtk::Settings::default()
            .unwrap()
            .set_gtk_icon_theme_name(Some("Adwaita"));
        let theme = Rc::new(RefCell::new(ThemeColors::default()));
        let view = gtk::TreeView::new();
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrFontFeatures::new("tnum 1"));
        let renderer = TableText::new(theme, 0.0, Some(&attrs), 8, 3);
        let column = gtk::TreeViewColumn::new();
        TreeViewColumnExt::pack_start(&column, &renderer, false);
        renderer.bind_with_icon(&column, 0, Some(1), Some(2), Some((3, "view-pin-symbolic")));
        let model = gtk::ListStore::new(&[
            String::static_type(),
            i32::static_type(),
            String::static_type(),
            String::static_type(),
        ]);
        let iter = model.append();
        let set_row = |style, background: Option<&str>, pin: Option<&str>| {
            model.set(
                &iter,
                &[
                    (0, &"zentop 12.4%"),
                    (1, &style),
                    (2, &background),
                    (3, &pin),
                ],
            );
            column.cell_set_cell_data(&model, &iter, false, false);
        };
        let selected = gtk::CellRendererState::SELECTED;
        let regular = gtk::CellRendererState::empty();

        set_row(cell_style(Ink::Default, 400), None, None);
        let (plain_width, _) = renderer.preferred_width(&view);
        renderer.preferred_height(&view);
        assert_eq!(renderer.imp().state.borrow().shaped_count, 1);
        set_row(cell_style(Ink::Black, 400), Some("#ffaa44"), Some("pin"));
        assert_eq!(
            renderer.preferred_width(&view).0,
            plain_width + ICON_SIZE + ICON_GAP
        );
        let highlighted = pixels(&renderer, &view, regular, 220);
        assert_ne!(&highlighted[..4], &[0; 4]);
        assert_eq!(renderer.imp().state.borrow().shaped_count, 1);
        assert_eq!(renderer.imp().state.borrow().icon_surfaces.len(), 1);
        assert_eq!(pixels(&renderer, &view, regular, 220), highlighted);
        assert_eq!(renderer.imp().state.borrow().icon_surfaces.len(), 1);

        view.style_context().set_state(gtk::StateFlags::SELECTED);
        let selected_pixels = pixels(&renderer, &view, selected, 220);
        assert_eq!(&selected_pixels[..4], &[0; 4]);
        assert_ne!(selected_pixels, highlighted);
        view.style_context().set_state(gtk::StateFlags::NORMAL);

        set_row(cell_style(Ink::Hot, 700), None, None);
        let unpinned = pixels(&renderer, &view, regular, 220);
        assert_eq!(renderer.imp().state.borrow().shaped_count, 2);
        set_row(cell_style(Ink::Hot, 700), None, Some("pin"));
        assert_ne!(pixels(&renderer, &view, regular, 220), unpinned);
        let clipped = pixels(&renderer, &view, regular, 24);
        let (rows, remainder) = clipped.as_chunks::<{ 240 * 4 }>();
        assert!(remainder.is_empty());
        assert!(
            rows.iter()
                .all(|row| row[29 * 4..].iter().all(|&byte| byte == 0))
        );
        assert!(attrs.iterator().get(pango::AttrType::Weight).is_none());

        let context = view.pango_context();
        context.set_font_description(&pango::FontDescription::from_string("Sans 22"));
        renderer.preferred_width(&view);
        assert_eq!(renderer.imp().state.borrow().shaped_count, 1);

        let formatted = TableText::new(
            Rc::new(RefCell::new(ThemeColors::default())),
            1.0,
            None,
            8,
            3,
        );
        assert_eq!(formatted.preferred_width(&view), (16, 16));
        for i in 1..MAX_LAYOUTS {
            formatted.set_text(Some(&format!("number {i}")));
            formatted.preferred_width(&view);
        }
        assert_eq!(formatted.imp().state.borrow().shaped_count, MAX_LAYOUTS);
        formatted.preferred_width(&view);
        assert_eq!(formatted.imp().state.borrow().shaped_count, MAX_LAYOUTS);
        formatted.set_text(Some("new text after the cap"));
        formatted.preferred_width(&view);
        assert_eq!(formatted.imp().state.borrow().shaped_count, 1);
        formatted.set_text(None);
        assert_eq!(formatted.preferred_width(&view), (16, 16));
    }

    fn pixels(
        renderer: &TableText,
        view: &gtk::TreeView,
        flags: gtk::CellRendererState,
        width: i32,
    ) -> Vec<u8> {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 240, 38).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        renderer.render(
            &cr,
            view,
            &gdk::Rectangle::new(0, 0, 240, 38),
            &gdk::Rectangle::new(5, 2, width, 34),
            flags,
        );
        let mut bytes = Vec::new();
        surface
            .with_data(|pixels| bytes.extend_from_slice(pixels))
            .unwrap();
        bytes
    }
}
