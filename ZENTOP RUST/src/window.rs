mod compact;
mod credits;
mod hud;
use crate::{
    config::AppConfig,
    process_feed::ProcessFeed,
    process_scan::ProcessRow,
    tab_filesystems::FilesystemsTab,
    tab_pie::PieTab,
    tab_processes::ProcessesTab,
    tab_resources::ResourcesTab,
    tab_themes::ThemesTab,
    theme::{THEMES, theme_file},
    util::{AppContext, fmt, ui},
};
use gtk::{gdk, gio, glib, prelude::*};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Processes,
    Resources,
    Pie,
    Filesystems,
    Themes,
}

impl Page {
    const SECONDARY: [(Self, &'static str); 4] = [
        (Self::Resources, "RESOURCES"),
        (Self::Pie, "PIE GRAPH"),
        (Self::Filesystems, "FILE SYSTEMS"),
        (Self::Themes, "THEMES"),
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Processes => "processes",
            Self::Resources => "resources",
            Self::Pie => "piegraph",
            Self::Filesystems => "filesystems",
            Self::Themes => "themes",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        if name == Self::Processes.name() {
            return Some(Self::Processes);
        }
        Self::SECONDARY
            .into_iter()
            .map(|(page, _)| page)
            .find(|page| page.name() == name)
    }

    fn refresh_due(self, ticks: u32, paused: bool) -> bool {
        match self {
            Self::Processes => ticks.is_multiple_of(2) && !paused,
            Self::Resources => true,
            Self::Pie => ticks.is_multiple_of(2),
            Self::Filesystems => ticks.is_multiple_of(5),
            Self::Themes => false,
        }
    }
}

pub struct ZentopWindow {
    state: Rc<WindowState>,
}

struct WindowState {
    window: gtk::ApplicationWindow,
    ctx: Rc<AppContext>,
    config: AppConfig,
    css: RefCell<gtk::CssProvider>,
    screen: gdk::Screen,
    theme_id: RefCell<String>,
    #[cfg(windows)]
    overlay: RefCell<Option<hud::Overlay>>,
    compact: compact::Compact,
    hdr_cpu: gtk::Label,
    hdr_mem: gtk::Label,
    hdr_hot: Cell<bool>,
    stack: gtk::Stack,
    processes: ProcessesTab,
    resources: OnceCell<ResourcesTab>,
    pie: OnceCell<PieTab>,
    jump: Cell<Option<(i32, i64)>>,
    filesystems: OnceCell<FilesystemsTab>,
    themes: OnceCell<ThemesTab>,
    active: Cell<Page>,
    feed: RefCell<ProcessFeed>,
    ticks: Cell<u32>,
    minimised: Cell<bool>,
    timer: Cell<Option<glib::SourceId>>,
    closed: Cell<bool>,
}

impl ZentopWindow {
    pub fn new(app: &gtk::Application) -> Self {
        Self::with_config(app, AppConfig::new())
    }

    pub fn with_config(app: &gtk::Application, config: AppConfig) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("zentop")
            .default_width(1440)
            .default_height(900)
            .build();
        let ctx = Rc::new(AppContext::new(&window));
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_alternative_sort_arrows(true);
        }

