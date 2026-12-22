//! Tests of the daily copies and of the restore (A-22).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use kartaro_core::{Actor, NewTask, Service, backup};

/// A temporary data folder with a database.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-backup-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn db(&self) -> PathBuf {
        self.0.join("kartaro.db")
    }

    fn open(&self) -> Service {
        Service::open(&self.db()).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add(svc: &mut Service, title: &str) {
    svc.create_task(&Actor::Human, "api", NewTask { title: title.into(), ..Default::default() }).unwrap();
}

fn titles(svc: &Service) -> Vec<String> {
    svc.list_tasks(None, "", None).unwrap().into_iter().map(|t| t.title).collect()
}

#[test]
fn daily_makes_one_copy_each_day_and_keeps_seven() {
    let home = Home::new("daily");
    let mut svc = home.open();
    svc.create_project("api", "").unwrap();
    let dir = backup::dir(&home.db());
    std::fs::create_dir_all(&dir).unwrap();
    for day in 1..=9 {
        std::fs::write(dir.join(format!("kartaro-2020-01-0{day}.db")), "old").unwrap();
    }
    std::fs::write(dir.join("before-restore-20200101-000000.db"), "old").unwrap();

    let made = backup::daily(&home.db()).unwrap().unwrap();
    assert!(made.exists());
    assert_eq!(backup::daily(&home.db()).unwrap(), None);

    let names = backup::list(&home.db()).unwrap();
    assert_eq!(names.len(), backup::KEEP + 1);
    assert_eq!(names[0], "kartaro-2020-01-04");
    // The copy from before a restore stays.
    assert_eq!(names[backup::KEEP], "before-restore-20200101-000000");
}

#[test]
fn a_failed_copy_removes_no_old_copy() {
    let home = Home::new("failed");
    let dir = backup::dir(&home.db());
    std::fs::create_dir_all(&dir).unwrap();
    for day in 1..=9 {
        std::fs::write(dir.join(format!("kartaro-2020-01-0{day}.db")), "old").unwrap();
    }
    std::fs::write(home.db(), "this is not a database, but it is long enough to look like a file").unwrap();
    assert!(backup::daily(&home.db()).is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 9);
}

#[test]
fn restore_works_with_an_open_connection() {
    let home = Home::new("restore");
    let mut svc = home.open();
    svc.create_project("api", "").unwrap();
    add(&mut svc, "before");
    backup::daily(&home.db()).unwrap();
    let name = backup::list(&home.db()).unwrap().remove(0);
    add(&mut svc, "after");
    let (cursor, version) = (svc.last_seq().unwrap(), svc.data_version().unwrap());

    let restored = backup::restore(&home.db(), &name).unwrap();
    assert!(!restored.damaged);

    // The open connection sees the change, and its event cursor is too old: it reads all again.
    assert_ne!(svc.data_version().unwrap(), version);
    assert!(svc.events_since(cursor).unwrap().is_none());
    assert_eq!(titles(&svc), ["before"]);
    add(&mut svc, "new");
    assert_eq!(titles(&svc).len(), 2);

    // The copy from before the restore brings the lost task back.
    let undo = restored.before.unwrap().file_stem().unwrap().to_str().unwrap().to_string();
    backup::restore(&home.db(), &undo).unwrap();
    let mut all = titles(&svc);
    all.sort();
    assert_eq!(all, ["after", "before"]);
    // No work file stays.
    assert!(
        std::fs::read_dir(backup::dir(&home.db())).unwrap().all(|f| f.unwrap().path().extension().unwrap() == "db")
    );
}

#[test]
fn restore_does_not_use_the_id_of_a_later_run_again() {
    let home = Home::new("run-ids");
    let mut svc = home.open();
    svc.create_project("api", "").unwrap();
    add(&mut svc, "card");
    backup::daily(&home.db()).unwrap();
    let name = backup::list(&home.db()).unwrap().remove(0);
    let insert = || {
        let conn = rusqlite::Connection::open(home.db()).unwrap();
        conn.execute(
            "INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, created_at, started_at)
             SELECT id, 'todo', 0, 'claude', 'headless', '', 'done', 0, 0 FROM tasks",
            [],
        )
        .unwrap();
        conn.last_insert_rowid()
    };
    let last = insert();
    backup::restore(&home.db(), &name).unwrap();
    assert_eq!(insert(), last + 1);
}

#[test]
fn restore_replaces_a_damaged_or_missing_database() {
    let home = Home::new("damaged");
    let mut svc = home.open();
    svc.create_project("api", "").unwrap();
    add(&mut svc, "kept");
    backup::daily(&home.db()).unwrap();
    drop(svc);
    let name = backup::list(&home.db()).unwrap().remove(0);

    std::fs::write(home.db(), "x".repeat(8192)).unwrap();
    let restored = backup::restore(&home.db(), &name).unwrap();
    assert!(restored.damaged);
    assert_eq!(std::fs::read(restored.before.unwrap()).unwrap().len(), 8192);
    assert_eq!(titles(&home.open()), ["kept"]);

    std::fs::remove_file(home.db()).unwrap();
    assert_eq!(backup::restore(&home.db(), &name).unwrap().before, None);
    assert_eq!(titles(&home.open()), ["kept"]);
}

#[test]
fn restore_refuses_an_unknown_or_damaged_backup() {
    let home = Home::new("refuse");
    let mut svc = home.open();
    svc.create_project("api", "").unwrap();
    add(&mut svc, "kept");
    assert!(backup::list(&home.db()).unwrap().is_empty());
    assert!(backup::restore(&home.db(), "../kartaro").unwrap_err().to_string().contains("not found"));

    let dir = backup::dir(&home.db());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("kartaro-2020-01-01.db"), "x".repeat(8192)).unwrap();
    assert!(backup::restore(&home.db(), "kartaro-2020-01-01").is_err());
    assert_eq!(titles(&svc), ["kept"]);
}

#[test]
fn a_backup_folder_that_cannot_open_gives_an_error() {
    let home = Home::new("folder");
    home.open();
    std::fs::write(backup::dir(&home.db()), "a file, not a folder").unwrap();
    assert!(backup::list(&home.db()).unwrap_err().to_string().starts_with("cannot read "));
    assert!(backup::daily(&home.db()).unwrap_err().to_string().starts_with("cannot create "));
}
