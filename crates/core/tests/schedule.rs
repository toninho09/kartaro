//! The rules of the schedules (P-47).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::config::RunMode;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kartaro_core::dispatch::{self, Dispatcher};
use kartaro_core::schedule::local_zone;
use kartaro_core::*;

const HUMAN: Actor = Actor::Human;
const HOUR: i64 = 3600;

fn card() -> ScheduleAction {
    ScheduleAction::Card(CardTemplate { title: "Update".into(), tags: vec!["deps".into()], ..Default::default() })
}

fn prompt() -> ScheduleAction {
    ScheduleAction::Agent { choice: AgentChoice::of("claude"), prompt: "Look at the logs".into(), mode: None }
}

/// Each hour, with no late start and no overlap.
fn hourly(action: ScheduleAction) -> ScheduleDraft {
    ScheduleDraft {
        name: "Hourly".into(),
        action,
        timing: Timing::Every { hours: 1, start: 0 },
        catch_up: false,
        overlap: false,
    }
}

fn prepare(s: &mut Service) {
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
}

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    prepare(&mut s);
    s
}

fn save(s: &mut Service, draft: ScheduleDraft) -> Schedule {
    s.save_schedule(&HUMAN, "api", None, draft, &local_zone()).unwrap()
}

fn get(s: &Service, id: i64) -> Schedule {
    s.schedules("api").unwrap().into_iter().find(|x| x.id == id).unwrap()
}

/// Starts the schedules `late` seconds after the next time of `id`.
fn fire(s: &mut Service, id: i64, late: i64) -> i64 {
    let at = get(s, id).next_at.unwrap() + late;
    s.fire_due(at, &local_zone(), None).unwrap();
    at
}

fn states(s: &Service, id: i64) -> Vec<ScheduleState> {
    s.schedule_runs(id).unwrap().iter().map(|r| r.state).collect()
}

fn claim(s: &mut Service) -> Option<ScheduleRun> {
    s.claim_schedule_run("api", &config::Config::default()).unwrap()
}