        let (saved_id, saved_upgraded) = config.appearance();
        let css = gtk::CssProvider::new();
        let (id, upgraded) = startup_theme(&css, &saved_id, saved_upgraded);
        ctx.set_upgraded(upgraded);
        let screen = gdk::Screen::default().expect("GTK application has a display");
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let state = Rc::new_cyclic(|weak: &Weak<WindowState>| {
            let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
            root.style_context().add_class("root-bg");
            window.add(&root);

            let header = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            header.style_context().add_class("zt-header");
            let title = credits::logo();
            title.set_margin_end(16);
            ui::margins(&header, 12, 12, 12, 0);
            header.pack_start(&title, false, false, 0);
            let stack = gtk::Stack::new();
            // A lazily loaded page must not impose its height on the other pages.
            stack.set_vhomogeneous(false);
            ctx.add_stack(&stack);
            let switcher = gtk::StackSwitcher::new();
            switcher.set_stack(Some(&stack));
            switcher.set_halign(gtk::Align::Start);
            switcher.style_context().add_class("pill-switcher");
            header.pack_start(&switcher, false, false, 0);
            let hdr_mem = header_stat(&header, "MEM", &ctx);
            let hdr_cpu = header_stat(&header, "CPU", &ctx);
            let compact_button = gtk::Button::with_label("COMPACT");
            AppContext::pointer_button(&compact_button);
            compact_button.style_context().add_class("zt-icon-btn");
            compact_button.set_tooltip_text(Some("Show just global CPU and RAM"));
            let target = weak.clone();
            compact_button.connect_clicked(move |_| {
                if let Some(state) = target.upgrade() {
                    state.toggle_compact()
                }
            });
            header.pack_end(&compact_button, false, false, 0);
            let hud = gtk::Button::with_label("HUD");
            AppContext::pointer_button(&hud);
            hud.style_context().add_class("zt-icon-btn");
            hud.set_tooltip_text(Some(if cfg!(windows) {
                "Configure the gaming overlay"
            } else {
                "Configure an optional MangoHud gaming overlay"
            }));
            let target = weak.clone();
            hud.connect_clicked(move |_| {
                if let Some(state) = target.upgrade() {
                    state.show_hud()
                }
            });
            header.pack_end(&hud, false, false, 0);
            root.pack_start(&header, false, false, 0);

            let refresh_target = weak.clone();
            let processes = ProcessesTab::with_config(ctx.clone(), config.clone(), move || {
                if let Some(state) = refresh_target.upgrade() {
                    state.request_processes();
                }
            });
            stack.add_titled(processes.widget(), Page::Processes.name(), "PROCESSES");
            for (page, title) in Page::SECONDARY {
                let placeholder = gtk::Box::new(gtk::Orientation::Vertical, 0);
                stack.add_titled(&placeholder, page.name(), title);
            }
            switcher.set_homogeneous(false);
            crate::navigation::attach(&switcher, &ctx);
            root.pack_start(&stack, true, true, 0);
            let target = weak.clone();
            let compact = compact::Compact::new(&ctx, &root, header, move || {
                if let Some(state) = target.upgrade() {
                    state.toggle_compact()
                }
            });
            root.show_all();

            let rows_target = weak.clone();
            let feed = ProcessFeed::new(move |rows| {
                if let Some(state) = rows_target.upgrade() {
                    state.on_rows(rows);
                }
            });
            WindowState {
                window,
                ctx,
                config,
                css: RefCell::new(css),
                screen,
                theme_id: RefCell::new(id.to_owned()),
                #[cfg(windows)]
                overlay: RefCell::default(),
                compact,
                hdr_cpu,
                hdr_mem,
                hdr_hot: Cell::default(),
                stack,
                processes,
                resources: OnceCell::new(),
                pie: OnceCell::new(),
                jump: Cell::default(),
                filesystems: OnceCell::new(),
                themes: OnceCell::new(),
                active: Cell::new(Page::Processes),
                feed: RefCell::new(feed),
                ticks: Cell::default(),
                minimised: Cell::default(),
                timer: Cell::default(),
                closed: Cell::default(),
            }
        });
        state
            .ctx
            .theme
            .borrow_mut()
            .read_from(&state.window.style_context());
        state.connect();
        state.refresh_header(false);
        state.refresh_now();
        state.start_timer();
        Self { state }
    }

    pub fn widget(&self) -> &gtk::ApplicationWindow {
        &self.state.window
    }
}

