use super::*;
use std::time::Duration;

use crate::PlanItem;
use crate::config::{AlertWhen, AlertsConfig};
use crate::secrets::Secret;

fn agent() -> Actor {
    Actor::Agent("claude-code".into())
}

fn with(alerts: AlertsConfig) -> AlertSettings {
    AlertSettings { config: Config { alerts, ..Default::default() }, ..Default::default() }
}

fn command() -> AlertsConfig {
    AlertsConfig { command: "true".into(), ..Default::default() }
}

fn on() -> AlertSettings {
    with(command())
}

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s
}

fn claim(s: &mut Service, title: &str) -> String {
    let new = NewTask { title: title.into(), ..Default::default() };
    let task = s.create_task(&Actor::Human, "api", new).unwrap();
    s.next_task("claude-code", task.project_id, "").unwrap().unwrap().reference
}

fn ask(s: &mut Service, reference: &str) {
    let question = Question { header: "Auth".into(), question: "Which one?".into(), ..Default::default() };
    s.ask_human("claude-code", reference, &[question]).unwrap();
}

fn to_review(s: &mut Service, reference: &str) {
    let update = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    s.update_task(&agent(), reference, update).unwrap();
}

fn collect(s: &mut Service, config: &AlertSettings) -> Vec<QueuedAlert> {
    s.collect_alerts(config).unwrap();
    s.pending_alerts().unwrap()
}

fn kinds(alerts: &[QueuedAlert]) -> Vec<AlertKind> {
    alerts.iter().map(|a| a.alert.kind).collect()
}

fn run(s: &Service, reference: &str, state: RunState, resume_at: Option<i64>) -> i64 {
    let task = find_task(&s.conn, reference).unwrap();
    s.conn
        .execute(
            "INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, reason, created_at, started_at, \
             ended_at, resume_at) VALUES (?1, 'work', 0, 'claude', 'headless', '', ?2, 'boom', 1, 1, 2, ?3)",
            params![task.id, state.as_str(), resume_at],
        )
        .unwrap();
    s.conn.last_insert_rowid()
}

fn automatic(s: &mut Service) {
    let mut wf = s.workflow("api").unwrap();
    wf.auto_approve = true;
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
}

fn count(s: &Service) -> i64 {
    s.conn.query_row("SELECT COUNT(*) FROM alerts", [], |r| r.get(0)).unwrap()
}

#[test]
fn a_question_and_a_review_of_an_agent_send_one_alert_each() {
    let mut s = setup();
    let card = claim(&mut s, "Login");
    assert!(collect(&mut s, &on()).is_empty());
    ask(&mut s, &card);
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::Question]);
    let alert = &alerts[0].alert;
    assert_eq!(
        (alert.title.as_str(), alert.body.as_str(), alert.card.as_deref()),
        ("api#1 asks you", "Auth: Which one?", Some("api#1"))
    );
    assert!(s.alert_is_current(&alerts[0]).unwrap());
    assert_eq!(collect(&mut s, &on()).len(), 1);

    s.answer(&card, &[Answer { other: Some("a".into()), ..Default::default() }]).unwrap();
    assert!(!s.alert_is_current(&alerts[0]).unwrap());
    to_review(&mut s, &card);
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::Question, AlertKind::Review]);
    assert_eq!((alerts[1].alert.title.as_str(), alerts[1].alert.body.as_str()), ("api#1 is ready for review", "Login"));
    assert!(s.alert_is_current(&alerts[1]).unwrap());
}

#[test]
fn a_human_move_and_an_automatic_review_send_nothing() {
    let mut s = setup();
    let first = claim(&mut s, "a");
    collect(&mut s, &on());
    let update = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    s.update_task(&Actor::Human, &first, update).unwrap();
    assert!(collect(&mut s, &on()).is_empty());

    automatic(&mut s);
    let second = claim(&mut s, "b");
    to_review(&mut s, &second);
    assert!(collect(&mut s, &on()).is_empty());
}

