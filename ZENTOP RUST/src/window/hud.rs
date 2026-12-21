//! Optional MangoHud profiles. Nothing is loaded into ZENTOP or into
//! unrelated games. An exported profile is sufficient after ZENTOP exits.
use super::WindowState;
use crate::{
    atomic_json,
    theme::Ink,
    theme::THEMES,
    util::{fmt, ui},
};
use gtk::prelude::*;
#[cfg(unix)]
use gtk::{gdk, glib};
#[cfg(windows)]
#[path = "../windows/overlay.rs"]
mod overlay;
#[cfg(windows)]
pub(super) use overlay::Overlay;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    rc::Rc,
};

const MARKER: &str = "# ZENTOP MangoHud profile v1";
const POSITIONS: &[&str] = &[
    "top-left",
    "top-right",
    "bottom-left",
    "bottom-right",
    "top-center",
    "bottom-center",
];
const HOTKEYS: &[&str] = &["Shift_R+F12", "Shift_L+F12", "Control_L+F11", "F10", "F12"];
const METRICS: &[(&str, &str)] = &[
    ("fps", "FPS"),
    ("frametime", "Frame time (ms)"),
    ("frame_timing", "Frame time graph"),
    ("gpu_stats", "GPU load"),
    ("gpu_temp", "GPU temperature"),
    ("gpu_core_clock", "GPU clock"),
    ("gpu_mem_clock", "GPU memory clock"),
    ("gpu_power", "GPU power"),
    ("vram", "VRAM"),
    ("cpu_stats", "CPU load"),
    ("cpu_temp", "CPU temperature"),
    ("cpu_mhz", "CPU clock"),
    ("cpu_power", "CPU power"),
    ("core_load", "Per-core load"),
    ("ram", "RAM"),
    ("swap", "Swap"),
    ("procmem", "Game RSS"),
    ("procmem_shared", "Shared process memory"),
    ("io_read", "Game reads"),
    ("io_write", "Game writes"),
    #[cfg(unix)]
    ("throttling_status", "Throttling"),
    ("battery", "Battery"),
    ("time", "Clock"),
    ("resolution", "Resolution"),
    ("engine_version", "Graphics API"),
    #[cfg(unix)]
    ("wine", "Wine / Proton"),
    ("fps_metrics=avg,0.01,0.001", "Average & lows *"),
    ("gpu_fan", "GPU fan *"),
    ("gpu_voltage", "GPU voltage (AMD) *"),
    ("gpu_mem_temp", "VRAM temperature *"),
    ("gpu_junction_temp", "GPU junction temperature *"),
    ("gpu_power_limit", "GPU power limit *"),
    ("battery_watt", "Battery power *"),
    ("proc_vram", "Game VRAM *"),
    ("network", "Network interface *"),
];

const PRESETS: [(&str, &str); 3] = [
    #[cfg(unix)]
    ("Minimal", "fps frametime"),
    #[cfg(windows)]
    ("Minimal", "fps cpu_stats gpu_stats ram"),
    (
        "Gaming",
        "fps frametime frame_timing gpu_stats gpu_temp vram cpu_stats cpu_temp ram",
    ),
    #[cfg(windows)]
    (
        "Diagnostic",
        "fps frametime frame_timing gpu_stats gpu_temp gpu_core_clock gpu_mem_clock gpu_power vram cpu_stats cpu_temp cpu_mhz cpu_power ram procmem io_read io_write resolution engine_version",
    ),
    #[cfg(unix)]
    (
        "Diagnostic",
        "fps frametime frame_timing gpu_stats gpu_temp gpu_core_clock gpu_mem_clock gpu_power vram cpu_stats cpu_temp cpu_mhz cpu_power ram procmem io_read io_write throttling_status resolution engine_version wine",
    ),
];

fn profile_path(base: &Path, name: &str) -> io::Result<PathBuf> {
    let name = name.trim();
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_ ".contains(&b))
    {
        return Err(io::Error::other(
            "Use 1–64 letters, numbers, spaces, - or _ for the profile name.",
        ));
    }
    Ok(base.join(format!("{name}.conf")))
}