impl WindowState {
    fn connect(self: &Rc<Self>) {
        let target = Rc::downgrade(self);
        self.stack.connect_visible_child_name_notify(move |stack| {
            if let Some(state) = target.upgrade()
                && !state.closed.get()
                && let Some(page) = stack
                    .visible_child_name()
                    .as_deref()
                    .and_then(Page::from_name)
            {
                if page != Page::Processes {
                    state.jump.take();
                }
                state.active.set(page);
                state.ensure_tab(page);
                state.refresh_now();
            }
        });

        let target = Rc::downgrade(self);
        self.window.connect_style_updated(move |_| {
            if let Some(state) = target.upgrade() {
                state.on_style_updated();
            }
        });

        let target = Rc::downgrade(self);
        self.window.connect_window_state_event(move |_, event| {
            if let Some(state) = target.upgrade() {
                state.set_minimised(
                    event
                        .new_window_state()
                        .contains(gdk::WindowState::ICONIFIED),
                );
            }
            glib::Propagation::Proceed
        });

        let target = Rc::downgrade(self);
        self.window.connect_destroy(move |_| {
            if let Some(state) = target.upgrade() {
                state.shutdown();
            }
        });
    }

    fn ensure_tab(self: &Rc<Self>, page: Page) {
        let tab = match page {
            Page::Resources if self.resources.get().is_none() => self
                .resources
                .get_or_init(|| {
                    let target = Rc::downgrade(self);
                    ResourcesTab::with_gpu(self.ctx.clone(), move || {
                        if let Some(state) = target.upgrade() {
                            state.request_gpu();
                        }
                    })
                })
                .widget(),
            Page::Pie if self.pie.get().is_none() => self
                .pie
                .get_or_init(|| {
                    let target = Rc::downgrade(self);
                    PieTab::with_jump(&self.ctx, move |id| {
                        let Some(state) = target.upgrade() else {
                            return;
                        };
                        if state.processes.paused() {
                            state.ctx.show_error(
                                "Resume the Processes table before following a live process.",
                            );
                            return;
                        }
                        state.jump.set(Some(id));
                        state.stack.set_visible_child_name(Page::Processes.name());
                    })
                })
                .widget(),
            Page::Filesystems if self.filesystems.get().is_none() => self
                .filesystems
                .get_or_init(|| FilesystemsTab::new(self.ctx.clone()))
                .widget(),
            Page::Themes if self.themes.get().is_none() => self
                .themes
                .get_or_init(|| {
                    let target = Rc::downgrade(self);
                    ThemesTab::new(
                        &self.ctx,
                        &self.theme_id.borrow(),
                        self.ctx.theme.borrow().upgraded,
                        move |id, upgraded| {
                            if let Some(state) = target.upgrade() {
                                state.apply_theme(id, upgraded);
                            }
                        },
                    )
                })
                .widget(),
            _ => return,
        };
        let placeholder = self
            .stack
            .child_by_name(page.name())
            .and_downcast::<gtk::Box>()
            .expect("secondary page has a placeholder");
        placeholder.pack_start(tab, true, true, 0);
        tab.show_all();
    }