fn finish(s: &mut Service, reference: &str) {
    s.update_task(&HUMAN, reference, TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
}

#[test]
fn a_schedule_creates_a_card() {
    let mut s = setup();
    let action = ScheduleAction::Card(CardTemplate {
        title: "Update".into(),
        description: "All of them".into(),
        tags: vec!["deps".into()],
        priority: Some(1),
        backlog: true,
        choice: AgentChoice { model: "haiku".into(), ..AgentChoice::of("claude") },
    });
    let id = save(&mut s, hourly(action)).id;
    s.fire_due(now(), &local_zone(), None).unwrap();
    assert!(states(&s, id).is_empty(), "the time did not come");
    let at = fire(&mut s, id, 10);
    assert_eq!(get(&s, id).next_at, Some(at - 10 + HOUR), "a late start does not move the next one");
    let run = s.schedule_runs(id).unwrap().remove(0);
    assert_eq!((run.state, run.reference.as_deref()), (ScheduleState::Done, Some("api#1")));
    let task = s.task("api#1").unwrap();
    assert_eq!((task.title.as_str(), task.status, task.priority), ("Update", Status::Backlog, Some(1)));
    assert_eq!((task.tags, task.agent.map(|c| c.model)), (vec!["deps".to_string()], Some("haiku".into())));
}

#[test]
fn a_late_start_occurs_one_time_or_never() {
    for catch_up in [true, false] {
        let mut s = setup();
        let id = save(&mut s, ScheduleDraft { catch_up, ..hourly(card()) }).id;
        let at = fire(&mut s, id, 10 * HOUR);
        let expected = if catch_up { ScheduleState::Done } else { ScheduleState::Skipped };
        assert_eq!(states(&s, id), [expected]);
        assert_eq!(get(&s, id).next_at, Some(at + HOUR));
        // Less than 5 minutes is not late.
        finish_all(&mut s);
        fire(&mut s, id, 300);
        assert_eq!(states(&s, id)[0], ScheduleState::Done);
    }
}

fn finish_all(s: &mut Service) {
    for t in s.list_tasks(None, "status:todo", None).unwrap() {
        finish(s, &t.reference);
    }
}

#[test]
fn a_schedule_for_one_time_goes_off() {
    let mut s = setup();
    let tz = local_zone();
    let once = |at| ScheduleDraft { timing: Timing::Once(at), ..hourly(card()) };
    let error = s.save_schedule(&HUMAN, "api", None, once(now() - 1), &tz).unwrap_err();
    assert_eq!(error.to_string(), "the time is in the past");
    let id = save(&mut s, once(now() + 1)).id;
    fire(&mut s, id, 0);
    assert_eq!((get(&s, id).enabled, get(&s, id).next_at), (false, None));
    std::thread::sleep(Duration::from_millis(1100));
    assert!(s.set_schedule_enabled(&HUMAN, id, true, &tz).is_err());
    // A new time turns it on again.
    let later = now() + HOUR;
    let saved = s.save_schedule(&HUMAN, "api", Some(id), once(later), &tz).unwrap();
    assert_eq!((saved.enabled, saved.next_at), (true, Some(later)));
}

#[test]
fn an_open_card_skips_the_start() {
    let mut s = setup();
    let id = save(&mut s, hourly(card())).id;
    fire(&mut s, id, 0);
    fire(&mut s, id, 0);
    assert_eq!(states(&s, id), [ScheduleState::Skipped, ScheduleState::Done]);
    assert_eq!(s.schedule_runs(id).unwrap()[0].reason, "api#1 is not finished");
    let error = s.run_schedule_now(&HUMAN, id).unwrap_err().to_string();
    assert_eq!(error, "'Hourly' did not start: api#1 is not finished");
    // The history is short, but an open card stays in it.
    for _ in 0..60 {
        fire(&mut s, id, 0);
    }
    assert_eq!(states(&s, id).len(), 51);
    // A deleted card counts as finished.
    s.delete_task(&HUMAN, "api#1").unwrap();
    fire(&mut s, id, 0);
    assert_eq!(states(&s, id)[0], ScheduleState::Done);

    let draft = ScheduleDraft { overlap: true, ..hourly(card()) };
    s.save_schedule(&HUMAN, "api", Some(id), draft, &local_zone()).unwrap();
    fire(&mut s, id, 0);
    assert_eq!(states(&s, id)[0], ScheduleState::Done);
}

#[test]
fn an_agent_uses_a_slot_of_the_workflow() {
    let mut s = setup();
    let rule = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    s.set_workflow(&HUMAN, "api", Workflow { work: rule, ..Default::default() }).unwrap();
    let id = save(&mut s, ScheduleDraft { overlap: true, ..hourly(prompt()) }).id;
    fire(&mut s, id, 0);
    // A second start in the queue has no use, also with overlap.
    fire(&mut s, id, 0);
    assert_eq!(states(&s, id), [ScheduleState::Skipped, ScheduleState::Queued]);

    s.create_task(&HUMAN, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let run = claim(&mut s).unwrap();
    assert_eq!((run.state, run.choice.agent.as_str()), (ScheduleState::Starting, "claude"));
    let reason = |s: &Service| s.run_candidates("api").unwrap()[0].blocked.clone();
    assert_eq!(reason(&s).as_deref(), Some("waits for a free slot"));
    // With overlap, the next start waits for the same slot.
    fire(&mut s, id, 0);
    assert!(claim(&mut s).is_none());
    assert_eq!(s.schedule_blocked("api").unwrap().as_deref(), Some("waits for a free slot"));
    assert!(s.delete_schedule(&HUMAN, id).is_err());

    assert!(s.begin_schedule_run(run.id).unwrap() && !s.begin_schedule_run(run.id).unwrap());
    s.end_schedule_run(run.id, None).unwrap();
    assert_eq!(reason(&s), None);
    // The card takes the slot, so the agent of the schedule waits.
    let candidate = s.run_candidates("api").unwrap().remove(0);
    assert!(s.claim_run(&candidate, &config::Config::default()).unwrap().is_some());
    assert!(claim(&mut s).is_none());
}

#[test]
fn a_running_agent_skips_the_start() {
    let mut s = setup();
    let id = save(&mut s, hourly(prompt())).id;
    fire(&mut s, id, 0);
    let run = claim(&mut s).unwrap();
    assert!(s.begin_schedule_run(run.id).unwrap());
    fire(&mut s, id, 0);
    assert_eq!(s.schedule_runs(id).unwrap()[0].reason, "the last agent still works");
    s.cancel_schedule_run(&HUMAN, run.id).unwrap();
    assert!(s.cancel_schedule_run(&HUMAN, run.id).is_err());
    // The agent keeps its slot until its process ends (P-101).
    fire(&mut s, id, 0);
    assert_eq!(s.schedule_runs(id).unwrap()[0].reason, "the last agent still works");
    assert_eq!(s.schedule_blocked("api").unwrap().as_deref(), Some("waits for a free slot"));
    s.settle_schedule_runs(|_| true).unwrap();
    assert!(s.schedule_work().unwrap().0 && s.schedule_blocked("api").unwrap().is_some());
    s.settle_schedule_runs(|_| false).unwrap();
    assert!(!s.schedule_work().unwrap().0 && s.schedule_blocked("api").unwrap().is_none());
    // The process sees the state. Its end does not change the state.
    s.end_schedule_run(run.id, Some("exit 1")).unwrap();
    assert_eq!(s.schedule_run(run.id).unwrap().state, ScheduleState::Cancelled);
    s.delete_schedule(&HUMAN, id).unwrap();
    assert!(s.schedule_run(run.id).is_err());
}

#[test]
fn a_paused_project_gets_cards_but_no_agents() {
    let mut s = setup();
    let cards = save(&mut s, hourly(card())).id;
    let agents = save(&mut s, ScheduleDraft { catch_up: true, ..hourly(prompt()) }).id;
    let queued = save(&mut s, hourly(prompt())).id;
    s.run_schedule_now(&HUMAN, queued).unwrap();
    s.set_paused(&HUMAN, "api", true).unwrap();
    let due = get(&s, agents).next_at;
    fire(&mut s, agents, HOUR / 60);
    assert_eq!(states(&s, cards), [ScheduleState::Done]);
    assert_eq!((states(&s, agents), get(&s, agents).next_at), (vec![], due));
    assert!(claim(&mut s).is_none());
    assert_eq!(s.schedule_blocked("api").unwrap().as_deref(), Some("the project is paused"));
    // After the pause, the choice for a late start applies.
    s.set_paused(&HUMAN, "api", false).unwrap();
    fire(&mut s, agents, HOUR);
    assert_eq!(states(&s, agents), [ScheduleState::Queued]);
}

#[test]
fn the_values_are_checked() {
    let mut s = setup();
    let tz = local_zone();
    let bot = Actor::Agent("claude".into());
    let id = save(&mut s, hourly(card())).id;
    for error in [
        s.save_schedule(&bot, "api", None, hourly(card()), &tz).unwrap_err(),
        s.set_schedule_enabled(&bot, id, false, &tz).unwrap_err(),
        s.delete_schedule(&bot, id).unwrap_err(),
        s.run_schedule_now(&bot, id).unwrap_err(),
        s.cancel_schedule_run(&bot, 1).unwrap_err(),
    ] {
        assert_eq!(error.to_string(), "agents cannot change the schedules");
    }
    let agent = |prompt: String| ScheduleAction::Agent { choice: AgentChoice::default(), prompt, mode: None };
    for (draft, text) in [
        (ScheduleDraft { name: " ".into(), ..hourly(card()) }, "the name of a schedule cannot be empty"),
        (
            ScheduleDraft { name: "x".repeat(101), ..hourly(card()) },
            "the name of a schedule has at most 100 characters",
        ),
        (hourly(ScheduleAction::Card(CardTemplate::default())), "title cannot be empty"),
        (hourly(agent(" ".into())), "the prompt cannot be empty"),
        (hourly(agent("x".repeat(17_000))), "the prompt is larger than 16 KiB"),
        (
            ScheduleDraft { timing: Timing::Every { hours: 0, start: 0 }, ..hourly(card()) },
            "the interval must be 1 to 8760 hours",
        ),
        (
            ScheduleDraft { timing: Timing::Cron("0 0 31 2 *".into()), ..hourly(card()) },
            "the cron expression has no date in the next 5 years",
        ),
    ] {
        assert_eq!(s.save_schedule(&HUMAN, "api", None, draft, &tz).unwrap_err().to_string(), text);
    }
    // A schedule stays in its project. A change of another value keeps the next time.
    s.create_project("web", "Web").unwrap();
    assert!(s.save_schedule(&HUMAN, "web", Some(id), hourly(card()), &tz).is_err());
    let old = get(&s, id).next_at;
    let renamed = ScheduleDraft { name: "Other".into(), ..hourly(card()) };
    assert_eq!(s.save_schedule(&HUMAN, "api", Some(id), renamed, &tz).unwrap().next_at, old);
    s.set_schedule_enabled(&HUMAN, id, false, &tz).unwrap();
    s.set_schedule_enabled(&HUMAN, id, false, &tz).unwrap();
    assert_eq!(get(&s, id).next_at, None);
    s.set_schedule_enabled(&HUMAN, id, true, &tz).unwrap();

    // An archived project starts nothing. The filter of `kartaro work` selects one project.
    let at = get(&s, id).next_at.unwrap();
    s.fire_due(at, &tz, Some("web")).unwrap();
    s.archive_project("api", true).unwrap();
    s.fire_due(at, &tz, None).unwrap();
    assert!(states(&s, id).is_empty());
    assert!(s.run_schedule_now(&HUMAN, id).is_err());
    assert!(s.save_schedule(&HUMAN, "api", None, hourly(card()), &tz).is_err());
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-schedule-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    platform::real_path(&dir).unwrap()
}

#[test]
fn two_dispatchers_start_a_time_once() {
    let db = temp("two").join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    prepare(&mut s);
    let id = save(&mut s, ScheduleDraft { overlap: true, ..hourly(card()) }).id;
    let at = get(&s, id).next_at.unwrap();
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let db = db.clone();
            std::thread::spawn(move || Service::open(&db).unwrap().fire_due(at, &local_zone(), None).unwrap())
        })
        .collect();
    threads.into_iter().for_each(|t| t.join().unwrap());
    assert_eq!(states(&s, id).len(), 1);
}