/// A card in review with a code round whose check has the state `state`.
fn checking(s: &mut Service, title: &str, state: &str) -> String {
    let card = claim(s, title);
    to_review(s, &card);
    s.conn
        .execute(
            "INSERT INTO code_rounds (task_id, round, author_kind, author, branch, base, files, added, removed, patch, \
             created_at, check_state, check_note) \
             SELECT id, 1, 'agent', 'a', 'b', 'main', 1, 1, 0, '', 1, ?2, 'no sandbox' FROM tasks WHERE number = ?1",
            params![find_task(&s.conn, &card).unwrap().number, state],
        )
        .unwrap();
    card
}

#[test]
fn the_review_alert_waits_for_the_check() {
    let mut s = setup();
    collect(&mut s, &on());
    let card = checking(&mut s, "Login", "pending");
    assert!(collect(&mut s, &on()).is_empty());
    let check = s.pending_checks("api").unwrap().remove(0);
    assert_eq!(check.reference, card);
    let outcome = crate::check::CheckOutcome {
        name: "check",
        passed: true,
        exit: Some(0),
        timed_out: false,
        timed_out_again: false,
        secs: 3,
        tail: String::new(),
        commands: Vec::new(),
    };
    let kartaro = Actor::Agent("kartaro".into());
    assert!(s.finish_check(&kartaro, &check, Ok(outcome.clone())).unwrap());
    assert_eq!(kinds(&collect(&mut s, &on())), [AlertKind::Review]);
    // The result of an old check changes nothing.
    assert!(!s.finish_check(&kartaro, &check, Ok(outcome)).unwrap());

    // A check that cannot run needs the human, in a project with no automatic approval too.
    checking(&mut s, "Other", "error");
    assert_eq!(kinds(&collect(&mut s, &on())), [AlertKind::Review, AlertKind::CardStopped]);
}

#[test]
fn the_first_collect_and_a_turn_on_send_nothing_old() {
    let mut s = setup();
    let card = claim(&mut s, "a");
    ask(&mut s, &card);
    run(&s, &card, RunState::Failed, None);
    assert!(collect(&mut s, &on()).is_empty());

    // Off: nothing stays. Then on again.
    assert!(collect(&mut s, &AlertSettings::default()).is_empty());
    assert_eq!(count(&s), 0);
    let other = claim(&mut s, "b");
    to_review(&mut s, &other);
    run(&s, &other, RunState::Failed, None);
    assert!(collect(&mut s, &AlertSettings::default()).is_empty());
    assert!(collect(&mut s, &on()).is_empty());
}

#[test]
fn a_muted_event_stays_silent_when_it_is_on_again() {
    let mut s = setup();
    let card = claim(&mut s, "a");
    let muted = with(AlertsConfig { muted: AlertKind::ALL.to_vec(), ..command() });
    collect(&mut s, &muted);
    run(&s, &card, RunState::Failed, None);
    to_review(&mut s, &card);
    assert!(collect(&mut s, &muted).is_empty());
    assert!(collect(&mut s, &on()).is_empty());
}

#[test]
fn a_failed_run_sends_again_only_after_a_new_end() {
    let mut s = setup();
    let card = claim(&mut s, "a");
    collect(&mut s, &on());
    let id = run(&s, &card, RunState::Failed, None);
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::AgentFailed]);
    assert_eq!((alerts[0].alert.title.as_str(), alerts[0].alert.body.as_str()), ("claude failed on api#1", "boom"));
    assert!(s.alert_is_current(&alerts[0]).unwrap());
    s.conn.execute("UPDATE runs SET state = 'running' WHERE id = ?1", [id]).unwrap();
    assert!(!s.alert_is_current(&alerts[0]).unwrap());
    s.conn.execute("UPDATE runs SET state = 'failed', ended_at = 9 WHERE id = ?1", [id]).unwrap();
    assert_eq!(collect(&mut s, &on()).len(), 2);
}

