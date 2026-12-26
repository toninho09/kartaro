//! The process that sends the alerts, with a command that writes to a file.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kartaro_core::config::{self, AlertWhen, Config};
use kartaro_core::journal::{self, Level};
use kartaro_core::{Actor, Question, Service, dispatch};

fn open(dir: &Path) -> Service {
    Service::open(&dir.join("kartaro.db")).unwrap()
}

/// A data folder with `command` and one question in the queue.
fn board(name: &str, command: &str) -> (PathBuf, Service) {
    let dir = std::env::temp_dir().join(format!("kartaro-alerts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = Config::default();
    config.alerts.command = command.into();
    config::save(&dir, &config).unwrap();
    let mut svc = open(&dir);
    svc.create_project("api", "API").unwrap();
    svc.collect_alerts(&config.alerts).unwrap();
    let project = svc.project("api").unwrap().id;
    let task = kartaro_core::NewTask { title: "a".into(), ..Default::default() };
    svc.create_task(&Actor::Human, "api", task).unwrap();
    svc.next_task("claude-code", project, "").unwrap().unwrap();
    let question = Question { question: "Which one?".into(), ..Default::default() };
    svc.ask_human("claude-code", "api#1", &[question]).unwrap();
    svc.collect_alerts(&config.alerts).unwrap();
    (dir, svc)
}

#[test]
fn two_processes_send_an_alert_one_time() {
    let (dir, mut svc) = board("two", r#"echo "$KARTARO_ALERT_KIND $KARTARO_ALERT_CARD" >> out; sleep 0.3"#);
    let processes: Vec<_> = (0..2)
        .map(|_| {
            let dir = dir.clone();
            std::thread::spawn(move || dispatch::exec_alerts(&mut open(&dir), &dir).unwrap())
        })
        .collect();
    processes.into_iter().for_each(|p| p.join().unwrap());
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("out")).unwrap(), "question api#1\n");
    assert!(svc.pending_alerts().unwrap().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_command_that_fails_keeps_the_alert_for_another_attempt() {
    let (dir, mut svc) = board("fail", "echo x >> out; exit 7");
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    let pending = svc.pending_alerts().unwrap();
    assert_eq!((pending.len(), pending[0].attempts), (1, 1));
    assert_eq!(std::fs::read_to_string(dir.join("out")).unwrap(), "x\n");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Changes `[alerts]` in the file of the data folder.
fn set_when(dir: &Path, when: AlertWhen, delay_minutes: u32) {
    let mut config = config::read(dir).unwrap();
    config.alerts.when = when;
    config.alerts.delay_minutes = delay_minutes;
    config::save(dir, &config).unwrap();
}

#[test]
fn a_step_starts_the_process_for_an_alert_that_is_due() {
    let (dir, mut svc) = board("tick", "true");
    let exe = dir.join("fake-kartaro");
    std::fs::write(&exe, "#!/bin/sh\necho \"$@\" > \"$KARTARO_HOME/started\"\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut dispatcher = dispatch::Dispatcher::new(dir.clone(), exe, false, None);
    let end = Instant::now() + Duration::from_secs(10);
    // A process that another test starts can keep the new script busy for a moment.
    while std::fs::read_to_string(dir.join("started")).unwrap_or_default() != "alert-exec\n" {
        assert!(Instant::now() < end, "alert-exec did not start");
        dispatcher.tick(&mut svc, &Config::default());
        std::thread::sleep(Duration::from_millis(50));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_pause_ends_at_the_time_of_the_next_alert() {
    let (dir, svc) = board("pause", "true");
    let dispatcher = dispatch::Dispatcher::new(dir.clone(), "true".into(), false, None);
    let due_now = dispatcher.pause(&svc).unwrap();
    assert!(due_now <= Duration::from_secs(5), "{due_now:?}");
    set_when(&dir, AlertWhen::Unanswered, 1);
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    db.execute("UPDATE alerts SET created_at = created_at - 30", []).unwrap();
    let pause = dispatcher.pause(&svc).unwrap().as_secs();
    assert!((20..=30).contains(&pause), "{pause}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_open_board_drops_the_alert_of_board_closed() {
    for open_board in [true, false] {
        let (dir, mut svc) = board(if open_board { "open" } else { "closed" }, "echo x >> out");
        set_when(&dir, AlertWhen::BoardClosed, 5);
        let listener = open_board.then(|| UnixListener::bind(dir.join("gui.sock")).unwrap());
        dispatch::exec_alerts(&mut svc, &dir).unwrap();
        assert_eq!(dir.join("out").exists(), !open_board);
        assert!(svc.pending_alerts().unwrap().is_empty());
        drop(listener);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn the_last_failure_goes_to_the_service_log_without_the_command() {
    let (dir, mut svc) = board("log", "echo secret-token; exit 7");
    journal::init(&dir, "cli", Level::Error);
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    for _ in 0..3 {
        dispatch::exec_alerts(&mut svc, &dir).unwrap();
        db.execute("UPDATE alerts SET next_try_at = 0", []).unwrap();
    }
    let lines = journal::read_last(&dir, Level::Error, "alert.send", 10).unwrap();
    assert_eq!(lines.len(), 1);
    let line = format!("{:?}", lines[0]);
    assert!(line.contains("question: exit code 7") && !line.contains("secret-token"), "{line}");
    std::fs::remove_dir_all(&dir).unwrap();
}
