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

pub const THEMES: [ThemeInfo; 12] = [
    ThemeInfo {
        id: "default",
        name: "DEFAULT — GitHub Dark",
        desc: "Ink blue, periwinkle and seafoam.",
        c1: "#0C101A",
        c2: "#98AEFF",
        c3: "#5DE2C6",
    },
    ThemeInfo {
        id: "eva01",
        name: "EVA-01",
        desc: "Aubergine, lavender and rose.",
        c1: "#181224",
        c2: "#C5A2FF",
        c3: "#FF95CF",
    },
    ThemeInfo {
        id: "magi",
        name: "MAGI",
        desc: "Espresso, apricot and sage.",
        c1: "#18130F",
        c2: "#FFBD78",
        c3: "#ADDE9A",
    },
    ThemeInfo {
        id: "eva00",
        name: "EVA-00",
        desc: "Deep teal, turquoise and sky blue.",
        c1: "#081B20",
        c2: "#60E1D2",
        c3: "#92BAFF",
    },
    ThemeInfo {
        id: "eva02",
        name: "EVA-02",
        desc: "Burgundy, coral and honey.",
        c1: "#200F1A",
        c2: "#FF94A5",
        c3: "#FFCF78",
    },
    ThemeInfo {
        id: "pastel",
        name: "PASTEL PINK",
        desc: "Blush, raspberry and plum.",
        c1: "#FFF2F7",
        c2: "#A51D59",
        c3: "#673598",
    },
    ThemeInfo {
        id: "dracula",
        name: "Dracula",
        desc: "Midnight, lilac and neon green.",
        c1: "#191927",
        c2: "#C49FFF",
        c3: "#50FA7B",
    },
    ThemeInfo {
        id: "tokyo-night",
        name: "Tokyo Night",
        desc: "Indigo, cornflower blue and apricot.",
        c1: "#151622",
        c2: "#8BB3FF",
        c3: "#FF9E64",
    },
    ThemeInfo {
        id: "everforest",
        name: "Everforest",
        desc: "Pine, sage and soft pink.",
        c1: "#101F1B",
        c2: "#B9DF80",
        c3: "#EBA8D1",
    },
    ThemeInfo {
        id: "solarized-light",
        name: "Solarized Light",
        desc: "Ivory, deep blue and burnt orange.",
        c1: "#FDF6E3",
        c2: "#00598F",
        c3: "#9F3400",
    },
    ThemeInfo {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        desc: "Pearl gray, violet and petrol.",
        c1: "#EFF1F5",
        c2: "#7026BE",
        c3: "#006569",
    },
    ThemeInfo {
        id: "github-light",
        name: "GitHub Light",
        desc: "Cool white, cobalt and forest green.",
        c1: "#F6F8FA",
        c2: "#0653B0",
        c3: "#004E24",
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

// A system package owns /usr/share/zentop. Keep relocatable bundles and
// Cargo builds independent of any system installation on the same machine.
#[cfg(unix)]
pub(crate) const fn system_install() -> bool {
    option_env!("ZENTOP_SYSTEM_INSTALL").is_some()
}

fn asset_dir(name: &str) -> PathBuf {
    #[cfg(unix)]
    if system_install() {
        return Path::new("/usr/share/zentop").join(name);
    }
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
