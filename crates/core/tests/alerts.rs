//! The process that sends the alerts, with a command that writes to a file.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kartaro_core::config::{self, AlertWhen, Config, Destination};
use kartaro_core::journal::{self, Level};
use kartaro_core::{Actor, AlertSettings, Question, Service, dispatch, secrets};

fn open(dir: &Path) -> Service {
    Service::open(&dir.join("kartaro.db")).unwrap()
}

fn settings(config: &Config) -> AlertSettings {
    AlertSettings { config: config.clone(), ..Default::default() }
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
    svc.collect_alerts(&settings(&config)).unwrap();
    let project = svc.project("api").unwrap().id;
    let task = kartaro_core::NewTask { title: "a".into(), ..Default::default() };
    svc.create_task(&Actor::Human, "api", task).unwrap();
    svc.next_task("claude-code", project, "").unwrap().unwrap();
    let question = Question { question: "Which one?".into(), ..Default::default() };
    svc.ask_human("claude-code", "api#1", &[question]).unwrap();
    svc.collect_alerts(&settings(&config)).unwrap();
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
fn each_plan_limit_sends_one_alert() {
    let (dir, mut svc) = board("plan-budget", r#"echo "$KARTARO_ALERT_KIND" >> out"#);
    let cfg = config::read(&dir).unwrap();
    let human = Actor::Human;
    let plan = svc.start_plan(&human, "api", "Goal", kartaro_core::AgentChoice::of("pi")).unwrap();
    svc.set_plan_budget(&human, plan.id, Some(50), Some(100)).unwrap();
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    conn.execute(
        "INSERT INTO agent_sessions (project_id, kind, plan_id, agent, session, folder, created_at, started_at, cost, input)
         VALUES (?1, 'plan', ?2, 'pi', '', '/', 1, 1, 0.5, 100)",
        (svc.project("api").unwrap().id, plan.id),
    ).unwrap();
    for _ in 0..2 {
        svc.collect_alerts(&settings(&cfg)).unwrap();
    }
    let pending = svc.pending_alerts().unwrap();
    let budgets: Vec<_> = pending.iter().filter(|a| a.alert.kind == config::AlertKind::PlanBudget).collect();
    assert_eq!(budgets.len(), 2);
    assert!(budgets.iter().any(|a| a.alert.body == "plan budget ($0.50/$0.50)"));
    assert!(budgets.iter().any(|a| a.alert.body == "plan budget (100/100 tokens)"));
    assert!(budgets.iter().all(|a| svc.alert_is_current(a).unwrap()));
    svc.set_plan_budget(&human, plan.id, Some(51), Some(100)).unwrap();
    assert!(!svc.alert_is_current(budgets.iter().find(|a| a.alert.body.contains('$')).unwrap()).unwrap());
    svc.set_plan_budget(&human, plan.id, Some(50), Some(100)).unwrap();
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    svc.collect_alerts(&settings(&cfg)).unwrap();
    assert!(svc.pending_alerts().unwrap().is_empty());
    assert_eq!(std::fs::read_to_string(dir.join("out")).unwrap().lines().filter(|l| *l == "plan_budget").count(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn plan_change_sends_one_alert_per_pending_revision() {
    use kartaro_core::{AgentChoice, PlanChangeCard, PlanChangeOp, PlanItem, Status};

    let (dir, mut svc) = board("plan-change", r#"echo "$KARTARO_ALERT_KIND $KARTARO_ALERT_BODY" >> out"#);
    let cfg = settings(&config::read(&dir).unwrap());
    let human = Actor::Human;
    let planner = Actor::agent("pi").unwrap();
    let plan = svc.start_plan(&human, "api", "Goal", AgentChoice::of("pi")).unwrap();
    let items = [PlanItem { title: "First card".into(), ..Default::default() }];
    svc.propose_plan(&planner, plan.id, None, &items).unwrap();
    svc.approve_plan(&human, plan.id, "", &items, Status::Todo, false).unwrap();
    let ops = [PlanChangeOp::Create { card: PlanChangeCard { title: "New card".into(), ..Default::default() } }];
    let send = |svc: &mut Service, reason| svc.propose_plan_change(&planner, plan.id, None, reason, &ops).unwrap();
    for reason in ["First revision", "Second revision"] {
        let change = send(&mut svc, reason);
        for _ in 0..2 {
            svc.collect_alerts(&cfg).unwrap();
        }
        let alerts = svc.pending_alerts().unwrap();
        let changes: Vec<_> = alerts.iter().filter(|a| a.alert.kind == config::AlertKind::PlanChange).collect();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].mark, change.revision);
        assert!(svc.alert_is_current(changes[0]).unwrap());
        dispatch::exec_alerts(&mut svc, &dir).unwrap();
    }
    send(&mut svc, "Replaced before send");
    svc.collect_alerts(&cfg).unwrap();
    let queued =
        svc.pending_alerts().unwrap().into_iter().find(|a| a.alert.kind == config::AlertKind::PlanChange).unwrap();
    let change = send(&mut svc, "Refused before send");
    assert!(!svc.alert_is_current(&queued).unwrap());
    svc.collect_alerts(&cfg).unwrap();
    svc.refuse_plan_change(&human, plan.id, change.revision, "No").unwrap();
    let change = send(&mut svc, "Approved before collection");
    svc.approve_plan_change(&human, plan.id, change.revision, "Yes").unwrap();
    svc.collect_alerts(&cfg).unwrap();
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    let sent = std::fs::read_to_string(dir.join("out")).unwrap();
    assert_eq!(
        sent.lines().filter(|line| line.starts_with("plan_change ")).collect::<Vec<_>>(),
        ["plan_change First revision", "plan_change Second revision"]
    );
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
        db.execute("UPDATE alert_deliveries SET next_try_at = 0", []).unwrap();
    }
    let lines = journal::read_last(&dir, Level::Error, "alert.send", 10).unwrap();
    // The log of the process is one: it also has the errors of the other tests.
    let lines: Vec<_> = lines.iter().map(|line| format!("{line:?}")).filter(|l| l.contains("to command")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert!(line.contains("question to command: exit code 7") && !line.contains("secret-token"), "{line}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Turns ntfy on with a server that is not valid, so the send fails with no request, and asks a second question.
fn add_ntfy(dir: &Path, svc: &mut Service) {
    let mut config = config::read(dir).unwrap();
    config.integrations.ntfy.enabled = true;
    // Never the default server: a test makes no request to a real service.
    config.integrations.ntfy.server = "nowhere".into();
    config::save(dir, &config).unwrap();
    secrets::set(dir, secrets::Secret::NtfyTopic, "topic").unwrap();
    let settings = AlertSettings::read(dir).unwrap();
    let project = svc.project("api").unwrap().id;
    let task = kartaro_core::NewTask { title: "b".into(), ..Default::default() };
    svc.create_task(&Actor::Human, "api", task).unwrap();
    svc.next_task("claude-code", project, "").unwrap().unwrap();
    let question = Question { question: "And now?".into(), ..Default::default() };
    svc.ask_human("claude-code", "api#2", &[question]).unwrap();
    svc.collect_alerts(&settings).unwrap();
}

#[test]
fn a_destination_that_fails_does_not_stop_the_other() {
    let (dir, mut svc) = board("two-destinations", "echo $KARTARO_ALERT_CARD >> out");
    add_ntfy(&dir, &mut svc);
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    // The first alert is from before ntfy was on.
    assert_eq!(std::fs::read_to_string(dir.join("out")).unwrap(), "api#1\napi#2\n");
    assert!(svc.pending_alerts().unwrap().is_empty());
    let last = svc.last_deliveries().unwrap();
    assert_eq!(last.len(), 2);
    assert_eq!((last[0].destination, &last[0].error), (Destination::Command, &None));
    assert_eq!(last[1].destination, Destination::Ntfy);
    assert!(last[1].error.as_deref().unwrap().contains("ntfy"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_broken_secrets_file_does_not_stop_the_command() {
    let (dir, mut svc) = board("broken", "echo x >> out");
    add_ntfy(&dir, &mut svc);
    std::fs::write(secrets::path(&dir), "broken =").unwrap();
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("out")).unwrap(), "x\nx\n");
    assert!(svc.pending_alerts().unwrap().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_token_that_is_not_valid_has_no_other_attempt() {
    let (dir, mut svc) = board("telegram-token", "");
    let mut config = config::read(&dir).unwrap();
    config.integrations.telegram.enabled = true;
    config.integrations.telegram.chat_id = "-100".into();
    config::save(&dir, &config).unwrap();
    // A token with this form makes no request.
    secrets::set(&dir, secrets::Secret::TelegramToken, "secret/token").unwrap();
    // The first collect only marks the present state as seen.
    svc.collect_alerts(&AlertSettings::read(&dir).unwrap()).unwrap();
    add_ntfy(&dir, &mut svc);
    dispatch::exec_alerts(&mut svc, &dir).unwrap();
    assert!(svc.pending_alerts().unwrap().is_empty());
    let last = svc.last_deliveries().unwrap();
    let telegram = last.iter().find(|d| d.destination == Destination::Telegram).unwrap();
    assert_eq!(telegram.error.as_deref(), Some("the Telegram token is not valid"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_slack_secret_that_is_not_valid_has_no_other_attempt() {
    use config::SlackMode;
    // These secrets make no request.
    let cases = [
        (SlackMode::Webhook, secrets::Secret::SlackWebhook, "https://example.com/secret", "not a Slack webhook"),
        (SlackMode::Bot, secrets::Secret::SlackBotToken, "secret token", "token is not valid"),
    ];
    for (mode, secret, value, expected) in cases {
        let (dir, mut svc) = board("slack-secret", "");
        let mut config = config::read(&dir).unwrap();
        config.integrations.slack.enabled = true;
        config.integrations.slack.mode = mode;
        config.integrations.slack.channel_id = "C1".into();
        config::save(&dir, &config).unwrap();
        secrets::set(&dir, secret, value).unwrap();
        // The first collect only marks the present state as seen.
        svc.collect_alerts(&AlertSettings::read(&dir).unwrap()).unwrap();
        add_ntfy(&dir, &mut svc);
        dispatch::exec_alerts(&mut svc, &dir).unwrap();
        assert!(svc.pending_alerts().unwrap().is_empty());
        let last = svc.last_deliveries().unwrap();
        let slack = last.iter().find(|d| d.destination == Destination::Slack).unwrap();
        let error = slack.error.as_deref().unwrap();
        assert!(error.contains(expected) && !error.contains("secret"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