#[test]
fn a_card_that_stops_again_sends_again() {
    let mut s = setup();
    automatic(&mut s);
    let card = claim(&mut s, "a");
    collect(&mut s, &on());
    let id = run(&s, &card, RunState::Failed, None);
    let alerts = collect(&mut s, &on());
    let stopped = alerts.iter().find(|a| a.alert.kind == AlertKind::CardStopped).unwrap().clone();
    assert_eq!((stopped.alert.title.as_str(), stopped.alert.body.as_str()), ("api#1 stopped", "a: boom"));
    assert!(s.alert_is_current(&stopped).unwrap());

    s.conn.execute("UPDATE runs SET state = 'done' WHERE id = ?1", [id]).unwrap();
    assert!(!s.alert_is_current(&stopped).unwrap());
    assert!(!kinds(&collect(&mut s, &on())).contains(&AlertKind::CardStopped));
    s.conn.execute("UPDATE runs SET state = 'failed' WHERE id = ?1", [id]).unwrap();
    assert!(kinds(&collect(&mut s, &on())).contains(&AlertKind::CardStopped));
}

#[test]
fn a_spent_budget_and_a_usage_limit_send_one_alert() {
    let mut s = setup();
    let first = claim(&mut s, "a");
    let second = claim(&mut s, "b");
    collect(&mut s, &on());
    let mut wf = s.workflow("api").unwrap();
    wf.day_tokens = 1;
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s.conn
        .execute(
            "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at, input) \
             VALUES (1, 'task', 'claude', '', '', ?1, ?1, 10)",
            [now()],
        )
        .unwrap();
    let until = now() + 3600;
    run(&s, &first, RunState::Queued, Some(until));
    run(&s, &second, RunState::Queued, Some(until));
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::DayBudget, AlertKind::UsageLimit]);
    assert_eq!(alerts[0].alert.title, "api reached its budget of today");
    assert!(alerts.iter().all(|a| s.alert_is_current(a).unwrap()));
    assert_eq!(collect(&mut s, &on()).len(), 2);
}

#[test]
fn a_failed_merge_sends_an_alert() {
    let mut s = setup();
    let card = claim(&mut s, "a");
    to_review(&mut s, &card);
    collect(&mut s, &on());
    let task = find_task(&s.conn, &card).unwrap();
    let tx = s.write().unwrap();
    record(&tx, "merge.failed", task.project_id, Some(task.id)).unwrap();
    record(&tx, "plan.merge_failed", task.project_id, None).unwrap();
    tx.commit().unwrap();
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::MergeFailed, AlertKind::MergeFailed]);
    assert_eq!(alerts[0].alert.title, "api#1 did not merge");
    assert!(s.alert_is_current(&alerts[0]).unwrap());
    // No plan of the project has a reason.
    assert!(!s.alert_is_current(&alerts[1]).unwrap());
}

#[test]
fn an_old_finished_alert_goes_away_and_its_state_stays_silent() {
    let mut s = setup();
    let card = claim(&mut s, "a");
    collect(&mut s, &on());
    to_review(&mut s, &card);
    run(&s, &card, RunState::Failed, None);
    collect(&mut s, &on());
    s.conn.execute("UPDATE alert_deliveries SET state = 'sent'", []).unwrap();
    s.conn.execute("UPDATE alerts SET created_at = 0", []).unwrap();
    assert!(collect(&mut s, &on()).is_empty());
    // The run is still failed, so its row stays. The row of the event goes.
    assert_eq!(count(&s), 1);
}

