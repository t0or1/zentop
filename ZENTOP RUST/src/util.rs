use crate::{config::ProcessConfig, resources_data::ResourcesSampler, theme::ThemeColors};
use gtk::{glib, pango, prelude::*};
use std::{cell::RefCell, rc::Rc};

pub mod fmt {
    use crate::theme::Ink;
    use gtk::{
        gdk::RGBA,
        glib::{DateTime, GString},
    };
    use std::{cell::RefCell, collections::HashMap};

    thread_local! {
        static CONTRAST_INK: RefCell<HashMap<String, Ink>> = RefCell::new(HashMap::new());
    }

    const BYTE_UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

    pub fn bytes(size: i64) -> String {
        if size < 0 {
            return "-".into();
        }
        if size < 1024 {
            return format!("{size}B");
        }

        let (unit, value) = scale_bytes(size);
        one_decimal(value, BYTE_UNITS[unit])
    }

    pub(crate) fn scale_bytes(size: i64) -> (usize, f64) {
        let mut value = size as f64;
        let mut unit = 0;
        while value >= 1024.0 && unit < BYTE_UNITS.len() - 1 {
            value /= 1024.0;
            unit += 1;
        }
        (unit, value)
    }

    pub(crate) fn same_bytes(a: i64, b: i64) -> bool {
        if a == b || (a < 0 && b < 0) {
            return true;
        }
        if a < 1024 || b < 1024 {
            return false;
        }
        let (a_unit, a_value) = scale_bytes(a);
        let (b_unit, b_value) = scale_bytes(b);
        a_unit == b_unit && same_one_decimal(a_value, b_value)
    }

    pub(crate) fn same_one_decimal(a: f64, b: f64) -> bool {
        if a.to_bits() == b.to_bits() {
            return true;
        }
        if a.is_sign_negative() != b.is_sign_negative() {
            return false;
        }
        let a_scaled = a * 10.0;
        let b_scaled = b * 10.0;
        let a_bucket = a_scaled.round();
        let b_bucket = b_scaled.round();
        const HALF_INTEGER_LIMIT: f64 = (1_u64 << (f64::MANTISSA_DIGITS - 1)) as f64;
        if a_scaled.abs().max(b_scaled.abs()) < HALF_INTEGER_LIMIT {
            let gap = (a_bucket - b_bucket).abs();
            // Multiplication can round to a half even when the original number
            // was just to one side of the decimal midpoint used by snprintf.
            if gap > 1.0
                || ((a_scaled - a_bucket).abs() != 0.5 && (b_scaled - b_bucket).abs() != 0.5)
            {
                return a_bucket == b_bucket;
            }
        }
        #[cfg(windows)]
        {
            one_decimal(a, "") == one_decimal(b, "")
        }
        #[cfg(unix)]
        {
            let mut a_buffer = [0; 32];
            let mut b_buffer = [0; 32];
            match (
                write_number(&mut a_buffer, a, Some(1)),
                write_number(&mut b_buffer, b, Some(1)),
            ) {
                (Some(a), Some(b)) => a == b,
                _ => one_decimal(a, "") == one_decimal(b, ""),
            }
        }
    }

    pub(crate) fn optional_bytes(value: Option<u64>) -> String {
        bytes(
            value
                .and_then(|value| i64::try_from(value).ok())
                .unwrap_or(-1),
        )
    }

    pub(crate) fn one_decimal(value: f64, suffix: &str) -> String {
        decimal(value, 1, suffix)
    }

    pub(crate) fn decimal(value: f64, digits: u8, suffix: &str) -> String {
        format_number(value, Some(digits), suffix)
    }

    #[cfg(unix)]
    pub(crate) fn general(value: f64, suffix: &str) -> String {
        format_number(value, None, suffix)
    }

    #[cfg(windows)]
    fn format_number(value: f64, digits: Option<u8>, suffix: &str) -> String {
        if let Some(digits) = digits {
            format!(
                "{value:.precision$}{suffix}",
                precision = usize::from(digits)
            )
        } else {
            format!("{value}{suffix}")
        }
    }
    #[cfg(unix)]
    fn format_number(value: f64, digits: Option<u8>, suffix: &str) -> String {
        let mut buffer = [0; 32];
        let number = if let Some(bytes) = write_number(&mut buffer, value, digits) {
            String::from_utf8_lossy(bytes)
        } else {
            match digits {
                Some(digits) => format!("{value:.precision$}", precision = usize::from(digits)),
                None => value.to_string(),
            }
            .into()
        };
        let mut text = String::with_capacity(number.len() + suffix.len());
        text.push_str(&number);
        text.push_str(suffix);
        text
    }