/// A board with an agent whose command is `body`, and a run of a schedule in the queue.
fn with_agent(name: &str, body: &str) -> (PathBuf, Service, config::Config, i64) {
    with_action(name, body, prompt())
}

fn with_action(name: &str, body: &str, action: ScheduleAction) -> (PathBuf, Service, config::Config, i64) {
    let dir = temp(name);
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let mut config = config::Config::default();
    let command = config::AgentCommands { headless: format!("{body} #{{prompt}}"), ..Default::default() };
    config.agent_commands.insert("claude".into(), command);
    // The tests must not start the ACP program of this computer.
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let id = save(&mut s, hourly(action)).id;
    s.run_schedule_now(&HUMAN, id).unwrap();
    (dir, s, config, id)
}

/// One step with an executable that does nothing. Returns the run that started.
fn tick(dir: &Path, exe: &str, s: &mut Service, config: &config::Config, id: i64) -> ScheduleRun {
    let step = Dispatcher::new(dir.to_path_buf(), exe.into(), false, None).tick(s, config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    s.schedule_runs(id).unwrap().remove(0)
}

/// Starts one run of a schedule with `prompt`. Returns the run and its script.
fn start_with_prompt(name: &str, prompt: &str, instructions: &str) -> (Service, ScheduleRun, i64, String) {
    let action = ScheduleAction::Agent { choice: AgentChoice::of("claude"), prompt: prompt.into(), mode: None };
    let (dir, mut s, config, id) = with_action(name, "exit 0", action);
    s.set_project_instructions(&HUMAN, "api", instructions).unwrap();
    let run = tick(&dir, &nothing(), &mut s, &config, id);
    // The extension of the script depends on the system.
    let script = std::fs::read_dir(dir.join("runs"))
        .into_iter()
        .flatten()
        .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap())
        .find(|text| text.contains("exit 0"))
        .unwrap_or_default();
    (s, run, id, script)
}

