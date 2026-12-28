//! The dispatcher and the wait for the changes, as an interface uses them.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use kartaro_app::worker::{NEEDS_APP, Worker, watch_database};
use kartaro_core::config::{Config, RunMode};
use kartaro_core::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-worker-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn add(s: &mut Service, title: &str) -> Task {
    s.create_task(&Actor::Human, "api", NewTask { title: title.into(), ..Default::default() }).unwrap()
}

#[test]
fn a_step_tells_why_the_cards_wait() {
    let dir = temp("step");
    let db = dir.join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    // The WIP limit holds the queue, so the test starts no agent.
    s.set_wip_limit(&Actor::Human, "api", 1).unwrap();
    let busy = add(&mut s, "Login");
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    s.update_task(&Actor::Human, &busy.reference, up).unwrap();
    let (one, two) = (add(&mut s, "Tokens").id, add(&mut s, "Page").id);

    let mut worker = Worker::new(&db, dir.clone(), "/nowhere/kartaro".into(), true).unwrap();
    let config = Config::default();
    let step = worker.step(&config).unwrap().unwrap();
    assert!(step.errors.is_empty() && step.started.is_empty() && step.close.is_empty(), "{:?}", step.errors);
    assert_eq!(step.flow.queue, [one, two]);
    assert_eq!(step.flow.waiting[&one], "WIP limit (1/1)");
    assert!(step.flow.quiet.is_empty() && step.flow.conflicts.is_empty());

    // The same database: nothing to do. A write makes a new step.
    while worker.step(&config).unwrap().is_some() {}
    s.update_task(&Actor::Human, "api#3", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    assert_eq!(worker.step(&config).unwrap().unwrap().flow.queue, [one]);
    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The browser has no terminals, so the page tells why the card does not start.
#[test]
fn a_card_that_needs_a_terminal_waits_for_the_app() {
    let dir = temp("terminal");
    let db = dir.join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Kartaro), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let card = add(&mut s, "Tokens").id;

    let mut worker = Worker::new(&db, dir.clone(), "/nowhere/kartaro".into(), false).unwrap();
    let step = worker.step(&Config::default()).unwrap().unwrap();
    assert!(step.errors.is_empty() && step.started.is_empty(), "{:?}", step.errors);
    assert_eq!((step.flow.waiting[&card].as_str(), step.flow.queue), (NEEDS_APP, vec![card]));
    assert!(s.task_detail("api#1").unwrap().runs.is_empty());
    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_error_of_one_project_does_not_stop_the_others() {
    let dir = temp("error");
    let db = dir.join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    s.create_project("bad", "Bad").unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    s.set_wip_limit(&Actor::Human, "api", 1).unwrap();
    let busy = add(&mut s, "Login");
    let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    s.update_task(&Actor::Human, &busy.reference, up).unwrap();
    let card = add(&mut s, "Tokens").id;
    let conn = kartaro_core::db::open(&db).unwrap();
    conn.execute("UPDATE projects SET workflow = 'bad' WHERE key = 'bad'", []).unwrap();

    let mut worker = Worker::new(&db, dir.clone(), "/nowhere/kartaro".into(), true).unwrap();
    // After an error, each step tries again, also with no change of the database.
    for _ in 0..2 {
        let step = worker.step(&Config::default()).unwrap().expect("a new try");
        assert!(step.errors.iter().any(|e| e.starts_with("bad: ")), "{:?}", step.errors);
        assert_eq!(step.flow.queue, [card]);
    }
    drop(worker);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_watch_tells_about_a_write_until_the_interface_stops() {
    let dir = temp("watch");
    let db = dir.join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut calls = 0;
    watch_database(db, move || {
        calls += 1;
        let _ = tx.send(());
        calls < 2
    });
    let soon = Duration::from_secs(4);
    rx.recv_timeout(soon).expect("the first call comes at the start");
    s.create_project("api", "API").unwrap();
    rx.recv_timeout(soon).expect("a write");
    assert!(rx.recv_timeout(soon).is_err_and(|e| e == mpsc::RecvTimeoutError::Disconnected), "the thread ended");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_database_is_an_error() {
    let dir = temp("bad");
    std::fs::write(dir.join("kartaro.db"), "not a database, but some text that is long enough").unwrap();
    assert!(Worker::new(&dir.join("kartaro.db"), dir.clone(), "kartaro".into(), true).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