    #[cfg(unix)]
    fn write_number(buffer: &mut [u8], value: f64, digits: Option<u8>) -> Option<&[u8]> {
        // Vala's printf uses the active numeric locale, including its
        // decimal separator. Keep that formatting in the Rust interface.
        let ptr = buffer.as_mut_ptr().cast();
        // SAFETY: the buffer is writable and each argument matches its C format.
        let len = unsafe {
            match digits {
                Some(digits) => libc::snprintf(
                    ptr,
                    buffer.len(),
                    c"%.*f".as_ptr(),
                    i32::from(digits),
                    value,
                ),
                None => libc::snprintf(ptr, buffer.len(), c"%g".as_ptr(), value),
            }
        };
        let len = usize::try_from(len).ok()?;
        (len < buffer.len()).then(|| &buffer[..len])
    }

    pub(crate) fn rate_bytes(value: f64) -> i64 {
        if !value.is_finite() || value < 0.0 {
            -1
        } else {
            value as i64
        }
    }

    pub fn rate(value: f64) -> String {
        let size = rate_bytes(value);
        if size < 0 {
            return "-".into();
        }
        let mut text = bytes(size);
        text.push_str("/s");
        text
    }

    pub fn duration(seconds: f64) -> String {
        let seconds = seconds as i32;
        let hours = seconds / 3600;
        let minutes = seconds % 3600 / 60;
        let seconds = seconds % 60;
        if hours > 0 {
            format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            format!("{minutes}:{seconds:02}")
        }
    }

    pub fn started(epoch: i64, today: i32) -> GString {
        if epoch > 0
            && let Ok(date) = DateTime::from_unix_local(epoch)
            && let Ok(text) = date.format(if ymd(&date) == today {
                "%H:%M:%S"
            } else {
                "%b %d"
            })
        {
            return text;
        }
        "-".into()
    }

    pub fn today_ymd() -> i32 {
        DateTime::now_local().as_ref().map_or(0, ymd)
    }

    pub(crate) fn ymd(date: &DateTime) -> i32 {
        date.year() * 1000 + date.day_of_year()
    }

    pub fn contrast_ink(hex: &str) -> Ink {
        CONTRAST_INK.with_borrow_mut(|cache| {
            if let Some(&ink) = cache.get(hex) {
                return ink;
            }
            let ink = RGBA::parse(hex).ok().map_or(Ink::White, |color| {
                let luminance = luminance(color) + 0.05;
                if luminance / 0.05 > 1.05 / luminance {
                    Ink::Black
                } else {
                    Ink::White
                }
            });
            cache.insert(hex.to_owned(), ink);
            ink
        })
    }

    pub fn luminance(color: RGBA) -> f64 {
        fn linear(value: f64) -> f64 {
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.red())
            + 0.7152 * linear(color.green())
            + 0.0722 * linear(color.blue())
    }

