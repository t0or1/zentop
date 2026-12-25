use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::tempdir;
use zentop::config::{AppConfig, ProcessConfig};

fn stored_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn reads_and_writes_legacy_process_preferences_by_exact_name() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("process_config.json");
    fs::write(
        &path,
        r##"{
            "Editor": {"pinned": true, "highlight_color": "#AABBCC"},
            "Terminal": {"pinned": true},
            "Ignored": 7
        }"##,
    )
    .unwrap();

    let mut config = ProcessConfig::in_dir(dir.path());
    assert!(config.is_pinned("Editor"));
    assert!(!config.is_pinned("editor"));
    assert_eq!(config.highlight_color("Editor"), Some("#AABBCC"));
    assert!(!config.is_pinned("Ignored"));

    config.toggle_pin("Editor").unwrap();
    assert_eq!(config.highlight_color("Editor"), Some("#AABBCC"));
    config.remove_highlight("Editor").unwrap();
    config.set_highlight("Terminal", "#002233").unwrap();

    assert_eq!(
        stored_json(&path),
        json!({"Terminal": {"pinned": true, "highlight_color": "#002233"}}),
    );
    let reloaded = ProcessConfig::in_dir(dir.path());
    assert!(!reloaded.is_pinned("Editor"));
    assert_eq!(reloaded.highlight_color("Editor"), None);
    assert!(reloaded.is_pinned("Terminal"));
    assert_eq!(reloaded.highlight_color("Terminal"), Some("#002233"));
}

#[test]
fn updating_app_preferences_preserves_unknown_keys_and_fresh_disk_values() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app_config.json");
    let config = AppConfig::in_dir(dir.path());
    fs::write(
        &path,
        r#"{"theme":"eva01","theme_style":"upgraded","newer":{"nested":[1,true,null]}}"#,
    )
    .unwrap();

    assert_eq!(config.get_theme(), "eva01");
    assert!(config.get_upgraded());
    config.set_theme("magi").unwrap();
    assert!(config.get_upgraded());
    config.set_upgraded(false).unwrap();

    assert_eq!(
        stored_json(&path),
        json!({
            "theme": "magi",
            "theme_style": "performance",
            "newer": {"nested": [1, true, null]}
        }),
    );
    let reloaded = AppConfig::in_dir(dir.path());
    assert_eq!(reloaded.get_theme(), "magi");
    assert!(!reloaded.get_upgraded());
}

#[test]
fn starts_empty_for_missing_invalid_or_wrongly_typed_settings() {
    let dir = tempdir().unwrap();
    let config_dir = dir.path().join("legacy");
    let app = AppConfig::in_dir(&config_dir);
    assert_eq!(app.get_theme(), "default");
    assert!(!app.get_upgraded());
    app.set_upgraded(true).unwrap();
    let app_path = config_dir.join("app_config.json");
    assert_eq!(stored_json(&app_path), json!({"theme_style": "upgraded"}));

    for bad in ["{broken", "[]", r#"{"theme":17,"theme_style":true}"#] {
        fs::write(&app_path, bad).unwrap();
        assert_eq!(app.get_theme(), "default");
        assert!(!app.get_upgraded());
    }

    fs::write(
        config_dir.join("process_config.json"),
        r#"{"Editor":{"pinned":"yes","highlight_color":9},"Terminal":{"pinned":true}}"#,
    )
    .unwrap();
    let config = ProcessConfig::in_dir(&config_dir);
    assert!(!config.is_pinned("Editor"));
    assert_eq!(config.highlight_color("Editor"), None);
    assert!(config.is_pinned("Terminal"));
}

#[test]
fn two_preference_handles_preserve_changes_to_other_processes() {
    let dir = tempdir().unwrap();
    let mut first = ProcessConfig::in_dir(dir.path());
    let mut second = ProcessConfig::in_dir(dir.path());
    first.toggle_pin("Editor").unwrap();
    second.set_highlight("Browser", "#AABBCC").unwrap();
    let loaded = ProcessConfig::in_dir(dir.path());
    assert!(loaded.is_pinned("Editor"));
    assert_eq!(loaded.highlight_color("Browser"), Some("#AABBCC"));
    first.remove_highlight("Browser").unwrap();
    assert_eq!(
        ProcessConfig::in_dir(dir.path()).highlight_color("Browser"),
        None
    );
}
#[test]
fn malformed_highlight_does_not_reach_the_table_or_erase_a_pin() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("process_config.json"),
        r##"{"Editor":{"pinned":true,"highlight_color":"#ZZZ\u0000"}} "##,
    )
    .unwrap();
    let mut cfg = ProcessConfig::in_dir(dir.path());
    assert!(cfg.is_pinned("Editor"));
    assert_eq!(cfg.highlight_color("Editor"), None);
    cfg.set_highlight("Editor", "#00aaff").unwrap();
    cfg.set_highlight("Editor", "oops").unwrap();
    assert_eq!(cfg.highlight_color("Editor"), Some("#00aaff"));
}

#[test]
fn app_edit_preserves_undecodable_preferences() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("app_config.json");
    let original = br#"{"process_table":{"sort":"cpu"},"theme":"eva01""#;
    fs::write(&path, original).unwrap();
    let cfg = AppConfig::in_dir(dir.path());
    assert!(cfg.set_theme("dracula").is_err());
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn failed_pin_edit_keeps_cached_pins_and_original_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("process_config.json");
    fs::write(&path, r#"{"Editor":{"pinned":true}}"#).unwrap();
    let mut config = ProcessConfig::in_dir(dir.path());
    let invalid = br#"{"Editor":{"pinned":true}"#;
    fs::write(&path, invalid).unwrap();
    assert!(config.toggle_pin("Other").is_err());
    assert_eq!(fs::read(path).unwrap(), invalid);
    assert!(config.is_pinned("Editor"));
    assert!(!config.is_pinned("Other"));
}
