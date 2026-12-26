//! The process that sends the alerts, with a command that writes to a file.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use kartaro_core::config::{self, Config};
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