    pub fn contrast(a: RGBA, b: RGBA) -> f64 {
        let a = luminance(a);
        let b = luminance(b);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// Shared state created once for a window and used by its tabs.
pub struct AppContext {
    pub theme: Rc<RefCell<ThemeColors>>,
    pub process_config: RefCell<ProcessConfig>,
    pub tnum: pango::AttrList,
    pub current_user: String,
    pub pin_icon: Option<&'static str>,
    pub total_mem: u64,
    pub sampler: RefCell<ResourcesSampler>,
    window: glib::WeakRef<gtk::Window>,
    stacks: RefCell<Vec<glib::WeakRef<gtk::Stack>>>,
}

impl AppContext {
    pub fn new(window: &impl IsA<gtk::Window>) -> Self {
        let mut sampler = ResourcesSampler::new();
        sampler.sample_cpu();
        sampler.sample_network();
        let total_mem = sampler.sample_memory().total.max(1);
        let tnum = pango::AttrList::new();
        tnum.insert(pango::AttrFontFeatures::new("tnum 1"));
        let pin_icon = gtk::IconTheme::default().and_then(|theme| {
            ["view-pin-symbolic", "starred-symbolic"]
                .into_iter()
                .find(|icon| theme.has_icon(icon))
        });
        Self {
            theme: Rc::new(RefCell::new(ThemeColors::default())),
            process_config: RefCell::new(ProcessConfig::new()),
            tnum,
            current_user: glib::user_name().to_string_lossy().into_owned(),
            pin_icon,
            total_mem,
            sampler: RefCell::new(sampler),
            window: window.as_ref().downgrade(),
            stacks: RefCell::new(Vec::new()),
        }
    }

    pub fn window(&self) -> Option<gtk::Window> {
        self.window.upgrade()
    }

    // Clicking navigation must not leave a keyboard indicator on the old tab.
    // Keep can-focus intact so Tab and arrow navigation remain available.
    pub(crate) fn pointer_button(button: &impl IsA<gtk::Widget>) {
        button.set_focus_on_click(false);
        button.connect_button_press_event(|button, _| {
            if let Some(window) = button.toplevel().and_downcast::<gtk::Window>() {
                window.set_focus_visible(false);
            }
            glib::Propagation::Proceed
        });
    }

    pub(crate) fn subtabs(&self, stack: &gtk::Stack) -> gtk::StackSwitcher {
        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(stack));
        switcher.set_homogeneous(false);
        switcher.style_context().add_class("zt-subtabs");
        crate::navigation::attach(&switcher, self);
        if let Some(window) = self.window() {
            let weak = switcher.downgrade();
            let sync_focus = move |window: &gtk::Window| {
                if let Some(tabs) = weak.upgrade() {
                    let style = tabs.style_context();
                    if window.gets_focus_visible() {
                        style.add_class("zt-keyboard");
                    } else {
                        style.remove_class("zt-keyboard");
                    }
                }
            };
            sync_focus(&window);
            window.connect_focus_visible_notify(sync_focus);
        }
        switcher
    }

    pub fn add_stack(&self, stack: &gtk::Stack) {
        let mut stacks = self.stacks.borrow_mut();
        let top = stacks.is_empty();
        stacks.push(stack.downgrade());
        drop(stacks);
        apply_motion(stack, top, self.theme.borrow().upgraded);
    }

    pub fn set_upgraded(&self, upgraded: bool) {
        self.theme.borrow_mut().upgraded = upgraded;
        // Override GtkSettings in this process only. GtkStack, CSS and our
        // frame callbacks must use the same mode, even at first startup.
        if let Some(settings) = self.window().and_then(|window| window.settings()) {
            settings.set_gtk_enable_animations(upgraded);
        }
        for (index, stack) in self.stacks.borrow().iter().enumerate() {
            if let Some(stack) = stack.upgrade() {
                apply_motion(&stack, index == 0, upgraded);
            }
        }
    }

    pub fn show_error(&self, message: &str) {
        let parent = self.window();
        let dialog = gtk::MessageDialog::new(
            parent.as_ref(),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Error,
            gtk::ButtonsType::Ok,
            message,
        );
        dialog.run();
        // SAFETY: this local dialog is never queried after destruction.
        unsafe { dialog.destroy() };
    }
}

fn apply_motion(stack: &gtk::Stack, top: bool, upgraded: bool) {
    use gtk::StackTransitionType::{Crossfade, None, SlideLeftRight};

    if upgraded {
        stack.set_transition_type(if top { Crossfade } else { SlideLeftRight });
        stack.set_transition_duration(if top { 280 } else { 320 });
    } else {
        stack.set_transition_type(None);
    }
}

pub mod ui {
    use gtk::{pango, prelude::*};

    /// Changing a GTK label can queue layout, even when its text matches.
    pub fn set_text(label: &gtk::Label, text: &str) {
        if label.label() != text {
            label.set_label(text);
        }
    }

    pub fn label(text: &str, css_class: &str, xalign: f32) -> gtk::Label {
        let label = gtk::Label::new(Some(text));
        label.set_xalign(xalign);
        label.style_context().add_class(css_class);
        label
    }

    pub fn section_label(text: &str) -> gtk::Label {
        label(text, "section-label", 0.0)
    }

    pub fn section_header(
        parent: &gtk::Box,
        text: &str,
        margin_top: i32,
        tnum: &pango::AttrList,
        with_value: bool,
    ) -> (gtk::Box, Option<gtk::Label>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.set_margin_top(margin_top);
        row.pack_start(&section_label(text), false, false, 0);
        let value = with_value.then(|| {
            let value = label("-", "zt-stat-value", 1.0);
            value.set_attributes(Some(tnum));
            row.pack_end(&value, false, false, 0);
            value
        });
        parent.pack_start(&row, false, false, 0);
        (row, value)
    }

    pub fn margins(widget: &impl IsA<gtk::Widget>, start: i32, end: i32, top: i32, bottom: i32) {
        widget.set_margin_start(start);
        widget.set_margin_end(end);
        widget.set_margin_top(top);
        widget.set_margin_bottom(bottom);
    }

    pub fn text_button(text: &str) -> gtk::Button {
        let button = gtk::Button::with_label(text);
        button.style_context().add_class("tree-toggle");
        button
    }
}