#[cfg(any(unix, test))]
fn launch(path: &Path, dlsym: bool) -> String {
    let flag = if dlsym { " --dlsym" } else { "" };
    format!(
        "MANGOHUD_CONFIGFILE={} mangohud{flag} %command%",
        gtk::glib::shell_quote(path).to_string_lossy()
    )
}

// Only serialize known keys. In particular, never import or emit exec lines.
struct Profile {
    metrics: Vec<&'static str>,
    theme: usize,
    position: usize,
    key: usize,
    numbers: [i32; 5],
    horizontal: bool,
    dlsym: bool,
}
const NUMBERS: [(&str, &str, i32, i32, i32); 5] = [
    ("font_size", "Font size", 10, 48, 18),
    ("background_alpha", "Opacity %", 0, 100, 65),
    ("fps_sampling_period", "FPS refresh (ms)", 100, 3000, 500),
    ("offset_x", "X offset", 0, 4096, 0),
    ("offset_y", "Y offset", 0, 4096, 0),
];

impl Profile {
    fn template(index: usize, theme: usize) -> Self {
        Self {
            metrics: PRESETS[index].1.split_ascii_whitespace().collect(),
            theme,
            position: 0,
            key: 0,
            numbers: NUMBERS.map(|n| n.4),
            horizontal: false,
            dlsym: false,
        }
    }
    fn encode(&self) -> String {
        let t = &THEMES[self.theme];
        let [bg, a, b] = [t.c1, t.c2, t.c3].map(|s| s.trim_start_matches('#'));
        let ink = if fmt::contrast_ink(t.c1) == Ink::Black {
            "18131C"
        } else {
            "F6F6FA"
        };
        let [font, alpha, period, x, y] = self.numbers;
        let mut out = format!(
            "{MARKER}\n# palette={}\n# dlsym={}\nlegacy_layout=0\nposition={}\ntoggle_hud={}\nfont_size={font}\nbackground_alpha={:.2}\nfps_sampling_period={period}\noffset_x={x}\noffset_y={y}\nbackground_color={bg}\ntext_color={ink}\ncpu_color={a}\ngpu_color={b}\nvram_color={b}\nram_color={a}\nframetime_color={a}\nio_color={b}\nengine_color={a}\nwine_color={b}\nbattery_color={a}\n",
            t.id,
            self.dlsym,
            POSITIONS[self.position],
            HOTKEYS[self.key],
            alpha as f64 / 100.
        );
        if self.horizontal {
            out.push_str("horizontal\n");
        }
        for default in ["cpu_stats", "gpu_stats", "fps", "frametime", "frame_timing"] {
            if !self.metrics.contains(&default) {
                out.push_str(default);
                out.push_str("=0\n");
            }
        }
        // MangoHud displays memory clock and temperature on the VRAM line.
        if !self.metrics.contains(&"vram")
            && self
                .metrics
                .iter()
                .any(|key| matches!(*key, "gpu_mem_clock" | "gpu_mem_temp"))
        {
            out.push_str("# implicit_vram=true\nvram\n");
        }
        for m in &self.metrics {
            out.push_str(m);
            out.push('\n');
        }
        out
    }
    fn load(text: &str) -> io::Result<Self> {
        if text.lines().next() != Some(MARKER) {
            return Err(io::Error::other("This file is not a ZENTOP profile."));
        }
        let get = |key: &str| {
            text.lines()
                .filter_map(|s| s.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v)
                .unwrap_or("")
        };
        let mut profile = Self::template(
            0,
            THEMES
                .iter()
                .position(|t| t.id == get("# palette"))
                .unwrap_or_default(),
        );
        profile.position = POSITIONS
            .iter()
            .position(|&s| s == get("position"))
            .unwrap_or_default();
        profile.key = HOTKEYS
            .iter()
            .position(|&s| s == get("toggle_hud"))
            .unwrap_or_default();
        profile.dlsym = get("# dlsym") == "true";
        profile.horizontal = text.lines().any(|s| s == "horizontal");
        for (i, &(key, _, min, max, _)) in NUMBERS.iter().enumerate() {
            if let Ok(n) = get(key).parse::<f64>()
                && n.is_finite()
            {
                let scale = if key == "background_alpha" {
                    100.0
                } else {
                    1.0
                };
                profile.numbers[i] = ((n * scale).round() as i32).clamp(min, max);
            }
        }
        profile.metrics.clear();
        for line in text.lines() {
            if let Some(&(key, _)) = METRICS.iter().find(|&&(k, _)| k == line)
                && !profile.metrics.contains(&key)
            {
                profile.metrics.push(key);
            }
        }
        if get("# implicit_vram") == "true"
            && profile
                .metrics
                .iter()
                .any(|key| matches!(*key, "gpu_mem_clock" | "gpu_mem_temp"))
        {
            profile.metrics.retain(|key| *key != "vram");
        }
        Ok(profile)
    }
    fn save(&self, path: &Path) -> io::Result<()> {
        if self.metrics.is_empty() {
            return Err(io::Error::other("Select at least one metric."));
        }
        if path.is_symlink()
            || (path.try_exists()?
                && (!path.is_file() || fs::read_to_string(path)?.lines().next() != Some(MARKER)))
        {
            return Err(io::Error::other(
                "Choose another name. This file was created outside ZENTOP.",
            ));
        }
        atomic_json::write(path, 0o700, 4096, |w| w.write_all(self.encode().as_bytes()))
    }
}

