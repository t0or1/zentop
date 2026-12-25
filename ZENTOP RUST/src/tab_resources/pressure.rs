use crate::{
    proc_reader::ProcReader,
    util::{fmt, ui},
};
use gtk::prelude::*;
use std::{cell::RefCell, path::Path};

pub(super) struct Pressure {
    expander: gtk::Expander,
    fields: Vec<(RefCell<ProcReader>, gtk::Label)>,
}

impl Pressure {
    pub(super) fn new(parent: &gtk::Box, dir: &Path) -> Option<Self> {
        if !dir.is_dir() {
            return None;
        }
        let expander = gtk::Expander::new(Some("WAIT PRESSURE  ·  10 S"));
        let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        let mut fields = Vec::new();
        for (file, key) in [("cpu", "CPU"), ("memory", "MEMORY"), ("io", "I/O")] {
            let path = dir.join(file);
            if !path.is_file() {
                continue;
            }
            line.pack_start(&ui::section_label(key), false, false, 0);
            let value = ui::label("—", "props-value", 0.);
            line.pack_start(&value, true, true, 0);
            fields.push((RefCell::new(ProcReader::new(path, 256)), value));
        }
        if fields.is_empty() {
            return None;
        }
        body.pack_start(&ui::label("Share of time at least one task was waiting for each resource. Higher means more waiting.","theme-desc",0.),false,false,0);
        body.pack_start(&line, false, false, 0);
        expander.style_context().add_class("zt-island");
        expander.add(&body);
        parent.pack_start(&expander, false, false, 0);
        Some(Self { expander, fields })
    }
    pub(super) fn refresh(&self) {
        if !self.expander.is_expanded() {
            return;
        }
        for (reader, label) in &self.fields {
            let mut reader = reader.borrow_mut();
            let percent = reader.read(true).then(|| parse(reader.bytes())).flatten();
            ui::set_text(
                label,
                &percent.map_or_else(|| "—".into(), |v| fmt::decimal(v, 2, "%")),
            );
        }
    }
}
fn parse(bytes: &[u8]) -> Option<f64> {
    let text = std::str::from_utf8(bytes).ok()?;
    let some = text.lines().find_map(|l| l.strip_prefix("some "))?;
    some.split_ascii_whitespace()
        .find_map(|f| f.strip_prefix("avg10="))?
        .parse()
        .ok()
        .filter(|v| (0.0..=100.).contains(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_some_and_ten_second_average_are_pressure() {
        assert_eq!(
            parse(b"full avg10=1.0\nsome avg60=7.2 avg10=5.03 total=42"),
            Some(5.03)
        );
        assert_eq!(parse(b"some avg10=0.00"), Some(0.));
        for s in [
            "",
            "full avg10=5",
            "some avg10=NaN",
            "some avg10=100.3",
            "some avg60=6",
        ] {
            assert_eq!(parse(s.as_bytes()), None);
        }
    }
}
