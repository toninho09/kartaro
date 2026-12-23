//! The service log of a process (A-29). The log is one for each process, so this file has one test.

use kartaro_core::journal::{self, Level, OrLog};
use kartaro_core::{Actor, NewTask, Service, Status, TaskUpdate};

#[test]
fn the_log_has_the_writes_the_errors_and_the_panics() {
    let home = std::env::temp_dir().join(format!("kartaro-journal-process-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let mut s = Service::open(&home.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    assert!(!journal::path(&home).exists(), "no log before `init`");

    journal::init(&home, "cli", Level::Debug);
    let ops = |level| -> Vec<String> {
        let lines = journal::read_last(&home, level, "", 100).unwrap();
        lines.into_iter().rev().map(|e| format!("{} {} {}", e.op, e.reference, e.text).trim().to_string()).collect()
    };
    let new = NewTask { title: "Secret title".into(), description: "Secret text".into(), ..Default::default() };
    s.create_task(&Actor::Human, "api", new).unwrap();
    let moved = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", moved).unwrap();
    assert_eq!(ops(Level::Debug), ["task.created api#1", "task.moved api#1 doing"]);

    // A write that fails has no line.
    let bad = TaskUpdate { waits_on: Some(vec!["api#9".into()]), ..Default::default() };
    assert!(s.update_task(&Actor::Human, "api#1", bad).is_err());
    assert_eq!(ops(Level::Debug).len(), 2);

    assert_eq!(s.project("none").or_log("read.project").map(|p| p.key), None);
    assert!(journal::found("read.task", s.task("api#9")).is_none());
    assert_eq!(journal::found("read.task", s.task("api#1")).unwrap().number, 1);
    journal::remove_file(&home.join("no file"));
    // A folder is not a file.
    journal::remove_file(&home);
    let warnings = ops(Level::Warn);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].starts_with("read.project") && warnings[1].starts_with("file.remove"), "{warnings:?}");

    journal::log_panics();
    assert!(std::thread::spawn(|| panic!("the test panics")).join().is_err());
    assert!(ops(Level::Error)[0].contains("the test panics"));

    journal::set_level(Level::Error);
    journal::info("op", "", "no line");
    journal::error("op", "", "last");
    assert_eq!(ops(Level::Debug).last().unwrap(), "op  last");
    assert!(!std::fs::read_to_string(journal::path(&home)).unwrap().contains("Secret"));
    let _ = std::fs::remove_dir_all(&home);
}