fn combo(items: impl IntoIterator<Item = &'static str>) -> gtk::ComboBoxText {
    let combo = gtk::ComboBoxText::new();
    for s in items {
        combo.append_text(s);
    }
    combo.set_active(Some(0));
    combo
}
fn add(grid: &gtk::Grid, n: i32, label: &str, w: &impl IsA<gtk::Widget>) {
    grid.attach(&ui::label(label, "props-key", 0.0), 0, n, 1, 1);
    grid.attach(w, 1, n, 1, 1);
}

struct Editor {
    metrics: gtk::Box,
    rows: Vec<(gtk::Box, gtk::CheckButton)>,
    theme: gtk::ComboBoxText,
    position: gtk::ComboBoxText,
    key: gtk::ComboBoxText,
    numbers: [gtk::SpinButton; 5],
    horizontal: gtk::CheckButton,
    dlsym: gtk::CheckButton,
    preview: gtk::Label,
}

impl Editor {
    fn new(container: &gtk::Box) -> Rc<Self> {
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 22);
        container.pack_start(&body, true, true, 0);
        let metrics = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let scroller = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_min_content_height(270);
        scroller.add(&metrics);
        body.pack_start(&scroller, true, true, 0);
        let grid = gtk::Grid::new();
        grid.set_row_spacing(6);
        grid.set_column_spacing(16);
        body.pack_start(&grid, false, false, 0);
        let theme = combo(THEMES.iter().map(|t| t.name));
        let position = combo(POSITIONS.iter().copied());
        let key = combo(HOTKEYS.iter().copied());
        add(&grid, 0, "PALETTE", &theme);
        add(&grid, 1, "POSITION", &position);
        add(&grid, 2, "TOGGLE HUD", &key);
        let numbers = std::array::from_fn(|i| {
            let (_, name, min, max, _) = NUMBERS[i];
            let spin = gtk::SpinButton::with_range(
                min.into(),
                max.into(),
                if i == 2 { 50.0 } else { 1.0 },
            );
            add(&grid, i as i32 + 3, name, &spin);
            spin
        });
        let horizontal = gtk::CheckButton::with_label("Horizontal layout");
        let dlsym = gtk::CheckButton::with_label("OpenGL compatibility (--dlsym)");
        grid.attach(&horizontal, 0, 8, 2, 1);
        #[cfg(unix)]
        grid.attach(&dlsym, 0, 9, 2, 1);
        let preview = gtk::Label::new(None);
        preview.set_xalign(0.0);
        preview.set_ellipsize(gtk::pango::EllipsizeMode::End);
        grid.attach(&preview, 0, 10, 2, 1);
        let mut rows = Vec::new();
        for &(key, label) in METRICS {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let check = gtk::CheckButton::with_label(label);
            check.set_tooltip_text(Some(match key {
                #[cfg(unix)]
                "gpu_mem_clock" | "gpu_mem_temp" => "Also enables the VRAM line in MangoHud",
                "procmem_shared" => "Shared pages of the game process in system RAM",
                #[cfg(unix)]
                "gpu_voltage" => "Requires AMD hardware and a compatible MangoHud version",
                "network" => "Interface traffic includes other applications",
                _ => key,
            }));
            row.pack_start(&check, true, true, 0);
            for (label, direction) in [("↑", -1), ("↓", 1)] {
                let button = gtk::Button::with_label(label);
                button.style_context().add_class("zt-icon-btn");
                button.set_tooltip_text(Some(if direction < 0 {
                    "Move up"
                } else {
                    "Move down"
                }));
                let weak = metrics.downgrade();
                let target = row.downgrade();
                button.connect_clicked(move |_| {
                    if let (Some(list), Some(row)) = (weak.upgrade(), target.upgrade()) {
                        let pos = list.child_property::<i32>(&row, "position");
                        list.reorder_child(
                            &row,
                            (pos + direction).clamp(0, METRICS.len() as i32 - 1),
                        );
                    }
                });
                row.pack_start(&button, false, false, 0);
            }
            metrics.pack_start(&row, false, false, 0);
            rows.push((row, check));
        }
        let editor = Rc::new(Self {
            metrics,
            rows,
            theme,
            position,
            key,
            numbers,
            horizontal,
            dlsym,
            preview,
        });
        let weak = Rc::downgrade(&editor);
        editor.theme.connect_changed(move |_| {
            if let Some(editor) = weak.upgrade() {
                editor.preview();
            }
        });
        editor
    }
    fn preview(&self) {
        let t = &THEMES[self.theme.active().unwrap_or_default() as usize];
        self.preview.set_markup(&format!("<span background=\"{}\" foreground=\"{}\" weight=\"bold\">  CPU 42%  </span><span background=\"{}\" foreground=\"{}\" weight=\"bold\">  GPU 76%  </span>",t.c1,t.c2,t.c1,t.c3));
        self.preview
            .set_tooltip_text(Some("Palette preview · sample values"));
    }
    fn apply(&self, profile: &Profile) {
        for (i, (_, check)) in self.rows.iter().enumerate() {
            check.set_active(profile.metrics.contains(&METRICS[i].0));
        }
        for (n, key) in profile.metrics.iter().enumerate() {
            if let Some(i) = METRICS.iter().position(|m| m.0 == *key) {
                self.metrics.reorder_child(&self.rows[i].0, n as i32);
            }
        }
        self.theme.set_active(Some(profile.theme as u32));
        self.position.set_active(Some(profile.position as u32));
        self.key.set_active(Some(profile.key as u32));
        self.horizontal.set_active(profile.horizontal);
        self.dlsym.set_active(profile.dlsym);
        for (spin, n) in self.numbers.iter().zip(profile.numbers) {
            spin.set_value(n.into());
        }
        self.preview();
    }
    fn read(&self) -> Profile {
        let mut metrics = Vec::new();
        for widget in self.metrics.children() {
            if let Some(i) = self.rows.iter().position(|(row, _)| row == &widget)
                && self.rows[i].1.is_active()
            {
                metrics.push(METRICS[i].0);
            }
        }
        let selected = |widget: &gtk::ComboBoxText| widget.active().unwrap_or_default() as usize;
        Profile {
            metrics,
            theme: selected(&self.theme),
            position: selected(&self.position),
            key: selected(&self.key),
            numbers: std::array::from_fn(|i| self.numbers[i].value_as_int()),
            horizontal: self.horizontal.is_active(),
            dlsym: self.dlsym.is_active(),
        }
    }
}

