use kartaro_core::config::{self, Config, ThemeChoice};
use std::path::PathBuf;

/// A new empty folder for one test.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("kartaro-config-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn missing_file_gives_default() {
    let cfg = config::load(&dir("missing")).unwrap();
    assert_eq!(cfg.gui.theme, ThemeChoice::System);
}

#[test]
fn save_then_load() {
    let d = dir("roundtrip");
    let mut cfg = Config::default();
    cfg.gui.theme = ThemeChoice::Dark;
    config::save(&d, &cfg).unwrap();
    let text = std::fs::read_to_string(config::path(&d)).unwrap();
    assert!(text.contains("[gui]") && text.contains("theme = \"dark\""), "{text}");
    assert_eq!(config::load(&d).unwrap(), cfg);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn bad_value_is_an_error() {
    let d = dir("bad");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\ntheme = \"pink\"\n").unwrap();
    assert!(config::load(&d).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn theme_names() {
    assert_eq!(ThemeChoice::parse("light"), Some(ThemeChoice::Light));
    assert_eq!(ThemeChoice::parse("x"), None);
}
