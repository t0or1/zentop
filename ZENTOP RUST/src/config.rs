use crate::atomic_json;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
#[cfg(unix)]
use std::env;
use std::fs::File;
use std::path::{Path, PathBuf};

pub fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        Some(gtk::glib::user_config_dir().join("ZENTOP"))
    }
    #[cfg(unix)]
    {
        env::home_dir().map(|home| home.join(".config/system-monitor-pp"))
    }
}

#[derive(Default)]
struct ProcessPreference {
    pinned: bool,
    highlight: Option<String>,
}

pub struct ProcessConfig {
    path: Option<PathBuf>,
    preferences: BTreeMap<String, ProcessPreference>,
}

impl Default for ProcessConfig {
    fn default() -> Self {
        Self::load(config_dir().map(|dir| dir.join("process_config.json")))
    }
}

fn valid_highlight(color: &str) -> bool {
    !color.contains('\0') && gtk::gdk::RGBA::parse(color).is_ok()
}

impl ProcessConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn in_dir(dir: impl AsRef<Path>) -> Self {
        Self::load(Some(dir.as_ref().join("process_config.json")))
    }

    fn load(path: Option<PathBuf>) -> Self {
        let preferences = read_json(path.as_deref())
            .into_iter()
            .filter_map(|(name, value)| {
                let entry = value.as_object()?;
                let pinned = entry
                    .get("pinned")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let highlight = entry
                    .get("highlight_color")
                    .and_then(Value::as_str)
                    .filter(|color| valid_highlight(color))
                    .map(str::to_owned);
                (pinned || highlight.is_some())
                    .then_some((name, ProcessPreference { pinned, highlight }))
            })
            .collect();
        Self { path, preferences }
    }

    pub(crate) fn style(&self, name: &str) -> (bool, Option<&str>) {
        self.preferences.get(name).map_or((false, None), |entry| {
            (entry.pinned, entry.highlight.as_deref())
        })
    }

    pub fn is_pinned(&self, name: &str) -> bool {
        self.style(name).0
    }

    pub fn highlight_color(&self, name: &str) -> Option<&str> {
        self.style(name).1
    }

    // Preferences are cached for rendering. Pick up changes from other
    // handles only on edits, never on the per-process refresh path.
    fn refresh_preferences(&mut self) {
        if let Some(path) = self.path.as_ref() {
            self.preferences = Self::load(Some(path.clone())).preferences;
        }
    }

    pub fn toggle_pin(&mut self, name: &str) {
        self.refresh_preferences();
        let entry = self.preferences.entry(name.to_owned()).or_default();
        entry.pinned = !entry.pinned;
        self.save(name);
    }

    pub fn set_highlight(&mut self, name: &str, hex: &str) {
        if !valid_highlight(hex) {
            return;
        }
        self.refresh_preferences();
        self.preferences
            .entry(name.to_owned())
            .or_default()
            .highlight = Some(hex.to_owned());
        self.save(name);
    }

    pub fn remove_highlight(&mut self, name: &str) {
        self.refresh_preferences();
        if let Some(entry) = self.preferences.get_mut(name) {
            entry.highlight = None;
        }
        self.save(name);
    }

    fn save(&mut self, updated_name: &str) {
        if self
            .preferences
            .get(updated_name)
            .is_some_and(|entry| !entry.pinned && entry.highlight.is_none())
        {
            self.preferences.remove(updated_name);
        }
        let values = self
            .preferences
            .iter()
            .map(|(name, entry)| {
                let mut value = Map::new();
                if entry.pinned {
                    value.insert("pinned".into(), Value::Bool(true));
                }
                if let Some(color) = &entry.highlight {
                    value.insert("highlight_color".into(), Value::String(color.clone()));
                }
                (name.clone(), Value::Object(value))
            })
            .collect();
        save_json(self.path.as_deref(), &values);
    }
}

#[derive(Clone)]
pub struct AppConfig {
    path: Option<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            path: config_dir().map(|dir| dir.join("app_config.json")),
        }
    }
}

impl AppConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn in_dir(dir: impl AsRef<Path>) -> Self {
        Self {
            path: Some(dir.as_ref().join("app_config.json")),
        }
    }

    pub fn get_theme(&self) -> String {
        self.appearance().0
    }

    pub(crate) fn appearance(&self) -> (String, bool) {
        let settings = read_json(self.path.as_deref());
        let id = settings
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_owned();
        let upgraded = settings.get("theme_style").and_then(Value::as_str) == Some("upgraded");
        (id, upgraded)
    }

    pub fn set_theme(&self, id: &str) {
        self.set(&[("theme", id)]);
    }

    pub fn get_upgraded(&self) -> bool {
        self.appearance().1
    }

    pub fn set_upgraded(&self, upgraded: bool) {
        self.set(&[("theme_style", theme_style(upgraded))]);
    }

    pub(crate) fn set_appearance(&self, id: &str, upgraded: bool) {
        self.set(&[("theme", id), ("theme_style", theme_style(upgraded))]);
    }

    pub(crate) fn hud_dir(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.parent()?.join("hud"))
    }

    pub(crate) fn process_table(&self) -> Value {
        read_json(self.path.as_deref())
            .remove("process_table")
            .unwrap_or_default()
    }

    pub(crate) fn save_process_table(&self, table: Value) {
        let path = self.path.as_deref();
        let mut values = read_json(path);
        values.insert("process_table".into(), table);
        save_json(path, &values);
    }

    fn set(&self, changes: &[(&str, &str)]) {
        let path = self.path.as_deref();
        let mut values = read_json(path);
        for &(key, value) in changes {
            values.insert(key.to_owned(), Value::String(value.to_owned()));
        }
        save_json(path, &values);
    }
}

fn theme_style(upgraded: bool) -> &'static str {
    if upgraded { "upgraded" } else { "performance" }
}

fn read_json(path: Option<&Path>) -> Map<String, Value> {
    path.and_then(|path| File::open(path).ok())
        .and_then(|file| serde_json::from_reader(file).ok())
        .unwrap_or_default()
}

fn save_json(path: Option<&Path>, values: &Map<String, Value>) {
    let Some(path) = path else {
        eprintln!("Could not save settings: home directory unavailable");
        return;
    };
    if let Err(error) = atomic_json::write(path, 0o755, 8 * 1024, |file| {
        serde_json::to_writer_pretty(file, values)
    }) {
        eprintln!("Could not save {}: {error}", path.display());
    }
}
