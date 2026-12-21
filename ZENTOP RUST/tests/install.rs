#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

#[test]
fn install_replaces_the_existing_launcher_after_a_successful_build() {
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().join("home");
    let data = fixture.path().join("data with spaces");
    let crate_dir = fixture.path().join("ZENTOP RUST");
    let tools = fixture.path().join("tools");
    let menu = data.join("applications/zentop.desktop");
    let installed = data.join("zentop/zentop");
    let cli = home.join(".local/bin/zentop");

    for dir in [
        crate_dir.as_path(),
        tools.as_path(),
        menu.parent().unwrap(),
        installed.parent().unwrap(),
        cli.parent().unwrap(),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    write_assets(fixture.path());
    fs::write(crate_dir.join("Cargo.toml"), "[package]\n").unwrap();
    make_executable(
        &fixture.path().join("zentop"),
        "#!/bin/sh\nprintf 'stale\n'\n",
    );

    let legacy = format!(
        "[Desktop Entry]\nName=zentop\nExec={}\n",
        installed.display()
    );
    fs::write(&menu, &legacy).unwrap();
    make_executable(&installed, "#!/bin/sh\nprintf 'Vala\n'\n");
    std::os::unix::fs::symlink(&installed, &cli).unwrap();
    make_executable(
        &tools.join("cargo"),
        r#"#!/bin/sh
set -eu
[ "${TEST_BUILD_FAIL:-0}" = 0 ]
while [ "$#" -gt 0 ] && [ "$1" != "--target-dir" ]; do shift; done
test "$#" -ge 2
if [ "${TEST_NEW_CLI:-0}" = 1 ]; then
    printf 'other' > "$HOME/.local/bin/zentop"
fi
mkdir -p "$2/release"
printf '#!/bin/sh\nprintf "Rust\\n"\n' > "$2/release/zentop"
"#,
    );

    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("install.sh");
    let installer = crate_dir.join("install.sh");
    fs::copy(source, &installer).expect("Rust installer");
    copy_root_installer(fixture.path());
    let run = |fail| {
        installer_command(&installer, &home, &data, &tools)
            .env("TEST_BUILD_FAIL", fail)
            .output()
            .unwrap()
    };

    assert!(!run("1").status.success());
    assert_eq!(fs::read_to_string(&menu).unwrap(), legacy);
    assert_eq!(Command::new(&cli).output().unwrap().stdout, b"Vala\n");

    // An unrelated executable can appear while cargo builds the update.
    fs::remove_file(&cli).unwrap();
    let conflict = installer_command(&installer, &home, &data, &tools)
        .env("TEST_NEW_CLI", "1")
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert_eq!(fs::read_to_string(&cli).unwrap(), "other");
    assert_eq!(fs::read_to_string(&menu).unwrap(), legacy);
    fs::remove_file(&cli).unwrap();
    std::os::unix::fs::symlink(&installed, &cli).unwrap();

    for _ in 0..2 {
        let result = run("0");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(Command::new(&cli).output().unwrap().stdout, b"Rust\n");
        let entry = fs::read_to_string(&menu).unwrap();
        assert!(entry.contains(&format!(
            "Exec=/usr/bin/env -- \"{}\"\n",
            installed.display()
        )));
        assert_eq!(menu.parent().unwrap().read_dir().unwrap().count(), 1);
        let executable = installed.canonicalize().unwrap();
        let bundle = executable.parent().unwrap();
        assert!(bundle.join("themes/upgraded/default.css").is_file());
        assert!(bundle.join("fonts/Inter-Regular.otf").is_file());
    }
}

#[test]
fn prebuilt_bundle_installs_and_uninstalls_without_cargo() {
    let fixture = tempfile::tempdir().unwrap();
    let bundle = fixture.path().join("bundle");
    let home = fixture.path().join("home");
    let data = fixture.path().join("data with spaces");
    let tools = fixture.path().join("tools");
    let config = home.join(".config/system-monitor-pp/app_config.json");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(&config, "settings").unwrap();
    fs::create_dir(&tools).unwrap();
    make_executable(&tools.join("cargo"), "#!/bin/sh\nexit 99\n");
    write_assets(&bundle);
    make_executable(&bundle.join("zentop"), "#!/bin/sh\nprintf 'package\n'\n");
    let installer = copy_root_installer(&bundle);
    let run = |args: &[&str]| {
        let result = installer_command(&installer, &home, &data, &tools)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };

    run(&[]);
    let menu = data.join("applications/zentop.desktop");
    let installed = data.join("zentop/zentop");
    let cli = home.join(".local/bin/zentop");
    assert!(menu.is_file());
    assert_eq!(Command::new(&cli).output().unwrap().stdout, b"package\n");
    let bundle = installed.canonicalize().unwrap();
    let bundle = bundle.parent().unwrap();
    assert!(bundle.join("themes/upgraded/default.css").is_file());
    assert!(bundle.join("fonts/Inter-Regular.otf").is_file());
    fs::create_dir_all(data.join("zentop/themes")).unwrap();
    fs::create_dir_all(data.join("zentop/fonts")).unwrap();
    let unrelated = data.join("zentop/custom");
    fs::write(&unrelated, "user file").unwrap();

    run(&["--uninstall"]);
    run(&["--uninstall"]);
    assert!(menu.symlink_metadata().is_err());
    assert!(installed.symlink_metadata().is_err());
    assert!(cli.symlink_metadata().is_err());
    assert!(!data.join("zentop/rust-releases").exists());
    assert!(!data.join("zentop/themes").exists());
    assert!(!data.join("zentop/fonts").exists());
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "user file");
    assert_eq!(fs::read_to_string(config).unwrap(), "settings");
}

