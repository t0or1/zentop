use std::process::Command;

#[test]
fn both_version_flags_report_the_package_version() {
    for flag in ["--version", "-v"] {
        let output = Command::new(env!("CARGO_BIN_EXE_zentop"))
            .arg(flag)
            .output()
            .unwrap();

        assert!(output.status.success());
        assert_eq!(
            output.stdout,
            concat!("zentop ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
        );
        assert!(output.stderr.is_empty());
    }
}