impl WindowState {
    pub(super) fn show_hud(&self) {
        let Some(base) = self.config.hud_dir() else {
            self.ctx
                .show_error("Cannot locate the user configuration folder.");
            return;
        };
        let dialog = gtk::Dialog::with_buttons(
            Some("ZENTOP · Gaming overlay"),
            Some(&self.window),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            &[
                ("Close", gtk::ResponseType::Close),
                ("Load", gtk::ResponseType::Other(1)),
                #[cfg(unix)]
                ("Save & copy Steam options", gtk::ResponseType::Apply),
                #[cfg(windows)]
                ("Stop HUD", gtk::ResponseType::Other(2)),
                #[cfg(windows)]
                ("Save & show HUD", gtk::ResponseType::Apply),
            ],
        );
        dialog.set_default_size(754, 614);
        let content = dialog.content_area();
        ui::margins(&content, 18, 18, 12, 12);
        content.set_spacing(10);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.pack_start(&ui::section_label("PROFILE"), false, false, 0);
        let name = gtk::ComboBoxText::with_entry();
        let mut names = vec!["default".to_owned()];
        if let Ok(files) = fs::read_dir(&base) {
            for file in files.flatten() {
                if let Some(id) = file
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".conf"))
                    && id != "default"
                    && profile_path(&base, id).is_ok()
                {
                    names.push(id.to_string());
                }
            }
        }
        names[1..].sort();
        for n in &names {
            name.append_text(n);
        }
        name.set_active(Some(0));
        name.set_tooltip_text(Some(
            "Type a new profile name or select an existing one and click Load",
        ));
        bar.pack_start(&name, true, true, 0);
        content.pack_start(&bar, false, false, 0);
        #[cfg(windows)]
        let note =
            "Windowed or borderless games  ·  Keep ZENTOP running  ·  Frame statistics need RTSS.";
        #[cfg(unix)]
        let note = if glib::find_program_in_path("mangohud").is_some() {
            "MangoHud detected  ·  Paste the copied line into the game’s Steam launch options."
        } else {
            "Install MangoHud to use this overlay. You can still save profiles."
        };
        content.pack_start(&ui::label(note, "theme-desc", 0.0), false, false, 0);
        let editor = Editor::new(&content);
        let theme = THEMES
            .iter()
            .position(|t| t.id == *self.theme_id.borrow())
            .unwrap_or_default();
        let load = |name: &str| -> io::Result<Profile> {
            Profile::load(&fs::read_to_string(profile_path(&base, name)?)?)
        };
        editor.apply(&load("default").unwrap_or_else(|_| Profile::template(0, theme)));
        for (i, (label, _)) in PRESETS.iter().enumerate() {
            let button = gtk::Button::with_label(label);
            let editor = editor.clone();
            button.connect_clicked(move |_| editor.apply(&Profile::template(i, theme)));
            bar.pack_start(&button, false, false, 0);
        }
        let info = ui::label(
            #[cfg(windows)]
            "* Hardware readings depend on available drivers and LibreHardwareMonitor. Game metrics follow the foreground window.",
            #[cfg(unix)]
            "* Requires newer MangoHud features. Sensor support and order depend on the driver and renderer.",
            "theme-desc",
            0.0,
        );
        info.set_line_wrap(true);
        info.set_max_width_chars(90);
        content.pack_start(&info, false, false, 0);
        let output = gtk::Entry::new();
        output.set_editable(false);
        #[cfg(unix)]
        output.set_placeholder_text(Some("Save a named profile to get its Steam launch options"));
        #[cfg(windows)]
        output.set_placeholder_text(Some("Choose a profile and click Save & show HUD"));
        content.pack_start(&output, false, false, 0);
        dialog.show_all();
        loop {
            let action = dialog.run();
            #[cfg(windows)]
            if action == gtk::ResponseType::Other(2) {
                self.overlay.take();
                break;
            }
            let id = name.active_text().unwrap_or_default();
            let id = id.trim();
            let result = match action {
                gtk::ResponseType::Other(1) => load(id).map(|profile| {
                    editor.apply(&profile);
                    output.set_text("");
                    info.set_label("Loaded. Edit a copy by typing a different name before saving.");
                }),
                gtk::ResponseType::Apply => profile_path(&base, id).and_then(|path| {
                    let profile = editor.read();
                    profile.save(&path)?;
                    if !names.iter().any(|s| s == id) {
                        names.push(id.to_string());
                        name.append_text(id);
                    }
                    #[cfg(windows)]
                    {
                        self.overlay.take();
                        self.overlay.replace(Some(Overlay::start(profile)?));
                        output.set_text("Running · Stop HUD to close the overlay");
                        info.set_label("Saved. Switch to your game.");
                    }
                    #[cfg(unix)]
                    {
                        let line = launch(&path, profile.dlsym);
                        output.set_text(&line);
                        let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
                        clipboard.set_text(&line);
                        clipboard.store();
                        info.set_label(
                            "Saved and copied. Remove the launch options to turn off the overlay.",
                        );
                    }
                    Ok(())
                }),
                _ => break,
            };
            if let Err(error) = result {
                output.set_text("");
                info.set_label(&error.to_string());
            }
        }
        // SAFETY: this modal dialog and all its children are local to this invocation.
        unsafe {
            dialog.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_memory_sensors_request_one_vram_line() {
        let mut p = Profile::template(0, 0);
        assert!(!p.encode().lines().any(|s| s == "vram"));
        for key in ["gpu_mem_clock", "gpu_mem_temp", "vram"] {
            p.metrics.push(key);
            assert_eq!(p.encode().lines().filter(|s| *s == "vram").count(), 1);
        }
    }
    #[test]
    fn presets_round_trip_without_global_configuration() {
        let tmp = tempfile::tempdir().unwrap();
        for theme in 0..THEMES.len() {
            for (i, (name, _)) in PRESETS.iter().enumerate() {
                let mut p = Profile::template(i, theme);
                p.position = 2;
                p.key = 3;
                p.numbers = [23, 37, 700, 12, 8];
                p.horizontal = true;
                p.dlsym = true;
                p.metrics.reverse();
                let path = profile_path(tmp.path(), name).unwrap();
                p.save(&path).unwrap();
                let loaded = Profile::load(&fs::read_to_string(&path).unwrap()).unwrap();
                assert_eq!(p.encode(), loaded.encode());
                let line = launch(&path, true);
                assert!(line.contains("mangohud --dlsym %command%"));
            }
        }
        let min = Profile::template(0, 0).encode();
        assert!(min.contains("frame_timing=0\n"));
        #[cfg(unix)]
        assert!(min.contains("cpu_stats=0\n"));
        #[cfg(windows)]
        assert!(min.lines().any(|line| line == "cpu_stats"));
        assert!(!min.contains("gpu_temp"));
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 3);
    }

    #[test]
    fn profiles_restrict_names_and_only_import_supported_fields() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["", "..", "/tmp/hud", "a/b", "$game", "foo\nexec=bad"] {
            assert!(profile_path(tmp.path(), name).is_err());
        }
        let native = tmp.path().join("external.conf");
        fs::write(&native, "fps\n").unwrap();
        assert!(Profile::template(1, 1).save(&native).is_err());
        assert_eq!(fs::read_to_string(native).unwrap(), "fps\n");
        let p = Profile::load(&format!(
            "{MARKER}\nfont_size=-1234\nfps\nexec=ignore\nfps\n"
        ))
        .unwrap();
        assert_eq!(p.metrics, ["fps"]);
        assert_eq!(p.numbers[0], 10);
        assert!(!p.encode().contains("exec="));
    }
    #[test]
    fn implicit_vram_line_does_not_change_the_saved_selection() {
        let mut p = Profile::template(0, 0);
        p.metrics = vec!["gpu_mem_temp", "fps", "gpu_mem_clock"];
        let text = p.encode();
        let loaded = Profile::load(&text).unwrap();
        assert_eq!(loaded.metrics, p.metrics);
        assert_eq!(loaded.encode(), text);
        p.metrics.insert(0, "vram");
        assert_eq!(Profile::load(&p.encode()).unwrap().metrics, p.metrics);
    }

    #[cfg(unix)]
    #[test]
    fn saving_a_profile_never_replaces_a_broken_link() {
        let tmp = tempfile::tempdir().unwrap();
        let path = profile_path(tmp.path(), "game").unwrap();
        std::os::unix::fs::symlink("missing.conf", &path).unwrap();
        assert!(Profile::template(0, 0).save(&path).is_err());
        assert_eq!(fs::read_link(path).unwrap(), Path::new("missing.conf"));
    }
}