#[test]
fn the_agent_gets_the_project_instructions_in_the_field() {
    let prompt = "Look at {ref}\n\n{project_instructions}";
    let (s, run, id, script) = start_with_prompt("instructions", prompt, "Use tabs.");
    assert!(script.contains("Look at {ref}\n\nInstructions of the project:\nUse tabs."), "{script}");
    assert!(!script.contains("{project_instructions}"), "{script}");
    // The database keeps the field.
    assert_eq!(run.prompt, prompt);
    let saved = get(&s, id).draft.action;
    assert!(matches!(saved, ScheduleAction::Agent { prompt: p, .. } if p == prompt));

    let (_, _, _, script) = start_with_prompt("no-field", "Look at the logs", "Use tabs.");
    assert!(script.contains("Look at the logs") && !script.contains("Use tabs."), "{script}");
}

#[test]
fn a_prompt_that_is_empty_after_the_fill_does_not_start() {
    let (s, run, _, script) = start_with_prompt("empty", "{project_instructions}", "");
    assert_eq!((run.state, run.reason.as_str()), (ScheduleState::Failed, "the prompt cannot be empty"));
    assert_eq!(script, "");
    assert!(s.unfinished_sessions().unwrap().is_empty());
}

#[test]
fn the_end_of_the_process_is_the_result() {
    for (name, body, state, reason) in [
        ("ok", "echo hello; exit 0", ScheduleState::Done, ""),
        ("bad", "exit 3", ScheduleState::Failed, "the agent ended (exit 3)"),
        ("killed", "kill -9 $$", ScheduleState::Failed, "the agent was stopped"),
    ] {
        // Windows has no signals.
        if cfg!(windows) && name == "killed" {
            continue;
        }
        let (dir, mut s, config, id) = with_agent(name, body);
        let run = tick(&dir, &nothing(), &mut s, &config, id);
        assert_eq!((run.state, run.folder.as_deref()), (ScheduleState::Starting, dir.to_str()), "{name}");
        dispatch::exec_schedule(&mut s, &dir, run.id).unwrap();
        let run = s.schedule_run(run.id).unwrap();
        assert_eq!((run.state, run.reason.as_str()), (state, reason), "{name}");
        assert_eq!(s.open_schedule_runs().unwrap().len(), usize::from(state == ScheduleState::Failed));
        assert!(dispatch::exec_schedule(&mut s, &dir, run.id).is_err(), "a run starts one time");
        assert!(s.unfinished_sessions().unwrap().is_empty(), "{name}");
        // The cost stays after the end of the schedule (P-52).
        s.delete_schedule(&HUMAN, id).unwrap();
        let costs = s.project_costs("api", None, &local_zone()).unwrap();
        assert_eq!((costs.total.sessions, costs.kinds[0].0), (1, CostKind::Schedule), "{name}");
        if name == "ok" {
            let log = std::fs::read_to_string(dispatch::schedule_log_path(&dir, run.id)).unwrap();
            assert_eq!(log, "hello\n");
        }
    }
}

