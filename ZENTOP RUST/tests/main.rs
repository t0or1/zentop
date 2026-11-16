use std::process::Command;

#[test]
fn gtk_help_and_invalid_options_work_without_a_display() {
    let run = |flag| {
        Command::new(env!("CARGO_BIN_EXE_zentop"))
            .env("LC_ALL", "C")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .arg(flag)
            .output()
            .unwrap()
    };

    let help = run("--help");
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("Usage:"));
    assert!(help.contains("--help-gtk"));

    let invalid = run("--zentop-invalid-test");
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    assert!(
        String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("Unknown option --zentop-invalid-test")
    );
}
