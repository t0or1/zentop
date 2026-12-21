use gtk::gdk;
use gtk::prelude::StyleContextExt;
use std::collections::HashMap;
use std::env;
#[cfg(unix)]
use std::ffi::{CString, c_int, c_uchar, c_void};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::ptr;

pub const COLOR_ROLES: [&str; 19] = [
    "ink", "idle", "hot", "bg", "g-bg", "g-grid", "g-cpu", "g-mem", "g-swap", "g-rx", "g-tx", "s0",
    "s1", "s2", "s3", "s4", "s5", "s6", "s7",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Ink {
    Default,
    Idle,
    Hot,
    Black,
    White,
}

pub struct ThemeInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub c1: &'static str,
    pub c2: &'static str,
    pub c3: &'static str,
}

pub const THEMES: [ThemeInfo; 6] = [
    ThemeInfo {
        id: "default",
        name: "DEFAULT — GitHub Dark",
        desc: "Graphite, violet and mint.",
        c1: "#0D1117",
        c2: "#AC94FF",
        c3: "#55D9BD",
    },
    ThemeInfo {
        id: "eva01",
        name: "EVA-01",
        desc: "Midnight purple, orchid and electric lime.",
        c1: "#150E27",
        c2: "#B78AFF",
        c3: "#A4F566",
    },
    ThemeInfo {
        id: "magi",
        name: "MAGI",
        desc: "Carbon black, amber and copper.",
        c1: "#100D09",
        c2: "#FFBF46",
        c3: "#FF8056",
    },
    ThemeInfo {
        id: "eva00",
        name: "EVA-00",
        desc: "Deep navy, tangerine and ice blue.",
        c1: "#0B1C30",
        c2: "#FFAB5F",
        c3: "#72D5FF",
    },
    ThemeInfo {
        id: "eva02",
        name: "EVA-02",
        desc: "Dark garnet, coral and warm gold.",
        c1: "#240F16",
        c2: "#FF7869",
        c3: "#FFD077",
    },
    ThemeInfo {
        id: "pastel",
        name: "PASTEL PINK",
        desc: "Blush pink, raspberry and violet.",
        c1: "#FFF2F7",
        c2: "#B32362",
        c3: "#7040A0",
    },
];

pub struct ThemeColors {
    roles: HashMap<&'static str, (gdk::RGBA, String)>,
    inks: [gdk::RGBA; 5],
    fallback: gdk::RGBA,
    pub generation: u32,
    pub upgraded: bool,
}

impl Default for ThemeColors {
    fn default() -> Self {
        let fallback = gdk::RGBA::new(0.5, 0.5, 0.5, 1.0);
        Self {
            roles: HashMap::with_capacity(COLOR_ROLES.len()),
            inks: [
                gdk::RGBA::new(0.0, 0.0, 0.0, 0.0),
                fallback,
                fallback,
                gdk::RGBA::BLACK,
                gdk::RGBA::WHITE,
            ],
            fallback,
            generation: 0,
            upgraded: false,
        }
    }
}

impl ThemeColors {
    pub fn get_role(&self, role: &str) -> gdk::RGBA {
        self.roles
            .get(role)
            .map_or(self.fallback, |(color, _)| *color)
    }

    pub fn hex(&self, role: &str) -> &str {
        self.roles
            .get(role)
            .map_or("#808080", |(_, hex)| hex.as_str())
    }

    pub fn ink(&self, ink: Ink) -> gdk::RGBA {
        self.inks[ink as usize]
    }

    /// Refresh the palette after a style update and report whether a role changed.
    pub fn read_from(&mut self, context: &gtk::StyleContext) -> bool {
        self.generation = self.generation.wrapping_add(1);
        let mut changed = false;
        for role in COLOR_ROLES {
            context.save();
            context.add_class(&format!("zt-c-{role}"));
            let color = context.color(gtk::StateFlags::NORMAL);
            context.restore();
            if self.roles.get(role).is_some_and(|(old, _)| old == &color) {
                continue;
            }
            let hex = format!(
                "#{:02X}{:02X}{:02X}",
                (color.red() * 255.0).round() as u8,
                (color.green() * 255.0).round() as u8,
                (color.blue() * 255.0).round() as u8,
            );
            self.roles.insert(role, (color, hex));
            changed = true;
        }
        if changed {
            self.inks[Ink::Idle as usize] = self.get_role("idle");
            self.inks[Ink::Hot as usize] = self.get_role("hot");
        }
        changed
    }
}

pub fn app_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_owned))
        .or_else(|| env::current_dir().ok())
        .unwrap_or_default()
}

fn asset_dir(name: &str) -> PathBuf {
    let installed = app_dir().join(name);
    if installed.is_dir() {
        return installed;
    }
    // Cargo binaries in target/ use the assets at the repository root.
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name);
    if project.is_dir() {
        return project;
    }
    installed
}

pub fn theme_file(id: &str, upgraded: bool) -> PathBuf {
    let dir = asset_dir("themes");
    let dir = if upgraded { dir.join("upgraded") } else { dir };
    dir.join(format!("{id}.css"))
}

pub fn fonts_dir() -> Option<PathBuf> {
    let dir = asset_dir("fonts");
    dir.join("Inter-Regular.otf").exists().then_some(dir)
}

#[cfg(unix)]
#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcConfigAppFontAddDir(config: *mut c_void, dir: *const c_uchar) -> c_int;
}

/// Register the bundled fonts for this process.
#[cfg(unix)]
pub fn register_app_fonts() -> bool {
    let Some(dir) = fonts_dir().and_then(|dir| CString::new(dir.as_os_str().as_bytes()).ok())
    else {
        return false;
    };
    // A null configuration uses Fontconfig's current configuration. The path
    // is NUL-terminated and stays alive for the call.
    unsafe { FcConfigAppFontAddDir(ptr::null_mut(), dir.as_ptr().cast()) != 0 }
}

#[cfg(windows)]
pub fn register_app_fonts() -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::Gdi::{AddFontResourceExW, FR_PRIVATE};
    let Some(files) = fonts_dir().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return false;
    };
    let mut registered = false;
    for file in files.flatten() {
        let path = file.path();
        if path.extension().is_some_and(|ext| ext == "otf") {
            let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            registered |=
                unsafe { AddFontResourceExW(name.as_ptr(), FR_PRIVATE, std::ptr::null()) } > 0;
        }
    }
    registered
}
