// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::Status;
use kartaro_core::config::{self, Config, GuiConfig, MenuBarFormat, NotificationKind, TalkDetail, ThemeChoice};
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
    assert_eq!(cfg.gui.waiting_statuses, vec![Status::AwaitingHuman, Status::Review]);
    assert_eq!(cfg.gui.my_tasks_query, "is:human is:open");
    assert_eq!(cfg.gui.quick_add_shortcut, None);
    assert_eq!(cfg.gui.quick_add_shortcut(), None);
    assert!(cfg.gui.columns.is_empty());
    assert_eq!(cfg.gui.columns_for("api"), Status::ALL.to_vec());
    assert_eq!(
        (cfg.gui.window_x, cfg.gui.window_y, cfg.gui.window_width, cfg.gui.window_height),
        (None, None, None, None)
    );
    assert_eq!(cfg.gui.last_view, None);
}

#[test]
fn window_state_loads_with_and_without_keys() {
    let d = dir("window-state");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        config::path(&d),
        "[gui]\nwindow_x = 12.5\nwindow_y = -40.0\nwindow_width = 1200.0\nwindow_height = 800.0\nlast_view = \"project:api\"\n",
    )
    .unwrap();
    let cfg = config::load(&d).unwrap();
    assert_eq!(cfg.gui.window_x, Some(12.5));
    assert_eq!(cfg.gui.window_y, Some(-40.0));
    assert_eq!(cfg.gui.window_width, Some(1200.0));
    assert_eq!(cfg.gui.window_height, Some(800.0));
    assert_eq!(cfg.gui.last_view.as_deref(), Some("project:api"));
    let old = dir("window-state-old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(config::path(&old), "[gui]\ntheme = \"dark\"\n").unwrap();
    let cfg = config::load(&old).unwrap();
    assert_eq!(
        (cfg.gui.window_x, cfg.gui.window_y, cfg.gui.window_width, cfg.gui.window_height),
        (None, None, None, None)
    );
    assert_eq!(cfg.gui.last_view, None);
    std::fs::remove_dir_all(&d).unwrap();
    std::fs::remove_dir_all(&old).unwrap();
}

#[test]
fn columns_load_per_project() {
    let d = dir("columns");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui.columns]\napi = [\"todo\", \"doing\", \"backlog\"]\n").unwrap();
    let cfg = config::load(&d).unwrap();
    assert_eq!(cfg.gui.columns.get("api"), Some(&vec![Status::Todo, Status::Doing, Status::Backlog]));
    assert_eq!(cfg.gui.columns_for("api"), vec![Status::Todo, Status::Doing, Status::Backlog]);
    // A project without a key uses all 7 columns in the default order.
    assert_eq!(cfg.gui.columns_for("web"), Status::ALL.to_vec());
    let cfg = GuiConfig {
        columns: std::collections::HashMap::from([("api".to_string(), Vec::new())]),
        ..GuiConfig::default()
    };
    // A board keeps at least one visible column: an empty list gives all 7 columns (G-76).
    assert_eq!(cfg.columns_for("api"), Status::ALL.to_vec());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn quick_add_shortcut_is_trimmed_and_empty_is_off() {
    let d = dir("quick-add");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\nquick_add_shortcut = \" cmd-shift-k \"\n").unwrap();
    let cfg = config::load(&d).unwrap();
    assert_eq!(cfg.gui.quick_add_shortcut().as_deref(), Some("cmd-shift-k"));
    let cfg = GuiConfig { quick_add_shortcut: Some("  ".into()), ..GuiConfig::default() };
    assert_eq!(cfg.quick_add_shortcut(), None);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn my_tasks_query_uses_the_file_and_empty_hides() {
    let d = dir("my-tasks");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\nmy_tasks_query = \"tag:ui is:open\"\n").unwrap();
    let cfg = config::load(&d).unwrap();
    assert_eq!(cfg.gui.my_tasks_query(), Some("tag:ui is:open".into()));
    let cfg = GuiConfig { my_tasks_query: "  ".into(), ..GuiConfig::default() };
    assert_eq!(cfg.my_tasks_query(), None);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn waiting_query_is_none_when_no_status_waits() {
    let cfg = GuiConfig { waiting_statuses: vec![], ..GuiConfig::default() };
    assert_eq!(cfg.waiting_query(), None);
}

