#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
#[path = "windows/runtime.rs"]
mod runtime;
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};
use zentop::{theme::register_app_fonts, version::ZENTOP_VERSION, window::ZentopWindow};

fn main() -> glib::ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    if args
        .get(1)
        .is_some_and(|arg| arg == "--version" || arg == "-v")
    {
        println!("zentop {ZENTOP_VERSION}");
        return glib::ExitCode::SUCCESS;
    }

    #[cfg(windows)]
    let _loader_cache = runtime::prepare();
    register_app_fonts();
    #[cfg(unix)]
    zentop::proc_reader::raise_fd_limit();
    let app = gtk::Application::new(Some("com.zentop.app"), gio::ApplicationFlags::empty());
    let current = Rc::new(RefCell::new(None));
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }

        let window = ZentopWindow::new(app);
        let slot = Rc::downgrade(&current);
        window.widget().connect_destroy(move |_| {
            if let Some(slot) = slot.upgrade() {
                slot.take();
            }
        });
        let widget = window.widget().clone();
        current.replace(Some(window));
        widget.present();
    });
    app.run_with_args_os(&args)
}