    fn start_timer(self: &Rc<Self>) {
        let target = Rc::downgrade(self);
        let timer = glib::timeout_add_seconds_local(1, move || {
            if let Some(state) = target.upgrade() {
                state.tick();
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        self.timer.set(Some(timer));
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
    }

    fn set_minimised(self: &Rc<Self>, minimised: bool) {
        if self.closed.get() || self.minimised.replace(minimised) == minimised {
            return;
        }
        if minimised {
            self.processes.interrupt_history();
            self.stop_timer();
        } else {
            self.refresh_now();
            self.start_timer();
        }
    }

    fn tick(self: &Rc<Self>) {
        let ticks = self.ticks.get().wrapping_add(1);
        self.ticks.set(ticks);
        let sampled = !self.compact.active()
            && self
                .active
                .get()
                .refresh_due(ticks, self.processes.paused())
            && self.refresh_now();
        if ticks.is_multiple_of(2) {
            self.refresh_header(sampled);
        }
    }

    /// Refresh the visible page and report whether it sampled CPU and memory.
    fn refresh_now(self: &Rc<Self>) -> bool {
        if self.compact.active() || self.minimised.get() {
            return false;
        }
        match self.active.get() {
            Page::Resources => return self.resources.get().is_some_and(ResourcesTab::refresh),
            Page::Processes | Page::Pie => self.request_processes(),
            Page::Filesystems => {
                if let Some(filesystems) = self.filesystems.get() {
                    filesystems.refresh();
                }
            }
            Page::Themes => {}
        }
        false
    }

    fn request_processes(self: &Rc<Self>) {
        if self.compact.active() || self.minimised.get() || self.closed.get() {
            return;
        }
        match self.active.get() {
            Page::Processes if !self.processes.paused() => {
                self.feed
                    .borrow_mut()
                    .request_processes(self.processes.gpu_memory_enabled());
            }
            Page::Pie => {
                let target = Rc::downgrade(self);
                self.feed.borrow_mut().request_pie(move |rows| {
                    if let Some(state) = target.upgrade() {
                        // A pending pie result has no fresh user or I/O data.
                        match state.active.get() {
                            Page::Pie => state.on_rows(rows),
                            Page::Processes if !state.minimised.get() => state.request_processes(),
                            _ => {}
                        }
                    }
                });
            }
            _ => {}
        }
    }

    fn request_gpu(self: &Rc<Self>) {
        if self.compact.active()
            || self.active.get() != Page::Resources
            || self.minimised.get()
            || self.closed.get()
        {
            return;
        }
        let target = Rc::downgrade(self);
        self.feed.borrow_mut().request_gpu(move |devices| {
            if let Some(state) = target.upgrade()
                && !state.compact.active()
                && state.active.get() == Page::Resources
                && !state.minimised.get()
                && let Some(resources) = state.resources.get()
                && resources.gpu_visible()
            {
                resources.apply_gpu(&devices);
            }
        });
    }

    fn on_rows(&self, rows: Vec<ProcessRow>) {
        if self.compact.active() || self.minimised.get() || self.closed.get() {
            return;
        }
        match self.active.get() {
            Page::Processes if !self.processes.paused() => {
                self.processes.apply(rows);
                if let Some(id) = self.jump.take()
                    && !self.processes.reveal(id)
                {
                    self.ctx
                        .show_error("The selected process has ended or is no longer visible.");
                }
            }
            Page::Pie => {
                if let Some(pie) = self.pie.get() {
                    pie.apply_owned(rows);
                }
            }
            _ => {}
        }
    }

    fn refresh_header(&self, fresh: bool) {
        let (cpu, mem) = {
            let mut sampler = self.ctx.sampler.borrow_mut();
            if !fresh {
                sampler.sample_cpu();
                sampler.sample_memory();
            }
            (sampler.cpu_total, sampler.mem)
        };
        if cpu.is_finite() {
            ui::set_text(&self.hdr_cpu, &format!("{cpu:.0}%"));
        } else {
            ui::set_text(&self.hdr_cpu, "-");
        }
        let ram = if mem.total == 0 {
            ui::set_text(&self.hdr_mem, "-");
            f64::NAN
        } else {
            ui::set_text(
                &self.hdr_mem,
                &format!(
                    "{} / {}",
                    fmt::bytes(mem.used as i64),
                    fmt::bytes(mem.total as i64)
                ),
            );
            mem.percent / 100.0
        };
        if self.compact.active() {
            self.compact.push(
                &self.hdr_cpu.text(),
                &self.hdr_mem.text(),
                [cpu / 100.0, ram],
            );
        }
        let hot = cpu >= 80.0;
        if self.hdr_hot.replace(hot) != hot {
            let style = self.hdr_cpu.style_context();
            if hot {
                style.add_class("zt-hot");
            } else {
                style.remove_class("zt-hot");
            }
        }
    }

    fn apply_theme(&self, id: &str, upgraded: bool) {
        let was_upgraded = self.ctx.theme.borrow().upgraded;
        if id == self.theme_id.borrow().as_str() && upgraded == was_upgraded {
            return;
        }
        let css = gtk::CssProvider::new();
        let change = load_theme(&css, id, upgraded)
            .map_err(|error| format!("Could not load theme {}: {error}", theme_file(id, upgraded).display()))
            .and_then(|()| self.config.set_appearance(id, upgraded)
                .map_err(|error| format!("Could not save the theme. Your previous theme is still selected.\n\n{error}")));
        if let Err(message) = change {
            if let Some(themes) = self.themes.get() {
                themes.restore_selection(&self.theme_id.borrow(), was_upgraded);
            }
            self.ctx.show_error(&message);
            return;
        }
        self.ctx.set_upgraded(upgraded);
        self.theme_id.replace(id.to_owned());
        let old = self.css.replace(css.clone());
        gtk::StyleContext::add_provider_for_screen(
            &self.screen,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        gtk::StyleContext::remove_provider_for_screen(&self.screen, &old);
        if was_upgraded != upgraded {
            self.redraw_tabs();
        }
    }

    fn on_style_updated(self: &Rc<Self>) {
        if self.closed.get() {
            return;
        }
        let changed = self
            .ctx
            .theme
            .borrow_mut()
            .read_from(&self.window.style_context());
        if changed {
            self.redraw_tabs();
            self.refresh_now();
        }
    }

    fn redraw_tabs(&self) {
        self.processes.invalidate();
        if let Some(resources) = self.resources.get() {
            resources.redraw();
        }
        if let Some(pie) = self.pie.get() {
            pie.redraw();
        }
        if let Some(filesystems) = self.filesystems.get() {
            filesystems.redraw();
        }
        if let Some(themes) = self.themes.get() {
            themes.redraw();
        }
    }

    fn shutdown(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.stop_timer();
        if let Some(filesystems) = self.filesystems.get() {
            filesystems.cancel_scan();
        }
        #[cfg(windows)]
        self.overlay.take();
        self.feed.borrow_mut().shutdown();
        gtk::StyleContext::remove_provider_for_screen(&self.screen, &*self.css.borrow());
    }
}

impl Drop for WindowState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn header_stat(header: &gtk::Box, key: &str, ctx: &AppContext) -> gtk::Label {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.set_margin_start(8);
    row.style_context().add_class("zt-meter");
    if key == "MEM" {
        row.style_context().add_class("zt-memory");
    }
    row.pack_start(&ui::label(key, "zt-stat-key", 0.0), false, false, 0);
    let value = ui::label("-", "zt-stat-value", 0.0);
    value.set_attributes(Some(&ctx.tnum));
    row.pack_start(&value, false, false, 0);
    header.pack_end(&row, false, false, 0);
    value
}

fn startup_theme(css: &gtk::CssProvider, id: &str, upgraded: bool) -> (&'static str, bool) {
    if let Some(theme) = THEMES.iter().find(|theme| theme.id == id) {
        if upgraded && load_theme(css, theme.id, true).is_ok() {
            return (theme.id, true);
        }
        if theme.id != "default" && load_theme(css, theme.id, false).is_ok() {
            return (theme.id, false);
        }
    }
    if let Err(error) = load_theme(css, "default", false) {
        eprintln!("Could not load the default theme: {error}");
    }
    ("default", false)
}

fn load_theme(css: &gtk::CssProvider, id: &str, upgraded: bool) -> Result<(), glib::Error> {
    css.load_from_file(&gio::File::for_path(theme_file(id, upgraded)))
}

#[cfg(test)]
mod tests {
    use super::Page;

    #[test]
    fn tick_refreshes_only_the_visible_page_on_its_cadence() {
        let due = |page: Page, paused| {
            (1..=10)
                .filter(|tick| page.refresh_due(*tick, paused))
                .collect::<Vec<_>>()
        };
        assert_eq!(due(Page::Processes, false), [2, 4, 6, 8, 10]);
        assert!(due(Page::Processes, true).is_empty());
        assert_eq!(due(Page::Resources, true), (1..=10).collect::<Vec<_>>());
        assert_eq!(due(Page::Pie, true), [2, 4, 6, 8, 10]);
        assert_eq!(due(Page::Filesystems, false), [5, 10]);
        assert!(due(Page::Themes, false).is_empty());
    }
}