#[test]
fn waiting_query_follows_the_board_order() {
    let cfg = GuiConfig { waiting_statuses: vec![Status::Review, Status::Backlog], ..GuiConfig::default() };
    assert_eq!(cfg.waiting_query().as_deref(), Some("status:backlog,review"));
}

#[test]
fn waiting_statuses_load_from_the_file() {
    let d = dir("waiting");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\nwaiting_statuses = [\"todo\"]\n").unwrap();
    let cfg = config::load(&d).unwrap();
    assert_eq!(cfg.gui.waiting_statuses, vec![Status::Todo]);
    assert_eq!(cfg.gui.theme, ThemeChoice::System);
}

#[test]
fn unknown_waiting_status_is_an_error() {
    let d = dir("waiting-bad");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\nwaiting_statuses = [\"later\"]\n").unwrap();
    assert!(config::load(&d).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn talk_detail_is_summary_by_default() {
    assert_eq!(Config::default().gui.talk_detail, TalkDetail::Summary);
    let read = |text: &str| toml::from_str::<Config>(text).unwrap().gui.talk_detail;
    assert_eq!(read("[gui]\n"), TalkDetail::Summary);
    assert_eq!(read("[gui]\ntalk_detail = \"changes\"\n"), TalkDetail::Changes);
    assert_eq!(read("[gui]\ntalk_detail = \"full\"\n"), TalkDetail::Full);
    let labels = TalkDetail::ALL.map(TalkDetail::label);
    assert_eq!(labels, ["Summary", "Summary and file changes", "All details"]);
}

#[test]
fn menubar_format_is_code_by_default() {
    assert_eq!(Config::default().gui.menubar_format, MenuBarFormat::Code);
    let cfg = config::load(&dir("menubar-default")).unwrap();
    assert_eq!(cfg.gui.menubar_format, MenuBarFormat::Code);
}

#[test]
fn menubar_format_loads_from_the_file() {
    let d = dir("menubar-format");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\nmenubar_format = \"name\"\n").unwrap();
    let cfg = config::load(&d).unwrap();
    assert_eq!(cfg.gui.menubar_format, MenuBarFormat::Name);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn unknown_menubar_format_is_an_error() {
    let d = dir("menubar-format-bad");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), "[gui]\nmenubar_format = \"letters\"\n").unwrap();
    assert!(config::load(&d).is_err());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn save_then_load() {
    let d = dir("roundtrip");
    let mut cfg = Config::default();
    cfg.gui.theme = ThemeChoice::Dark;
    cfg.gui.quick_add_shortcut = Some("cmd-shift-k".into());
    cfg.gui.columns.insert("api".into(), vec![Status::Todo, Status::Doing]);
    cfg.gui.window_x = Some(10.0);
    cfg.gui.window_y = Some(20.0);
    cfg.gui.window_width = Some(1200.0);
    cfg.gui.window_height = Some(800.0);
    cfg.gui.floating_x = Some(30.0);
    cfg.gui.floating_y = Some(40.0);
    cfg.gui.last_view = Some("project:api".into());
    cfg.gui.menubar_format = MenuBarFormat::Name;
    cfg.gui.code_font_size = 16.0;
    config::save(&d, &cfg).unwrap();
    let text = std::fs::read_to_string(config::path(&d)).unwrap();
    assert!(
        text.contains("[gui]")
            && text.contains("theme = \"dark\"")
            && text.contains("waiting_statuses = [\"awaiting_human\", \"review\"]")
            && text.contains("menubar_format = \"name\"")
            && text.contains("quick_add_shortcut = \"cmd-shift-k\"")
            && text.contains("window_x = 10.0")
            && text.contains("code_font_size = 16.0")
            && text.contains("last_view = \"project:api\"")
            && text.contains("[gui.columns]")
            && text.contains("api = [\"todo\", \"doing\"]"),
        "{text}"
    );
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
fn unreadable_file_moves_to_bad() {
    let d = dir("not-utf8");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(config::path(&d), b"[gui]\ntheme = \"\xff\"\n").unwrap();
    assert!(config::load(&d).is_err());
    assert!(!config::path(&d).exists());
    assert!(d.join("config.toml.bad").exists());
    // A second bad file does not replace the first copy.
    std::fs::write(config::path(&d), "[gui]\ntheme = \"pink\"\n").unwrap();
    assert!(config::load(&d).is_err());
    let copies = std::fs::read_dir(&d)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("config.toml.bad"));
    assert_eq!(copies.count(), 2);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn theme_names() {
    assert_eq!(ThemeChoice::parse("light"), Some(ThemeChoice::Light));
    assert_eq!(ThemeChoice::parse("x"), None);
}

#[test]
fn the_user_selects_the_notifications() {
    let dir = dir("notifications");
    std::fs::create_dir_all(&dir).unwrap();
    let load = |text: &str| {
        std::fs::write(config::path(&dir), text).unwrap();
        config::read(&dir).unwrap().gui
    };
    // An old file keeps its statuses. Then the two lists are independent.
    let mut gui = load("[gui]\nwaiting_statuses = [\"todo\"]\n");
    gui.waiting_statuses.clear();
    assert!(gui.notifies_status(Status::Todo) && !gui.notifies_status(Status::Review));
    assert!(load("[gui]\nnotify_statuses = []\n").notify_statuses().is_empty());
    // All the kinds are on, also the ones that are not in the file.
    let kinds = || NotificationKind::PROGRESS.into_iter().chain(NotificationKind::PROBLEMS);
    assert!(kinds().all(|k| GuiConfig::default().notifies(k) && !k.text().0.is_empty()));

    gui.muted_notifications = vec![NotificationKind::PlanComplete];
    config::save(&dir, &Config { gui, ..Config::default() }).unwrap();
    let mut gui = config::read(&dir).unwrap().gui;
    assert!(!gui.notifies(NotificationKind::PlanComplete) && gui.notifies(NotificationKind::PlanReady));
    assert!(gui.notifies_status(Status::Todo));
    // The main switch stops all.
    gui.notifications = false;
    assert!(!kinds().any(|k| gui.notifies(k)) && !gui.notifies_status(Status::Todo));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A save keeps the link of a folder of dotfiles, and `read` does not move a file with an error.
#[cfg(unix)]
#[test]
fn a_save_keeps_a_link_and_a_read_changes_no_file() {
    let d = dir("link");
    std::fs::create_dir_all(d.join("dotfiles")).unwrap();
    let real = d.join("dotfiles/kartaro.toml");
    // The file of the link does not exist yet.
    std::os::unix::fs::symlink("dotfiles/kartaro.toml", config::path(&d)).unwrap();
    config::save(&d, &config::Config::default()).unwrap();
    assert!(config::path(&d).is_symlink() && real.exists());
    std::fs::write(&real, "").unwrap();
    config::save(&d, &config::Config::default()).unwrap();
    assert!(config::path(&d).is_symlink());
    assert!(!std::fs::read_to_string(&real).unwrap().is_empty());
    std::fs::write(&real, "[gui").unwrap();
    assert!(config::read(&d).is_err());
    assert_eq!(std::fs::read_to_string(config::path(&d)).unwrap(), "[gui");
    std::fs::remove_dir_all(&d).unwrap();
}