#[test]
fn a_process_that_does_not_start_is_a_failure() {
    let (dir, mut s, config, id) = with_agent("no-exe", "exit 0");
    let run = tick(&dir, "/no/such/kartaro", &mut s, &config, id);
    assert_eq!(run.state, ScheduleState::Failed);
    assert!(run.reason.starts_with("cannot start the agent"), "{}", run.reason);
}

#[test]
fn a_dead_process_is_a_failure() {
    let (dir, mut s, config, id) = with_agent("dead", "exit 0");
    let run = tick(&dir, &nothing(), &mut s, &config, id);
    s.settle_schedule_runs(|_| false).unwrap();
    assert_eq!(s.schedule_run(run.id).unwrap().state, ScheduleState::Starting, "the process has some time to start");
    assert!(s.begin_schedule_run(run.id).unwrap());
    s.settle_schedule_runs(|_| true).unwrap();
    assert_eq!(s.schedule_run(run.id).unwrap().state, ScheduleState::Running);
    let run = tick(&dir, &nothing(), &mut s, &config, id);
    assert_eq!((run.state, run.reason.as_str()), (ScheduleState::Failed, "the agent process stopped"));
    assert!(s.unfinished_sessions().unwrap().is_empty());
}

#[test]
fn a_cancel_stops_the_agent() {
    let (dir, mut s, config, id) = with_agent("cancel", "sleep 60");
    let run = tick(&dir, &nothing(), &mut s, &config, id);
    let (home, start) = (dir.clone(), Instant::now());
    let thread = std::thread::spawn(move || {
        dispatch::exec_schedule(&mut Service::open(&home.join("kartaro.db")).unwrap(), &home, run.id).unwrap();
    });
    while s.schedule_run(run.id).unwrap().state != ScheduleState::Running {
        assert!(start.elapsed() < Duration::from_secs(20), "the agent did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    s.cancel_schedule_run(&HUMAN, run.id).unwrap();
    thread.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(30));
    assert_eq!(s.schedule_run(run.id).unwrap().state, ScheduleState::Cancelled);
}

#[test]
fn a_cancel_kills_an_agent_that_does_not_end() {
    // The shell of the script ends at SIGTERM, but this agent does not.
    let agent = "sh -c 'trap \"\" TERM; (cat /proc/$$/winpid 2> /dev/null || echo $$) > agent.pid; sleep 60; sleep 60'";
    let (dir, mut s, mut config, id) = with_agent("kill", agent);
    config.stop_grace_s = 1;
    config::save(&dir, &config).unwrap();
    let run = tick(&dir, &nothing(), &mut s, &config, id);
    let (home, start) = (dir.clone(), Instant::now());
    let thread = std::thread::spawn(move || {
        dispatch::exec_schedule(&mut Service::open(&home.join("kartaro.db")).unwrap(), &home, run.id).unwrap();
    });
    let pid = loop {
        match std::fs::read_to_string(dir.join("agent.pid")) {
            Ok(pid) if pid.ends_with('\n') => break pid.trim().to_string(),
            _ => std::thread::sleep(Duration::from_millis(5)),
        }
        assert!(start.elapsed() < Duration::from_secs(20), "the agent did not start");
    };
    let cancel = Instant::now();
    s.cancel_schedule_run(&HUMAN, run.id).unwrap();
    thread.join().unwrap();
    // Windows ends the agent at once (A-28).
    assert!(cfg!(windows) || cancel.elapsed() >= Duration::from_secs(1), "the agent has time to end");
    assert!(cancel.elapsed() < Duration::from_secs(20));
    // The system can collect the process a moment later. A zombie is already stopped.
    let pid: u32 = pid.parse().unwrap();
    while kartaro_core::platform::process_running(pid) {
        assert!(cancel.elapsed() < Duration::from_secs(20), "the agent still works");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_dispatcher_sleeps_until_there_is_work() {
    let dir = std::env::temp_dir().join(format!("kartaro-pause-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let d = kartaro_core::dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let pause = |s: &Service| d.pause(s).unwrap().as_secs();
    assert_eq!(pause(&s), 60);

    // The next start of a schedule is sooner. A start that is late comes at once.
    let id = save(&mut s, hourly(prompt())).id;
    let sql = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    let next = |secs: i64| sql.execute("UPDATE schedules SET next_at = ?1", [kartaro_core::now() + secs]).unwrap();
    // A slow computer can take some seconds here. The result is not 5 (work in progress) or 60 (no work).
    next(55);
    let secs = pause(&s);
    assert!((6..=55).contains(&secs), "{secs}");
    next(-20);
    assert_eq!(pause(&s), 1);
    // The agents of a paused project do not start, so their time does not count.
    s.set_paused(&HUMAN, "api", true).unwrap();
    assert_eq!(pause(&s), 60);
    s.set_paused(&HUMAN, "api", false).unwrap();

    // An agent in the queue needs more steps.
    fire(&mut s, id, 0);
    assert_eq!(pause(&s), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that does nothing.
fn nothing() -> String {
    platform::posix_program("true").display().to_string()
}
