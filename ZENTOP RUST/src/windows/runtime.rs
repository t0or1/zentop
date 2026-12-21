//! Keep the GTK runtime relocatable, including paths with spaces and Unicode.
use std::{env, fs, io::Write, os::windows::process::CommandExt, process::Command};
use tempfile::NamedTempFile;
pub(super) fn prepare() -> Option<NamedTempFile> {
    let root = zentop::theme::app_dir();
    let share = root.join("share");
    let modules = root.join("lib/gdk-pixbuf-2.0/2.10.0/loaders");
    if !modules.is_dir() {
        return None;
    }
    // Called once at the very start of main, before GTK or any worker starts.
    unsafe {
        if root.join("fonts.conf").is_file() {
            set_runtime_var("PANGOCAIRO_BACKEND", "fc");
            set_runtime_var("FONTCONFIG_FILE", root.join("fonts.conf"));
        }
        set_runtime_var("GTK_DATA_PREFIX", &root);
        set_runtime_var("GTK_EXE_PREFIX", &root);
        set_runtime_var("XDG_DATA_DIRS", &share);
        set_runtime_var("GSETTINGS_SCHEMA_DIR", share.join("glib-2.0/schemas"));
        set_runtime_var("GSETTINGS_BACKEND", "memory");
        set_runtime_var("GDK_PIXBUF_MODULEDIR", &modules);
    }
    // Generate an absolute module list in a private file, never write to the
    // executable directory and never run a utility found via PATH.
    let helper = root.join("gdk-pixbuf-query-loaders.exe");
    let mut cmd = Command::new(helper);
    cmd.current_dir(&root).creation_flags(0x08000000);
    for file in [
        "libpixbufloader-png.dll",
        "pixbufloader_svg.dll",
        "libpixbufloader-ico.dll",
        "libpixbufloader-bmp.dll",
    ] {
        let path = modules.join(file);
        if fs::metadata(&path).is_ok_and(|m| m.is_file()) {
            cmd.arg(path);
        }
    }
    let output = cmd.output().ok()?;
    if !output.status.success() || output.stdout.is_empty() {
        return None;
    }
    let mut cache = NamedTempFile::new().ok()?;
    cache.write_all(&output.stdout).ok()?;
    cache.flush().ok()?;
    unsafe {
        set_runtime_var("GDK_PIXBUF_MODULE_FILE", cache.path());
    }
    Some(cache)
}

// MSYS2 GTK uses UCRT. Its cached environment can diverge from the
// Win32 environment set by Rust, particularly when running under Wine.
// Safety: only call before GTK initialization and before starting threads.
unsafe fn set_runtime_var(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "ucrtbase")]
    unsafe extern "C" {
        fn _wputenv_s(name: *const u16, value: *const u16) -> i32;
    }
    let name: Vec<_> = key.encode_utf16().chain([0]).collect();
    let text: Vec<_> = value.as_ref().encode_wide().chain([0]).collect();
    unsafe {
        _wputenv_s(name.as_ptr(), text.as_ptr());
        env::set_var(key, value);
    }
}