#[test]
fn two_connections_collect_one_alert() {
    let dir = std::env::temp_dir().join(format!("kartaro-alerts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("kartaro.db");
    let mut first = Service::open(&path).unwrap();
    first.create_project("api", "API").unwrap();
    let card = claim(&mut first, "a");
    collect(&mut first, &on());
    let mut second = Service::open(&path).unwrap();
    to_review(&mut first, &card);
    std::thread::scope(|scope| {
        scope.spawn(|| first.collect_alerts(&on()).unwrap());
        scope.spawn(|| second.collect_alerts(&on()).unwrap());
    });
    assert_eq!(second.pending_alerts().unwrap().len(), 1);
    // A collect with no news writes nothing.
    let version = first.data_version().unwrap();
    second.collect_alerts(&on()).unwrap();
    assert_eq!(first.data_version().unwrap(), version);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_draft_and_each_failure_of_a_plan_sends_an_alert() {
    let mut s = setup();
    collect(&mut s, &on());
    let plan = s.start_plan(&Actor::Human, "api", "Add a login", AgentChoice::of("claude")).unwrap().id;
    let item = PlanItem { title: "a".into(), ..Default::default() };
    s.propose_plan(&agent(), plan, None, std::slice::from_ref(&item)).unwrap();
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::PlanReady]);
    assert_eq!(
        (alerts[0].alert.title.as_str(), alerts[0].alert.body.as_str()),
        ("The plan for api is ready", "1 cards to review")
    );
    assert!(s.alert_is_current(&alerts[0]).unwrap());

    s.propose_plan(&agent(), plan, None, &[item]).unwrap();
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::PlanReady, AlertKind::PlanReady]);
    assert!(!s.alert_is_current(&alerts[0]).unwrap());
    assert!(s.alert_is_current(&alerts[1]).unwrap());
    s.discard_plan(&Actor::Human, plan).unwrap();
    assert!(!s.alert_is_current(&alerts[1]).unwrap());

    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap().id;
    s.fail_plan(plan, "no credits").unwrap();
    let failed = collect(&mut s, &on()).pop().unwrap();
    assert_eq!(
        (failed.alert.title.as_str(), failed.alert.body.as_str()),
        ("The planning for api failed", "no credits")
    );
    assert!(s.alert_is_current(&failed).unwrap());
    s.retry_plan(&Actor::Human, plan).unwrap();
    assert!(!s.alert_is_current(&failed).unwrap());
    assert!(!kinds(&collect(&mut s, &on())).contains(&AlertKind::PlanFailed));
    s.fail_plan(plan, "no credits").unwrap();
    assert!(kinds(&collect(&mut s, &on())).contains(&AlertKind::PlanFailed));
}

#[test]
fn a_failed_schedule_sends_one_alert() {
    let mut s = setup();
    s.conn
        .execute_batch(
            "INSERT INTO schedules (project_id, name, action, timing, catch_up, overlap, created_at, updated_at) \
             VALUES (1, 'Nightly', '{}', '{}', 0, 0, 1, 1)",
        )
        .unwrap();
    let fail = |s: &Service| {
        s.conn
            .execute_batch(
                "INSERT INTO schedule_runs (schedule_id, due_at, state, reason, agent, model, effort, profile, prompt, \
                 created_at) VALUES (1, 1, 'failed', 'boom', 'claude', '', '', '', '', 1)",
            )
            .unwrap();
    };
    fail(&s);
    // The first collect sends nothing old.
    assert!(collect(&mut s, &on()).is_empty());
    fail(&s);
    // An event wakes no one here, so the state alone gives the alert.
    let alerts = collect(&mut s, &on());
    assert_eq!(kinds(&alerts), [AlertKind::ScheduleFailed]);
    assert_eq!(
        (alerts[0].alert.title.as_str(), alerts[0].alert.body.as_str()),
        ("The schedule Nightly failed", "boom")
    );
    assert!(s.alert_is_current(&alerts[0]).unwrap());
    s.conn.execute("DELETE FROM schedule_runs", []).unwrap();
    assert!(!s.alert_is_current(&alerts[0]).unwrap());
    assert_eq!(collect(&mut s, &on()).len(), 1);
}

fn due(s: &mut Service, config: &AlertSettings, board_open: bool) -> Option<QueuedAlert> {
    s.claim_alert(config, board_open, &[]).unwrap()
}

/// A queue with one question.
fn one_question(s: &mut Service) {
    collect(s, &on());
    claim(s, "a");
    ask(s, "api#1");
    collect(s, &on());
}

fn state(s: &Service) -> String {
    s.conn.query_row("SELECT state FROM alert_deliveries", [], |r| r.get(0)).unwrap()
}

