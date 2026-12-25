use crate::atomic_json;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
#[cfg(unix)]
use std::env;
use std::fs::File;
use std::io;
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
        let preferences = Self::parse(read_json(path.as_deref()).unwrap_or_default());
        Self { path, preferences }
    }

    fn parse(values: Map<String, Value>) -> BTreeMap<String, ProcessPreference> {
        values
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
            .collect()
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

    pub fn toggle_pin(&mut self, name: &str) -> io::Result<()> {
        self.edit(name, |entry| entry.pinned = !entry.pinned)
    }

    pub fn set_highlight(&mut self, name: &str, hex: &str) -> io::Result<()> {
        if !valid_highlight(hex) {
            return Ok(());
        }
        self.edit(name, |entry| entry.highlight = Some(hex.to_owned()))
    }

    pub fn remove_highlight(&mut self, name: &str) -> io::Result<()> {
        self.edit(name, |entry| entry.highlight = None)
    }

    // Re-read on edits only. Publish the new cache after the atomic write succeeds.
    fn edit(&mut self, name: &str, change: impl FnOnce(&mut ProcessPreference)) -> io::Result<()> {
        let path = self.path.as_deref();
        let mut preferences = Self::parse(read_json(path)?);
        let entry = preferences.entry(name.to_owned()).or_default();
        change(entry);
        if !entry.pinned && entry.highlight.is_none() {
            preferences.remove(name);
        }
        let values = preferences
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
        save_json(path, &values)?;
        self.preferences = preferences;
        Ok(())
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
        let settings = read_json(self.path.as_deref()).unwrap_or_default();
        let id = settings
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_owned();
        let upgraded = settings.get("theme_style").and_then(Value::as_str) == Some("upgraded");
        (id, upgraded)
    }

    pub fn set_theme(&self, id: &str) -> io::Result<()> {
        self.set(&[("theme", id)])
    }

    pub fn get_upgraded(&self) -> bool {
        self.appearance().1
    }

    pub fn set_upgraded(&self, upgraded: bool) -> io::Result<()> {
        self.set(&[("theme_style", theme_style(upgraded))])
    }

    pub(crate) fn set_appearance(&self, id: &str, upgraded: bool) -> io::Result<()> {
        self.set(&[("theme", id), ("theme_style", theme_style(upgraded))])
    }

    pub(crate) fn hud_dir(&self) -> Option<PathBuf> {
        Some(self.path.as_ref()?.parent()?.join("hud"))
    }

    pub(crate) fn process_table(&self) -> Value {
        read_json(self.path.as_deref())
            .unwrap_or_default()
            .remove("process_table")
            .unwrap_or_default()
    }

    pub(crate) fn save_process_table(&self, table: Value) -> io::Result<()> {
        let path = self.path.as_deref();
        let mut values = read_json(path)?;
        values.insert("process_table".into(), table);
        save_json(path, &values)
    }

    fn set(&self, changes: &[(&str, &str)]) -> io::Result<()> {
        let path = self.path.as_deref();
        let mut values = read_json(path)?;
        for &(key, value) in changes {
            values.insert(key.to_owned(), Value::String(value.to_owned()));
        }
        save_json(path, &values)
    }
}

fn theme_style(upgraded: bool) -> &'static str {
    if upgraded { "upgraded" } else { "performance" }
}

// Startup may fall back to defaults. A write must distinguish an absent
// file from one whose existing preferences could not be recovered.
fn read_json(path: Option<&Path>) -> io::Result<Map<String, Value>> {
    let path = path.ok_or_else(|| io::Error::other("Settings directory unavailable"))?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            return Ok(Map::new());
        }
        Err(e) => {
            return Err(io::Error::new(
                e.kind(),
                format!("Cannot read {}: {e}", path.display()),
            ));
        }
    };
    serde_json::from_reader(file).map_err(|e| {
        io::Error::new(
            e.io_error_kind().unwrap_or(io::ErrorKind::InvalidData),
            format!("Cannot read {}: {e}", path.display()),
        )
    })
}

fn save_json(path: Option<&Path>, values: &Map<String, Value>) -> io::Result<()> {
    let path = path.ok_or_else(|| io::Error::other("Settings directory unavailable"))?;
    atomic_json::write(path, 0o755, 8 * 1024, |file| {
        serde_json::to_writer_pretty(file, values)
    })
}