#[test]
fn rapl_options_manage_privileged_access_without_installing_the_app() {
    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().join("home");
    let data = fixture.path().join("data");
    let tools = fixture.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let installer = copy_root_installer(fixture.path());
    make_executable(&tools.join("getent"), "#!/bin/sh\nexit 2\n");
    make_executable(
        &tools.join("sudo"),
        "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$*\" >> \"$RAPL_TEST_LOG\"\nif [ \"$1\" = tee ]; then cat > \"$RAPL_TEST_RULE\"; fi\n",
    );
    let log = fixture.path().join("calls.log");
    let rule = fixture.path().join("rule");
    for option in ["--rapl", "--remove-rapl"] {
        let result = installer_command(&installer, &home, &data, &tools)
            .arg(option)
            .env("SUDO_USER", "test-user")
            .env("RAPL_TEST_LOG", &log)
            .env("RAPL_TEST_RULE", &rule)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    let actions = fs::read_to_string(log).unwrap();
    assert!(
        actions
            .lines()
            .any(|command| command == "groupadd --system rapl")
    );
    assert!(
        actions
            .lines()
            .any(|command| command == "usermod -aG rapl test-user")
    );
    assert!(actions.contains("tee /etc/udev/rules.d/70-zentop-rapl.rules\n"));
    assert!(actions.contains("udevadm trigger --subsystem-match=powercap --action=add\n"));
    assert!(actions.contains("rm -f -- /etc/udev/rules.d/70-zentop-rapl.rules\n"));
    assert!(
        actions
            .lines()
            .any(|command| command == "gpasswd -d test-user rapl")
    );
    let rule = fs::read_to_string(rule).unwrap();
    assert!(rule.contains("SUBSYSTEM==\"powercap\""));
    assert!(rule.contains("/usr/bin/chgrp rapl /sys%p/energy_uj"));
    assert!(rule.contains("/usr/bin/chmod g+r /sys%p/energy_uj"));
    assert!(!data.exists());
}

fn write_assets(root: &Path) {
    fs::create_dir_all(root.join("themes/upgraded")).unwrap();
    fs::create_dir_all(root.join("fonts")).unwrap();
    fs::write(root.join("themes/default.css"), "performance").unwrap();
    fs::write(root.join("themes/upgraded/default.css"), "upgraded").unwrap();
    fs::write(root.join("fonts/Inter-Regular.otf"), "font").unwrap();
}

fn copy_root_installer(root: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../install.sh");
    let installer = root.join("install.sh");
    fs::copy(source, &installer).expect("root installer");
    installer
}

fn installer_command(installer: &Path, home: &Path, data: &Path, tools: &Path) -> Command {
    let inherited = env::var_os("PATH").unwrap();
    let path =
        env::join_paths(std::iter::once(tools.to_owned()).chain(env::split_paths(&inherited)))
            .unwrap();
    let mut command = Command::new("bash");
    command
        .arg(installer)
        .env("HOME", home)
        .env("XDG_DATA_HOME", data)
        .env("PATH", path);
    command
}

fn make_executable(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn foreign_commands_and_replaced_links_survive_install_and_uninstall() {
    let fixture = tempfile::tempdir().unwrap();
    let dir = fixture.path();
    let home = dir.join("home");
    let data = dir.join("data");
    let cli = home.join(".local/bin/zentop");
    fs::create_dir_all(cli.parent().unwrap()).unwrap();
    write_assets(dir);
    make_executable(&dir.join("zentop"), "#!/bin/sh\nexit 0\n");
    let installer = copy_root_installer(dir);
    let run = |args: &[&str]| {
        installer_command(&installer, &home, &data, &dir.join("tools"))
            .args(args)
            .output()
            .unwrap()
            .status
    };
    make_executable(&cli, "other");
    assert!(run(&["--uninstall"]).success());
    assert_eq!(fs::read_to_string(&cli).unwrap(), "other");
    assert!(!run(&[]).success());
    assert_eq!(fs::read_to_string(&cli).unwrap(), "other");
    fs::remove_file(&cli).unwrap();
    assert!(run(&[]).success());
    fs::remove_file(&cli).unwrap();
    let added = data
        .join("zentop/zentop")
        .canonicalize()
        .unwrap()
        .with_file_name("custom.txt");
    fs::write(&added, "user data").unwrap();
    std::os::unix::fs::symlink("other", &cli).unwrap();
    let menu = data.join("applications/zentop.desktop");
    fs::write(&menu, "[Desktop Entry]\nName=zentop\nExec=other\n").unwrap();
    assert!(run(&["--uninstall"]).success());
    assert_eq!(fs::read_link(cli).unwrap(), Path::new("other"));
    assert_eq!(fs::read_to_string(added).unwrap(), "user data");
    assert!(fs::read_to_string(menu).unwrap().contains("Exec=other"));
}