/// The claim and the retry end.
fn pass_time(s: &Service) {
    s.conn.execute("UPDATE alert_deliveries SET next_try_at = 0", []).unwrap();
}

#[test]
fn when_says_the_time_of_the_send() {
    for (when, board_open, sends) in
        [(AlertWhen::Always, true, true), (AlertWhen::BoardClosed, false, true), (AlertWhen::BoardClosed, true, false)]
    {
        let mut s = setup();
        one_question(&mut s);
        let config = with(AlertsConfig { when, ..command() });
        assert_eq!(due(&mut s, &config, board_open).is_some(), sends, "{when:?} {board_open}");
        assert_eq!(state(&s), if sends { "pending" } else { "dropped" });
    }
    let mut s = setup();
    one_question(&mut s);
    let config = with(AlertsConfig { when: AlertWhen::Unanswered, ..command() });
    assert_eq!(due(&mut s, &config, true), None);
    assert!(s.next_alert_at(&config).unwrap().unwrap() >= now() + 299);
    s.conn.execute("UPDATE alerts SET created_at = created_at - 300", []).unwrap();
    assert!(due(&mut s, &config, true).is_some());
}

#[test]
fn an_answer_or_an_event_that_is_off_drops_the_alert() {
    let mut s = setup();
    one_question(&mut s);
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    assert_eq!(due(&mut s, &on(), false), None);
    assert_eq!(state(&s), "dropped");

    // Off with an alert that still waits for its time.
    let mut s = setup();
    one_question(&mut s);
    let config = with(AlertsConfig { when: AlertWhen::Unanswered, muted: vec![AlertKind::Question], ..command() });
    assert_eq!(s.next_alert_at(&config).unwrap(), Some(0));
    assert_eq!(due(&mut s, &config, false), None);
    assert_eq!(state(&s), "dropped");
}

#[test]
fn a_claim_keeps_other_processes_out_until_it_ends() {
    let mut s = setup();
    one_question(&mut s);
    let first = due(&mut s, &on(), false).unwrap();
    assert_eq!(due(&mut s, &on(), false), None);
    // The process died.
    pass_time(&s);
    assert_eq!(due(&mut s, &on(), false).unwrap().id, first.id);
    assert!(!s.finish_alert(first.id, &SendResult::Sent).unwrap());
    pass_time(&s);
    assert_eq!((due(&mut s, &on(), false), state(&s).as_str()), (None, "sent"));
}

#[test]
fn an_alert_fails_after_three_attempts() {
    let mut s = setup();
    one_question(&mut s);
    for attempt in 1..=3 {
        let id = due(&mut s, &on(), false).unwrap().id;
        assert_eq!(s.finish_alert(id, &retry(None)).unwrap(), attempt == 3);
        if attempt < 3 {
            assert!(s.next_alert_at(&on()).unwrap().unwrap() >= now() + 59);
            assert_eq!(due(&mut s, &on(), false), None);
            pass_time(&s);
        }
    }
    assert_eq!((state(&s).as_str(), s.next_alert_at(&on()).unwrap()), ("failed", None));
}

fn retry(wait: Option<u64>) -> SendResult {
    SendResult::Retry { error: "exit code 7".into(), wait: wait.map(Duration::from_secs) }
}

/// The command and ntfy, both ready.
fn two() -> AlertSettings {
    let mut settings = on();
    settings.config.integrations.ntfy.enabled = true;
    settings.secrets.put(Secret::NtfyTopic, "topic");
    settings
}

fn destinations(alerts: &[QueuedAlert]) -> Vec<Destination> {
    alerts.iter().map(|a| a.destination).collect()
}

