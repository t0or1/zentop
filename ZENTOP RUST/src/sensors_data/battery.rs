use super::{Sensor, read_line};
use std::{collections::VecDeque, path::PathBuf};

const PERIOD: i64 = 15_000_000;
const WINDOW: i64 = 600_000_000;

pub(crate) struct Battery {
    name: String,
    pub changed: bool,
    dir: PathBuf,
    sampled: Option<i64>,
    status: String,
    pub points: VecDeque<(i64, u8, bool)>,
    pub level: Option<u8>,
    gap: bool,
}
impl Battery {
    pub fn new(name: &str, dir: PathBuf) -> Self {
        Self {
            name: name.to_owned(),
            changed: false,
            dir,
            sampled: None,
            status: String::new(),
            points: VecDeque::new(),
            level: None,
            gap: true,
        }
    }

    pub fn sample(&mut self, now: i64, sensors: &[Sensor]) {
        self.changed = false;
        let source = sensors
            .iter()
            .find(|s| s.group == "Battery" && s.source == self.name);
        let status = source.and_then(|s| s.note.as_deref());
        let changed = status.is_some_and(|s| s != self.status);
        if !changed && self.sampled.is_some_and(|t| now - t < PERIOD) {
            return;
        }
        self.changed = true;
        let long_gap = self
            .sampled
            .replace(now)
            .is_some_and(|t| now - t > 2 * PERIOD);
        let next = status.map(str::to_owned).unwrap_or_else(|| {
            read_line(self.dir.join("status"))
                .unwrap_or_default()
                .to_lowercase()
        });
        self.gap |= long_gap || next != self.status;
        self.status = next;
        self.level = read_line(self.dir.join("capacity"))
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|&n| n <= 100);
        while self
            .points
            .front()
            .is_some_and(|(t, _, _)| now - t > WINDOW)
            || self.points.len() >= 41
        {
            self.points.pop_front();
        }
        if let Some(level) = self.level {
            self.points.push_back((now, level, self.gap));
            self.gap = false;
        } else {
            self.gap = true;
        }
    }

    pub fn interrupt(&mut self) {
        self.gap = true;
        self.sampled = None;
    }

    pub fn summary(&self) -> String {
        let mut text = format!("{}   {}%", self.name, self.level.unwrap_or_default());
        if !self.status.is_empty() {
            text.push_str("   ·   ");
            text.push_str(&self.status);
        }
        if self.status == "discharging"
            && let Some(&(end, value, _)) = self.points.back()
        {
            let &(start, first, _) = self
                .points
                .iter()
                .rev()
                .find(|p| p.2)
                .or(self.points.front())
                .unwrap();
            if end - start >= 60_000_000 {
                text.push_str(&format!(
                    "   ·   {:+} pp in {}:{:02}",
                    i16::from(value) - i16::from(first),
                    (end - start) / 60_000_000,
                    (end - start) / 1_000_000 % 60
                ));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_missing_levels_pauses_and_charger_transitions() {
        let f = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| std::fs::write(f.path().join(file), text).unwrap();
        let mut b = Battery::new("BAT1", f.path().to_owned());
        write("status", "Discharging");
        write("capacity", "88");
        b.sample(0, &[]);
        write("capacity", "86");
        b.sample(1_000_000, &[]);
        assert_eq!(b.level, Some(88));
        for i in 1..=4 {
            b.sample(i * PERIOD, &[]);
        }
        assert!(b.summary().contains("-2 pp"));
        write("status", "Charging");
        b.sample(5 * PERIOD, &[]);
        assert!(!b.summary().contains("pp"));
        assert!(b.points.back().unwrap().2);
        write("capacity", "101");
        b.sample(6 * PERIOD, &[]);
        assert_eq!(b.level, None);
        write("capacity", "0");
        b.sample(7 * PERIOD, &[]);
        assert_eq!(b.level, Some(0));
        assert!(b.points.back().unwrap().2);
        b.sample(11 * PERIOD, &[]);
        assert!(b.points.back().unwrap().2);
        for i in 12..90 {
            b.sample(i * PERIOD, &[]);
        }
        assert_eq!(b.points.len(), 41);
    }
}