#[test]
fn a_failure_of_one_destination_does_not_send_to_the_other_again() {
    let mut s = setup();
    collect(&mut s, &two());
    claim(&mut s, "a");
    ask(&mut s, "api#1");
    assert_eq!(destinations(&collect(&mut s, &two())), [Destination::Command, Destination::Ntfy]);
    let command = due(&mut s, &two(), false).unwrap();
    let ntfy = s.claim_alert(&two(), false, &[Destination::Command]).unwrap().unwrap();
    assert_eq!((command.destination, ntfy.destination), (Destination::Command, Destination::Ntfy));
    assert!(!s.finish_alert(command.id, &SendResult::Sent).unwrap());
    assert!(!s.finish_alert(ntfy.id, &retry(Some(600))).unwrap());
    assert!(s.next_alert_at(&two()).unwrap().unwrap() >= now() + 599);
    assert_eq!(destinations(&s.pending_alerts().unwrap()), [Destination::Ntfy]);
    pass_time(&s);
    assert_eq!(due(&mut s, &two(), false).unwrap().destination, Destination::Ntfy);
    let error = "é".repeat(300);
    assert!(s.finish_alert(ntfy.id, &SendResult::Failed { error }).unwrap());
    assert!(s.pending_alerts().unwrap().is_empty());

    let last = s.last_deliveries().unwrap();
    let results: Vec<_> = last.iter().map(|l| (l.destination, l.error.as_ref().map(|e| e.chars().count()))).collect();
    assert_eq!(results, [(Destination::Command, None), (Destination::Ntfy, Some(200))]);
    assert!(last.iter().all(|l| l.at >= now() - 5));
}

#[test]
fn each_destination_gets_its_own_events() {
    let mut s = setup();
    let mut settings = two();
    settings.config.integrations.ntfy.muted = vec![AlertKind::Question];
    settings.config.alerts.muted = vec![AlertKind::Review];
    collect(&mut s, &settings);
    let card = claim(&mut s, "a");
    ask(&mut s, &card);
    assert_eq!(destinations(&collect(&mut s, &settings)), [Destination::Command]);
    s.answer(&card, &[Answer { other: Some("a".into()), ..Default::default() }]).unwrap();
    to_review(&mut s, &card);
    assert_eq!(destinations(&collect(&mut s, &settings)), [Destination::Command, Destination::Ntfy]);
    assert_eq!(s.pending_alerts().unwrap()[1].alert.kind, AlertKind::Review);
}

#[test]
fn a_destination_turned_on_later_gets_only_new_events_and_one_off_drops_its_own() {
    let mut s = setup();
    collect(&mut s, &on());
    let card = claim(&mut s, "a");
    ask(&mut s, &card);
    collect(&mut s, &on());
    // Ntfy is on now. The question is old for it.
    assert_eq!(destinations(&collect(&mut s, &two())), [Destination::Command]);
    s.answer(&card, &[Answer { other: Some("a".into()), ..Default::default() }]).unwrap();
    to_review(&mut s, &card);
    let alerts = collect(&mut s, &two());
    assert_eq!(destinations(&alerts), [Destination::Command, Destination::Command, Destination::Ntfy]);

    // Off again: its delivery goes away, and it does not come back.
    assert_eq!(s.next_alert_at(&on()).unwrap(), Some(0));
    while due(&mut s, &on(), false).is_some() {}
    assert_eq!(destinations(&s.pending_alerts().unwrap()), [Destination::Command]);
    assert_eq!(destinations(&collect(&mut s, &two())), [Destination::Command]);

    // All off.
    assert!(collect(&mut s, &AlertSettings::default()).is_empty());
    assert_eq!(count(&s), 0);
}

#[test]
fn the_state_of_a_destination() {
    use DestinationState::{Error, NotConnected, Off, On};
    let mut config = Config::default();
    let none = Secrets::default();
    let failed = [LastDelivery { destination: Destination::Command, at: 1, error: Some("exit code 1".into()) }];
    let state = |config: &Config, last: &[LastDelivery]| config.destination_state(&none, Destination::Command, last);
    assert_eq!(state(&config, &failed), NotConnected);
    config.alerts.command = "true".into();
    assert_eq!((state(&config, &[]), state(&config, &failed)), (On, Error));
    config.alerts.command_off = true;
    assert_eq!(state(&config, &failed), Off);
}
