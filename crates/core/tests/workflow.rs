//! The rules of the workflow.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

mod common;

use kartaro_core::config::RunMode;
use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::prompts::PromptKind;
use kartaro_core::*;

fn agent(name: &str) -> Actor {
    Actor::Agent(name.into())
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-workflow-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    platform::real_path(&dir).unwrap()
}

fn all_on() -> Workflow {
    let rule = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    Workflow { work: rule.clone(), changes: rule.clone(), review: rule, ..Default::default() }
}

/// A project with a folder and the workflow `wf`.
fn setup(wf: Workflow) -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s
}

fn add(s: &mut Service, title: &str) -> Task {
    s.create_task(&Actor::Human, "api", NewTask { title: title.into(), ..Default::default() }).unwrap()
}

fn mv(s: &mut Service, actor: &Actor, r: &str, status: Status) {
    let code = (status == Status::Review).then_some(CodeChange::None);
    s.update_task(actor, r, TaskUpdate { status: Some(status), code, ..Default::default() }).unwrap();
}

/// The first candidate and why it does not start.
fn first(s: &Service) -> Option<(String, RuleKind, Option<String>)> {
    s.run_candidates("api").unwrap().into_iter().next().map(|c| (c.reference, c.rule, c.blocked))
}

fn claim(s: &mut Service) -> Run {
    let r =
        s.run_candidates("api").unwrap().into_iter().find(|c| c.blocked.is_none()).expect("a card is ready").reference;
    claim_ref(s, &r)
}

/// Claims the run of one card by its reference.
fn claim_ref(s: &mut Service, r: &str) -> Run {
    let c = s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == r).expect("the card is a candidate");
    let run = s.claim_run(&c, &config::Config::default()).unwrap().unwrap();
    assert!(s.begin_run(run.id).unwrap());
    run
}

fn state(s: &Service, run: &Run) -> RunState {
    s.run(run.id).unwrap().state
}

/// Saves an ended conversation that the headless run can continue.
fn saved_session(s: &mut Service, run: &Run, dir: &Path) -> String {
    let owner = SessionOwner::Run(run.id);
    session::prepare(s, owner, "claude", "claude {prompt}", RunMode::Headless, dir, false, None).unwrap();
    let open = s.last_session(owner).unwrap().unwrap();
    std::fs::create_dir_all(dir.join("projects/-api")).unwrap();
    std::fs::write(dir.join(format!("projects/-api/{}.jsonl", open.session)), "").unwrap();
    let mut stores = session::Stores::from_env();
    stores.claude = dir.join("projects");
    session::finish(s, &stores, &open, None).unwrap();
    assert!(!open.session.is_empty());
    open.session
}

/// The next card of the project, from the full queue of the dispatcher.
fn next(s: &Service) -> Option<i64> {
    dispatch::next_card(s, "api", &dispatch::queue(s, "api", &config::Config::default()).unwrap()).unwrap()
}

#[test]
fn a_card_in_todo_starts_one_time() {
    let mut s = setup(all_on());
    add(&mut s, "a");
    let c = s.run_candidates("api").unwrap().remove(0);
    let run = s.claim_run(&c, &config::Config::default()).unwrap().unwrap();
    assert_eq!((run.rule, run.state, run.mode), (RuleKind::Work, RunState::Starting, RunMode::Headless));
    // A second dispatcher with the same candidate gets nothing. `next_task` skips the card.
    assert!(s.claim_run(&c, &config::Config::default()).unwrap().is_none());
    let pid = s.project("api").unwrap().id;
    assert!(s.next_task("codex", pid, "").unwrap().is_none());

    assert!(s.begin_run(run.id).unwrap());
    assert!(!s.begin_run(run.id).unwrap());
    // The process ends and the card did not move: a failure, with no automatic start.
    s.end_run(run.id, "exit 1").unwrap();
    let failed = s.run(run.id).unwrap();
    assert_eq!((failed.state, failed.reason.as_str()), (RunState::Failed, "exit 1"));
    assert!(first(&s).is_none());
    assert_eq!(s.board_runs().unwrap().len(), 1);

    assert!(s.retry_run(&agent("claude"), run.id, None).is_err());
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    assert!(s.retry_run(&Actor::Human, run.id, None).is_err());
    let c = s.run_candidates("api").unwrap().remove(0);
    assert_eq!(c.resume, Some(run.id));
    assert_eq!(s.claim_run(&c, &config::Config::default()).unwrap().unwrap().id, run.id);
}

#[test]
fn a_failed_headless_run_retries_one_time_in_its_conversation() {
    let dir = temp("retry-once");
    let mut s = setup(Workflow { max_runs: 1, ..all_on() });
    let task = add(&mut s, "a");
    let run = claim(&mut s);
    let session_id = saved_session(&mut s, &run, &dir);
    assert!(s.run(run.id).unwrap().can_continue);
    let reason = "the agent ended (exit 3) and did not finish the card";
    s.end_run(run.id, reason).unwrap();
    let queued = s.run(run.id).unwrap();
    assert_eq!(
        (queued.state, queued.reason.as_str(), queued.can_continue),
        (RunState::Queued, "the agent stopped; one automatic retry", true)
    );
    assert!(queued.retried);
    assert_eq!(s.runs(task.id).unwrap().len(), 1);
    let log = s.logs(task.id).unwrap();
    assert!(log.iter().any(|l| l.body == format!("one automatic retry: {reason}")), "{log:?}");

    // The queued run is the same execution: it continues its conversation and it does not count in max_runs.
    let c = s.run_candidates("api").unwrap().remove(0);
    assert_eq!((c.resume, c.blocked.as_deref()), (Some(run.id), None));
    let again = s.claim_run(&c, &config::Config::default()).unwrap().unwrap();
    assert_eq!((again.id, again.state, again.reason.as_str()), (run.id, RunState::Starting, ""));
    assert!(s.begin_run(run.id).unwrap());
    // The conversation keeps its ID, and it can continue again.
    let open = s.last_session(SessionOwner::Run(run.id)).unwrap().unwrap();
    let mut stores = session::Stores::from_env();
    stores.claude = dir.join("projects");
    session::finish(&mut s, &stores, &open, None).unwrap();
    assert_eq!(s.last_session(SessionOwner::Run(run.id)).unwrap().unwrap().session, session_id);
    s.end_run(run.id, "the agent ended (exit 4) and did not finish the card").unwrap();
    let failed = s.run(run.id).unwrap();
    assert_eq!(
        (failed.state, failed.reason.as_str(), failed.retried),
        (RunState::Failed, "the agent ended (exit 4) and did not finish the card", true)
    );
    assert_eq!(s.runs(task.id).unwrap().len(), 1);
    assert_eq!(first(&s), None);

    // A human Continue does not grant another automatic retry.
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    let human = s.run(run.id).unwrap();
    assert_eq!((human.state, human.reason.as_str(), human.retried), (RunState::Queued, "", true));
    assert_eq!(s.run_candidates("api").unwrap()[0].resume, Some(run.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_headless_run_does_not_retry_when_it_cannot_continue() {
    let dir = temp("retry-no");
    let normal = "the agent ended (exit 3) and did not finish the card";
    for reason in [
        "stopped after 5 min (time limit)",
        "setup failed: x",
        "setup failed (exit 1)",
        "setup timed out after 60 s",
        "the setup was stopped",
        "cannot run the agent: x",
        "cannot start the agent: x",
    ] {
        let mut s = setup(all_on());
        add(&mut s, "a");
        let run = claim(&mut s);
        saved_session(&mut s, &run, &dir);
        s.end_run(run.id, reason).unwrap();
        let failed = s.run(run.id).unwrap();
        assert_eq!((failed.state, failed.reason.as_str(), failed.retried), (RunState::Failed, reason, false));
    }
    // An unfinished conversation is not saved.
    let mut s = setup(all_on());
    add(&mut s, "a");
    let run = claim(&mut s);
    session::prepare(
        &mut s,
        SessionOwner::Run(run.id),
        "claude",
        "claude {prompt}",
        RunMode::Headless,
        &dir,
        false,
        None,
    )
    .unwrap();
    s.end_run(run.id, normal).unwrap();
    assert_eq!((state(&s, &run), s.run(run.id).unwrap().retried), (RunState::Failed, false));
    // In settle_runs, an unfinished conversation is not saved either.
    let mut s = setup(all_on());
    add(&mut s, "a");
    let run = claim(&mut s);
    session::prepare(
        &mut s,
        SessionOwner::Run(run.id),
        "claude",
        "claude {prompt}",
        RunMode::Headless,
        &dir,
        false,
        None,
    )
    .unwrap();
    s.settle_runs(|_| false).unwrap();
    assert_eq!((state(&s, &run), s.run(run.id).unwrap().retried), (RunState::Failed, false));
    // No saved conversation.
    let mut s = setup(all_on());
    add(&mut s, "a");
    let run = claim(&mut s);
    s.end_run(run.id, normal).unwrap();
    assert_eq!((state(&s, &run), s.run(run.id).unwrap().retried), (RunState::Failed, false));
    // The process did not start.
    let mut s = setup(all_on());
    add(&mut s, "a");
    let c = s.run_candidates("api").unwrap().remove(0);
    let run = s.claim_run(&c, &config::Config::default()).unwrap().unwrap();
    saved_session(&mut s, &run, &dir);
    s.end_run(run.id, normal).unwrap();
    assert_eq!((state(&s, &run), s.run(run.id).unwrap().retried), (RunState::Failed, false));
    // A human stop and a move by the human cancel the run.
    let mut s = setup(all_on());
    add(&mut s, "a");
    let run = claim(&mut s);
    saved_session(&mut s, &run, &dir);
    s.cancel_run(&Actor::Human, run.id).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let run = claim_ref(&mut s, &r);
    saved_session(&mut s, &run, &dir);
    mv(&mut s, &Actor::Human, &r, Status::Backlog);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dead_headless_run_retries_through_settle_runs() {
    let dir = temp("retry-settle");
    let mut s = setup(all_on());
    let task = add(&mut s, "a");
    let run = claim(&mut s);
    let session_id = saved_session(&mut s, &run, &dir);
    s.settle_runs(|_| false).unwrap();
    let queued = s.run(run.id).unwrap();
    assert_eq!(
        (queued.state, queued.reason.as_str(), queued.can_continue, queued.retried),
        (RunState::Queued, "the agent stopped; one automatic retry", true, true)
    );
    assert_eq!(s.runs(task.id).unwrap().len(), 1);
    assert!(
        s.logs(task.id).unwrap().iter().any(|l| l.body.ends_with("one automatic retry: the agent process stopped"))
    );
    assert_eq!(s.run_candidates("api").unwrap()[0].resume, Some(run.id));
    assert_eq!(s.last_session(SessionOwner::Run(run.id)).unwrap().unwrap().session, session_id);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_headless_run_retries_in_the_same_dispatcher_conversation() {
    let (dir, mut s, mut config) = with_agent("retry-dispatch", "exit 0\n", true);
    let work =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("claude"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let command = config::AgentCommands {
        headless: "/no/claude {prompt}".into(),
        terminal: "/no/claude {prompt}".into(),
        ..Default::default()
    };
    config.agent_commands.insert("claude".into(), command);
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let mut stores = session::Stores::from_env();
    stores.claude = dir.join("projects");
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    assert!(s.begin_run(run.id).unwrap());
    let owner = SessionOwner::Run(run.id);
    let script = || std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    let first = s.last_session(owner).unwrap().unwrap();
    assert!(script().contains(&format!("/no/claude --session-id {} ", first.session)), "{}", script());
    std::fs::create_dir_all(dir.join("projects/-api")).unwrap();
    std::fs::write(dir.join(format!("projects/-api/{}.jsonl", first.session)), "").unwrap();
    session::finish(&mut s, &stores, &first, None).unwrap();
    s.end_run(run.id, "the agent ended (exit 3) and did not finish the card").unwrap();
    let after = s.run(run.id).unwrap();
    assert_eq!(after.state, RunState::Queued, "{after:?}");

    // The dispatcher starts the same run and continues the same conversation.
    let started = d.tick(&mut s, &config).started;
    assert_eq!(started.len(), 1);
    let (again, _) = &started[0];
    assert_eq!(again.id, run.id);
    assert!(script().contains(&format!("/no/claude --resume {} 'Continue your work on api#1", first.session)));
    assert!(s.last_session(owner).unwrap().unwrap().session == first.session);
    assert_eq!(s.runs(s.task("api#1").unwrap().id).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_budget_blocks_the_automatic_retry() {
    let dir = temp("retry-budget");
    let db = dir.join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let wf = Workflow { card_cost_cents: 500, ..all_on() };
    s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    add(&mut s, "a");
    let run = claim(&mut s);
    saved_session(&mut s, &run, &dir);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute("UPDATE agent_sessions SET cost = 5.10 WHERE run_id = ?1", [run.id])
        .unwrap();
    s.end_run(run.id, "the agent ended (exit 3) and did not finish the card").unwrap();
    assert_eq!(s.run(run.id).unwrap().state, RunState::Queued);
    let blocked =
        |s: &Service| s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == "api#1").unwrap().blocked;
    assert_eq!(blocked(&s).as_deref(), Some("card budget ($5.10/$5.00); move the card to start again"));
    // The budget of the day blocks it too.
    s.set_workflow(&Actor::Human, "api", Workflow { card_cost_cents: 0, day_cost_cents: 500, ..wf }).unwrap();
    assert_eq!(blocked(&s).as_deref(), Some("day budget ($5.10/$5.00)"));
    s.set_workflow(&Actor::Human, "api", all_on()).unwrap();
    assert_eq!(blocked(&s), None);
    assert_eq!(s.run_candidates("api").unwrap()[0].resume, Some(run.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_connections_start_a_card_one_time() {
    let db = temp("claim").join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    s.set_workflow(&Actor::Human, "api", all_on()).unwrap();
    add(&mut s, "a");
    let candidate = s.run_candidates("api").unwrap().remove(0);
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let (db, c) = (db.clone(), candidate.clone());
            std::thread::spawn(move || {
                Service::open(&db).unwrap().claim_run(&c, &config::Config::default()).unwrap().is_some()
            })
        })
        .collect();
    assert_eq!(threads.into_iter().filter_map(|t| t.join().unwrap().then_some(())).count(), 1);
}

#[test]
fn the_reasons_that_stop_a_card() {
    let mut s = setup(all_on());
    let a = add(&mut s, "a");
    let blocked = |s: &Service| first(s).unwrap().2.unwrap_or_default();
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert_eq!(blocked(&s), "the project is paused");
    s.set_paused(&Actor::Human, "api", false).unwrap();

    // The card waits for a dependency, and is ready when the dependency ends.
    let b =
        s.create_task(&Actor::Human, "api", NewTask { title: "b".into(), human: true, ..Default::default() }).unwrap();
    let up = TaskUpdate { waits_on: Some(vec![b.reference.clone()]), ..Default::default() };
    s.update_task(&Actor::Human, &a.reference, up).unwrap();
    assert_eq!(blocked(&s), "api#1 waits on api#2");
    // A card for humans never starts.
    assert_eq!(s.run_candidates("api").unwrap().len(), 1);
    mv(&mut s, &Actor::Human, &b.reference, Status::Done);
    assert_eq!(first(&s), Some(("api#1".into(), RuleKind::Work, None)));

    // The WIP limit and the slots.
    let c = add(&mut s, "c");
    s.set_wip_limit(&Actor::Human, "api", 1).unwrap();
    mv(&mut s, &Actor::Human, &c.reference, Status::Doing);
    assert_eq!(blocked(&s), "WIP limit (1/1)");
    s.set_wip_limit(&Actor::Human, "api", 0).unwrap();
    claim(&mut s);
    add(&mut s, "d");
    assert_eq!(blocked(&s), "waits for a free slot");
    let wf = Workflow { concurrency: Concurrency::Parallel, max_parallel: 2, ..all_on() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert_eq!(blocked(&s), "");

    s.archive_project("api", true).unwrap();
    assert!(first(&s).is_none());

    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.set_workflow(&Actor::Human, "api", all_on()).unwrap();
    add(&mut s, "a");
    assert_eq!(blocked(&s), "link the repository folder first");
}

#[test]
fn the_order_is_priority_then_review_before_work() {
    let mut s = setup(all_on());
    let a = add(&mut s, "a");
    let b = add(&mut s, "b");
    add(&mut s, "c");
    mv(&mut s, &agent("claude"), &b.reference, Status::Doing);
    mv(&mut s, &agent("claude"), &b.reference, Status::Review);
    let order = |s: &Service| s.run_candidates("api").unwrap().into_iter().map(|c| c.reference).collect::<Vec<_>>();
    assert_eq!(order(&s), ["api#2", "api#1", "api#3"]);
    s.update_task(&Actor::Human, &a.reference, TaskUpdate { priority: Some(Some(0)), ..Default::default() }).unwrap();
    assert_eq!(order(&s), ["api#1", "api#2", "api#3"]);
}

#[test]
fn the_card_with_more_blocked_cards_starts_first() {
    let mut s = setup(all_on());
    let add_wait = |s: &mut Service, title: &str, on: &str| {
        s.create_task(
            &Actor::Human,
            "api",
            NewTask { title: title.into(), waits_on: vec![on.into()], ..Default::default() },
        )
        .unwrap()
    };
    let order = |s: &Service| s.run_candidates("api").unwrap().into_iter().map(|c| c.reference).collect::<Vec<_>>();
    let x = add(&mut s, "x");
    let a = add(&mut s, "a");
    let b = add_wait(&mut s, "b", &a.reference);
    let c = add_wait(&mut s, "c", &b.reference);
    // Chain: a blocks b and c, b blocks c. A blocked card with an earlier position loses.
    assert_eq!(order(&s), [a.reference, b.reference, x.reference, c.reference]);

    // Diamond: z blocks p, q and r. a blocks b, c and d through the diamond; d counts one time.
    let mut d = setup(all_on());
    let z = add(&mut d, "z");
    for title in ["p", "q", "r"] {
        add_wait(&mut d, title, &z.reference);
    }
    let a = add(&mut d, "a");
    let b = add_wait(&mut d, "b", &a.reference);
    let c = add_wait(&mut d, "c", &a.reference);
    let dd = d
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "d".into(), waits_on: vec![b.reference, c.reference], ..Default::default() },
        )
        .unwrap();
    let all = order(&d);
    assert_eq!(&all[..2], [z.reference.as_str(), a.reference.as_str()]);
    assert!(all.contains(&dd.reference));
}

#[test]
fn a_finished_dependent_does_not_count() {
    let mut s = setup(all_on());
    let y = add(&mut s, "y");
    s.create_task(
        &Actor::Human,
        "api",
        NewTask { title: "py".into(), waits_on: vec![y.reference.clone()], ..Default::default() },
    )
    .unwrap();
    let a = add(&mut s, "a");
    let b = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "b".into(), waits_on: vec![a.reference.clone()], ..Default::default() },
        )
        .unwrap();
    let c = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "c".into(), waits_on: vec![a.reference.clone()], ..Default::default() },
        )
        .unwrap();
    mv(&mut s, &Actor::Human, &b.reference, Status::Done);
    // a has only c open, the same as y. y has the earlier position, so y is first.
    let order = s.run_candidates("api").unwrap().into_iter().map(|c| c.reference).collect::<Vec<_>>();
    assert_eq!(&order[..2], [y.reference.as_str(), a.reference.as_str()]);
    assert!(order.contains(&c.reference));
}

#[test]
fn a_higher_priority_still_wins_over_blocked_cards() {
    let mut s = setup(all_on());
    let a = add(&mut s, "a");
    for title in ["b", "c"] {
        s.create_task(
            &Actor::Human,
            "api",
            NewTask { title: title.into(), waits_on: vec![a.reference.clone()], ..Default::default() },
        )
        .unwrap();
    }
    let z = add(&mut s, "z");
    s.update_task(&Actor::Human, &z.reference, TaskUpdate { priority: Some(Some(0)), ..Default::default() }).unwrap();
    let order = s.run_candidates("api").unwrap().into_iter().map(|c| c.reference).collect::<Vec<_>>();
    assert_eq!(order[0], z.reference);
}

#[test]
fn a_tie_of_blocked_cards_uses_the_position() {
    let mut s = setup(all_on());
    let z = add(&mut s, "z");
    s.create_task(
        &Actor::Human,
        "api",
        NewTask { title: "pz".into(), waits_on: vec![z.reference.clone()], ..Default::default() },
    )
    .unwrap();
    let a = add(&mut s, "a");
    s.create_task(
        &Actor::Human,
        "api",
        NewTask { title: "pa".into(), waits_on: vec![a.reference.clone()], ..Default::default() },
    )
    .unwrap();
    let order = s.run_candidates("api").unwrap().into_iter().map(|c| c.reference).collect::<Vec<_>>();
    assert_eq!(order[0], z.reference);
    assert_eq!(order[1], a.reference);
}

#[test]
fn author_and_reviewer_work_in_rounds() {
    let mut s = setup(Workflow { review_rounds: 1, max_runs: 4, ..all_on() });
    let r = add(&mut s, "a").reference;
    let (author, reviewer) = (agent("claude"), agent("codex"));
    // No review run: no verdict.
    assert!(s.review_task(&reviewer, &r, Verdict::Approve, "ok", None, &[]).is_err());

    let work = claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &work), RunState::Done);

    let review = claim(&mut s);
    assert_eq!(review.rule, RuleKind::Review);
    let t = s.review_task(&reviewer, &r, Verdict::Changes, "src/a.rs:1 is wrong", None, &[]).unwrap();
    assert_eq!((t.status, t.owner), (Status::Todo, None));
    // The slot is free when the process ends, and its exit code does not change the result.
    assert_eq!(state(&s, &review), RunState::Running);
    s.end_run(review.id, "exit 0").unwrap();
    assert_eq!(state(&s, &review), RunState::Done);

    let changes = claim(&mut s);
    assert_eq!(changes.rule, RuleKind::Changes);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.end_run(changes.id, "").unwrap();
    assert_eq!(state(&s, &changes), RunState::Done);

    // No rounds left: the card stays in review for the human.
    let last = claim(&mut s);
    let t = s.review_task(&reviewer, &r, Verdict::Changes, "still wrong", None, &[]).unwrap();
    s.end_run(last.id, "exit 0").unwrap();
    assert_eq!((t.status, t.owner.as_deref()), (Status::Review, Some("claude")));
    assert!(first(&s).is_none());

    // A move by the human starts the limits again.
    mv(&mut s, &Actor::Human, &r, Status::Todo);
    assert_eq!(first(&s), Some((r, RuleKind::Changes, None)));
}

/// The author is `claude`, the reviewer is `codex`, and the escalation agent `pi` comes after two rounds
/// with `changes`.
#[test]
fn the_changes_escalate_to_another_agent_after_some_rounds() {
    let rule = |agent: &str| Rule {
        enabled: true,
        mode: Some(RunMode::Headless),
        choice: AgentChoice::of(agent),
        ..Default::default()
    };
    let wf = Workflow {
        work: rule("claude"),
        changes: rule("claude"),
        review: rule("codex"),
        review_rounds: 4,
        max_runs: 12,
        escalation: AgentChoice::of("pi"),
        escalation_rounds: 2,
        ..Default::default()
    };
    let mut s = setup(wf);
    let r = add(&mut s, "a").reference;
    let changes = |s: &mut Service, agent: &Actor, r: &str, run: &Run| {
        mv(s, agent, r, Status::Doing);
        mv(s, agent, r, Status::Review);
        s.end_run(run.id, "").unwrap();
        s.settle_runs(|_| false).unwrap();
    };
    // The first round with `changes` goes to the author. After two requests, the escalation agent does the
    // second one, and the next ones too.
    for (round, (kind, who)) in [
        (RuleKind::Work, "claude"),
        (RuleKind::Changes, "claude"),
        (RuleKind::Changes, "pi"),
        (RuleKind::Changes, "pi"),
    ]
    .into_iter()
    .enumerate()
    {
        let run = claim(&mut s);
        assert_eq!((run.rule, run.choice.agent.as_str(), run.escalation), (kind, who, who == "pi"), "round {round}");
        changes(&mut s, &agent(who), &r, &run);
        // The reviewer does not change.
        let review = claim(&mut s);
        assert_eq!((review.rule, review.choice.agent.as_str(), review.escalation), (RuleKind::Review, "codex", false));
        let t = s.review_task(&agent("codex"), &r, Verdict::Changes, "wrong", None, &[]).unwrap();
        assert_eq!(t.status, Status::Todo);
        s.end_run(review.id, "exit 0").unwrap();
    }
    // A move by the human starts the count again: the author comes back.
    mv(&mut s, &Actor::Human, &r, Status::Review);
    let review = claim(&mut s);
    s.review_task(&agent("codex"), &r, Verdict::Changes, "wrong", None, &[]).unwrap();
    s.end_run(review.id, "exit 0").unwrap();
    let run = claim(&mut s);
    assert_eq!((run.rule, run.choice.agent.as_str(), run.escalation), (RuleKind::Changes, "claude", false));
}

#[test]
fn a_send_and_start_over_use_escalation() {
    let mut k = Kept::new("escalation-send", true).escalate("pi", 1);
    let mut wf = k.s.workflow("api").unwrap();
    wf.changes.choice = AgentChoice::of("claude");
    k.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    mv(&mut k.s, &Actor::Human, "api#1", Status::Review);
    let review = k.tick().unwrap();
    k.s.review_task(&agent("claude"), "api#1", Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    k.s.send_to_agent(&Actor::Human, "api#1", RuleKind::Changes, &k.config).unwrap();
    let run = k.tick().unwrap();
    assert_eq!((run.choice.agent.as_str(), run.escalation), ("pi", true));
    let talk = k.session(SessionOwner::Run(run.id));
    k.finish(&talk, 10);
    k.s.end_run(run.id, "failed").unwrap();
    k.s.retry_run(&Actor::Human, run.id, Some(&k.config)).unwrap();
    let over = k.tick().unwrap();
    assert_eq!((over.id, over.choice.agent.as_str(), over.escalation), (run.id, "pi", true));
    assert_ne!(k.session(SessionOwner::Run(over.id)).session, talk.session);
    let _ = std::fs::remove_dir_all(&k.dir);
}

#[test]
fn the_reserve_agent_can_take_an_escalation_run() {
    let mut k = Kept::new("escalation-reserve", true).escalate("pi", 1);
    let wf = Workflow { reserve: AgentChoice::of("claude"), ..k.s.workflow("api").unwrap() };
    k.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    mv(&mut k.s, &Actor::Human, "api#1", Status::Review);
    let review = k.tick().unwrap();
    k.s.review_task(&agent("claude"), "api#1", Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    let conn = rusqlite::Connection::open(k.dir.join("kartaro.db")).unwrap();
    conn.execute("INSERT INTO agent_limits (agent, until) VALUES (?1, ?2)", ("pi", now() + 3600)).unwrap();
    let run = k.tick().unwrap();
    assert_eq!((run.rule, run.choice.agent.as_str(), run.escalation), (RuleKind::Changes, "claude", true));
    let _ = std::fs::remove_dir_all(&k.dir);
}

/// One code round without a repository: the files are enough for the rules of the board.
fn round() -> CodeChange {
    CodeChange::Round(CodeSnapshot {
        branch: Some("fix".into()),
        base: Some("main".into()),
        commits: Vec::new(),
        files: vec![CodeFile {
            path: "src/a.rs".into(),
            old_path: None,
            added: 2,
            removed: 0,
            shown: true,
            image: None,
        }],
        patch: None,
        images: Vec::new(),
        range: None,
        since: None,
    })
}

fn approval(s: &Service, task_id: i64) -> Option<String> {
    s.agent_approvals().unwrap().get(&task_id).map(|agents| agents.join(", "))
}

#[test]
fn the_board_shows_the_approval_of_the_reviewer() {
    let review = Rule {
        enabled: true,
        mode: Some(RunMode::Headless),
        choice: AgentChoice { agent: "codex".into(), ..Default::default() },
        ..Default::default()
    };
    let mut s = setup(Workflow { review, review_rounds: 1, max_runs: 8, ..all_on() });
    let task = add(&mut s, "a");
    let r = task.reference.clone();
    let (author, reviewer) = (agent("claude"), agent("codex"));

    claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.settle_runs(|_| false).unwrap();
    let review = claim(&mut s);
    assert_eq!(review.rule, RuleKind::Review);

    // No verdict: no approval.
    assert_eq!(approval(&s, task.id), None);

    // The verdict counts at once, also while the run still runs, and after its end.
    s.review_task(&reviewer, &r, Verdict::Approve, "ok", None, &[]).unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("codex"));
    s.end_run(review.id, "exit 0").unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("codex"));

    // The card leaves `review`: no approval, and the old one does not come back with the card.
    // No new code round is here, so only the status and the stay (`entry`) can hide the mark.
    mv(&mut s, &Actor::Human, &r, Status::Todo);
    assert_eq!(approval(&s, task.id), None);
    mv(&mut s, &Actor::Human, &r, Status::Review);
    assert_eq!(approval(&s, task.id), None);

    // A new verdict in the new stay counts again.
    let again = claim(&mut s);
    assert_eq!(again.rule, RuleKind::Review);
    s.review_task(&reviewer, &r, Verdict::Approve, "ok now", None, &[]).unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("codex"));
    s.end_run(again.id, "exit 0").unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("codex"));

    // New code in the same stay: the reviewer did not read it. The rule compares seconds, so the
    // round must come in a later second than the start of the run.
    while now() <= again.started_at {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    s.update_task(&author, &r, TaskUpdate { code: Some(round()), ..Default::default() }).unwrap();
    assert_eq!(approval(&s, task.id), None);

    // The card starts a new stay: the round is older than the run of the new stay, so it does not
    // hide the mark. Only a new code round can do that.
    mv(&mut s, &Actor::Human, &r, Status::Todo);
    mv(&mut s, &Actor::Human, &r, Status::Review);
    let last = claim(&mut s);
    s.review_task(&reviewer, &r, Verdict::Approve, "third", None, &[]).unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("codex"));
    s.end_run(last.id, "exit 0").unwrap();

    // A newer review run in the same stay with no verdict: its run is the latest, so the old
    // approval does not count.
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Review));
    s.send_to_agent(&Actor::Human, &r, RuleKind::Review, &config::Config::default()).unwrap();
    assert_eq!(approval(&s, task.id), None);
}

#[test]
fn the_verdict_changes_shows_no_approval() {
    let mut s = setup(Workflow { changes: Rule { enabled: false, ..Default::default() }, ..all_on() });
    let task = add(&mut s, "a");
    let r = task.reference.clone();
    let (author, reviewer) = (agent("claude"), agent("codex"));

    claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.settle_runs(|_| false).unwrap();
    let review = claim(&mut s);

    // `changes` with no rounds left: the card stays in review and no approval shows.
    let t = s.review_task(&reviewer, &r, Verdict::Changes, "not yet", None, &[]).unwrap();
    assert_eq!(t.status, Status::Review);
    assert_eq!(approval(&s, task.id), None);
    s.end_run(review.id, "exit 0").unwrap();
    assert_eq!(approval(&s, task.id), None);
}

#[test]
fn the_run_limit_stops_a_card() {
    let mut s = setup(Workflow { max_runs: 1, ..all_on() });
    let r = add(&mut s, "a").reference;
    claim(&mut s);
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    mv(&mut s, &agent("claude"), &r, Status::Review);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(first(&s).unwrap().2.unwrap(), "run limit (1/1); move the card to start again");
}

#[test]
fn a_question_keeps_the_run_and_the_answer_continues_it() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    add(&mut s, "b");
    let run = claim(&mut s);
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &r, &[q]).unwrap();
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Running);
    s.end_run(run.id, "exit 0").unwrap();
    assert_eq!(state(&s, &run), RunState::Waiting);
    // The slot is not free: the folder can have changes.
    assert_eq!(first(&s).unwrap().2.unwrap(), "waits for a free slot");
    s.answer(&r, &[Answer { selected: vec![], other: Some("this".into()) }]).unwrap();
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &run), RunState::Queued);
    let c = s.run_candidates("api").unwrap().remove(0);
    assert_eq!((c.reference.as_str(), c.resume, c.blocked), (r.as_str(), Some(run.id), None));
}

#[test]
fn a_worktree_that_waits_for_the_human_frees_its_slot() {
    let mut s = setup(Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, ..all_on() });
    let a = add(&mut s, "a").reference;
    let b = add(&mut s, "b").reference;
    let run = claim_ref(&mut s, &a);
    s.set_run_folder(run.id, Path::new("/"), Some("kartaro/api-1")).unwrap();
    mv(&mut s, &agent("claude"), &a, Status::Doing);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &a, &[q]).unwrap();
    s.end_run(run.id, "exit 0").unwrap();
    assert_eq!(state(&s, &run), RunState::Waiting);
    assert_eq!(why(&s, &b), None);
    let other = claim_ref(&mut s, &b);
    assert_eq!(state(&s, &other), RunState::Running);
}

#[test]
fn a_live_worktree_that_waits_for_the_human_frees_its_slot() {
    let mut s = setup(Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, ..all_on() });
    let a = add(&mut s, "a").reference;
    let b = add(&mut s, "b").reference;
    let run = claim_ref(&mut s, &a);
    s.set_run_folder(run.id, Path::new("/"), Some("kartaro/api-1")).unwrap();
    mv(&mut s, &agent("claude"), &a, Status::Doing);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &a, &[q]).unwrap();
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Running);
    assert_eq!(why(&s, &b), None);
    let other = claim_ref(&mut s, &b);
    assert_eq!(state(&s, &other), RunState::Running);
}

#[test]
fn the_shared_folder_keeps_the_slot_of_a_run_that_waits_for_the_human() {
    let mut s = setup(all_on());
    let a = add(&mut s, "a").reference;
    let b = add(&mut s, "b").reference;
    let run = works(&mut s, &a);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &a, &[q]).unwrap();
    s.end_run(run.id, "exit 0").unwrap();
    assert_eq!(state(&s, &run), RunState::Waiting);
    assert_eq!(why(&s, &b).as_deref(), Some("waits for a free slot"));
}

#[test]
fn an_answer_with_no_free_slot_keeps_the_run_in_the_queue() {
    let mut s = setup(Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, ..all_on() });
    let a = add(&mut s, "a").reference;
    let b = add(&mut s, "b").reference;
    let run = claim_ref(&mut s, &a);
    s.set_run_folder(run.id, Path::new("/"), Some("kartaro/api-1")).unwrap();
    mv(&mut s, &agent("claude"), &a, Status::Doing);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &a, &[q]).unwrap();
    s.end_run(run.id, "exit 0").unwrap();
    assert_eq!(state(&s, &run), RunState::Waiting);
    assert_eq!(why(&s, &b), None);
    let other = claim_ref(&mut s, &b);
    s.answer(&a, &[Answer { selected: vec![], other: Some("this".into()) }]).unwrap();
    s.settle_runs(|id| id == other.id).unwrap();
    assert_eq!(state(&s, &run), RunState::Queued);
    assert_eq!(why(&s, &a).as_deref(), Some("waits for a free slot"));
}

#[test]
fn an_answer_to_a_live_process_holds_the_slot() {
    let mut s = setup(Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, ..all_on() });
    let a = add(&mut s, "a").reference;
    let b = add(&mut s, "b").reference;
    let run = claim_ref(&mut s, &a);
    s.set_run_folder(run.id, Path::new("/"), Some("kartaro/api-1")).unwrap();
    mv(&mut s, &agent("claude"), &a, Status::Doing);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &a, &[q]).unwrap();
    s.settle_runs(|_| true).unwrap();
    assert_eq!(why(&s, &b), None);
    s.answer(&a, &[Answer { selected: vec![], other: Some("this".into()) }]).unwrap();
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Running);
    assert_eq!(why(&s, &b).as_deref(), Some("waits for a free slot"));
    s.end_run(run.id, "exit 1").unwrap();
    assert_eq!(why(&s, &b), None);
}

#[test]
fn a_stopped_worktree_run_keeps_its_slot() {
    let mut s = setup(Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, ..all_on() });
    let a = add(&mut s, "a").reference;
    let b = add(&mut s, "b").reference;
    let run = claim_ref(&mut s, &a);
    s.set_run_folder(run.id, Path::new("/"), Some("kartaro/api-1")).unwrap();
    mv(&mut s, &agent("claude"), &a, Status::Doing);
    let q = Question { header: String::new(), question: "Which?".into(), options: vec![], multi_select: false };
    s.ask_human("claude", &a, &[q]).unwrap();
    s.settle_runs(|_| true).unwrap();
    s.cancel_run(&Actor::Human, run.id).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
    assert_eq!(why(&s, &b).as_deref(), Some("waits for a free slot"));
    s.settle_runs(|_| false).unwrap();
    assert_eq!(why(&s, &b), None);
}

#[test]
fn an_answered_run_keeps_the_shared_folder() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let run = claim(&mut s);
    s.set_run_folder(run.id, Path::new("/"), None).unwrap();
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    mv(&mut s, &Actor::Human, &r, Status::AwaitingHuman);
    s.end_run(run.id, "exit 0").unwrap();
    let urgent = NewTask { title: "b".into(), priority: Some(0), ..Default::default() };
    let b = s.create_task(&Actor::Human, "api", urgent).unwrap().reference;
    mv(&mut s, &Actor::Human, &r, Status::Doing);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &run), RunState::Queued);
    // The urgent card comes first in the order, but the folder has the changes of the first card.
    let all = s.run_candidates("api").unwrap();
    let blocked = |r: &str| all.iter().find(|c| c.reference == r).unwrap().blocked.clone();
    assert_eq!(blocked(&b).as_deref(), Some("waits for a free slot"));
    assert_eq!(blocked(&r), None);
}

#[test]
fn another_agent_waits_for_the_terminal_of_the_author() {
    let mut k = Kept::new("other-agent", false);
    let run = k.tick().unwrap();
    let talk = k.session(SessionOwner::Run(run.id));
    k.back();
    let c = dispatch::queue(&k.s, "api", &k.config).unwrap().remove(0);
    assert_eq!((c.rule, c.choice.agent.as_str()), (RuleKind::Changes, "pi"));
    assert_eq!(c.blocked.as_deref(), Some("waits for the terminal of claude to close"));
    // The conversation does not continue, so the board does not close its terminal.
    assert!(c.open_conversation().is_none());
    k.finish(&talk, 1);
    assert_eq!(k.blocked(), None);
}

/// Claims the card `r` in the shared folder and moves it to `doing`.
fn works(s: &mut Service, r: &str) -> Run {
    let run = claim_ref(s, r);
    s.set_run_folder(run.id, Path::new("/"), None).unwrap();
    mv(s, &agent("claude"), r, Status::Doing);
    run
}

/// The run asks, its process ends, and the human answers.
fn asks(s: &mut Service, r: &str, run: &Run) {
    mv(s, &Actor::Human, r, Status::AwaitingHuman);
    s.end_run(run.id, "exit 0").unwrap();
    mv(s, &Actor::Human, r, Status::Doing);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(s, run), RunState::Queued);
}

#[test]
fn two_runs_that_hold_the_folder_do_not_wait_for_each_other() {
    let mut s = setup(all_on());
    let (a, b) = (add(&mut s, "a").reference, add(&mut s, "b").reference);
    let first = works(&mut s, &a);
    s.end_run(first.id, "exit 1").unwrap();
    let second = works(&mut s, &b);
    s.retry_run(&Actor::Human, first.id, None).unwrap();
    asks(&mut s, &b, &second);
    assert_eq!((why(&s, &a), why(&s, &b)), (None, None));
    claim_ref(&mut s, &a);
    assert_eq!(why(&s, &b).as_deref(), Some("waits for a free slot"));
}

#[test]
fn a_run_that_holds_the_folder_goes_before_an_older_run_of_its_plan() {
    let mut s = setup(all_on());
    let r = one_agent_plan(&mut s, &["a", "b"]);
    let first = claim_ref(&mut s, &r[0]);
    s.end_run(first.id, "exit 1").unwrap();
    let second = works(&mut s, &r[1]);
    s.retry_run(&Actor::Human, first.id, None).unwrap();
    asks(&mut s, &r[1], &second);
    assert_eq!(why(&s, &r[1]), None);
    assert!(why(&s, &r[0]).is_some());
}

#[test]
fn a_card_for_a_human_does_not_hold_the_folder() {
    let mut s = setup(all_on());
    let (a, b) = (add(&mut s, "a").reference, add(&mut s, "b").reference);
    let run = works(&mut s, &a);
    asks(&mut s, &a, &run);
    assert_eq!(why(&s, &b).as_deref(), Some("waits for a free slot"));
    let up = TaskUpdate { human: Some(true), ..Default::default() };
    s.update_task(&Actor::Human, &a, up).unwrap();
    assert_eq!(why(&s, &b), None);
}

#[test]
fn a_new_card_does_not_start_on_old_work() {
    let dir = temp("old-work");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    // The branch of a deleted project with the same key.
    git(&repo, &["checkout", "-q", "-b", "kartaro/api-1"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "old"]);
    git(&repo, &["checkout", "-q", "main"]);

    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Worktree, ..all_on() }).unwrap();
    add(&mut s, "a");
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, Some("api".into()));
    assert!(d.tick(&mut s, &config::Config::default()).started.is_empty());
    let run = s.recent_runs(None, 1).unwrap().remove(0);
    assert_eq!(run.state, RunState::Failed);
    assert!(run.reason.contains("commits of an old card"), "{}", run.reason);
    assert!(!dir.join("worktrees/api-1").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_human_move_or_stop_cancels_the_run() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let run = claim(&mut s);
    mv(&mut s, &Actor::Human, &r, Status::Backlog);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
    // The slot is free after the end of the process.
    s.settle_runs(|_| false).unwrap();
    mv(&mut s, &Actor::Human, &r, Status::Todo);
    let run = claim(&mut s);
    assert!(s.cancel_run(&agent("claude"), run.id).is_err());
    s.cancel_run(&Actor::Human, run.id).unwrap();
    assert!(s.cancel_run(&Actor::Human, run.id).is_err());
    assert_eq!(state(&s, &run), RunState::Cancelled);
    assert!(first(&s).is_none());

    s.settle_runs(|_| false).unwrap();
    // The card leaves review with no verdict.
    mv(&mut s, &Actor::Human, &r, Status::Review);
    let run = claim(&mut s);
    mv(&mut s, &Actor::Human, &r, Status::Done);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
    assert!(s.retry_run(&Actor::Human, run.id, None).is_err());
}

#[test]
fn the_settings_are_checked() {
    let mut s = setup(Workflow::default());
    let r = add(&mut s, "a").reference;
    assert!(first(&s).is_none(), "all the rules are off by default");
    assert!(!s.workflow("api").unwrap().enabled());
    assert_eq!(s.count_rule_cards("api", RuleKind::Work).unwrap(), 1);
    assert_eq!(s.count_rule_cards("api", RuleKind::Changes).unwrap(), 0);
    assert!(s.set_workflow(&agent("claude"), "api", all_on()).is_err());
    let (parallel, runs, rounds) = (PARALLEL_RANGE, RUNS_RANGE, ROUNDS_RANGE);
    for (step, ok) in [(0, true), (1, false)] {
        for wf in [
            Workflow { max_parallel: parallel.start() - step, ..all_on() },
            Workflow { max_parallel: parallel.end() + step, ..all_on() },
            Workflow { max_runs: runs.start() - step, ..all_on() },
            Workflow { max_runs: runs.end() + step, ..all_on() },
            Workflow { review_rounds: rounds.start() - step, ..all_on() },
            Workflow { review_rounds: rounds.end() + step, ..all_on() },
        ] {
            assert_eq!(s.set_workflow(&Actor::Human, "api", wf.clone()).is_ok(), ok, "{wf:?}");
        }
    }
    s.set_workflow(&Actor::Human, "api", Workflow::default()).unwrap();
    let mut wf = all_on();
    wf.work.choice.effort = "very high".into();
    assert!(s.set_workflow(&Actor::Human, "api", wf).is_err());
    // The escalation agent is off by default, with 2 rounds.
    let saved = s.workflow("api").unwrap();
    assert_eq!((saved.escalation.agent.as_str(), saved.escalation_rounds), ("", 2));
    assert!(serde_json::from_str::<Workflow>("{}").unwrap().escalation.agent.is_empty());
    for (rounds, ok) in [(0, false), (1, true), (20, true), (21, false)] {
        // The rules stay off: the card in review below must not start.
        let wf = Workflow { escalation_rounds: rounds, escalation: AgentChoice::of("pi"), ..Workflow::default() };
        assert_eq!(s.set_workflow(&Actor::Human, "api", wf).is_ok(), ok, "{rounds}");
    }
    let mut wf = all_on();
    wf.escalation = AgentChoice { member: Some(1), ..AgentChoice::of("pi") };
    assert!(s.set_workflow(&Actor::Human, "api", wf).is_err());
    // A card that was in review before the rule does not start.
    mv(&mut s, &Actor::Human, &r, Status::Review);
    common::next_second();
    s.set_workflow(&Actor::Human, "api", all_on()).unwrap();
    assert!(first(&s).is_none());
    assert!(RuleKind::parse("x").is_err() && RunState::parse("x").is_err() && Verdict::parse("x").is_err());
    assert_eq!(Verdict::parse("approve").unwrap(), Verdict::Approve);
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_card_has_its_own_worktree() {
    let dir = temp("worktree");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);

    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let id = format!("path:{}", repo.display());
    s.link_repo("api", &id, Some(&repo)).unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Worktree, ..all_on() }).unwrap();
    let a = add(&mut s, "a").reference;
    let b = NewTask { title: "b".into(), waits_on: vec![a.clone()], ..Default::default() };
    s.create_task(&Actor::Human, "api", b).unwrap();

    // `true` is the process: this test starts no agent.
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, Some("api".into()));
    let started = d.tick(&mut s, &config::Config::default()).started;
    assert_eq!(started.len(), 1);
    let run = s.run(started[0].0.id).unwrap();
    assert_eq!(run.branch.as_deref(), Some("kartaro/api-1"));
    let folder = PathBuf::from(run.folder.unwrap());
    assert!(
        std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id)))
            .unwrap()
            .replace('\\', "/")
            .contains("worktrees/api-1")
    );
    // The worktree has no remote, and it is still the folder of the project.
    assert_eq!(s.resolve_project(&folder).unwrap().unwrap().key, "api");

    // A dependency that is done but not merged stops the next card.
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    std::fs::write(folder.join("left"), "x").unwrap();
    mv(&mut s, &Actor::Human, &a, Status::Done);
    assert!(d.tick(&mut s, &config::Config::default()).started.is_empty());
    assert_eq!(
        dispatch::queue(&s, "api", &config::Config::default()).unwrap()[0].blocked.as_deref(),
        Some("merge kartaro/api-1 first")
    );
    // The folder has a file with no commit, so it stays and the log says so one time.
    assert!(folder.exists());
    assert!(d.tick(&mut s, &config::Config::default()).errors.is_empty());
    assert_eq!(s.task_detail(&a).unwrap().logs.len(), 1);

    std::fs::remove_file(folder.join("left")).unwrap();
    git(&repo, &["merge", "-q", "kartaro/api-1"]);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    assert_eq!(d.tick(&mut s, &config::Config::default()).started.len(), 1);
    assert!(!folder.exists(), "the folder goes, the branch stays");
    git(&repo, &["rev-parse", "--verify", "kartaro/api-1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A git repository in `dir/repo` with one commit on `main`.
fn repo_in(dir: &Path) -> PathBuf {
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    repo
}

/// The commit of a branch or of `HEAD`.
fn head(dir: &Path, reference: &str) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["rev-parse", reference]).output().unwrap();
    assert!(out.status.success(), "git rev-parse {reference}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A project in worktrees, with `main` as base, one run at a time, and a plan with `items`. `shared`:
/// the plan has many agents and shares one branch. `false`: one agent.
fn plan_project(dir: &Path, repo: &Path, items: &[PlanItem], shared: bool) -> Service {
    plan_project_with(dir, repo, items, !shared, false)
}

/// A project as `plan_project`. `same_agent`: one agent does all the cards. `legacy`: the plan keeps
/// the old flow with the column off, as a plan approved before the new flow.
fn plan_project_with(dir: &Path, repo: &Path, items: &[PlanItem], same_agent: bool, legacy: bool) -> Service {
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(repo)).unwrap();
    let wf = Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, base_branch: "main".into(), ..all_on() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("pi")).unwrap().id;
    s.propose_plan(&agent("pi"), id, None, items).unwrap();
    s.approve_plan(&Actor::Human, id, "", items, Status::Todo, same_agent).unwrap();
    if legacy {
        rusqlite::Connection::open(dir.join("kartaro.db"))
            .unwrap()
            .execute("UPDATE plans SET shared_branch = 0 WHERE id = ?1", [id])
            .unwrap();
    }
    s
}

/// Starts the cards that can start, then ends their runs. `true` is the process: the tests start no agent.
fn tick(dir: &Path, s: &mut Service) -> Vec<Run> {
    // The process of `true` ends at once. A run that waits for the human ends before the tick, so its
    // slot is free. A run that starts ends after the tick.
    s.settle_runs(|_| false).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.to_path_buf(), platform::posix_program("true"), true, Some("api".into()));
    let started = d.tick(s, &config::Config::default()).started.into_iter().map(|(run, _)| run).collect();
    s.settle_runs(|_| false).unwrap();
    started
}

/// The cards of a plan with the titles `titles`.
fn items(titles: &[&str]) -> Vec<PlanItem> {
    titles.iter().map(|t| PlanItem { title: (*t).into(), ..Default::default() }).collect()
}

/// The card of `run` writes `file` with `text` and commits it.
fn commit_file(run: &Run, file: &str, text: &str) {
    let folder = PathBuf::from(run.folder.clone().unwrap());
    std::fs::write(folder.join(file), text).unwrap();
    git(&folder, &["add", file]);
    git(&folder, &["commit", "-q", "-m", file]);
}

/// Puts the code of the branch `from` in the branch `to`, with no checkout.
fn put(repo: &Path, from: &str, to: &str) {
    git(repo, &["fetch", "-q", ".", &format!("{from}:{to}")]);
}

/// Commits `file` with `text` in `repo` (the checked out branch).
fn commit_main(repo: &Path, file: &str, text: &str) {
    std::fs::write(repo.join(file), text).unwrap();
    git(repo, &["add", file]);
    git(repo, &["commit", "-q", "-m", "base"]);
}

#[test]
fn the_cards_of_a_plan_share_one_branch() {
    let dir = temp("plan-branch");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let a = s.run(started[0].id).unwrap();
    // The card keeps its worktree and its branch. The plan has only a branch, at the base.
    assert_eq!(a.branch.as_deref(), Some("kartaro/api-1"));
    assert!(Path::new(a.folder.as_deref().unwrap()).ends_with("worktrees/api-1"));
    assert_eq!(head(&repo, "kartaro/api-plan1"), head(&repo, "main"));
    assert!(!dir.join("worktrees/api-plan1").exists());

    // The code of the first card goes into the branch of the plan.
    commit_file(&a, "a.txt", "a");
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);

    // The plan started, so its branch with its own commits is not old work. The second card
    // starts there, with the code of the first.
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let b = s.run(started[0].id).unwrap();
    assert_eq!(b.branch.as_deref(), Some("kartaro/api-2"));
    let folder = PathBuf::from(b.folder.unwrap());
    assert_eq!(std::fs::read_to_string(folder.join("a.txt")).unwrap(), "a");
    assert_eq!(head(&folder, "HEAD"), head(&repo, "kartaro/api-plan1"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Kartaro runs the check later only for a card with its own branch.
#[test]
fn a_card_that_shares_its_folder_or_branch_has_its_check_before_the_move() {
    for (concurrency, same_agent, later) in [
        (Concurrency::Worktree, false, true),
        (Concurrency::Worktree, true, false),
        (Concurrency::Sequential, false, false),
    ] {
        let dir = temp(&format!("check-{concurrency:?}-{same_agent}"));
        let repo = repo_in(&dir);
        let mut s = plan_project_with(&dir, &repo, &items(&["a", "b"]), same_agent, false);
        let wf = Workflow { concurrency, ..s.workflow("api").unwrap() };
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        s.set_check(
            &Actor::Human,
            "api",
            &[kartaro_core::CheckItem { command: ("true").to_string(), timeout_s: 60 }],
            kartaro_core::CheckMode::Sequential,
            kartaro_core::CheckOnFailure::Stop,
        )
        .unwrap();
        let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        let run = d.tick(&mut s, &config::Config::default()).started.remove(0).0;
        commit_file(&run, "a.txt", "a");
        let folder = PathBuf::from(run.folder.clone().unwrap());
        let code = repo::snapshot(&folder, &CodeSpec::Commits(vec!["HEAD".into()])).unwrap();
        let up = TaskUpdate { status: Some(Status::Review), code: Some(CodeChange::Round(code)), ..Default::default() };
        let author = Actor::Agent(run.choice.agent);
        assert_eq!(s.check_for(&author, "api#1", &up).unwrap().is_none(), later, "{concurrency:?} {same_agent}");
        assert_eq!(s.update_task(&author, "api#1", up).is_ok(), later);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// "Run agent" on a card of the plan counts as a start of the plan.
#[test]
fn a_run_agent_start_counts_as_the_start_of_the_plan() {
    let dir = temp("plan-agent-start");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    // "Run agent" on card 1 makes its worktree and saves its branch with no run.
    let folder = dispatch::card_folder(&s, &dir, "api#1", None).unwrap();
    let task = s.task("api#1").unwrap();
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute(
            "INSERT INTO agent_sessions (project_id, kind, task_id, agent, session, folder, created_at, started_at, branch) \
             VALUES (?1, 'task', ?2, 'claude', '', ?3, 0, 0, 'kartaro/api-1')",
            (task.project_id, task.id, folder.to_string_lossy()),
        )
        .unwrap();
    // The branch of the plan has a commit of the work of "Run agent". It is not old work.
    std::fs::write(folder.join("a.txt"), "a").unwrap();
    git(&folder, &["add", "a.txt"]);
    git(&folder, &["commit", "-q", "-m", "a"]);
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);

    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let b = s.run(started[0].id).unwrap();
    assert!(PathBuf::from(b.folder.unwrap()).ends_with("worktrees/api-2"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_first_card_of_the_plan_does_not_start_on_an_old_branch() {
    let dir = temp("plan-old-branch");
    let repo = repo_in(&dir);
    // The branch of a deleted plan with the same ID.
    git(&repo, &["checkout", "-q", "-b", "kartaro/api-plan1"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "old"]);
    git(&repo, &["checkout", "-q", "main"]);
    let old = head(&repo, "kartaro/api-plan1");
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, Some("api".into()));
    assert!(d.tick(&mut s, &config::Config::default()).started.is_empty());
    let run = s.recent_runs(None, 1).unwrap().remove(0);
    assert_eq!(run.state, RunState::Failed);
    assert!(run.reason.contains("commits of an old card"), "{}", run.reason);
    assert!(!dir.join("worktrees/api-1").exists());
    assert_eq!(head(&repo, "kartaro/api-plan1"), old, "the old branch stays as it is");

    // The human deletes the old branch and moves the card. The plan makes its branch at the base.
    git(&repo, &["branch", "-D", "kartaro/api-plan1"]);
    mv(&mut s, &Actor::Human, "api#1", Status::Backlog);
    mv(&mut s, &Actor::Human, "api#1", Status::Todo);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().branch.as_deref(), Some("kartaro/api-1"));
    assert_eq!(head(&repo, "kartaro/api-plan1"), head(&repo, "main"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_of_the_plan_waits_for_the_code_of_its_dependency_in_the_plan_branch() {
    let dir = temp("plan-inside");
    let repo = repo_in(&dir);
    let mut items = items(&["a", "b"]);
    items[1].waits_on = vec![1];
    let mut s = plan_project(&dir, &repo, &items, true);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    commit_file(&s.run(started[0].id).unwrap(), "a.txt", "a");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);

    // The code of the dependency is not in the branch of the plan. The base branch is not in the check.
    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(why(&s, "api#2").as_deref(), Some("merge kartaro/api-1 first"));
    assert_eq!(next(&s), None);
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let b = s.run(started[0].id).unwrap();
    assert_eq!(b.branch.as_deref(), Some("kartaro/api-2"));
    assert!(PathBuf::from(b.folder.unwrap()).join("a.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_out_of_the_plan_waits_for_the_plan_in_the_base() {
    let dir = temp("plan-outside");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a"]), true);
    let c = NewTask { title: "c".into(), waits_on: vec!["api#1".into()], ..Default::default() };
    s.create_task(&Actor::Human, "api", c).unwrap();
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    commit_file(&s.run(started[0].id).unwrap(), "a.txt", "a");
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);

    // The plan is not in the base branch. The dependency of the other card is the plan.
    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(why(&s, "api#2").as_deref(), Some("merge kartaro/api-plan1 first"));
    assert_eq!(next(&s), None);
    git(&repo, &["merge", "-q", "kartaro/api-plan1"]);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let c = s.run(started[0].id).unwrap();
    // The card out of the plan starts at the base, in its own branch.
    assert_eq!(c.branch.as_deref(), Some("kartaro/api-2"));
    assert!(PathBuf::from(c.folder.unwrap()).join("a.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_of_the_plan_waits_for_a_merge_into_the_plan_branch() {
    let dir = temp("plan-base");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let x = add(&mut s, "x").reference;
    s.update_task(&Actor::Human, &x, TaskUpdate { priority: Some(Some(3)), ..Default::default() }).unwrap();
    let up = TaskUpdate { waits_on: Some(vec![x.clone()]), ..Default::default() };
    s.update_task(&Actor::Human, "api#2", up).unwrap();
    // The plan makes its branch at the base, before the other card is in the base.
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().reference, x);
    commit_file(&s.run(started[0].id).unwrap(), "x.txt", "x");
    mv(&mut s, &Actor::Human, &x, Status::Done);

    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(why(&s, "api#2").as_deref(), Some("merge kartaro/api-3 first"));
    git(&repo, &["merge", "-q", "kartaro/api-3"]);
    // The base is not in the branch of the plan: the card waits for that merge.
    assert_eq!(why(&s, "api#2").as_deref(), Some("merge main into kartaro/api-plan1 first"));
    assert_eq!(next(&s), None);
    // The dispatcher merges the base into the plan branch, and the card starts.
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let b = s.run(started[0].id).unwrap();
    let folder = PathBuf::from(b.folder.unwrap());
    assert!(folder.join("x.txt").exists());
    assert_eq!(head(&repo, "kartaro/api-plan1"), head(&folder, "HEAD"));
    let parents = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-list", "--parents", "-n", "1", "kartaro/api-plan1"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&parents.stdout).split_whitespace().count(), 3, "a merge commit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_conflict_keeps_the_plan_branch_and_the_card_waits() {
    let dir = temp("plan-update-conflict");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let x = add(&mut s, "x").reference;
    s.update_task(&Actor::Human, &x, TaskUpdate { priority: Some(Some(3)), ..Default::default() }).unwrap();
    let up = TaskUpdate { waits_on: Some(vec![x.clone()]), ..Default::default() };
    s.update_task(&Actor::Human, "api#2", up).unwrap();
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let a = s.run(started[0].id).unwrap();
    commit_file(&a, "a.txt", "plan");
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().reference, x);
    commit_file(&s.run(started[0].id).unwrap(), "a.txt", "base");
    mv(&mut s, &Actor::Human, &x, Status::Done);
    git(&repo, &["merge", "-q", "kartaro/api-3"]);

    let before = head(&repo, "kartaro/api-plan1");
    let events = || {
        rusqlite::Connection::open(dir.join("kartaro.db"))
            .unwrap()
            .query_row("SELECT COUNT(*) FROM events WHERE kind = 'plan.changed'", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let count = events();
    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(head(&repo, "kartaro/api-plan1"), before, "the branch does not change");
    assert_eq!(why(&s, "api#2").as_deref(), Some("merge main into kartaro/api-plan1 first: a.txt"));
    assert_eq!(events(), count + 1);
    let files: String = rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .query_row("SELECT conflict_files FROM plans WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(files, r#"["a.txt"]"#);

    // The commits did not change: the dispatcher does not try the conflict again.
    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(head(&repo, "kartaro/api-plan1"), before);
    assert_eq!(events(), count + 1);

    // The base changes to the code of the plan: the update succeeds and the card starts.
    commit_main(&repo, "a.txt", "plan");
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().reference, "api#2");
    let files: String = rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .query_row("SELECT conflict_files FROM plans WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert!(files.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_update_waits_for_the_merge_queue() {
    let dir = temp("plan-update-lock");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let x = add(&mut s, "x").reference;
    s.update_task(&Actor::Human, &x, TaskUpdate { priority: Some(Some(3)), ..Default::default() }).unwrap();
    let up = TaskUpdate { waits_on: Some(vec![x.clone()]), ..Default::default() };
    s.update_task(&Actor::Human, "api#2", up).unwrap();
    let started = tick(&dir, &mut s);
    let a = s.run(started[0].id).unwrap();
    commit_file(&a, "a.txt", "plan");
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    let started = tick(&dir, &mut s);
    commit_file(&s.run(started[0].id).unwrap(), "x.txt", "x");
    mv(&mut s, &Actor::Human, &x, Status::Done);
    git(&repo, &["merge", "-q", "kartaro/api-3"]);

    std::fs::create_dir_all(dir.join("runs")).unwrap();
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("runs/merge-api.lock"))
        .unwrap();
    file.lock().unwrap();
    let before = head(&repo, "kartaro/api-plan1");
    // The automatic update waits: the branch and the cause do not change.
    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(head(&repo, "kartaro/api-plan1"), before);
    assert_eq!(why(&s, "api#2").as_deref(), Some("merge main into kartaro/api-plan1 first"));
    // A human request gives a clear error while the merge queue works.
    let error = s.update_plan_branch(&Actor::Human, 1).unwrap_err().to_string();
    assert!(error.contains("a merge of api works already"), "{error}");
    drop(file);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().reference, "api#2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_human_can_update_the_plan_branch() {
    let dir = temp("plan-update-human");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let started = tick(&dir, &mut s);
    let a = s.run(started[0].id).unwrap();
    commit_file(&a, "a.txt", "plan");
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    commit_main(&repo, "base.txt", "base");
    let count: i64 = rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM events WHERE kind = 'plan.changed'", [], |r| r.get(0))
        .unwrap();
    let update = s.update_plan_branch(&Actor::Human, 1).unwrap();
    assert_eq!(update.base, "main");
    assert_eq!(update.branch, "kartaro/api-plan1");
    assert!(update.new_commit && update.conflicts.is_empty());
    assert_eq!(head(&repo, "kartaro/api-plan1"), update.commit);
    let out = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["merge-base", "--is-ancestor", "main", "kartaro/api-plan1"])
        .status()
        .unwrap();
    assert!(out.success());
    let after: i64 = rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM events WHERE kind = 'plan.changed'", [], |r| r.get(0))
        .unwrap();
    assert!(after > count);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_update_checks_the_request() {
    let dir = temp("plan-update-errors");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let error = s.update_plan_branch(&agent("pi"), 1).unwrap_err().to_string();
    assert!(error.contains("agents cannot update the plan branch"), "{error}");
    let started = tick(&dir, &mut s);
    let a = s.run(started[0].id).unwrap();
    commit_file(&a, "a.txt", "plan");
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    commit_main(&repo, "a.txt", "plan");
    let error = s.update_plan_branch(&Actor::Human, 1).unwrap_err().to_string();
    assert!(error.contains("the branch kartaro/api-plan1 already has the code of main"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_human_update_rejects_a_branch_already_in_the_base() {
    let dir = temp("plan-update-in-base");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    assert_eq!(tick(&dir, &mut s).len(), 1);
    commit_main(&repo, "base.txt", "base");
    let error = s.update_plan_branch(&Actor::Human, 1).unwrap_err().to_string();
    assert!(error.contains("the branch kartaro/api-plan1 is already in main"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_with_one_agent_has_no_branch_to_update() {
    let dir = temp("plan-update-single");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a"]), false);
    assert!(tick(&dir, &mut s).len() == 1);
    let error = s.update_plan_branch(&Actor::Human, 1).unwrap_err().to_string();
    assert!(error.contains("plan 1 has no branch"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cards_of_a_plan_wait_when_the_project_leaves_worktrees() {
    let dir = temp("plan-mode");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    assert_eq!(tick(&dir, &mut s).len(), 1);
    mv(&mut s, &Actor::Human, "api#1", Status::Done);

    // The branch of the plan exists. With no worktrees, the other card cannot start there.
    let wf = Workflow { concurrency: Concurrency::Sequential, ..s.workflow("api").unwrap() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert!(tick(&dir, &mut s).is_empty());
    assert_eq!(
        why(&s, "api#2").as_deref(),
        Some("the plan has its branch kartaro/api-plan1; use worktrees again, or archive the cards of the plan")
    );
    assert_eq!(next(&s), None);

    // The project uses worktrees again: the card starts in its worktree.
    let wf = Workflow { concurrency: Concurrency::Worktree, ..s.workflow("api").unwrap() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().branch.as_deref(), Some("kartaro/api-2"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no base branch, no card waits on a merge. A card of a plan with its branch stays the next card.
#[test]
fn a_card_of_the_plan_stays_the_next_card_with_no_base_branch() {
    let dir = temp("plan-no-base");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b"]), true);
    let started = tick(&dir, &mut s);
    commit_file(&s.run(started[0].id).unwrap(), "f", "a");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    // The process of the first card ends: its slot is free.
    s.settle_runs(|_| false).unwrap();
    let wf = Workflow { base_branch: "nope".into(), ..s.workflow("api").unwrap() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert_eq!(why(&s, "api#2").as_deref(), Some("the base branch nope does not exist"));
    assert_eq!(next(&s), Some(s.task("api#2").unwrap().id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_with_no_shared_branch_keeps_the_old_flow() {
    let dir = temp("plan-no-branch");
    let repo = repo_in(&dir);
    let mut s = plan_project_with(&dir, &repo, &items(&["a", "b"]), false, true);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(s.run(started[0].id).unwrap().branch.as_deref(), Some("kartaro/api-1"));
    let has = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-parse", "--verify", "-q", "kartaro/api-plan1"])
        .output()
        .unwrap()
        .status
        .success();
    assert!(!has, "the plan makes no branch");

    // With no worktrees, the other card starts in the folder of the project, with no branch.
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    let wf = Workflow { concurrency: Concurrency::Sequential, ..s.workflow("api").unwrap() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let b = s.run(started[0].id).unwrap();
    assert!(b.branch.is_none());
    assert_eq!(PathBuf::from(b.folder.unwrap()).canonicalize().unwrap(), repo.canonicalize().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cards_of_a_plan_are_compared_with_the_plan_branch() {
    let dir = temp("plan-conflicts");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a", "b", "c"]), true);
    // No reviewer starts: the cards stay in review with the code of their work.
    let mut wf = s.workflow("api").unwrap();
    wf.review.enabled = false;
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let look = |s: &Service| conflicts::Detector::default().look(s).unwrap().clone();
    let started = tick(&dir, &mut s);
    commit_file(&s.run(started[0].id).unwrap(), "f", "a");
    mv(&mut s, &Actor::Human, "api#1", Status::Review);
    // The code of the first card is in the branch of the plan. The second card continues it.
    put(&repo, "kartaro/api-1", "kartaro/api-plan1");
    let started = tick(&dir, &mut s);
    commit_file(&s.run(started[0].id).unwrap(), "f", "b");
    mv(&mut s, &Actor::Human, "api#2", Status::Review);
    assert!(look(&s).is_empty(), "the second card starts from the work of the first");

    // The third card starts from the branch of the plan too. It changes the file of the second card.
    let started = tick(&dir, &mut s);
    commit_file(&s.run(started[0].id).unwrap(), "f", "c");
    mv(&mut s, &Actor::Human, "api#3", Status::Review);
    let found = look(&s);
    assert_eq!(found[&s.task("api#2").unwrap().id][0].text(), "Conflicts with api#3: f");
    assert_eq!(found[&s.task("api#3").unwrap().id][0].text(), "Conflicts with api#2: f");
    assert!(!found.contains_key(&s.task("api#1").unwrap().id), "the first card is in the plan");
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Run agent" on a card uses the same worktree as the workflow.
#[test]
fn run_agent_works_in_the_worktree_of_the_card() {
    let dir = temp("run-agent-worktree");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let task = add(&mut s, "a");
    let owner = SessionOwner::Task(task.id);
    let r = task.reference.as_str();
    let start = |s: &mut Service, folder: &Path| {
        let (template, mode) = ("claude {prompt}", RunMode::Kartaro);
        session::prepare(s, owner, "claude", template, mode, folder, false, None).unwrap();
        s.last_session(owner).unwrap().unwrap()
    };

    // Without worktrees, the agent works in the folder of the repository.
    let folder = dispatch::card_folder(&s, &dir, r, None).unwrap();
    assert_eq!(folder, repo);
    assert_eq!(start(&mut s, &folder).branch, None);

    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Worktree, ..all_on() }).unwrap();
    let folder = dispatch::card_folder(&s, &dir, r, None).unwrap();
    assert!(folder.ends_with("worktrees/api-1") && folder.is_dir());
    let open = start(&mut s, &folder);
    assert_eq!(open.branch.as_deref(), Some("kartaro/api-1"));

    // The setup of the project runs in the worktree. A failure goes to the work log.
    s.set_setup(&Actor::Human, "api", "exit 3", 60).unwrap();
    assert!(dispatch::exec_session_setup(&mut s, &dir, open.id).is_err());
    assert_eq!(s.task_detail(r).unwrap().logs.len(), 1);
    s.set_setup(&Actor::Human, "api", "git branch --show-current > ../name", 60).unwrap();
    dispatch::exec_session_setup(&mut s, &dir, open.id).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("worktrees/name")).unwrap().trim(), "kartaro/api-1");

    // The branch has a commit of "Run agent": the workflow and the merge know it.
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    assert_eq!(dispatch::card_folder(&s, &dir, r, None).unwrap(), folder);
    mv(&mut s, &Actor::Human, r, Status::Review);
    assert_eq!(s.review_branches().unwrap()[&task.id].branch, "kartaro/api-1");

    // The folder of a finished card goes after the end of the agent. "Continue" makes it again.
    mv(&mut s, &Actor::Human, r, Status::Done);
    assert!(s.finished_worktrees().unwrap().is_empty());
    session::end(&mut s, open.id).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    d.tick(&mut s, &config::Config::default());
    assert!(!folder.exists());
    assert_eq!(dispatch::card_folder(&s, &dir, r, Some(&open)).unwrap(), folder);
    assert!(folder.is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project with a folder and the agent `fake`, a script that runs `body`.
fn with_agent(name: &str, body: &str, headless: bool) -> (PathBuf, Service, config::Config) {
    let dir = temp(name);
    let fake = dir.join("fake.sh");
    std::fs::write(&fake, body).unwrap();
    let command = format!("/bin/sh {} {{prompt}}", fake.display()).replace('\\', "/");
    let toml = format!("[agent_commands.fake]\nheadless = \"{command}\"\nterminal = \"{command}\"\n");
    std::fs::write(dir.join("config.toml"), toml).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = Rule {
        enabled: true,
        mode: headless.then_some(RunMode::Headless),
        choice: AgentChoice::of("fake"),
        ..Default::default()
    };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    add(&mut s, "a");
    let config = config::load(&dir).unwrap();
    (dir, s, config)
}

fn dispatcher(dir: &Path, exe: &str, terminals: bool) -> dispatch::Dispatcher {
    dispatch::Dispatcher::new(dir.to_path_buf(), exe.into(), terminals, None)
}

/// `{moves}` says what the agent can do with the settings of the project.
#[test]
fn the_moves_of_a_run_follow_the_settings() {
    let mut s = setup(Workflow { review_rounds: 1, max_runs: 9, ..all_on() });
    let r = add(&mut s, "a").reference;
    let (author, reviewer) = (agent("claude"), agent("codex"));
    let set = |s: &mut Service, change: &dyn Fn(&mut Workflow)| {
        let mut wf = s.workflow("api").unwrap();
        change(&mut wf);
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
    };

    let work = claim(&mut s);
    let text = s.run_moves(&work).unwrap();
    assert!(text.contains("Then an agent reviews") && text.contains("Kartaro refuses them"), "{text}");
    assert!(!text.contains("runs the check"), "{text}");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("make check").to_string(), timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    s.set_agents_can_finish("api", true).unwrap();
    set(&mut s, &|wf| wf.review.enabled = false);
    let text = s.run_moves(&work).unwrap();
    assert!(text.contains("the check `make check`") && text.contains("Then the human reviews"), "{text}");
    assert!(text.contains("the project permits them"), "{text}");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("").to_string(), timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    s.set_agents_can_finish("api", false).unwrap();
    set(&mut s, &|wf| wf.review.enabled = true);

    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.settle_runs(|_| false).unwrap();
    let review = claim(&mut s);
    let text = s.run_moves(&review).unwrap();
    assert!(text.contains("goes back to todo") && text.contains("the human decides about the merge"), "{text}");
    set(&mut s, &|wf| wf.auto_approve = true);
    assert!(s.run_moves(&review).unwrap().contains("Kartaro can merge"));
    set(&mut s, &|wf| wf.changes.enabled = false);
    assert!(s.run_moves(&review).unwrap().contains("stays in review with your comment"));
    set(&mut s, &|wf| wf.changes.enabled = true);

    // The round is used, so the same verdict has a different result.
    s.review_task(&reviewer, &r, Verdict::Changes, "wrong", None, &[]).unwrap();
    s.end_run(review.id, "exit 0").unwrap();
    let changes = claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.end_run(changes.id, "").unwrap();
    let last = claim(&mut s);
    assert!(s.run_moves(&last).unwrap().contains("stays in review with your comment"));
}

/// The moves of the reviewer name the check that passed on the latest code round, and only that check.
#[test]
fn the_moves_of_the_reviewer_name_the_passed_check() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let author = agent("claude");
    // A move to `review` with a new code round. `check`: the seconds of the passed check, when there was one.
    let send = |s: &mut Service, check: Option<u32>| {
        s.update_task(
            &author,
            &r,
            TaskUpdate { status: Some(Status::Review), code: Some(round()), check, ..Default::default() },
        )
        .unwrap();
    };
    // The card goes back to `todo` and its review run ends.
    let back = |s: &mut Service| {
        mv(s, &Actor::Human, &r, Status::Todo);
        s.settle_runs(|_| false).unwrap();
    };
    const LINE: &str = "Do not run that command again";

    // No check command: the check of the move is not saved, so the moves name no check.
    claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    send(&mut s, Some(42));
    s.settle_runs(|_| false).unwrap();
    let review = claim(&mut s);
    assert_eq!(review.rule, RuleKind::Review);
    assert!(!s.run_moves(&review).unwrap().contains(LINE), "{}", s.run_moves(&review).unwrap());

    // The check passed on the latest code round: the moves give its command and its time.
    back(&mut s);
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("make check").to_string(), timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    mv(&mut s, &author, &r, Status::Doing);
    send(&mut s, Some(42));
    let review = claim(&mut s);
    assert_eq!(review.rule, RuleKind::Review);
    let text = s.run_moves(&review).unwrap();
    assert!(text.contains("The check `make check` passed on the latest code round (42 s)"), "{text}");
    assert!(text.contains(LINE) && text.contains("Run only a specific test"), "{text}");

    // A check of an old round: the author sent new code, so the moves name no check.
    back(&mut s);
    s.update_task(&author, &r, TaskUpdate { code: Some(round()), ..Default::default() }).unwrap();
    let checks: Vec<_> = s.task_detail(&r).unwrap().rounds.into_iter().map(|round| round.check_secs).collect();
    assert_eq!(checks, [None, Some(42), None]);
    mv(&mut s, &Actor::Human, &r, Status::Review);
    let review = claim(&mut s);
    assert_eq!(review.rule, RuleKind::Review);
    assert!(!s.run_moves(&review).unwrap().contains(LINE), "{}", s.run_moves(&review).unwrap());
}

/// When the card has open steps, the moves of the author ask to mark them.
#[test]
fn the_moves_of_the_author_ask_for_the_open_steps() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let step = |done| Step { text: "s".into(), done };
    let set = |s: &mut Service, steps: Vec<Step>| {
        s.update_task(&Actor::Human, &r, TaskUpdate { steps: Some(steps), ..Default::default() }).unwrap();
    };
    let text = |s: &Service, run: &Run| s.run_moves(run).unwrap();

    let work = claim(&mut s);
    assert!(!text(&s, &work).contains("open steps"), "{}", text(&s, &work));

    // Two open steps: the line counts them.
    set(&mut s, vec![step(false), step(false)]);
    let moves = text(&s, &work);
    assert!(moves.contains("This card has 2 open steps. Mark each step as done with `update_task`"), "{moves}");

    // All the steps done: no line.
    set(&mut s, vec![step(true), step(true)]);
    assert!(!text(&s, &work).contains("open steps"), "{}", text(&s, &work));
}

#[test]
fn a_run_gets_its_moves_and_the_call_of_get_task() {
    let (dir, mut s, config) = with_agent("moves", "exit 0\n", true);
    let (run, _) = dispatcher(&dir, &nothing(), false).tick(&mut s, &config).started.remove(0);
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(script.contains(r#"get_task {"id": "api#1"}"#), "{script}");
    assert!(script.contains("The moves of this card") && !script.contains("{moves}"), "{script}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_run_uses_the_project_instructions_only_with_the_field() {
    let (dir, mut s, config) = with_agent("instructions-default", "exit 0\n", true);
    s.set_project_instructions(&Actor::Human, "api", "Follow AGENTS.md.").unwrap();
    let (run, _) = dispatcher(&dir, &nothing(), false).tick(&mut s, &config).started.remove(0);
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(script.contains("Instructions of the project:\nFollow AGENTS.md."), "{script}");
    let _ = std::fs::remove_dir_all(&dir);

    let (dir, mut s, config) = with_agent("instructions-rule", "exit 0\n", true);
    s.set_project_instructions(&Actor::Human, "api", "Follow AGENTS.md.").unwrap();
    let rule = Rule {
        enabled: true,
        mode: Some(RunMode::Headless),
        prompt: "Do {ref} my way".into(),
        choice: AgentChoice::of("fake"),
    };
    let wf = s.workflow("api").unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { work: rule, ..wf }).unwrap();
    let (run, _) = dispatcher(&dir, &nothing(), false).tick(&mut s, &config).started.remove(0);
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(script.contains("Do api#1 my way"), "{script}");
    assert!(!script.contains("Follow AGENTS.md.") && !script.contains("Instructions of the project"), "{script}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_terminal_run_ends_and_starts_again_in_its_folder() {
    let (dir, mut s, mut config) = with_agent("terminal", "exit 3\n", false);
    config.set_prompt(PromptKind::Work, "Do {ref} my way").unwrap();
    // Another project, or a caller with no terminals, starts nothing.
    s.create_project("web", "Web").unwrap();
    let mut other = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, Some("web".into()));
    assert!(other.tick(&mut s, &config).started.is_empty());
    assert!(dispatcher(&dir, &nothing(), false).tick(&mut s, &config).started.is_empty());

    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, program) = d.tick(&mut s, &config).started.remove(0);
    assert_eq!(program, (nothing(), vec!["run-exec".to_string(), run.id.to_string()]));
    dispatch::exec(&mut s, &dir, run.id).unwrap();
    let ended = s.run(run.id).unwrap();
    assert_eq!(ended.state, RunState::Failed);
    assert!(ended.reason.contains("exit 3"), "{}", ended.reason);

    s.retry_run(&Actor::Human, run.id, None).unwrap();
    let (again, _) = d.tick(&mut s, &config).started.remove(0);
    assert_eq!((again.id, again.folder), (run.id, ended.folder));
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(script.contains("Do api#1 my way\n\nYou worked on this task before"), "{script}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An agent with a child. Git Bash has its own process IDs, and `winpid` has the ID of Windows.
const CHILD: &str =
    "sleep 60 &\nid=$(cat /proc/$!/winpid 2> /dev/null || echo $!)\necho $id > \"$(dirname \"$0\")/pid\"\nwait\n";

#[test]
fn a_cancel_stops_a_headless_agent_and_its_children() {
    stops_the_agent("cancel", |s, run| {
        s.cancel_run(&Actor::Human, run.id).unwrap();
        assert_eq!(state(s, run), RunState::Cancelled);
    });
}

#[test]
fn a_delete_of_the_card_or_the_project_stops_its_agent() {
    stops_the_agent("delete-card", |s, run| s.delete_task(&Actor::Human, &run.reference).unwrap());
    stops_the_agent("delete-project", |s, run| s.delete_project(&Actor::Human, &run.project, true).unwrap());
}

/// Starts a headless agent, calls `stop` and waits for the end of the agent and its child.
fn stops_the_agent(name: &str, stop: impl FnOnce(&mut Service, &Run)) {
    let (dir, mut s, config) = with_agent(name, CHILD, true);
    let (run, _) = dispatcher(&dir, &nothing(), false).tick(&mut s, &config).started.remove(0);
    let home = dir.clone();
    let id = run.id;
    let process = std::thread::spawn(move || {
        dispatch::exec(&mut Service::open(&home.join("kartaro.db")).unwrap(), &home, id).unwrap();
    });
    let start = std::time::Instant::now();
    let pid = loop {
        match std::fs::read_to_string(dir.join("pid")) {
            Ok(pid) if pid.ends_with('\n') => break pid.trim().to_string(),
            _ => assert!(start.elapsed().as_secs() < 20, "the agent did not start"),
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    stop(&mut s, &run);
    process.join().unwrap();
    assert!(start.elapsed().as_secs() < 30, "the agent did not stop");
    // The system can need a moment to collect it. A zombie is already stopped.
    let pid: u32 = pid.parse().unwrap();
    let gone = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        !kartaro_core::platform::process_running(pid)
    });
    assert!(gone, "the child of the agent still runs");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_headless_run_keeps_its_slot_until_the_process_ends() {
    let wf = all_on();
    let headless = |r: &Rule| Rule { mode: Some(RunMode::Headless), ..r.clone() };
    let mut s = setup(Workflow {
        work: headless(&wf.work),
        review: headless(&wf.review),
        changes: headless(&wf.changes),
        review_rounds: 1,
        ..wf
    });
    let r = add(&mut s, "a").reference;
    add(&mut s, "b");
    let (author, reviewer) = (agent("claude"), agent("codex"));
    let work = claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &work), RunState::Running);
    assert!(s.run_candidates("api").unwrap().iter().all(|c| c.blocked.is_some()), "the slot is not free");
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &work), RunState::Done);

    // The reviewer keeps its slot after the verdict too, and gives one verdict only.
    let review = claim(&mut s);
    assert_eq!(review.rule, RuleKind::Review);
    s.review_task(&reviewer, &r, Verdict::Changes, "wrong", None, &[]).unwrap();
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &review), RunState::Running);
    assert!(s.review_task(&reviewer, &r, Verdict::Approve, "ok", None, &[]).is_err());
    // A stop after the verdict does not change the result.
    s.cancel_run(&Actor::Human, review.id).unwrap();
    assert_eq!(state(&s, &review), RunState::Done);
}

#[test]
fn a_card_that_moves_before_the_start_does_not_start_the_agent() {
    let (dir, mut s, config) = with_agent("moved", "touch \"$(dirname \"$0\")/started\"\n", true);
    let (run, _) = dispatcher(&dir, &nothing(), false).tick(&mut s, &config).started.remove(0);
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Done);
    assert!(dispatch::exec(&mut s, &dir, run.id).is_err());
    assert!(!dir.join("started").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_start_error_is_a_failed_run() {
    let (dir, mut s, config) = with_agent("error", "", true);
    assert!(dispatcher(&dir, "/no/such/kartaro", false).tick(&mut s, &config).started.is_empty());
    let run = s.board_runs().unwrap().remove(0);
    assert_eq!(run.state, RunState::Failed);
    assert!(run.reason.starts_with("cannot start the agent"), "{}", run.reason);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_worktree_uses_the_branch_that_exists() {
    let dir = temp("branch");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    assert!(worktree::remove(&repo).is_err());
    assert!(worktree::ensure(&repo, &dir.join("trees"), "api-1", "").is_err());
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["-c", "user.email=a@b.c", "-c", "user.name=a", "commit", "-q", "--allow-empty", "-m", "one"]);
    let (folder, branch) = worktree::ensure(&repo, &dir.join("trees"), "api-1", "").unwrap();
    assert_eq!(worktree::ensure(&repo, &dir.join("trees"), "api-1", "").unwrap(), (folder.clone(), branch.clone()));
    // The user deletes the folder: the next run gets it again, on the same branch.
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(worktree::ensure(&repo, &dir.join("trees"), "api-1", "").unwrap(), (folder.clone(), branch));
    assert!(folder.join(".git").exists());
    // The folder of an old repository is not the worktree of a new one.
    let new = dir.join("new");
    std::fs::create_dir_all(&new).unwrap();
    git(&new, &["init", "-q", "-b", "main"]);
    git(&new, &["-c", "user.email=a@b.c", "-c", "user.name=a", "commit", "-q", "--allow-empty", "-m", "one"]);
    let e = worktree::ensure(&new, &dir.join("trees"), "api-1", "").unwrap_err().to_string();
    assert!(e.contains("not a worktree of this repository") && folder.exists(), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The base of the branch of a card comes from Kartaro.
#[test]
fn the_code_of_a_card_has_the_base_of_its_branch() {
    let dir = temp("code-base");
    let repo = repo_in(&dir);
    let trees = dir.join("trees");
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    let card = add(&mut s, "a").reference;
    let own = "kartaro/api-1";
    // No folder of the repository.
    assert_eq!(s.code_base(&card, own).unwrap(), None);
    assert_eq!(s.card_branch(&card).unwrap(), None);
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    assert_eq!(s.card_branch(&card).unwrap(), None);

    // The open branch is the base, also after the human opens another branch.
    git(&repo, &["checkout", "-q", "-b", "feat"]);
    worktree::ensure(&repo, &trees, "api-1", "").unwrap();
    git(&repo, &["checkout", "-q", "main"]);
    assert_eq!(s.code_base(&card, own).unwrap().as_deref(), Some("feat"));
    assert_eq!(s.card_branch(&card).unwrap(), Some((own.into(), "feat".into())));
    assert_eq!(s.code_base(&card, "feat").unwrap(), None);
    assert!(s.branch_code(&card, "feat".into(), None).unwrap_err().to_string().contains("needs base"));
    let (_, notice) = s.branch_code(&card, own.into(), Some("main".into())).unwrap();
    assert_eq!(notice.as_deref(), Some("base: feat (not main)"));
    assert_eq!(s.branch_code(&card, own.into(), Some("feat".into())).unwrap().1, None);

    // The saved base is gone: the base branch of the project, then the open branch.
    git(&repo, &["branch", "-q", "dev"]);
    git(&repo, &["branch", "-q", "-D", "feat"]);
    assert_eq!(s.code_base(&card, own).unwrap().as_deref(), Some("main"));
    s.set_workflow(&Actor::Human, "api", Workflow { base_branch: "dev".into(), ..Default::default() }).unwrap();
    assert_eq!(s.code_base(&card, own).unwrap().as_deref(), Some("dev"));

    // A new branch with the same name has its own base. The deletion removes the saved base.
    worktree::remove(&trees.join("api-1")).unwrap();
    assert!(kartaro_core::merge::delete_branch(&repo, own, &head(&repo, own)));
    let config = || std::fs::read_to_string(repo.join(".git/config")).unwrap().to_lowercase();
    assert!(!config().contains("kartarobase"), "{}", config());
    worktree::ensure(&repo, &trees, "api-1", "main").unwrap();
    assert_eq!(s.code_base(&card, own).unwrap().as_deref(), Some("main"));

    // A detached HEAD has no name to save.
    git(&repo, &["checkout", "-q", "--detach"]);
    worktree::ensure(&repo, &trees, "api-9", "").unwrap();
    assert!(!config().contains("api-9"), "{}", config());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_end_of_an_old_process_does_not_change_a_new_start() {
    let mut s = setup(all_on());
    add(&mut s, "a");
    let run = claim(&mut s);
    s.end_run_from(run.id, Some(run.started_at - 60), "exit 143").unwrap();
    assert_eq!(state(&s, &run), RunState::Running);
    s.end_run_from(run.id, Some(run.started_at), "exit 1").unwrap();
    assert_eq!(state(&s, &run), RunState::Failed);
}

#[test]
fn recent_runs_and_agents_at_work() {
    let mut s = setup(all_on());
    let claude = Actor::agent("claude").unwrap();
    add(&mut s, "a");
    add(&mut s, "b");
    let run = claim(&mut s);
    assert!(s.recent_runs(None, 20).unwrap().is_empty());
    assert!(s.agents_at_work().unwrap().is_empty());
    s.end_run(run.id, "stopped").unwrap();
    assert_eq!(s.recent_runs(None, 20).unwrap().iter().map(|r| r.id).collect::<Vec<_>>(), [run.id]);
    assert!(s.recent_runs(None, 0).unwrap().is_empty());
    let project = s.project(&run.project).unwrap().id;
    assert_eq!(s.recent_runs(Some(project), 20).unwrap().len(), 1);
    assert!(s.recent_runs(Some(project + 1), 20).unwrap().is_empty());
    mv(&mut s, &claude, "api#2", Status::Doing);
    mv(&mut s, &Actor::Human, "api#1", Status::Doing);
    let work: Vec<String> = s.agents_at_work().unwrap().into_iter().map(|(_, r)| r).collect();
    assert_eq!(work, ["api#2"]);
}

#[test]
fn an_agent_continues_its_conversation() {
    let (dir, mut s, mut config) = with_agent("session", "exit 3\n", false);
    let work = Rule { enabled: true, choice: AgentChoice::of("claude"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let command = config::AgentCommands { terminal: "/no/claude {prompt}".into(), ..Default::default() };
    config.agent_commands.insert("claude".into(), command);
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let mut stores = session::Stores::from_env();
    stores.claude = dir.join("projects");
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let owner = SessionOwner::Run(run.id);
    let script = || std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    let first = s.last_session(owner).unwrap().unwrap();
    assert!(script().contains(&format!("/no/claude --session-id {} ", first.session)), "{}", script());
    // The process can still work, so the conversation is not in the list of the ended ones.
    assert!(s.unfinished_sessions().unwrap().is_empty());
    assert!(!s.run(run.id).unwrap().can_continue);

    std::fs::create_dir_all(dir.join("projects/-api")).unwrap();
    std::fs::write(dir.join(format!("projects/-api/{}.jsonl", first.session)), "").unwrap();
    session::finish(&mut s, &stores, &first, None).unwrap();
    s.end_run(run.id, "stopped").unwrap();
    assert!(s.run(run.id).unwrap().can_continue);

    // "Continue" keeps the conversation and sends the short prompt.
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    assert!(d.tick(&mut s, &config).errors.is_empty());
    assert!(script().contains(&format!("/no/claude --resume {} 'Continue your work on api#1", first.session)));
    assert!(!script().contains("do not have that conversation"));
    session::finish(&mut s, &stores, &first, None).unwrap();
    s.end_run(run.id, "stopped").unwrap();

    // The command of the user selects a conversation now, so Kartaro cannot continue this one.
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    let old = config.clone();
    config.agent_commands.get_mut("claude").unwrap().terminal = "/no/claude -c {prompt}".into();
    assert!(d.tick(&mut s, &config).started.is_empty());
    let failed = s.run(run.id).unwrap();
    assert!(failed.state == RunState::Failed && failed.reason.contains("start over"), "{}", failed.reason);

    // "Start over" makes a new conversation. One without a file cannot continue.
    s.retry_run(&Actor::Human, run.id, Some(&old)).unwrap();
    assert!(d.tick(&mut s, &old).errors.is_empty());
    let second = s.last_session(owner).unwrap().unwrap();
    assert_ne!(second.session, first.session);
    assert!(script().contains(&format!("--session-id {}", second.session)));
    assert!(script().contains("do not have that conversation"));
    session::finish(&mut s, &stores, &second, None).unwrap();
    s.end_run(run.id, "stopped").unwrap();
    assert!(!s.run(run.id).unwrap().can_continue);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dead_process_does_not_lose_its_conversation() {
    let (dir, mut s, config) = with_agent("dead", "", false);
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    s.cancel_run(&Actor::Human, run.id).unwrap();
    assert_eq!(s.unfinished_sessions().unwrap().len(), 1);
    assert!(d.tick(&mut s, &config).errors.is_empty());
    assert!(s.unfinished_sessions().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_time_of_a_run_counts_one_time() {
    let (dir, mut s, config) = with_agent("spent", "exit 0\n", false);
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let owner = SessionOwner::Run(run.id);
    let stores = session::Stores::from_env();
    let open = s.last_session(owner).unwrap().unwrap();
    session::finish(&mut s, &stores, &open, Some(open.started_at + 90)).unwrap();
    // The process ended already, so a second end changes nothing.
    session::finish(&mut s, &stores, &open, Some(open.started_at + 500)).unwrap();
    s.end_run(run.id, "stopped").unwrap();
    let detail = s.task_detail("api#1").unwrap();
    let spent = detail.spent[&run.id];
    assert_eq!((spent.secs, spent.sessions, spent.with_tokens), (Some(90), 1, 0));
    let found = |q: &str| s.list_tasks(None, q, None).unwrap().len();
    assert_eq!((found("run:failed"), found("run:done,queued"), found("-run:done")), (1, 0, 1));
    // The cost is not known, so no compare is true.
    assert_eq!((found("cost:>=0"), found("cost:<5"), found("-cost:>1")), (0, 0, 1));

    // A second conversation of the same run adds to the use of the run. Its end is not known.
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    assert!(d.tick(&mut s, &config).errors.is_empty());
    let again = s.last_session(owner).unwrap().unwrap();
    session::finish(&mut s, &stores, &again, None).unwrap();
    let spent = s.task_detail("api#1").unwrap().spent[&run.id];
    assert_eq!((spent.secs, spent.sessions), (Some(90), 2));
    s.end_run(run.id, "stopped").unwrap();

    // The human sends the card back from review: it counts for the author.
    mv(&mut s, &Actor::Human, "api#1", Status::Review);
    mv(&mut s, &Actor::Human, "api#1", Status::Todo);
    let usage = s.agent_usage(None, 0).unwrap();
    assert_eq!(usage.len(), 1);
    assert_eq!((usage[0].agent.as_str(), usage[0].cards, usage[0].returned), ("fake", 1, 1));
    assert_eq!(usage[0].spent, spent);
    assert!(s.agent_usage(None, now() + 60).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_card_and_the_routes_select_the_agent() {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/x", Some(std::path::Path::new("/"))).unwrap();
    let choice = |agent: &str, model: &str| AgentChoice { model: model.into(), ..AgentChoice::of(agent) };
    let route = |tag: &str, priority, agent: &str| Route { tag: tag.into(), priority, choice: choice(agent, "m") };
    let work = Rule { enabled: true, choice: choice("", " base "), ..Default::default() };
    let wf = Workflow {
        work: work.clone(),
        review: work,
        concurrency: Concurrency::Parallel,
        max_parallel: 16,
        max_runs: 9,
        routes: vec![route("Docs", Some(1), "pi"), route("docs", None, "codex"), route("", Some(0), "agy")],
        ..Default::default()
    };
    s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    assert_eq!(s.workflow("api").unwrap().routes[0].tag, "docs");
    let mut card = |tags: &[&str], priority, agent: Option<AgentChoice>| {
        let new = NewTask {
            title: "x".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            priority,
            ..Default::default()
        };
        let t = s.create_task(&Actor::Human, "api", new).unwrap();
        let up = TaskUpdate { agent: Some(agent), ..Default::default() };
        s.update_task(&Actor::Human, &t.reference, up).unwrap()
    };
    let cards = [
        card(&["docs"], Some(1), None),
        card(&["docs"], None, None),
        card(&[], Some(0), None),
        card(&["docs"], None, Some(choice(" gemini ", ""))),
        card(&["other"], None, None),
    ];
    assert_eq!(s.count_route_cards("api").unwrap(), [1, 1, 1]);
    for c in s.run_candidates("api").unwrap() {
        s.claim_run(&c, &config::Config::default()).unwrap().unwrap();
    }
    let used = |s: &Service, t: &Task| {
        let run = s.runs(t.id).unwrap().remove(0);
        format!("{} {}", run.choice.agent, run.choice.model)
    };
    let all: Vec<String> = cards.iter().map(|t| used(&s, t)).collect();
    assert_eq!(all, ["pi m", "codex m", "agy m", "gemini ", "claude base"]);

    // The reviewer is the agent of the rule, also for a card with its own agent.
    let t = &cards[3];
    s.end_run(s.runs(t.id).unwrap()[0].id, "x").unwrap();
    let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    s.update_task(&Actor::Human, &t.reference, up).unwrap();
    let review = s.run_candidates("api").unwrap().into_iter().find(|c| c.task_id == t.id).unwrap();
    s.claim_run(&review, &config::Config::default()).unwrap().unwrap();
    assert_eq!(used(&s, t), "claude base");
    assert!(s.task_detail(&t.reference).unwrap().changes.iter().any(|c| c.field == "agent" && c.new_value == "gemini"));

    // Only a human selects the agent. The texts are safe for a shell.
    let set = |s: &mut Service, actor: &Actor, agent| {
        s.update_task(actor, "api#1", TaskUpdate { agent: Some(agent), ..Default::default() })
    };
    let error = set(&mut s, &Actor::Agent("claude".into()), None).unwrap_err();
    assert!(matches!(error, Error::Forbidden(_)));
    for bad in [choice("", "x"), choice("pi", "a b"), choice("pi", "-x"), choice("pi", "a;b")] {
        assert!(set(&mut s, &Actor::Human, Some(bad)).is_err());
    }
    for bad in [route("", None, "pi"), route("a", None, " "), route("a", Some(9), "pi")] {
        assert!(s.set_workflow(&Actor::Human, "api", Workflow { routes: vec![bad], ..wf.clone() }).is_err());
    }
    let many = vec![route("a", None, "pi"); 21];
    assert!(s.set_workflow(&Actor::Human, "api", Workflow { routes: many, ..wf }).is_err());
}

#[test]
fn a_run_keeps_the_defaults_of_its_start() {
    let mut s = setup(all_on());
    let task = add(&mut s, "a");
    let mut config = config::Config { default_agent: "opencode".into(), ..Default::default() };
    let defaults = |profile: &str, model: &str, effort: &str| config::AgentDefaults {
        profile: profile.into(),
        model: model.into(),
        effort: effort.into(),
        ..Default::default()
    };
    config.agent_defaults.insert("opencode".into(), defaults("", "a/b", "high"));
    let c = s.run_candidates("api").unwrap().remove(0);
    let run = s.claim_run(&c, &config).unwrap().unwrap();
    assert_eq!(run.choice.text(), "opencode (a/b, high)");
    config.agent_defaults.insert("opencode".into(), defaults("", "c", ""));
    s.end_run(run.id, "x").unwrap();
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    let c = s.run_candidates("api").unwrap().remove(0);
    assert_eq!(s.claim_run(&c, &config).unwrap().unwrap().choice, run.choice);

    // The review has its own profile. The card keeps all the options too.
    s.end_run(run.id, "x").unwrap();
    let review = AgentChoice { profile: " review ".into(), ..AgentChoice::of("opencode") };
    let up = TaskUpdate { agent: Some(Some(review.clone())), ..Default::default() };
    s.update_task(&Actor::Human, &task.reference, up).unwrap();
    assert_eq!(s.task(&task.reference).unwrap().agent.unwrap().text(), "opencode (review)");
    let mut wf = all_on();
    wf.review.choice = review;
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    common::next_second();
    mv(&mut s, &Actor::Human, &task.reference, Status::Review);
    let c = s.run_candidates("api").unwrap().remove(0);
    assert_eq!(s.claim_run(&c, &config).unwrap().unwrap().choice.text(), "opencode (review)");
}

#[test]
fn a_fresh_start_uses_the_present_model_and_effort_of_the_card() {
    let (dir, mut s, mut config) = with_agent("over-model", "exit 3\n", false);
    let work = Rule { enabled: true, choice: AgentChoice::of("claude"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let command = config::AgentCommands { terminal: "/no/claude {prompt}".into(), ..Default::default() };
    config.agent_commands.insert("claude".into(), command);
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let script = || std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(!script().contains("--model"), "{}", script());
    s.end_run(run.id, "x").unwrap();

    // The human selects another model and an effort on the card.
    let own = AgentChoice { model: "opus".into(), effort: "high".into(), ..AgentChoice::of("claude") };
    let up = TaskUpdate { agent: Some(Some(own.clone())), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    assert_eq!(s.run(run.id).unwrap().choice, own);
    assert!(d.tick(&mut s, &config).errors.is_empty());
    assert!(script().contains("--model opus") && script().contains("--effort high"), "{}", script());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fresh_start_of_a_card_with_no_agent_uses_the_present_route_then_the_present_rule() {
    let mut s = setup(all_on());
    let task = add(&mut s, "a");
    let route = Route { tag: "docs".into(), priority: None, choice: AgentChoice::of("pi") };
    s.set_workflow(&Actor::Human, "api", Workflow { routes: vec![route], ..all_on() }).unwrap();
    let defaults = |model: &str, effort: &str| config::AgentDefaults {
        model: model.into(),
        effort: effort.into(),
        ..Default::default()
    };
    let mut config = config::Config { default_agent: "codex".into(), ..Default::default() };
    // The card matches no route: the agent of the rule is empty, so the default agent works.
    let c = s.run_candidates("api").unwrap().remove(0);
    let run = s.claim_run(&c, &config).unwrap().unwrap();
    assert_eq!(run.choice.text(), "codex");
    s.end_run(run.id, "x").unwrap();

    // The human adds the tag of the route to the card. The route comes before the rule.
    let up = TaskUpdate { tags: Some(vec!["docs".into()]), ..Default::default() };
    s.update_task(&Actor::Human, &task.reference, up).unwrap();
    config.agent_defaults.insert("pi".into(), defaults("p/q", "low"));
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    let over = s.run(run.id).unwrap();
    assert_eq!((over.state, over.choice.text()), (RunState::Queued, "pi (p/q, low)".into()));
    let c = s.run_candidates("api").unwrap().remove(0);
    s.claim_run(&c, &config).unwrap().unwrap();
    s.end_run(run.id, "x").unwrap();

    // The human removes the tag. The rule gives the agent, with the present defaults.
    let up = TaskUpdate { tags: Some(vec![]), ..Default::default() };
    s.update_task(&Actor::Human, &task.reference, up).unwrap();
    config.agent_defaults.insert("codex".into(), defaults("c/m", "high"));
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    assert_eq!(s.run(run.id).unwrap().choice.text(), "codex (c/m, high)");
}

#[test]
fn a_fresh_start_uses_the_new_cli_of_the_card_its_mode_and_no_old_owner() {
    let dir = temp("over-cli");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    // claude works in a terminal. pi opens as a conversation (ACP), its default mode.
    let work = Rule { enabled: true, choice: AgentChoice::of("claude"), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    add(&mut s, "a");
    let mut config = config::Config::default();
    let command = config::AgentCommands { terminal: "/no/claude {prompt}".into(), ..Default::default() };
    config.agent_commands.insert("claude".into(), command);
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    assert_eq!((run.choice.agent.as_str(), run.mode), ("claude", RunMode::Kartaro));
    let (folder, branch) = (run.folder.clone(), run.branch.clone());
    assert!(folder.is_some() && branch.is_some());
    let owner = SessionOwner::Run(run.id);
    assert!(s.last_session(owner).unwrap().is_some());
    // claude is the owner of the card.
    mv(&mut s, &agent("claude"), "api#1", Status::Doing);
    assert_eq!(s.task("api#1").unwrap().owner.as_deref(), Some("claude"));
    s.end_run(run.id, "x").unwrap();
    // A usage limit for each CLI. "Start over" deletes only the limit of the new agent.
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    for agent in ["pi", "claude"] {
        conn.execute("INSERT INTO agent_limits (agent, until) VALUES (?1, ?2)", (agent, now() + 3600)).unwrap();
    }
    drop(conn);

    // The human selects pi on the card. The run gets pi and its mode.
    let up = TaskUpdate { agent: Some(Some(AgentChoice::of("pi"))), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    let over = s.run(run.id).unwrap();
    assert_eq!((over.state, over.choice.agent.as_str(), over.mode), (RunState::Queued, "pi", RunMode::Acp));
    assert_eq!((s.agent_limit("pi").unwrap().is_some(), s.agent_limit("claude").unwrap().is_some()), (false, true));
    // A new conversation. The card has no owner, so pi can take it. The folder and the branch stay.
    assert!(s.last_session(owner).unwrap().is_none());
    assert_eq!(s.task("api#1").unwrap().owner, None);
    assert_eq!((over.folder, over.branch), (folder, branch));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fresh_start_uses_the_present_preset_of_the_member() {
    let mut s = setup(all_on());
    let task = add(&mut s, "a");
    let member = |model: &str| MemberDraft {
        name: "Ana".into(),
        use_for: "Backend".into(),
        choice: AgentChoice { model: model.into(), ..AgentChoice::of("claude") },
        ..Default::default()
    };
    let id = s.create_member(&Actor::Human, "api", member("sonnet")).unwrap();
    let up =
        TaskUpdate { agent: Some(Some(AgentChoice { member: Some(id), ..Default::default() })), ..Default::default() };
    s.update_task(&Actor::Human, &task.reference, up).unwrap();
    let config = config::Config::default();
    let c = s.run_candidates("api").unwrap().remove(0);
    let run = s.claim_run(&c, &config).unwrap().unwrap();
    assert_eq!((run.choice.text(), run.choice.member), ("claude (sonnet)".into(), Some(id)));
    s.end_run(run.id, "x").unwrap();

    // The human changes the model of the member.
    s.update_member(&Actor::Human, id, member("opus")).unwrap();
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    let over = s.run(run.id).unwrap();
    assert_eq!(
        (over.state, over.choice.text(), over.choice.member),
        (RunState::Queued, "claude (opus)".into(), Some(id))
    );
}

#[test]
fn a_fresh_start_of_the_first_card_of_a_plan_calculates_its_agent_again() {
    let mut k = Kept::new("plan-over", false);
    // claude has a default model, so the first run saves it.
    k.config.agent_defaults.get_mut("claude").unwrap().model = "sonnet".into();
    mv(&mut k.s, &Actor::Human, "api#1", Status::Done);
    let r = one_agent_plan(&mut k.s, &["a", "b"]);
    let first = k.tick().unwrap();
    assert_eq!((first.reference.as_str(), first.choice.text()), (r[0].as_str(), "claude (sonnet)".into()));
    k.s.end_run(first.id, "x").unwrap();

    // The default model of claude changes. The card has no agent: the fresh start gets the present default,
    // not the old values of the first run.
    k.config.agent_defaults.get_mut("claude").unwrap().model = "opus".into();
    k.s.retry_run(&Actor::Human, first.id, Some(&k.config)).unwrap();
    assert_eq!(k.s.run(first.id).unwrap().choice.text(), "claude (opus)");
    k.tick().unwrap();
    k.s.end_run(first.id, "x").unwrap();

    // A later card of the plan follows the agent of the plan, with its present values.
    mv(&mut k.s, &Actor::Human, &r[0], Status::Review);
    let second = k.tick().unwrap();
    assert_eq!((second.reference.as_str(), second.choice.text()), (r[1].as_str(), "claude (opus)".into()));
    let _ = std::fs::remove_dir_all(&k.dir);
}

#[test]
fn a_fresh_start_of_a_review_run_keeps_its_values() {
    let mut s = setup(all_on());
    let task = add(&mut s, "a");
    let config = config::Config::default();
    let reviewer = AgentChoice { profile: "strict".into(), ..AgentChoice::of("codex") };
    let mut wf = all_on();
    wf.review.choice = reviewer.clone();
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    mv(&mut s, &Actor::Human, &task.reference, Status::Review);
    let c = s.run_candidates("api").unwrap().remove(0);
    let run = s.claim_run(&c, &config).unwrap().unwrap();
    assert_eq!((run.rule, run.choice.clone()), (RuleKind::Review, reviewer.clone()));
    s.end_run(run.id, "x").unwrap();

    // The human changes the reviewer. The run keeps its values.
    let mut wf = all_on();
    wf.review.choice = AgentChoice::of("pi");
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s.retry_run(&Actor::Human, run.id, Some(&config)).unwrap();
    let over = s.run(run.id).unwrap();
    assert_eq!((over.state, over.choice), (RunState::Queued, reviewer));
}

#[test]
fn an_old_workflow_keeps_its_agent() {
    let old = r#"{"work": {"enabled": true, "agent": "claude", "model": "opus", "headless": true, "prompt": ""},
        "routes": [{"tag": "docs", "priority": null, "choice": {"agent": "pi", "model": ""}}]}"#;
    let wf: Workflow = serde_json::from_str(old).unwrap();
    assert_eq!((wf.work.choice.text().as_str(), wf.work.mode), ("claude (opus)", Some(RunMode::Headless)));
    assert_eq!(wf.routes[0].choice, AgentChoice::of("pi"));
    assert_eq!(wf.review.choice, AgentChoice::default());
    assert_eq!(serde_json::from_str::<Workflow>(&serde_json::to_string(&wf).unwrap()).unwrap(), wf);
}

#[test]
fn run_agent_keeps_the_conversation_of_the_task() {
    let mut s = setup(Workflow::default());
    let task = add(&mut s, "a").id;
    let dir = temp("task-session");
    let mut stores = session::Stores::from_env();
    stores.claude = dir.join("projects");
    let owner = SessionOwner::Task(task);
    let template = "claude --model opus {prompt}";
    let start = |s: &mut Service| {
        let mode = config::RunMode::Headless;
        session::prepare(s, owner, "claude", template, mode, &dir, false, None).unwrap();
        s.last_session(owner).unwrap().unwrap()
    };
    let first = start(&mut s);
    std::fs::create_dir_all(dir.join("projects/-api")).unwrap();
    std::fs::write(dir.join(format!("projects/-api/{}.jsonl", first.session)), "").unwrap();
    // The agent still works.
    assert!(s.task_detail("api#1").unwrap().conversation.unwrap().running);
    assert!(s.task_conversation(task).unwrap().is_none());
    session::finish(&mut s, &stores, &first, None).unwrap();
    let open = s.task_detail("api#1").unwrap().conversation.unwrap();
    assert_eq!((open.id, open.owner, open.running), (first.id, owner, false));
    // "Run agent" is a part of the use of the agents.
    assert_eq!(s.agent_usage(None, 0).unwrap()[0].cards, 1);
    assert_eq!(s.card_costs().unwrap()[&task].sessions, 1);

    let command = session::continue_task(&mut s, &open, template).unwrap();
    assert_eq!(command, format!("claude --resume {} --model opus {{prompt}}", first.session));
    assert!(s.task_conversation(task).unwrap().is_none(), "it runs again");
    session::finish(&mut s, &stores, &first, None).unwrap();
    assert!(s.task_conversation(task).unwrap().is_some());

    // A new start replaces the old conversation. Without a file it cannot continue.
    let second = start(&mut s);
    session::end(&mut s, second.id).unwrap();
    session::end(&mut s, second.id).unwrap();
    assert!(s.task_conversation(task).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saves a conversation of "Run agent" on a card with this cost, and one of `claude` has these tokens.
fn spend(dir: &Path, task: &Task, started: i64, cost: f64, tokens: i64) {
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    conn.execute(
        "INSERT INTO agent_sessions (project_id, kind, task_id, agent, session, folder, created_at, started_at, \
         ended_at, input, output, cost) VALUES (?1, 'task', ?2, 'claude', '', '/', ?3, ?3, ?3, ?4, 0, ?5)",
        (task.project_id, task.id, started, tokens, cost),
    )
    .unwrap();
}

#[test]
fn a_budget_stops_the_new_runs() {
    let dir = temp("budget");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let wf = Workflow { card_cost_cents: 500, concurrency: Concurrency::Parallel, ..all_on() };
    s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    let a = add(&mut s, "a");
    spend(&dir, &a, now() - 5, 4.99, 100);
    assert_eq!(first(&s).unwrap().2, None);
    let run = claim(&mut s);
    spend(&dir, &a, now() - 5, 0.11, 100);
    // The run at work continues, and the human can start it again.
    s.end_run(run.id, "x").unwrap();
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    assert_eq!(first(&s).unwrap().2, None);
    s.cancel_run(&Actor::Human, run.id).unwrap();
    // A move by an agent is a new entry, but it does not start the count again.
    mv(&mut s, &agent("claude"), "api#1", Status::Doing);
    mv(&mut s, &agent("claude"), "api#1", Status::Review);
    let reason = first(&s).unwrap().2.unwrap();
    assert_eq!(reason, "card budget ($5.10/$5.00); move the card to start again");
    common::next_second();
    mv(&mut s, &Actor::Human, "api#1", Status::Todo);
    assert_eq!(first(&s).unwrap().2, None);

    assert!(s.over_day_budget().unwrap().is_empty());
    // The budget of the day counts all the cards of the project, and only today.
    spend(&dir, &a, now() - 3 * 86_400, 100., 9_000_000);
    s.set_workflow(&Actor::Human, "api", Workflow { card_cost_cents: 0, day_tokens: 201, ..wf.clone() }).unwrap();
    let today = first(&s).unwrap().2;
    // Some seconds after midnight, the conversations are from yesterday.
    if today.is_some() {
        panic!("200 tokens are under the budget: {today:?}");
    }
    spend(&dir, &a, now(), 0., 2_000);
    assert_eq!(first(&s).unwrap().2.unwrap(), "day budget (2.2k/201 tokens)");
    assert_eq!(s.schedule_blocked("api").unwrap().unwrap(), "day budget (2.2k/201 tokens)");
    assert_eq!(s.over_day_budget().unwrap()["api"], "day budget (2.2k/201 tokens)");
    let bad = Workflow { day_cost_cents: -1, ..wf };
    assert!(s.set_workflow(&Actor::Human, "api", bad).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_budget_stops_only_new_automatic_runs_in_that_plan() {
    let dir = temp("plan-budget");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let wf = Workflow { concurrency: Concurrency::Parallel, ..all_on() };
    let human = Actor::Human;
    s.set_workflow(&human, "api", wf).unwrap();
    let approve = |s: &mut Service, titles: &[&str]| {
        let id = s.start_plan(&human, "api", "goal", AgentChoice::of("pi")).unwrap().id;
        let items: Vec<_> = titles.iter().map(|t| PlanItem { title: (*t).into(), ..Default::default() }).collect();
        s.propose_plan(&agent("pi"), id, None, &items).unwrap();
        (id, s.approve_plan(&human, id, "", &items, Status::Todo, false).unwrap())
    };
    let (id, cards) = approve(&mut s, &["a", "b"]);
    let (_, other) = approve(&mut s, &["other"]);
    let run = claim_ref(&mut s, &cards[0].reference);
    let check = |s: &Service, task: &Task| {
        s.run_candidates("api").unwrap().into_iter().find(|c| c.task_id == task.id).unwrap().blocked
    };
    s.set_plan_budget(&human, id, Some(500), Some(100)).unwrap();
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    conn.execute(
        "INSERT INTO agent_sessions (project_id, kind, plan_id, agent, session, folder, created_at, started_at, cost)
         VALUES (?1, 'plan', ?2, 'pi', '', '/', ?3, ?3, 4.0)",
        (cards[0].project_id, id, now()),
    )
    .unwrap();
    spend(&dir, &cards[0], now(), 1.0, 100);
    assert_eq!(check(&s, &cards[1]).as_deref(), Some("plan budget ($5.00/$5.00)"));
    assert_eq!(check(&s, &other[0]), None);
    assert_eq!(state(&s, &run), RunState::Running);
    s.end_run(run.id, "test").unwrap();
    mv(&mut s, &human, &cards[0].reference, Status::Doing);
    mv(&mut s, &human, &cards[0].reference, Status::Todo);
    assert_eq!(check(&s, &cards[0]).as_deref(), Some("plan budget ($5.00/$5.00)"));
    s.set_plan_budget(&human, id, Some(501), Some(100)).unwrap();
    assert_eq!(check(&s, &cards[1]).as_deref(), Some("plan budget (100/100 tokens)"));
    s.set_plan_budget(&human, id, Some(501), Some(101)).unwrap();
    assert_eq!(check(&s, &cards[1]), None);
    s.set_plan_budget(&human, id, None, Some(100)).unwrap();
    assert!(check(&s, &cards[1]).is_some());
    s.set_plan_budget(&human, id, None, None).unwrap();
    assert_eq!(check(&s, &cards[1]), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that does nothing.
fn nothing() -> String {
    platform::posix_program("true").display().to_string()
}

/// A project whose author is the CLI `claude`, and whose `changes` rule has the agent `pi`.
struct Kept {
    dir: PathBuf,
    s: Service,
    config: config::Config,
    stores: session::Stores,
    d: dispatch::Dispatcher,
}

impl Kept {
    fn new(name: &str, keep: bool) -> Self {
        let (dir, mut s, mut config) = with_agent(name, "exit 0\n", false);
        let rule = |agent: &str| Rule { enabled: true, choice: AgentChoice::of(agent), ..Default::default() };
        let (work, changes) = (rule("claude"), rule("pi"));
        let wf = Workflow { work, changes, keep_conversation: keep, max_runs: 20, ..Default::default() };
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        for agent in ["claude", "pi"] {
            let terminal = format!("/no/{agent} {{prompt}}");
            let command = config::AgentCommands { terminal, ..Default::default() };
            config.agent_commands.insert(agent.into(), command);
            config.agent_defaults.insert(agent.into(), config::AgentDefaults { acp: false, ..Default::default() });
        }
        std::fs::create_dir_all(dir.join("projects/-api")).unwrap();
        std::fs::create_dir_all(dir.join("pi-projects/-api")).unwrap();
        let mut stores = session::Stores::from_env();
        stores.claude = dir.join("projects");
        stores.pi = dir.join("pi-projects");
        let d = dispatcher(&dir, &nothing(), true);
        Self { dir, s, config, stores, d }
    }

    fn tick(&mut self) -> Option<Run> {
        self.d.tick(&mut self.s, &self.config).started.pop().map(|(run, _)| run)
    }

    /// The review is by `claude`, and the escalation agent `agent` does the `changes` after `rounds`
    /// requests.
    fn escalate(mut self, agent: &str, rounds: i64) -> Self {
        let review = Rule { enabled: true, choice: AgentChoice::of("claude"), ..Default::default() };
        let wf = Workflow {
            review,
            review_rounds: 5,
            escalation: AgentChoice::of(agent),
            escalation_rounds: rounds,
            ..self.s.workflow("api").unwrap()
        };
        self.s.set_workflow(&Actor::Human, "api", wf).unwrap();
        self
    }

    fn script(&self, run: &Run) -> String {
        std::fs::read_to_string(self.dir.join(format!("runs/run-{}.sh", run.id))).unwrap()
    }

    fn session(&self, owner: SessionOwner) -> AgentSession {
        self.s.last_session(owner).unwrap().unwrap()
    }

    /// The process ends, and its conversation has `tokens` of output from its start.
    fn finish(&mut self, s: &AgentSession, tokens: i64) {
        let line = format!(
            r#"{{"type":"assistant","requestId":"r","message":{{"id":"m","model":"x","usage":{{"input_tokens":1,"output_tokens":{tokens}}}}}}}"#
        );
        // Each CLI keeps its conversations in its own files.
        let file = if s.agent == "pi" {
            format!("pi-projects/-api/_{}.jsonl", s.session)
        } else {
            format!("projects/-api/{}.jsonl", s.session)
        };
        std::fs::write(self.dir.join(file), line + "\n").unwrap();
        session::finish(&mut self.s, &self.stores, s, None).unwrap();
    }

    fn back(&mut self) {
        mv(&mut self.s, &Actor::Human, "api#1", Status::Review);
        self.s.settle_runs(|_| true).unwrap();
        mv(&mut self.s, &Actor::Human, "api#1", Status::Todo);
    }

    fn blocked(&self) -> Option<String> {
        dispatch::queue(&self.s, "api", &self.config).unwrap().remove(0).blocked
    }
}

#[test]
fn the_changes_go_to_the_conversation_of_the_author() {
    let mut k = Kept::new("kept", true);
    let first = k.tick().unwrap();
    let talk = k.session(SessionOwner::Run(first.id));
    mv(&mut k.s, &Actor::Human, "api#1", Status::Review);
    // The CLI stays open in its terminal. The other reasons come first.
    k.s.settle_runs(|_| true).unwrap();
    mv(&mut k.s, &Actor::Human, "api#1", Status::Todo);
    k.s.set_paused(&Actor::Human, "api", true).unwrap();
    let c = dispatch::queue(&k.s, "api", &k.config).unwrap().remove(0);
    assert!(c.blocked.as_deref() == Some("the project is paused") && c.open_conversation().is_none());
    k.s.set_paused(&Actor::Human, "api", false).unwrap();
    let c = dispatch::queue(&k.s, "api", &k.config).unwrap().remove(0);
    assert_eq!(c.blocked.as_deref(), Some("waits for the terminal of claude to close"));
    assert_eq!(c.open_conversation().unwrap().id, talk.id);

    // The prompt of a new conversation has no `since`.
    assert!(!k.script(&first).contains("since"), "{}", k.script(&first));
    // One comment came before the first run read the card. The other one came during the run.
    let task_id = first.task_id;
    for (body, at) in [("before", talk.started_at - 1), ("during", talk.started_at)] {
        let up = TaskUpdate { comment: Some(body.into()), ..Default::default() };
        k.s.update_task(&Actor::Human, "api#1", up).unwrap();
        let db = rusqlite::Connection::open(k.dir.join("kartaro.db")).unwrap();
        db.execute("UPDATE comments SET created_at = ?1 WHERE task_id = ?2 AND body = ?3", (at, task_id, body))
            .unwrap();
    }
    let comments = k.s.task_detail("api#1").unwrap().comment_list;
    let before = comments.iter().find(|c| c.body == "before").unwrap().id;

    k.finish(&talk, 100);
    let second = k.tick().unwrap();
    assert_eq!((second.rule, second.choice.agent.as_str()), (RuleKind::Changes, "claude"));
    assert_ne!(second.id, first.id);
    let script = k.script(&second);
    assert!(script.contains(&format!(r#"get_task {{"id": "api#1", "since": {before}}}"#)), "{script}");
    assert!(script.contains(&format!("/no/claude --resume {} 'The review of api#1", talk.session)), "{script}");
    let again = k.session(SessionOwner::Run(second.id));
    assert_eq!((again.session.as_str(), again.running), (talk.session.as_str(), true));
    // The old run cannot continue it too, and the use counts one time.
    assert!(k.s.last_session(SessionOwner::Run(first.id)).unwrap().is_none());
    k.finish(&again, 150);
    let spent = k.s.task_detail("api#1").unwrap().spent;
    assert_eq!((spent[&first.id].output, spent[&second.id].output), (100, 50));
    assert_eq!((spent[&first.id].input, spent[&second.id].input), (1, 0));

    // "Continue" and "Start over" work for the new run.
    k.s.end_run(second.id, "stopped").unwrap();
    assert!(k.s.run(second.id).unwrap().can_continue);
    k.s.retry_run(&Actor::Human, second.id, None).unwrap();
    k.tick().unwrap();
    assert!(k.script(&second).contains(&format!("--resume {} 'Continue", talk.session)));
    k.finish(&again, 150);
    k.s.end_run(second.id, "stopped").unwrap();
    k.s.retry_run(&Actor::Human, second.id, Some(&k.config)).unwrap();
    k.tick().unwrap();
    assert!(k.script(&second).contains("--session-id"));
    let _ = std::fs::remove_dir_all(&k.dir);
}

#[test]
fn the_escalation_agent_works_in_its_own_conversation() {
    let mut k = Kept::new("escalation", true).escalate("pi", 2);
    let first = k.tick().unwrap();
    assert_eq!((first.rule, first.choice.agent.as_str(), first.escalation), (RuleKind::Work, "claude", false));
    let talk = k.session(SessionOwner::Run(first.id));
    k.finish(&talk, 100);
    // One request: the author does the `changes` and continues its conversation.
    mv(&mut k.s, &Actor::Human, "api#1", Status::Review);
    k.s.settle_runs(|_| true).unwrap();
    let review = k.tick().unwrap();
    assert_eq!((review.rule, review.choice.agent.as_str(), review.escalation), (RuleKind::Review, "claude", false));
    k.s.review_task(&agent("claude"), "api#1", Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    let second = k.tick().unwrap();
    assert_eq!((second.rule, second.choice.agent.as_str(), second.escalation), (RuleKind::Changes, "claude", false));
    assert!(k.script(&second).contains(&format!("/no/claude --resume {} ", talk.session)), "{}", k.script(&second));
    // Two requests: the escalation agent does the `changes`, in a new conversation.
    mv(&mut k.s, &agent("claude"), "api#1", Status::Review);
    k.s.end_run(second.id, "exit 0").unwrap();
    let review = k.tick().unwrap();
    k.s.review_task(&agent("claude"), "api#1", Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    let third = k.tick().unwrap();
    assert_eq!((third.rule, third.choice.agent.as_str(), third.escalation), (RuleKind::Changes, "pi", true));
    let script = k.script(&third);
    assert!(script.contains("/no/pi --session-id ") && !script.contains(&talk.session), "{script}");
    let own = k.session(SessionOwner::Run(third.id));
    assert_ne!(own.session, talk.session);
    k.finish(&own, 50);
    // The next `changes` continue the conversation of the escalation agent.
    mv(&mut k.s, &agent("pi"), "api#1", Status::Review);
    k.s.end_run(third.id, "exit 0").unwrap();
    let review = k.tick().unwrap();
    assert_eq!((review.rule, review.choice.agent.as_str(), review.escalation), (RuleKind::Review, "claude", false));
    k.s.review_task(&agent("claude"), "api#1", Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    let fourth = k.tick().unwrap();
    assert_eq!((fourth.rule, fourth.choice.agent.as_str(), fourth.escalation), (RuleKind::Changes, "pi", true));
    let script = k.script(&fourth);
    assert!(script.contains(&format!("/no/pi --session-id {} ", own.session)), "{script}");
    // A move by the human starts the count again. The author comes back, in a new conversation: the last
    // one is of the escalation agent.
    mv(&mut k.s, &Actor::Human, "api#1", Status::Review);
    k.s.settle_runs(|_| true).unwrap();
    let review = k.tick().unwrap();
    k.s.review_task(&agent("claude"), "api#1", Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    let fifth = k.tick().unwrap();
    assert_eq!((fifth.rule, fifth.choice.agent.as_str(), fifth.escalation), (RuleKind::Changes, "claude", false));
    let script = k.script(&fifth);
    assert!(script.contains("/no/claude --session-id ") && !script.contains("--resume"), "{script}");
}

#[test]
fn the_changes_get_a_new_conversation_when_the_old_one_does_not_fit() {
    // The option is on by default, also for a saved workflow without the field. Here it is off.
    assert!(serde_json::from_str::<Workflow>("{}").unwrap().keep_conversation);
    let mut k = Kept::new("kept-off", false);
    let run = k.tick().unwrap();
    let talk = k.session(SessionOwner::Run(run.id));
    k.back();
    // The terminal of the author is open.
    assert_eq!(k.blocked().as_deref(), Some("waits for the terminal of claude to close"));
    k.finish(&talk, 1);
    assert_eq!(k.blocked(), None);
    let next = k.tick().unwrap();
    assert_eq!((next.rule, next.choice.agent.as_str()), (RuleKind::Changes, "pi"));
    assert_ne!(next.id, run.id);
    let _ = std::fs::remove_dir_all(&k.dir);

    // Each case ends the work of the first run, and changes one thing.
    let start = |name: &str| {
        let mut k = Kept::new(name, true);
        let run = k.tick().unwrap();
        let talk = k.session(SessionOwner::Run(run.id));
        (k, talk)
    };
    let new = |k: &mut Kept, agent: &str| {
        let run = k.tick().unwrap();
        assert_eq!((run.rule, run.choice.agent.as_str()), (RuleKind::Changes, agent));
        assert!(k.script(&run).contains(&format!("/no/{agent} --session-id ")), "{}", k.script(&run));
        let _ = std::fs::remove_dir_all(&k.dir);
    };

    // The CLI has no file of the conversation. The agent of `work` does the changes.
    let (mut k, talk) = start("kept-lost");
    session::finish(&mut k.s, &k.stores, &talk, None).unwrap();
    k.back();
    new(&mut k, "claude");

    // The human selected another CLI on the card.
    let (mut k, talk) = start("kept-card");
    k.finish(&talk, 1);
    k.back();
    let up = TaskUpdate { agent: Some(Some(AgentChoice::of("pi"))), ..Default::default() };
    k.s.update_task(&Actor::Human, "api#1", up).unwrap();
    new(&mut k, "pi");

    // The repository has another folder now. The author stays.
    let (mut k, talk) = start("kept-folder");
    k.finish(&talk, 1);
    k.back();
    let other = k.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    k.s.link_repo("api", "path:/nowhere", Some(&other)).unwrap();
    new(&mut k, "claude");

    // The command of the human selects a conversation itself. The open terminal still holds the folder.
    let (mut k, talk) = start("kept-command");
    k.back();
    k.config.agent_commands.get_mut("claude").unwrap().terminal = "/no/claude -c {prompt}".into();
    assert_eq!(k.blocked().as_deref(), Some("waits for the terminal of claude to close"));
    k.finish(&talk, 1);
    assert_eq!(k.blocked(), None);
    let run = k.tick().unwrap();
    assert!(k.script(&run).contains("/no/claude -c 'The review of"), "{}", k.script(&run));
    let _ = std::fs::remove_dir_all(&k.dir);
}

#[test]
fn the_changes_skip_the_reviewer_and_accept_run_agent() {
    let mut k = Kept::new("kept-author", true);
    let mut wf = k.s.workflow("api").unwrap();
    wf.review = wf.changes.clone();
    k.s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    let author = k.tick().unwrap();
    let talk = k.session(SessionOwner::Run(author.id));
    k.finish(&talk, 1);
    mv(&mut k.s, &Actor::Human, "api#1", Status::Review);
    assert_eq!(k.tick().unwrap().rule, RuleKind::Review);
    mv(&mut k.s, &Actor::Human, "api#1", Status::Todo);
    let model = AgentChoice { model: "opus".into(), ..AgentChoice::of("claude") };
    let up = TaskUpdate { agent: Some(Some(model)), ..Default::default() };
    k.s.update_task(&Actor::Human, "api#1", up).unwrap();
    // The options of the card apply to the same conversation.
    let run = k.tick().unwrap();
    let script = k.script(&run);
    assert!(script.contains(&format!("--resume {}", talk.session)) && script.contains("--model opus"), "{script}");
    let again = k.session(SessionOwner::Run(run.id));
    k.finish(&again, 1);

    // The human worked with "Run agent" after that.
    let owner = SessionOwner::Task(run.task_id);
    let (mode, dir) = (config::RunMode::Kartaro, k.dir.clone());
    session::prepare(&mut k.s, owner, "claude", "/no/claude {prompt}", mode, &dir, false, None).unwrap();
    let own = k.session(owner);
    k.finish(&own, 1);
    k.back();
    // With worktrees, "Run agent" worked in another folder.
    let tree = Workflow { concurrency: Concurrency::Worktree, ..wf.clone() };
    k.s.set_workflow(&Actor::Human, "api", tree).unwrap();
    assert!(k.s.run_candidates("api").unwrap().remove(0).from.is_none());
    k.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let run = k.tick().unwrap();
    assert!(k.script(&run).contains(&format!("--resume {}", own.session)), "{}", k.script(&run));
    assert!(k.s.task_conversation(run.task_id).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&k.dir);
}

/// An error of one project stops neither the other projects nor the list of the runs that started (A-30).
#[test]
fn an_error_of_a_project_does_not_stop_the_others() {
    let dir = temp("isolated");
    let path = dir.join("kartaro.db");
    let mut s = Service::open(&path).unwrap();
    for key in ["a", "bad", "c"] {
        s.create_project(key, key).unwrap();
        s.link_repo(key, &format!("path:/{key}"), Some(&dir)).unwrap();
        s.set_workflow(&Actor::Human, key, all_on()).unwrap();
        s.create_task(&Actor::Human, key, NewTask { title: "x".into(), ..Default::default() }).unwrap();
    }
    let conn = kartaro_core::db::open(&path).unwrap();
    conn.execute("UPDATE projects SET workflow = 'bad' WHERE key = 'bad'", []).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let step = d.tick(&mut s, &config::Config::default());
    let started: Vec<_> = step.started.iter().map(|(run, _)| run.reference.as_str()).collect();
    assert_eq!(started, ["a#1", "c#1"]);
    assert_eq!(step.errors.len(), 1, "{:?}", step.errors);
    assert!(step.errors[0].starts_with("project bad: the saved workflow is not valid"), "{:?}", step.errors);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The setup command prepares a worktree one time, before the agent.
#[cfg(unix)]
#[test]
fn the_setup_runs_before_the_agent_in_a_new_worktree() {
    let (dir, mut s, config) = with_agent("setup", "echo agent >> agent.txt\n", true);
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "a@b.c"]);
    git(&dir, &["config", "user.name", "a"]);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let wf = s.workflow("api").unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Worktree, ..wf }).unwrap();
    assert!(s.set_setup(&agent("x"), "api", "true", 60).is_err());
    assert!(s.set_setup(&Actor::Human, "api", "true", 3601).is_err());
    assert_eq!(s.setup_for("api").unwrap(), None);

    // The process of the run is this test, not the program of the dispatcher.
    let mut d = dispatcher(&dir, "true", false);
    let start = |s: &mut Service, d: &mut dispatch::Dispatcher| {
        assert_eq!(d.tick(s, &config).errors, Vec::<String>::new());
        let run = s.runs(s.task("api#1").unwrap().id).unwrap().remove(0);
        dispatch::exec(s, &dir, run.id).unwrap();
        s.run(run.id).unwrap()
    };
    let lines = |run: &Run, name: &str| {
        let file = Path::new(run.folder.as_ref().unwrap()).join(name);
        std::fs::read_to_string(file).unwrap_or_default().lines().count()
    };
    s.set_setup(&Actor::Human, "api", "echo broken; exit 3", 60).unwrap();
    let run = start(&mut s, &mut d);
    assert_eq!(run.state, RunState::Failed);
    assert!(run.reason.starts_with("setup failed (exit 3"), "{}", run.reason);
    assert_eq!(lines(&run, "agent.txt"), 0);
    let logs = s.task_detail("api#1").unwrap().logs;
    assert!(logs.iter().any(|l| l.body.starts_with("setup failed") && l.body.ends_with("broken")), "{logs:?}");

    // "Try again" runs the setup again. After it passed, it does not run again.
    s.set_setup(&Actor::Human, "api", "echo \"$KARTARO_REPO\" >> ready.txt", 60).unwrap();
    for agents in 1..=2 {
        s.retry_run(&Actor::Human, run.id, None).unwrap();
        let run = start(&mut s, &mut d);
        assert!(run.reason.starts_with("the agent ended"), "{}", run.reason);
        assert_eq!((lines(&run, "ready.txt"), lines(&run, "agent.txt")), (1, agents));
    }
    let text = std::fs::read_to_string(Path::new(run.folder.as_ref().unwrap()).join("ready.txt")).unwrap();
    assert_eq!(text.trim(), dir.to_string_lossy());
    // Another command runs in the same worktree.
    s.set_setup(&Actor::Human, "api", "echo b >> ready.txt", 60).unwrap();
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    assert_eq!(lines(&start(&mut s, &mut d), "ready.txt"), 2);

    // A stop of the run ends the setup, and the agent does not start.
    s.set_setup(&Actor::Human, "api", "touch began; sleep 60", 60).unwrap();
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    d.tick(&mut s, &config);
    let began = Path::new(run.folder.as_ref().unwrap()).join("began");
    let time = std::time::Instant::now();
    std::thread::scope(|t| {
        t.spawn(|| {
            while !began.exists() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Service::open(&dir.join("kartaro.db")).unwrap().cancel_run(&Actor::Human, run.id).unwrap();
        });
        dispatch::exec(&mut s, &dir, run.id).unwrap();
    });
    assert!(time.elapsed() < std::time::Duration::from_secs(30));
    assert_eq!((state(&s, &run), lines(&run, "agent.txt")), (RunState::Cancelled, 3));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The approved cards show how good each agent and model is.
#[test]
fn the_quality_of_an_agent_comes_from_its_approved_cards() {
    let dir = temp("quality");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let choice = AgentChoice { model: "opus".into(), ..AgentChoice::of("claude") };
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), choice, ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    // One run of the author, then the review and the approval.
    let author = |s: &mut Service, r: &str| {
        let run = claim(s);
        assert_eq!(run.reference, r);
        s.end_run(run.id, "x").unwrap();
        mv(s, &Actor::Human, r, Status::Review);
        run.id
    };
    add(&mut s, "good");
    let good = author(&mut s, "api#1");
    mv(&mut s, &Actor::Human, "api#1", Status::Done);
    spend_run(&dir, good, None, Some(1.));

    add(&mut s, "back");
    let up = TaskUpdate { tags: Some(vec!["ui".into()]), ..Default::default() };
    s.update_task(&Actor::Human, "api#2", up).unwrap();
    let back = author(&mut s, "api#2");
    s.add_log(&agent("claude"), "api#2", "check failed (exit 1, 3 s):\nx").ok();
    s.add_log(&Actor::Human, "api#2", "check timed out after 9 s").unwrap();
    s.add_log(&agent("claude"), "api#2", "check failed\n✗ make test: failed (exit 1, 3 s)\nx").unwrap();
    s.add_log(&Actor::Human, "api#2", "setup failed (exit 1, 3 s)").unwrap();
    mv(&mut s, &Actor::Human, "api#2", Status::Todo);
    mv(&mut s, &Actor::Human, "api#2", Status::Review);
    assert_eq!(s.project_quality("api", None, None).unwrap()[0].approved, 1, "a card in review does not count");
    mv(&mut s, &Actor::Human, "api#2", Status::Done);
    spend_run(&dir, back, None, Some(2.));

    // The last author gets the card. A card with no run does not count.
    let pi = TaskUpdate { agent: Some(Some(AgentChoice::of("pi"))), ..Default::default() };
    add(&mut s, "pi");
    s.update_task(&Actor::Human, "api#3", pi).unwrap();
    author(&mut s, "api#3");
    mv(&mut s, &Actor::Human, "api#3", Status::Done);
    s.set_workflow(&Actor::Human, "api", Workflow::default()).unwrap();
    add(&mut s, "by hand");
    mv(&mut s, &Actor::Human, "api#4", Status::Review);
    mv(&mut s, &Actor::Human, "api#4", Status::Done);

    let q = s.project_quality("api", None, None).unwrap();
    let names: Vec<_> = q.iter().map(AgentQuality::label).collect();
    assert_eq!(names, ["claude opus", "pi"]);
    assert_eq!((q[0].approved, q[0].first_try, q[0].returned), (2, 1, 1));
    assert!(
        q[0].text().starts_with("2 cards · 1 of 2 approved the first time · 1 back from review · "),
        "{}",
        q[0].text()
    );
    assert_eq!(q[0].failed_checks, 3, "{}", q[0].failed_checks);
    assert_eq!(q[0].card_cost().unwrap(), "$1.50 per card");
    assert_eq!((q[1].card_cost(), q[1].text().as_str()), (None, "1 card · 1 of 1 approved the first time"));
    let ui = s.project_quality("api", None, Some("ui")).unwrap();
    assert_eq!((ui.len(), ui[0].approved, ui[0].first_try), (1, 1, 0));
    assert!(s.project_quality("api", Some(now() + 60), None).unwrap().is_empty());
    // A card that the human opened again is not approved.
    mv(&mut s, &Actor::Human, "api#3", Status::Todo);
    assert_eq!(s.project_quality("api", None, None).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saves the conversation of a run with this work time and cost.
fn spend_run(dir: &Path, run: i64, secs: Option<i64>, cost: Option<f64>) {
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    conn.execute(
        "INSERT INTO agent_sessions (project_id, kind, run_id, agent, session, folder, created_at, started_at, \
         ended_at, work_secs, cost) SELECT t.project_id, 'run', r.id, r.agent, '', '/', ?2, ?2, ?2, ?3, ?4 \
         FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1",
        (run, now(), secs, cost),
    )
    .unwrap();
}

/// Each row of the quality has only the cost and the time of its own agent and model.
#[test]
fn the_quality_has_the_cost_of_each_agent_and_model() {
    let dir = temp("quality-cost");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    // A run that ended, with its conversation.
    let ran = |task: &Task, agent: &str, model: &str, rule: &str, secs: Option<i64>, cost: Option<f64>| {
        let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
        conn.execute(
            "INSERT INTO runs (task_id, rule, entry, agent, model, mode, prompt, state, created_at, started_at) \
             VALUES (?1, ?2, 0, ?3, ?4, 'headless', '', 'done', ?5, ?5)",
            (task.id, rule, agent, model, now()),
        )
        .unwrap();
        spend_run(&dir, conn.last_insert_rowid(), secs, cost);
    };
    let approve = |s: &mut Service, r: &str| {
        mv(s, &Actor::Human, r, Status::Review);
        mv(s, &Actor::Human, r, Status::Done);
    };

    // `pi` starts the first card and `claude opus` ends it. Two models review it.
    let a = add(&mut s, "a");
    ran(&a, "pi", "", "work", None, Some(0.5));
    ran(&a, "claude", "opus", "work", Some(1800), Some(2.));
    ran(&a, "claude", "opus", "review", Some(600), Some(1.));
    ran(&a, "codex", "", "review", Some(600), Some(0.5));
    // "Run agent" has no model.
    spend(&dir, &a, now(), 9., 10);
    approve(&mut s, "api#1");
    // `codex` is the author of the second card and `claude opus` its reviewer.
    let b = add(&mut s, "b");
    ran(&b, "codex", "", "work", Some(1200), Some(1.));
    ran(&b, "claude", "opus", "review", Some(1200), Some(3.));
    approve(&mut s, "api#2");

    let rows = |s: &Service| -> Vec<_> {
        let row = |q: &AgentQuality| (q.label(), q.text(), q.card_cost(), q.hour_cost());
        s.project_quality("api", None, None).unwrap().iter().map(row).collect()
    };
    let row = |label: &str, text: &str, card: &str, hour: Option<&str>| {
        (label.to_string(), text.to_string(), Some(card.to_string()), hour.map(String::from))
    };
    let both = "2 cards · 1 of 1 approved the first time";
    let claude = row("claude opus", &format!("{both} · 2 reviewed"), "$3.00 per card", Some("$6.00/hour"));
    let codex = row("codex", &format!("{both} · 1 reviewed"), "$0.75 per card", Some("$3.00/hour"));
    let pi = row("pi", "1 card", "$0.50 per card", None);
    assert_eq!(rows(&s), [claude, codex, pi]);

    // A conversation with no time or no cost does not change the cost of an hour.
    ran(&b, "claude", "opus", "review", None, Some(2.));
    ran(&b, "claude", "opus", "review", Some(9000), None);
    let claude = &rows(&s)[0];
    assert_eq!((claude.2.as_deref(), claude.3.as_deref()), (Some("$4.00+ per card"), Some("$6.00/hour")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_next_card_skips_a_card_that_waits_on_another() {
    let mut s = setup(all_on());
    let dep = add(&mut s, "dep");
    let w =
        NewTask { title: "w".into(), priority: Some(0), waits_on: vec![dep.reference.clone()], ..Default::default() };
    let w = s.create_task(&Actor::Human, "api", w).unwrap();

    // The waiting card has the higher priority, but the card that can start now is next.
    assert_eq!(next(&s), Some(dep.id));

    // All the slots in use: `waits for a free slot` does not move the next card.
    let z = add(&mut s, "z");
    claim_ref(&mut s, &z.reference);
    assert_eq!(next(&s), Some(dep.id));

    // The pause hides the reason of the waiting card in `blocked`, but the card still waits.
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert_eq!(next(&s), Some(dep.id));
    s.set_paused(&Actor::Human, "api", false).unwrap();

    // The waiting card is next when its dependency ends.
    mv(&mut s, &Actor::Human, &dep.reference, Status::Done);
    assert_eq!(next(&s), Some(w.id));
}

#[test]
fn the_next_card_skips_a_card_at_its_run_limit_and_budget() {
    // The run limit holds the card: the card behind it is next.
    let mut s = setup(Workflow { max_runs: 1, ..all_on() });
    let a = add(&mut s, "a");
    let b = add(&mut s, "b");
    claim_ref(&mut s, &a.reference);
    mv(&mut s, &agent("claude"), &a.reference, Status::Review);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(first(&s).unwrap().2.unwrap(), "run limit (1/1); move the card to start again");
    assert_eq!(next(&s), Some(b.id));

    // The budget of the card holds the card.
    let dir = temp("next-budget");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let wf = Workflow { card_cost_cents: 500, ..all_on() };
    s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    let a = add(&mut s, "a");
    let b = add(&mut s, "b");
    spend(&dir, &a, now() - 5, 5.01, 100);
    assert!(first(&s).unwrap().2.unwrap().starts_with("card budget"));
    assert_eq!(next(&s), Some(b.id));

    // The budget of the day does not hold a card: the first card stays next.
    s.set_workflow(&Actor::Human, "api", Workflow { card_cost_cents: 0, day_tokens: 100, ..wf }).unwrap();
    spend(&dir, &a, now(), 0., 150);
    assert!(first(&s).unwrap().2.unwrap().starts_with("day budget"));
    assert_eq!(next(&s), Some(a.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_next_card_keeps_a_card_at_a_limit_of_the_project() {
    let mut s = setup(all_on());
    let a = add(&mut s, "a");
    let z = add(&mut s, "z");

    // All the slots in use: the card waits for a slot, and stays next.
    claim_ref(&mut s, &z.reference);
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("waits for a free slot"));
    assert_eq!(next(&s), Some(a.id));

    // The WIP limit.
    let wf = Workflow { concurrency: Concurrency::Parallel, max_parallel: 2, ..all_on() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s.set_wip_limit(&Actor::Human, "api", 1).unwrap();
    mv(&mut s, &Actor::Human, &z.reference, Status::Doing);
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("WIP limit (1/1)"));
    assert_eq!(next(&s), Some(a.id));

    // The pause stops the project, and the first card stays next.
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert_eq!(next(&s), Some(a.id));
}

#[test]
fn the_next_card_skips_a_card_whose_dependency_has_no_merge() {
    let dir = temp("next-merge");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);

    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let id = format!("path:{}", repo.display());
    s.link_repo("api", &id, Some(&repo)).unwrap();
    s.set_workflow(
        &Actor::Human,
        "api",
        Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, base_branch: "main".into(), ..all_on() },
    )
    .unwrap();
    let a = add(&mut s, "a");
    let b = NewTask { title: "b".into(), waits_on: vec![a.reference.clone()], ..Default::default() };
    let b = s.create_task(&Actor::Human, "api", b).unwrap();
    let c = add(&mut s, "c");
    let warning = |s: &Service| dispatch::missing_code(s, &b.reference).unwrap();
    assert!(warning(&s).unwrap().contains("not finished"));

    // The code of the done card a is not in the base branch.
    let (folder, _) = worktree::ensure(&repo, &dir.join("trees"), &format!("api-{}", a.number), "main").unwrap();
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    mv(&mut s, &Actor::Human, &a.reference, Status::Done);
    // "Run agent" warns about it.
    assert!(warning(&s).unwrap().ends_with("merge kartaro/api-1 first"));
    assert_eq!(dispatch::missing_code(&s, &c.reference).unwrap(), None);

    // All the slots in use, so no card can start: `waits for a free slot` hides
    // `merge kartaro/api-1 first`, but the next card is still the card behind b.
    let z = add(&mut s, "z");
    claim_ref(&mut s, &z.reference);
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("waits for a free slot"));
    assert_eq!(next(&s), Some(c.id));

    // The merge clears the obstacle of b, and the earlier card is next again.
    git(&repo, &["merge", "-q", "kartaro/api-1"]);
    assert_eq!(next(&s), Some(b.id));
    assert_eq!(warning(&s), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_next_card_checks_a_merge_with_the_default_base_branch() {
    // The empty base branch is the default and is valid: it is the `HEAD` of the repository. The
    // check of the dependencies also runs with it.
    let dir = temp("next-merge-head");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);

    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let id = format!("path:{}", repo.display());
    s.link_repo("api", &id, Some(&repo)).unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Worktree, max_parallel: 1, ..all_on() })
        .unwrap();
    let a = add(&mut s, "a");
    let b = NewTask { title: "b".into(), waits_on: vec![a.reference.clone()], ..Default::default() };
    let b = s.create_task(&Actor::Human, "api", b).unwrap();
    let c = add(&mut s, "c");

    // The code of the done card a is not in `HEAD`, the base of the worktrees.
    let (folder, _) = worktree::ensure(&repo, &dir.join("trees"), &format!("api-{}", a.number), "").unwrap();
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    mv(&mut s, &Actor::Human, &a.reference, Status::Done);

    // All the slots in use, so no card can start: `waits for a free slot` hides
    // `merge kartaro/api-1 first`, but the next card is still the card behind b.
    let z = add(&mut s, "z");
    claim_ref(&mut s, &z.reference);
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("waits for a free slot"));
    assert_eq!(next(&s), Some(c.id));

    // The merge into `main` clears the obstacle of b, and the earlier card is next again.
    git(&repo, &["merge", "-q", "kartaro/api-1"]);
    assert_eq!(next(&s), Some(b.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_next_card_skips_a_card_in_the_merge_queue() {
    let dir = temp("next-queue");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);

    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    let id = format!("path:{}", repo.display());
    s.link_repo("api", &id, Some(&repo)).unwrap();
    s.set_workflow(&Actor::Human, "api", all_on()).unwrap();
    let a = add(&mut s, "a");
    let b = add(&mut s, "b");
    git(&repo, &["branch", "kartaro/api-1"]);
    mv(&mut s, &Actor::Human, &a.reference, Status::Review);
    s.queue_merge(&Actor::Human, &a.reference, &order(&repo, a.number)).unwrap();

    // The merge queue holds the review card, also when the pause hides the reason.
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("the project is paused"));
    assert_eq!(next(&s), Some(b.id));
    s.set_paused(&Actor::Human, "api", false).unwrap();
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("the card is in the merge queue"));
    assert_eq!(next(&s), Some(b.id));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The merge order for one card, like in the test of the merge queue.
fn order(repo: &Path, card: i64) -> MergeOrder {
    MergeOrder {
        target: "main".into(),
        kind: merge::MergeKind::Merge,
        message: format!("card {card}"),
        delete_branch: true,
        branch_commit: merge::branch_commit(repo, &format!("kartaro/api-{card}")).unwrap(),
    }
}

#[test]
fn the_next_card_is_none_with_no_start() {
    // All the rules of the workflow are off.
    let mut s = setup(Workflow::default());
    add(&mut s, "a");
    assert_eq!(next(&s), None);
    // An empty queue.
    assert_eq!(dispatch::next_card(&s, "api", &[]).unwrap(), None);
}

#[test]
fn a_send_in_review_starts_a_new_review_run() {
    let (dir, mut s, config) = with_agent("send-review", "exit 0\n", true);
    let rule =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("fake"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { review: rule, ..s.workflow("api").unwrap() }).unwrap();
    let r = "api#1";
    // The reviewer approves, and the card stays in `review`.
    mv(&mut s, &Actor::Human, r, Status::Review);
    let review1 = claim_ref(&mut s, r);
    assert_eq!(review1.rule, RuleKind::Review);
    let reviewer = agent("codex");
    s.review_task(&reviewer, r, Verdict::Approve, "ok", None, &[]).unwrap();
    s.settle_runs(|_| false).unwrap();
    assert_eq!(s.task(r).unwrap().status, Status::Review);

    // The human sends the card to the reviewer again, without a change of the status.
    assert_eq!(s.send_rule(r).unwrap(), Some(RuleKind::Review));
    s.send_to_agent(&Actor::Human, r, RuleKind::Review, &config).unwrap();
    assert_eq!(s.task(r).unwrap().status, Status::Review);
    let review2 = claim_ref(&mut s, r);
    assert!(review2.id > review1.id);
    s.review_task(&reviewer, r, Verdict::Approve, "ok again", None, &[]).unwrap();
    assert_eq!(s.task(r).unwrap().status, Status::Review);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_send_in_doing_clears_the_owner_and_another_agent_takes_the_card() {
    let (dir, mut s, mut config) = with_agent("send-owner", "exit 3\n", false);
    config.set_prompt(PromptKind::Work, "Do {ref} again").unwrap();
    let r = "api#1";
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run1, _) = d.tick(&mut s, &config).started.remove(0);
    // The author works on the card. The run is still at work: the send waits for its end.
    let author = agent("claude");
    mv(&mut s, &author, r, Status::Doing);
    assert!(s.send_to_agent(&Actor::Human, r, RuleKind::Work, &config).is_err());
    dispatch::exec(&mut s, &dir, run1.id).unwrap();
    s.send_to_agent(&Actor::Human, r, RuleKind::Work, &config).unwrap();
    let a = s.task(r).unwrap();
    assert_eq!((a.status, a.owner.as_deref()), (Status::Doing, None));
    let (run2, _) = d.tick(&mut s, &config).started.remove(0);
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run2.id))).unwrap();
    assert!(script.contains("Do api#1 again\n\nYou worked on this task before"), "{script}");
    dispatch::exec(&mut s, &dir, run2.id).unwrap();
    // The owner is free: another agent takes the card and moves it to `review`.
    mv(&mut s, &agent("codex"), r, Status::Doing);
    assert_eq!(s.task(r).unwrap().owner.as_deref(), Some("codex"));
    mv(&mut s, &agent("codex"), r, Status::Review);
    assert_eq!(s.task(r).unwrap().status, Status::Review);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_from_review_sends_changes() {
    let mut s = setup(Workflow { review_rounds: 1, ..all_on() });
    let r = add(&mut s, "a").reference;
    // A new card sends `work`, in `todo` and in `doing`.
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Work));
    mv(&mut s, &Actor::Human, &r, Status::Doing);
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Work));
    mv(&mut s, &Actor::Human, &r, Status::Todo);

    // The reviewer asks changes: the card in `todo` sends `changes`, like `candidates`.
    let author = agent("claude");
    let work = claim(&mut s);
    mv(&mut s, &author, &r, Status::Doing);
    mv(&mut s, &author, &r, Status::Review);
    s.settle_runs(|_| false).unwrap();
    s.end_run(work.id, "exit 0").unwrap();
    let review = claim(&mut s);
    s.review_task(&agent("codex"), &r, Verdict::Changes, "fix it", None, &[]).unwrap();
    s.end_run(review.id, "exit 0").unwrap();
    assert_eq!(s.task(&r).unwrap().status, Status::Todo);
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Changes));

    // In `doing`, and also after the card waited for the human, the send stays `changes`.
    mv(&mut s, &author, &r, Status::Doing);
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Changes));
    mv(&mut s, &Actor::Human, &r, Status::AwaitingHuman);
    mv(&mut s, &Actor::Human, &r, Status::Doing);
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Changes));
}

#[test]
fn a_send_needs_a_status_and_an_enabled_rule() {
    let mut s = setup(all_on());
    let human = &Actor::Human;
    let cfg = config::Config::default();
    let r = add(&mut s, "a").reference;
    // A card for a human has no send.
    s.create_task(human, "api", NewTask { title: "h".into(), human: true, ..Default::default() }).unwrap();
    assert_eq!(s.send_rule("api#2").unwrap(), None);
    assert!(s.send_to_agent(human, "api#2", RuleKind::Work, &cfg).is_err());
    // Backlog, awaiting human and done have no send.
    mv(&mut s, human, &r, Status::Backlog);
    assert_eq!(s.send_rule(&r).unwrap(), None);
    mv(&mut s, human, &r, Status::AwaitingHuman);
    assert_eq!(s.send_rule(&r).unwrap(), None);
    mv(&mut s, human, &r, Status::Done);
    assert_eq!(s.send_rule(&r).unwrap(), None);
    // A rule that is off: no send in `review`.
    let off = Rule { enabled: false, ..Default::default() };
    s.set_workflow(human, "api", Workflow { review: off, ..all_on() }).unwrap();
    mv(&mut s, human, &r, Status::Review);
    assert_eq!(s.send_rule(&r).unwrap(), None);
    assert!(s.send_to_agent(human, &r, RuleKind::Review, &cfg).is_err());
}

#[test]
fn a_send_passes_the_limits_of_a_start_by_a_rule() {
    let dir = temp("send-limits");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { card_cost_cents: 500, max_runs: 1, ..all_on() }).unwrap();
    let a = add(&mut s, "a");
    let r = a.reference.clone();
    // One run of the card is over, and the card is over its budget: a start by a rule waits at
    // the run limit. The author gave the card back, so the entry is new and it is a
    // candidate again.
    let past = claim(&mut s);
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    s.end_run(past.id, "exit 1").unwrap();
    mv(&mut s, &agent("claude"), &r, Status::Todo);
    spend(&dir, &a, now() - 5, 5.01, 100);
    let before =
        s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == r).expect("the card is a candidate");
    assert_eq!(before.blocked.as_deref(), Some("run limit (1/1); move the card to start again"));

    // The run limit and the budget of a start by a rule do not count for a send.
    s.send_to_agent(&Actor::Human, &r, RuleKind::Work, &config::Config::default()).unwrap();
    let c = s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == r).expect("the card is a candidate");
    assert_eq!(c.blocked, None);

    // The pause of the project still stops the run.
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("the project is paused"));
    s.set_paused(&Actor::Human, "api", false).unwrap();

    // One slot: the queued run waits for the run of another card.
    let z = add(&mut s, "z");
    claim_ref(&mut s, &z.reference);
    assert_eq!(first(&s).unwrap().2.as_deref(), Some("waits for a free slot"));
    s.settle_runs(|_| false).unwrap();

    // The usage limit of the CLI stops the run, and the send does not delete it.
    let key = match c.choice.agent.as_str() {
        "claude" | "codex" => c.choice.agent.clone(),
        _ => format!("{} {}", c.choice.agent, c.choice.model).trim_end().into(),
    };
    let conn = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    conn.execute("INSERT INTO agent_limits (agent, until) VALUES (?1, ?2)", (&key, now() + 3600)).unwrap();
    drop(conn);
    let mut queue = dispatch::queue(&s, "api", &config::Config::default()).unwrap();
    let blocked = queue.remove(0).blocked;
    assert!(blocked.as_deref().unwrap_or_default().starts_with(&format!("{}: usage limit until", key)), "{blocked:?}");
    assert!(s.agent_limit(&key).unwrap().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_send_checks_the_actor_the_run_and_the_rule() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let cfg = config::Config::default();
    // Only a human sends.
    assert!(s.send_to_agent(&agent("claude"), &r, RuleKind::Work, &cfg).is_err());
    // The rule must be the rule of the card now.
    assert!(s.send_to_agent(&Actor::Human, &r, RuleKind::Review, &cfg).is_err());
    assert!(s.send_to_agent(&Actor::Human, &r, RuleKind::Changes, &cfg).is_err());
    // A run works on the card: no second run.
    let run = claim(&mut s);
    assert!(s.send_to_agent(&Actor::Human, &r, RuleKind::Work, &cfg).is_err());
    s.end_run(run.id, "exit 1").unwrap();
    // The rule changed since the menu opened: the send with the old rule fails.
    mv(&mut s, &Actor::Human, &r, Status::Review);
    assert!(s.send_to_agent(&Actor::Human, &r, RuleKind::Work, &cfg).is_err());
    assert_eq!(s.send_rule(&r).unwrap(), Some(RuleKind::Review));
    // A run that waits for the human is also a run at work: no second run.
    let b = add(&mut s, "b").reference;
    let wait = claim_ref(&mut s, &b);
    mv(&mut s, &Actor::Human, &b, Status::AwaitingHuman);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &wait), RunState::Waiting);
    mv(&mut s, &Actor::Human, &b, Status::Doing);
    match s.send_to_agent(&Actor::Human, &b, RuleKind::Work, &cfg) {
        Err(Error::Invalid(msg)) => assert!(msg.contains("has a run that works"), "{msg}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_send_waits_for_the_open_conversation_of_the_author() {
    // The run is over, but the CLI of the author is still open in its terminal: the send waits.
    let (dir, mut s, config) = with_agent("send-terminal", "exit 0\n", false);
    let mut d = dispatcher(&dir, &nothing(), true);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    // The human stops the run in the board. The terminal of the author stays open.
    s.end_run(run.id, "exit 0").unwrap();
    match s.send_to_agent(&Actor::Human, "api#1", RuleKind::Work, &config) {
        Err(Error::Invalid(msg)) => assert!(msg.contains("works in its terminal"), "{msg}"),
        other => panic!("{other:?}"),
    }
    // With the conversation closed, the send goes through and frees the card.
    let open = s.last_session(SessionOwner::Run(run.id)).unwrap().expect("the conversation is open");
    session::end(&mut s, open.id).unwrap();
    s.send_to_agent(&Actor::Human, "api#1", RuleKind::Work, &config).unwrap();
    assert_eq!(s.task("api#1").unwrap().owner, None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_prompt_of_a_send_matches_the_work_in_the_folder() {
    let (dir, mut s, mut config) = with_agent("send-prompt", "exit 0\n", true);
    config.set_prompt(PromptKind::Work, "Do {ref} my way").unwrap();
    let rule =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("fake"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { review: rule, ..s.workflow("api").unwrap() }).unwrap();
    let mut d = dispatcher(&dir, &nothing(), true);

    // A card in `review` starts clean: no note about an earlier work.
    mv(&mut s, &Actor::Human, "api#1", Status::Review);
    assert_eq!(s.send_rule("api#1").unwrap(), Some(RuleKind::Review));
    s.send_to_agent(&Actor::Human, "api#1", RuleKind::Review, &config).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(script.contains("Review the code of api#1"), "{script}");
    assert!(!script.contains("worked on this task"), "{script}");
    dispatch::exec(&mut s, &dir, run.id).unwrap();

    // A card in `doing`: the agent worked in the folder, and the prompt says it.
    let b = add(&mut s, "b");
    mv(&mut s, &Actor::Human, &b.reference, Status::Doing);
    s.send_to_agent(&Actor::Human, &b.reference, RuleKind::Work, &config).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let script = std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    assert!(script.contains("Do api#2 my way\n\nYou worked on this task before"), "{script}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Sends the card to review with a code round that has the changes `since` the round before it.
fn send_code(s: &mut Service, r: &str, since: Option<&str>) {
    let CodeChange::Round(mut snapshot) = round() else { unreachable!() };
    snapshot.since = since.map(Into::into);
    let up = TaskUpdate { status: Some(Status::Review), code: Some(CodeChange::Round(snapshot)), ..Default::default() };
    s.update_task(&Actor::Agent("fake".into()), r, up).unwrap();
}

#[test]
fn the_second_review_of_a_reviewer_reads_only_the_changes() {
    let (dir, mut s, mut config) = with_agent("review-again", "exit 0\n", true);
    let rule =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("fake"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { review: rule, ..s.workflow("api").unwrap() }).unwrap();
    let mut d = dispatcher(&dir, &nothing(), true);
    let reviewer = Actor::Agent("fake".into());
    let script = |run: &Run| std::fs::read_to_string(dir.join(format!("runs/run-{}.sh", run.id))).unwrap();
    let again = "You reviewed this card before. Now do a short review.";
    // `true` when `part` comes after the prompt `head` in the script.
    let after = |text: &str, head: &str| text.find(head).zip(text.find(again)).is_some_and(|(a, b)| a < b);
    let verdict = |s: &mut Service, dir: &Path, run: &Run, text: &str| {
        s.review_task(&reviewer, "api#1", Verdict::Changes, text, Some(run.id), &[]).unwrap();
        dispatch::exec(s, dir, run.id).unwrap();
    };

    // The first review of the reviewer is complete.
    send_code(&mut s, "api#1", None);
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let text = script(&run);
    assert!(text.contains("Review the code of api#1") && !text.contains(again), "{text}");
    verdict(&mut s, &dir, &run, "wrong");

    // The human sends the card to the same reviewer: it reads only the changes since that round.
    send_code(&mut s, "api#1", Some("diff of round 2"));
    s.send_to_agent(&Actor::Human, "api#1", RuleKind::Review, &config).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let text = script(&run);
    assert!(after(&text, "Review the code of api#1"), "{text}");
    assert!(text.contains(&format!("{{\"id\": \"api#1\", \"run\": {}}}", run.id)), "{text}");
    verdict(&mut s, &dir, &run, "still wrong");

    // The prompt of the human stays, with the part of the second review after it.
    config.set_prompt(PromptKind::Review, "Read {ref} your way").unwrap();
    send_code(&mut s, "api#1", Some("diff of round 3"));
    s.send_to_agent(&Actor::Human, "api#1", RuleKind::Review, &config).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let text = script(&run);
    assert!(after(&text, "Read api#1 your way"), "{text}");
    verdict(&mut s, &dir, &run, "wrong again");

    // The card has no new code (a rebase with no change): the changes are empty and the review is short.
    send_code(&mut s, "api#1", Some(""));
    s.send_to_agent(&Actor::Human, "api#1", RuleKind::Review, &config).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let text = script(&run);
    assert!(after(&text, "Read api#1 your way"), "{text}");
    assert!(text.contains("shows no new code") && text.contains("conflict markers"), "{text}");
    verdict(&mut s, &dir, &run, "nothing new");

    // Kartaro does not know the changes: the review is complete.
    send_code(&mut s, "api#1", None);
    s.send_to_agent(&Actor::Human, "api#1", RuleKind::Review, &config).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    let text = script(&run);
    assert!(text.contains("Read api#1 your way") && !text.contains(again), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Approves a plan with one agent and gives the references of its cards.
fn one_agent_plan(s: &mut Service, titles: &[&str]) -> Vec<String> {
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("pi")).unwrap().id;
    let items: Vec<_> = titles.iter().map(|t| PlanItem { title: (*t).into(), ..Default::default() }).collect();
    s.propose_plan(&agent("pi"), id, None, &items).unwrap();
    let tasks = s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    tasks.into_iter().map(|t| t.reference).collect()
}

fn why(s: &Service, r: &str) -> Option<String> {
    let list = dispatch::queue(s, "api", &config::Config::default()).unwrap();
    list.into_iter().find(|c| c.reference == r).expect("the card is a candidate").blocked
}

#[test]
fn the_cards_of_a_plan_go_to_one_conversation() {
    let mut k = Kept::new("plan-one", false);
    // The first card of the project comes from `Kept`.
    mv(&mut k.s, &Actor::Human, "api#1", Status::Done);
    let r = one_agent_plan(&mut k.s, &["a", "b", "c", "d"]);
    let first = k.tick().unwrap();
    assert_eq!((first.reference.as_str(), first.choice.agent.as_str()), (r[0].as_str(), "claude"));
    let talk = k.session(SessionOwner::Run(first.id));
    mv(&mut k.s, &Actor::Human, &r[0], Status::Review);
    k.s.settle_runs(|_| true).unwrap();
    // The terminal of the first card is open.
    assert_eq!(why(&k.s, &r[1]).unwrap(), "waits for the terminal of claude to close");
    k.finish(&talk, 10);
    // "Agents by card" does not change the agent of the plan.
    let mut wf = k.s.workflow("api").unwrap();
    wf.work.choice = AgentChoice::of("pi");
    k.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let second = k.tick().unwrap();
    assert_eq!((second.reference.as_str(), second.choice.agent.as_str()), (r[1].as_str(), "claude"));
    assert!(k.script(&second).contains(&format!("--resume {}", talk.session)), "{}", k.script(&second));
    let next = k.session(SessionOwner::Run(second.id));
    k.finish(&next, 25);

    // The changes of the first card continue the last conversation, also with `keep_conversation` off.
    mv(&mut k.s, &Actor::Human, &r[1], Status::Review);
    mv(&mut k.s, &Actor::Human, &r[0], Status::Todo);
    k.s.settle_runs(|_| false).unwrap();
    let changes = k.tick().unwrap();
    assert_eq!((changes.reference.as_str(), changes.rule), (r[0].as_str(), RuleKind::Changes));
    assert!(k.script(&changes).contains(&format!("--resume {}", talk.session)));
    let last = k.session(SessionOwner::Run(changes.id));
    k.finish(&last, 30);
    mv(&mut k.s, &Actor::Human, &r[0], Status::Review);
    k.s.settle_runs(|_| false).unwrap();

    // Another CLI on a card has its own conversation. The plan keeps its conversation.
    let up = TaskUpdate { agent: Some(Some(AgentChoice::of("pi"))), ..Default::default() };
    k.s.update_task(&Actor::Human, &r[2], up).unwrap();
    let other = k.tick().unwrap();
    assert_eq!((other.reference.as_str(), other.choice.agent.as_str()), (r[2].as_str(), "pi"));
    let own = k.session(SessionOwner::Run(other.id));
    session::finish(&mut k.s, &k.stores, &own, None).unwrap();
    mv(&mut k.s, &Actor::Human, &r[2], Status::Review);
    k.s.settle_runs(|_| false).unwrap();

    // A send is always a new conversation, with the agent of the plan.
    mv(&mut k.s, &Actor::Human, &r[3], Status::Doing);
    k.s.send_to_agent(&Actor::Human, &r[3], RuleKind::Work, &k.config).unwrap();
    let sent = k.tick().unwrap();
    assert_eq!((sent.reference.as_str(), sent.choice.agent.as_str()), (r[3].as_str(), "claude"));
    assert!(k.script(&sent).contains("/no/claude --session-id "), "{}", k.script(&sent));
    let _ = std::fs::remove_dir_all(&k.dir);
}

#[test]
fn a_plan_does_not_continue_an_escalation_conversation() {
    let mut k = Kept::new("plan-escalation", true).escalate("claude", 1);
    let mut wf = k.s.workflow("api").unwrap();
    wf.escalation.model = "opus".into();
    k.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    mv(&mut k.s, &Actor::Human, "api#1", Status::Done);
    let cards = one_agent_plan(&mut k.s, &["a", "b"]);
    let first = k.tick().unwrap();
    let talk = k.session(SessionOwner::Run(first.id));
    k.finish(&talk, 10);
    mv(&mut k.s, &Actor::Human, &cards[0], Status::Review);
    k.s.settle_runs(|_| true).unwrap();
    let review = k.tick().unwrap();
    assert_eq!((review.reference.as_str(), review.rule), (cards[0].as_str(), RuleKind::Review));
    k.s.review_task(&agent("claude"), &cards[0], Verdict::Changes, "wrong", None, &[]).unwrap();
    k.s.end_run(review.id, "exit 0").unwrap();
    let escalated = k.tick().unwrap();
    assert_eq!(escalated.reference, cards[0]);
    assert!(escalated.escalation);
    assert_eq!(escalated.choice.model, "opus");
    let own = k.session(SessionOwner::Run(escalated.id));
    assert_ne!(own.session, talk.session);
    k.finish(&own, 10);
    mv(&mut k.s, &Actor::Human, &cards[0], Status::Done);
    k.s.settle_runs(|_| true).unwrap();
    let next = k.tick().unwrap();
    assert_eq!(next.reference, cards[1]);
    assert_eq!(next.choice, first.choice);
    assert_eq!(k.session(SessionOwner::Run(next.id)).session, talk.session);
    let _ = std::fs::remove_dir_all(&k.dir);
}

#[test]
fn a_card_waits_for_the_agent_of_its_plan() {
    let mut s = setup(Workflow { concurrency: Concurrency::Parallel, max_parallel: 4, ..all_on() });
    let r = one_agent_plan(&mut s, &["a", "b"]);
    let free = add(&mut s, "free");
    let a = claim_ref(&mut s, &r[0]);
    let busy = format!("waits for {}: one agent does the plan", r[0]);
    assert_eq!(why(&s, &r[1]), Some(busy.clone()));
    // A card out of the plan uses the free slot.
    assert_eq!(next(&s), Some(free.id));
    let c = claim(&mut s);
    assert_eq!(c.reference, free.reference);

    // A run that failed can leave changes in the folder.
    s.end_run(a.id, "x").unwrap();
    assert_eq!(why(&s, &r[1]), None, "the card of the failed run is still in todo");
    mv(&mut s, &Actor::Human, &r[0], Status::Doing);
    assert_eq!(why(&s, &r[1]), Some(format!("waits for {}: its agent failed", r[0])));

    // Two runs in the queue: the older one starts, and the other one waits.
    mv(&mut s, &Actor::Human, &r[1], Status::Doing);
    let config = config::Config::default();
    s.send_to_agent(&Actor::Human, &r[1], RuleKind::Work, &config).unwrap();
    s.retry_run(&Actor::Human, a.id, None).unwrap();
    assert_eq!((why(&s, &r[0]), why(&s, &r[1])), (None, Some(busy.clone())));
    let again = claim_ref(&mut s, &r[0]);
    assert_eq!(again.id, a.id);
    // The process still works after the approval of its card.
    mv(&mut s, &Actor::Human, &r[0], Status::Done);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(why(&s, &r[1]), Some(busy));
    s.settle_runs(|_| false).unwrap();
    assert_eq!(why(&s, &r[1]), None);
}

#[test]
fn a_project_has_work_while_an_agent_works_or_can_start() {
    let mut s = setup(all_on());
    assert!(!s.has_agent_work("api").unwrap());
    add(&mut s, "a");
    assert!(s.has_agent_work("api").unwrap(), "the card can start");
    assert!(s.working_projects().unwrap().is_empty());
    s.set_paused(&Actor::Human, "api", true).unwrap();
    assert!(!s.has_agent_work("api").unwrap(), "the project is paused");
    s.set_paused(&Actor::Human, "api", false).unwrap();
    let run = claim(&mut s);
    assert_eq!(s.working_projects().unwrap(), ["api"]);
    assert!(s.has_agent_work("api").unwrap());
    s.end_run(run.id, "exit 1").unwrap();
    assert!(s.working_projects().unwrap().is_empty() && !s.has_agent_work("api").unwrap());
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    assert!(s.has_agent_work("api").unwrap(), "the run is in the queue");
}

#[test]
fn a_stopped_run_keeps_its_slot_until_its_process_ends() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let other = add(&mut s, "b").reference;
    let blocked =
        |s: &Service, r: &str| s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == r).unwrap().blocked;
    let run = claim(&mut s);
    // The human moves the card. The agent still ends.
    mv(&mut s, &Actor::Human, &r, Status::Backlog);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
    assert_eq!(blocked(&s, &other).as_deref(), Some("waits for a free slot"));
    s.end_run_from(run.id, Some(run.started_at), "exit 0").unwrap();
    assert_eq!((state(&s, &run), blocked(&s, &other)), (RunState::Cancelled, None));

    // The human stops the run, and something kills its process.
    let run = claim_ref(&mut s, &other);
    mv(&mut s, &Actor::Human, &r, Status::Todo);
    s.cancel_run(&Actor::Human, run.id).unwrap();
    s.settle_runs(|_| true).unwrap();
    assert_eq!(blocked(&s, &r).as_deref(), Some("waits for a free slot"));
    // Another slot is free, but the same card waits for its old agent.
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Parallel, ..all_on() }).unwrap();
    assert_eq!(blocked(&s, &r), None);
    // An agent with MCP does not get the card of the agent that still ends.
    let project = s.task(&other).unwrap().project_id;
    mv(&mut s, &Actor::Human, &r, Status::Backlog);
    mv(&mut s, &Actor::Human, &other, Status::Todo);
    assert!(s.next_task("codex", project, "").unwrap().is_none());
    mv(&mut s, &Actor::Human, &r, Status::Todo);
    s.retry_run(&Actor::Human, run.id, None).unwrap();
    assert_eq!(blocked(&s, &other).as_deref(), Some("waits for a free slot"));
    s.settle_runs(|_| false).unwrap();
    assert_eq!(blocked(&s, &other), None);
}

#[test]
fn only_the_owner_or_the_reviewer_adds_a_subtask() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let free = add(&mut s, "free").reference;
    let sub = |s: &mut Service, by: &str| {
        let new = NewTask { title: "sub".into(), parent: Some(r.clone()), ..Default::default() };
        s.create_task(&agent(by), "api", new)
    };
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    let done = sub(&mut s, "claude").unwrap().reference;
    mv(&mut s, &Actor::Human, &done, Status::Done);
    assert!(matches!(sub(&mut s, "codex"), Err(Error::Forbidden(_))));
    let up = TaskUpdate { parent: Some(Some(r.clone())), ..Default::default() };
    assert!(matches!(s.update_task(&agent("codex"), &free, up.clone()), Err(Error::Forbidden(_))));
    mv(&mut s, &agent("claude"), &r, Status::Review);
    assert!(sub(&mut s, "codex").is_err(), "no review run works");
    claim_ref(&mut s, &r);
    sub(&mut s, "codex").unwrap();
    s.update_task(&agent("codex"), &free, up.clone()).unwrap();
    s.review_task(&agent("codex"), &r, Verdict::Approve, "ok", None, &[]).unwrap();
    assert!(sub(&mut s, "codex").is_err(), "the review ended");
    // The same parent again is not a change.
    s.update_task(&agent("codex"), &free, up).unwrap();
}

/// Three reviewers in sequence: `claude`, then `codex` and `pi`.
fn three() -> Workflow {
    let mut wf = Workflow { review_rounds: 2, max_runs: 20, ..all_on() };
    wf.review.choice = AgentChoice::of("claude");
    wf.extra_reviewers = ["codex", "pi"]
        .map(|bin| Reviewer {
            name: bin.into(),
            choice: AgentChoice::of(bin),
            mode: Some(RunMode::Headless),
            prompt: format!("Prompt of {bin}"),
            ..Default::default()
        })
        .into();
    wf
}

/// A card in review after the run of its author.
fn in_review(wf: Workflow) -> (Service, Task) {
    let mut s = setup(wf);
    let task = add(&mut s, "a");
    write(&mut s, &task.reference);
    (s, task)
}

/// The author does the work of the next run.
fn write(s: &mut Service, r: &str) {
    claim(s);
    mv(s, &agent("claude"), r, Status::Doing);
    mv(s, &agent("claude"), r, Status::Review);
    s.settle_runs(|_| false).unwrap();
}

/// The next reviewer gives its verdict and its process ends.
fn review(s: &mut Service, r: &str, verdict: Verdict) -> Run {
    let run = claim(s);
    assert_eq!(run.rule, RuleKind::Review);
    s.review_task(&agent("reviewer"), r, verdict, "text", None, &[]).unwrap();
    s.end_run(run.id, "exit 0").unwrap();
    s.run(run.id).unwrap()
}

fn who(run: &Run) -> (i64, i64, &str) {
    (run.reviewer, run.round, run.choice.agent.as_str())
}

#[test]
fn all_the_reviewers_approve_in_sequence() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    let one = claim(&mut s);
    assert_eq!(who(&one), (0, 0, "claude"));
    // One run at a time, also before the verdict.
    assert!(s.run_candidates("api").unwrap().is_empty());
    let moves = s.run_moves(&one).unwrap();
    assert!(moves.contains("1 of 3") && moves.contains("the next reviewer starts"), "{moves}");
    s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", None, &[]).unwrap();
    s.end_run(one.id, "exit 0").unwrap();
    assert_eq!(approval(&s, task.id), None);

    let second = review(&mut s, r, Verdict::Approve);
    assert_eq!((who(&second), second.prompt.as_str()), ((1, 0, "codex"), "Prompt of codex"));
    assert_eq!(approval(&s, task.id), None);
    let third = claim(&mut s);
    assert_eq!(who(&third), (2, 0, "pi"));
    assert!(!s.run_moves(&third).unwrap().contains("next reviewer"));
    s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", None, &[]).unwrap();
    s.end_run(third.id, "exit 0").unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("claude, codex, pi"));
    assert_eq!(first(&s), None);
}

#[test]
fn changes_stop_the_round_and_all_review_again() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    review(&mut s, r, Verdict::Approve);
    review(&mut s, r, Verdict::Changes);
    assert_eq!(s.task(r).unwrap().status, Status::Todo);
    write(&mut s, r);
    for id in 0..3 {
        assert_eq!(review(&mut s, r, Verdict::Approve).reviewer, id);
    }
    assert!(approval(&s, task.id).is_some());

    // A send to the reviewers opens a new round with all of them.
    s.send_to_agent(&Actor::Human, r, RuleKind::Review, &config::Config::default()).unwrap();
    assert_eq!(approval(&s, task.id), None);
    let again = review(&mut s, r, Verdict::Approve);
    assert_eq!((again.reviewer, again.round), (0, 1));
    assert_eq!(review(&mut s, r, Verdict::Approve).reviewer, 1);
}

#[test]
fn the_rounds_count_one_time_each() {
    let (mut s, task) = in_review(Workflow { review_rounds: 2, ..three() });
    let r = &task.reference;
    for _ in 0..2 {
        review(&mut s, r, Verdict::Approve);
        review(&mut s, r, Verdict::Changes);
        assert_eq!(s.task(r).unwrap().status, Status::Todo);
        write(&mut s, r);
    }
    review(&mut s, r, Verdict::Changes);
    assert_eq!(s.task(r).unwrap().status, Status::Review);
    assert_eq!(first(&s), None);
}

#[test]
fn a_failed_reviewer_stops_the_sequence_until_a_new_try() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    review(&mut s, r, Verdict::Approve);
    let failed = claim(&mut s);
    s.end_run(failed.id, "exit 1").unwrap();
    assert_eq!(state(&s, &failed), RunState::Failed);
    assert_eq!(first(&s), None);

    s.retry_run(&Actor::Human, failed.id, None).unwrap();
    let again = review(&mut s, r, Verdict::Approve);
    assert_eq!((again.id, again.reviewer, again.prompt.as_str()), (failed.id, 1, "Prompt of codex"));
    assert_eq!(review(&mut s, r, Verdict::Approve).reviewer, 2);
    assert!(approval(&s, task.id).is_some());
}

#[test]
fn a_failed_reviewer_retries_in_its_conversation_and_gives_one_verdict() {
    let dir = temp("retry-review");
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    review(&mut s, r, Verdict::Approve);
    let failed = claim(&mut s);
    assert_eq!((failed.rule, failed.reviewer), (RuleKind::Review, 1));
    saved_session(&mut s, &failed, &dir);
    s.end_run(failed.id, "the agent ended (exit 3) and did not finish the card").unwrap();
    assert_eq!(state(&s, &failed), RunState::Queued);
    assert_eq!(s.run_candidates("api").unwrap()[0].resume, Some(failed.id));

    let again = claim(&mut s);
    assert_eq!((again.id, again.reviewer, again.round), (failed.id, 1, 0));
    s.review_task(&agent("reviewer"), r, Verdict::Approve, "one", None, &[]).unwrap();
    s.end_run(again.id, "exit 0").unwrap();
    assert_eq!(state(&s, &again), RunState::Done);
    assert!(s.run_candidates("api").unwrap()[0].resume.is_none());
    let next = claim(&mut s);
    assert_eq!((next.reviewer, next.round), (2, 0));
    assert_eq!(approval(&s, task.id), None);
    s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", None, &[]).unwrap();
    s.end_run(next.id, "exit 0").unwrap();
    assert_eq!(approval(&s, task.id).as_deref(), Some("claude, codex, pi"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn new_code_in_a_round_hides_the_approval() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    let first = review(&mut s, r, Verdict::Approve);
    while now() <= first.started_at {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    s.update_task(&agent("claude"), r, TaskUpdate { code: Some(round()), ..Default::default() }).unwrap();
    review(&mut s, r, Verdict::Approve);
    review(&mut s, r, Verdict::Approve);
    assert_eq!(approval(&s, task.id), None);
}

#[test]
fn the_run_limit_stops_a_round() {
    let (mut s, task) = in_review(Workflow { max_runs: 2, ..three() });
    review(&mut s, &task.reference, Verdict::Approve);
    let (_, _, blocked) = first(&s).unwrap();
    assert!(blocked.unwrap().starts_with("run limit (2/2)"));
    assert_eq!(approval(&s, task.id), None);
}

#[test]
fn the_reviewers_can_change_during_a_review() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    review(&mut s, r, Verdict::Approve);
    // `pi` goes away and a new reviewer comes. The card does not wait for them.
    while now() <= s.task(r).unwrap().status_at {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut wf = s.workflow("api").unwrap();
    wf.extra_reviewers.pop();
    wf.extra_reviewers.push(Reviewer { name: "late".into(), ..Default::default() });
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    assert_eq!(review(&mut s, r, Verdict::Approve).reviewer, 1);
    assert_eq!(first(&s), None);
    assert_eq!(approval(&s, task.id).as_deref(), Some("claude, codex"));
    // A send has all the reviewers of now.
    s.send_to_agent(&Actor::Human, r, RuleKind::Review, &config::Config::default()).unwrap();
    for id in [0, 1, 3] {
        assert_eq!(review(&mut s, r, Verdict::Approve).reviewer, id);
    }
}

#[test]
fn a_reviewer_added_after_a_send_does_not_join_the_round() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    for _ in 0..3 {
        review(&mut s, r, Verdict::Approve);
    }
    s.send_to_agent(&Actor::Human, r, RuleKind::Review, &config::Config::default()).unwrap();
    let add_reviewer = |s: &mut Service, name: &str| {
        let sent = s.runs(task.id).unwrap().remove(0).created_at;
        while now() <= sent {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let mut wf = s.workflow("api").unwrap();
        wf.extra_reviewers.push(Reviewer { name: name.into(), ..Default::default() });
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
    };
    add_reviewer(&mut s, "during");
    for id in 0..3 {
        assert_eq!(review(&mut s, r, Verdict::Approve).reviewer, id);
    }
    add_reviewer(&mut s, "after");
    assert_eq!(first(&s), None);
    assert!(approval(&s, task.id).is_some());
}

/// Three reviewers that work at the same time, with `slots` places.
fn at_once(slots: i64) -> Workflow {
    let parallel = (Concurrency::Parallel, ReviewOrder::Parallel);
    Workflow { concurrency: parallel.0, review_order: parallel.1, max_parallel: slots, ..three() }
}

/// Claims all the runs that can start now.
fn claim_all(s: &mut Service) -> Vec<Run> {
    let mut runs = Vec::new();
    while s.run_candidates("api").unwrap().iter().any(|c| c.blocked.is_none()) {
        runs.push(claim(s));
    }
    runs
}

fn verdict(s: &mut Service, run: &Run, verdict: Verdict) -> Task {
    let t = s.review_task(&agent("reviewer"), &run.reference, verdict, "text", Some(run.id), &[]).unwrap();
    s.end_run(run.id, "exit 0").unwrap();
    t
}

#[test]
fn parallel_reviewers_start_together_within_the_slots() {
    let (mut s, _) = in_review(at_once(2));
    let runs = claim_all(&mut s);
    assert_eq!(runs.iter().map(|r| r.reviewer).collect::<Vec<_>>(), [0, 1]);
    let waiting = s.run_candidates("api").unwrap();
    assert_eq!((waiting.len(), waiting[0].reviewer), (1, 2));
    assert_eq!(waiting[0].blocked.as_deref(), Some("waits for a free slot"));
    let moves = s.run_moves(&runs[1]).unwrap();
    assert!(moves.contains(&format!("run = {}.", runs[1].id)), "{moves}");
    assert!(moves.contains("at the same time") && !moves.contains("next reviewer"), "{moves}");
    verdict(&mut s, &runs[0], Verdict::Approve);
    assert_eq!(claim(&mut s).reviewer, 2);
}

#[test]
fn a_verdict_selects_its_run() {
    let (mut s, task) = in_review(at_once(3));
    let r = &task.reference;
    let runs = claim_all(&mut s);
    let mut error = |run: Option<i64>| {
        s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", run, &[]).unwrap_err().to_string()
    };
    assert!(error(None).contains("give `run`"));
    assert!(error(Some(9999)).contains("is not a run of api#1"));
    // The first run is the run of the author.
    assert!(error(Some(runs[0].id - 1)).contains("is not a review run"));
    s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", Some(runs[0].id), &[]).unwrap();
    let again = s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", Some(runs[0].id), &[]).unwrap_err();
    assert!(again.to_string().contains("has a verdict already"), "{again}");
    s.cancel_run(&Actor::Human, runs[1].id).unwrap();
    let stopped = s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", Some(runs[1].id), &[]).unwrap_err();
    assert!(stopped.to_string().contains("is not active"), "{stopped}");
    // One run waits for a verdict, so `run` is not necessary.
    s.review_task(&agent("reviewer"), r, Verdict::Approve, "ok", None, &[]).unwrap();
}

#[test]
fn changes_wait_for_the_reviewers_at_work_and_count_one_round() {
    let (mut s, task) = in_review(Workflow { review_rounds: 2, ..at_once(2) });
    let r = &task.reference;
    for round in 1..=2 {
        let runs = claim_all(&mut s);
        assert_eq!(verdict(&mut s, &runs[0], Verdict::Changes).status, Status::Review);
        // No other reviewer starts, also with a free slot.
        assert!(s.run_candidates("api").unwrap().is_empty());
        assert!(s.run_moves(&runs[1]).unwrap().contains("back to todo after the other"), "round {round}");
        assert_eq!(verdict(&mut s, &runs[1], Verdict::Changes).status, Status::Todo);
        write(&mut s, r);
    }
    // Two rounds with two `changes` each are two rounds. No round is left.
    let runs = claim_all(&mut s);
    assert_eq!(verdict(&mut s, &runs[0], Verdict::Changes).status, Status::Review);
    assert_eq!(verdict(&mut s, &runs[1], Verdict::Approve).status, Status::Review);
    assert!(s.run_candidates("api").unwrap().is_empty());
}

#[test]
fn the_failure_or_the_cancel_of_the_last_reviewer_returns_the_card() {
    for stop in [0, 1, 2] {
        let (mut s, task) = in_review(at_once(2));
        let runs = claim_all(&mut s);
        assert_eq!(verdict(&mut s, &runs[0], Verdict::Changes).status, Status::Review);
        match stop {
            0 => s.end_run(runs[1].id, "exit 1").unwrap(),
            1 => s.cancel_run(&Actor::Human, runs[1].id).unwrap(),
            _ => s.settle_runs(|id| id != runs[1].id).unwrap(),
        }
        let card = s.task(&task.reference).unwrap();
        assert_eq!((card.status, card.owner), (Status::Todo, None), "{stop}");
    }
}

#[test]
fn an_approval_after_changes_returns_the_card() {
    let (mut s, task) = in_review(at_once(3));
    let runs = claim_all(&mut s);
    verdict(&mut s, &runs[1], Verdict::Changes);
    assert_eq!(verdict(&mut s, &runs[2], Verdict::Approve).status, Status::Review);
    assert_eq!(verdict(&mut s, &runs[0], Verdict::Approve).status, Status::Todo);
    assert_eq!(approval(&s, task.id), None);
}

#[test]
fn a_failed_reviewer_can_start_again_after_a_later_one_ended() {
    let (mut s, task) = in_review(at_once(3));
    let runs = claim_all(&mut s);
    s.end_run(runs[0].id, "exit 1").unwrap();
    verdict(&mut s, &runs[1], Verdict::Approve);
    // The board shows the run at work, then the failed one.
    let shown = |s: &Service| s.board_runs().unwrap().iter().map(|r| r.id).collect::<Vec<_>>();
    assert_eq!(shown(&s), [runs[2].id]);
    verdict(&mut s, &runs[2], Verdict::Approve);
    assert_eq!(shown(&s), [runs[0].id]);
    s.retry_run(&Actor::Human, runs[0].id, None).unwrap();
    assert_eq!(claim(&mut s).id, runs[0].id);
    verdict(&mut s, &runs[0], Verdict::Approve);
    assert!(approval(&s, task.id).is_some());
}

/// The states of the reviewers of a card, or an empty list.
fn states(s: &Service, id: i64) -> Vec<ReviewerState> {
    let mut all = s.review_progress().unwrap();
    all.remove(&id).unwrap_or_default().into_iter().map(|r| r.state).collect()
}

#[test]
fn the_progress_shows_a_partial_and_a_complete_round() {
    use ReviewerState::{Approved, ToDo, Working};
    let (mut s, task) = in_review(three());
    assert_eq!(states(&s, task.id), []);
    let one = claim(&mut s);
    assert_eq!(states(&s, task.id), [Working, ToDo, ToDo]);
    s.review_task(&agent("reviewer"), &task.reference, Verdict::Approve, "ok", None, &[]).unwrap();
    s.end_run(one.id, "exit 0").unwrap();
    assert_eq!(states(&s, task.id), [Approved, ToDo, ToDo]);
    review(&mut s, &task.reference, Verdict::Approve);
    review(&mut s, &task.reference, Verdict::Approve);
    assert_eq!(states(&s, task.id), [Approved; 3]);
    let list = s.review_progress().unwrap().remove(&task.id).unwrap();
    assert_eq!(list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Reviewer", "codex", "pi"]);
}

#[test]
fn the_progress_shows_a_failed_reviewer_who_can_start_again() {
    use ReviewerState::{Approved, Failed, ToDo};
    let (mut s, task) = in_review(three());
    review(&mut s, &task.reference, Verdict::Approve);
    let second = claim(&mut s);
    s.end_run(second.id, "exit 1").unwrap();
    assert_eq!(states(&s, task.id), [Approved, Failed, ToDo]);
    let detail = s.task_detail(&task.reference).unwrap();
    assert!(detail.is_latest_run(second.id));
}

#[test]
fn the_progress_shows_the_reviewers_that_work_at_the_same_time() {
    use ReviewerState::{Changes, Working};
    let (mut s, task) = in_review(at_once(3));
    let runs = [claim(&mut s), claim(&mut s), claim(&mut s)];
    assert_eq!(states(&s, task.id), [Working; 3]);
    s.review_task(&agent("reviewer"), &task.reference, Verdict::Changes, "fix", Some(runs[1].id), &[]).unwrap();
    assert_eq!(states(&s, task.id), [Working, Changes, Working]);
    s.end_run(runs[0].id, "exit 1").unwrap();
    let detail = s.task_detail(&task.reference).unwrap();
    assert!(runs.iter().all(|r| detail.is_latest_run(r.id)));
}

#[test]
fn one_reviewer_has_no_progress() {
    let (mut s, task) = in_review(all_on());
    claim(&mut s);
    assert_eq!(states(&s, task.id), []);
}

#[test]
fn a_run_of_an_earlier_stay_in_review_is_not_the_latest() {
    let (mut s, task) = in_review(three());
    let r = &task.reference;
    review(&mut s, r, Verdict::Approve);
    let failed = claim(&mut s);
    s.end_run(failed.id, "exit 1").unwrap();
    mv(&mut s, &Actor::Human, r, Status::Todo);
    write(&mut s, r);
    claim(&mut s);
    assert!(!s.task_detail(r).unwrap().is_latest_run(failed.id));
}

#[test]
fn a_failed_reviewer_of_a_card_that_left_review_is_not_the_latest() {
    let (mut s, task) = in_review(at_once(3));
    let r = &task.reference;
    let runs = [claim(&mut s), claim(&mut s), claim(&mut s)];
    s.end_run(runs[0].id, "exit 1").unwrap();
    for (run, verdict) in [(&runs[1], Verdict::Changes), (&runs[2], Verdict::Approve)] {
        s.review_task(&agent("reviewer"), r, verdict, "text", Some(run.id), &[]).unwrap();
        s.end_run(run.id, "exit 0").unwrap();
    }
    let detail = s.task_detail(r).unwrap();
    assert_eq!(detail.task.status, Status::Todo);
    assert!(!detail.is_latest_run(runs[0].id));
}

#[test]
fn a_plan_review_card_has_no_author_agent() {
    let dir = temp("plan-review-no-author");
    let repo = repo_in(&dir);
    let s = plan_project(&dir, &repo, &items(&["a"]), true);
    let card = s.task("api#1").unwrap();
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute("UPDATE tasks SET plan_item = NULL, plan_review = 1 WHERE id = ?1", [card.id])
        .unwrap();
    let card = s.task("api#1").unwrap();
    assert!(card.plan_review && card.plan.is_some());
    let candidates = dispatch::queue(&s, "api", &config::Config::default()).unwrap();
    assert!(candidates.iter().all(|c| c.reference != "api#1"), "{candidates:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project with a real repository, worktrees and a review rule.
fn review_project(dir: &Path, repo: &Path) -> Service {
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(repo)).unwrap();
    let wf = Workflow {
        concurrency: Concurrency::Worktree,
        max_parallel: 1,
        base_branch: "main".into(),
        review_rounds: 1,
        ..all_on()
    };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s
}

#[test]
fn a_conflict_before_review_returns_the_card_and_starts_no_review_run() {
    let dir = temp("review-conflict");
    let repo = repo_in(&dir);
    let mut s = review_project(&dir, &repo);
    let wf = Workflow { escalation: AgentChoice::of("pi"), escalation_rounds: 1, ..s.workflow("api").unwrap() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let card = add(&mut s, "a").reference;
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let work = s.run(started[0].id).unwrap();
    commit_file(&work, "file.txt", "card");
    commit_main(&repo, "file.txt", "main");
    mv(&mut s, &Actor::Human, &card, Status::Review);

    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].rule, RuleKind::Changes, "the card returns to an author, not to a reviewer");
    let detail = s.task_detail(&card).unwrap();
    assert_eq!(detail.task.status, Status::Todo);
    assert!(detail.runs.iter().all(|r| r.rule != RuleKind::Review));
    assert!(detail.rounds.is_empty(), "a conflict return uses no review round");
    assert!(!s.run(started[0].id).unwrap().escalation, "a conflict does not count for escalation");
    assert!(detail.changes.iter().any(|c| c.field == "merge" && c.new_value == "not merged: conflict with main"));
    assert!(
        detail.comment_list.iter().any(|c| c.body.contains("conflict with `main`")),
        "the comment tells the agent about the conflict"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_clean_branch_starts_the_review_run() {
    let dir = temp("review-clean");
    let repo = repo_in(&dir);
    let mut s = review_project(&dir, &repo);
    let card = add(&mut s, "a").reference;
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let work = s.run(started[0].id).unwrap();
    commit_file(&work, "file.txt", "card");
    mv(&mut s, &Actor::Human, &card, Status::Review);

    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].rule, RuleKind::Review);
    assert_eq!(s.task(&card).unwrap().status, Status::Review);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_with_no_branch_skips_the_conflict_check() {
    let dir = temp("review-no-branch");
    let repo = repo_in(&dir);
    let mut s = review_project(&dir, &repo);
    let card = add(&mut s, "a").reference;
    mv(&mut s, &Actor::Human, &card, Status::Review);

    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].rule, RuleKind::Review);
    assert_eq!(s.task(&card).unwrap().status, Status::Review);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_shared_plan_card_tests_against_the_plan_branch() {
    let dir = temp("review-plan-conflict");
    let repo = repo_in(&dir);
    let mut s = plan_project(&dir, &repo, &items(&["a"]), true);
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let work = s.run(started[0].id).unwrap();
    commit_file(&work, "file.txt", "card");
    git(&repo, &["checkout", "-q", "kartaro/api-plan1"]);
    commit_main(&repo, "file.txt", "plan");
    git(&repo, &["checkout", "-q", "main"]);
    mv(&mut s, &Actor::Human, "api#1", Status::Review);

    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].rule, RuleKind::Changes, "the card returns to an author, not to a reviewer");
    let detail = s.task_detail("api#1").unwrap();
    assert_eq!(detail.task.status, Status::Todo);
    assert!(detail.runs.iter().all(|r| r.rule != RuleKind::Review));
    assert!(
        detail
            .changes
            .iter()
            .any(|c| { c.field == "merge" && c.new_value == "not merged: conflict with kartaro/api-plan1" })
    );
    assert!(
        detail
            .comment_list
            .iter()
            .any(|c| { c.body.contains("`kartaro/api-plan1`") && c.body.contains("`kartaro/api-1`") })
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_conflict_cancels_a_queued_review_run() {
    let dir = temp("review-conflict-queued");
    let repo = repo_in(&dir);
    let mut s = review_project(&dir, &repo);
    let card = add(&mut s, "a").reference;
    let started = tick(&dir, &mut s);
    assert_eq!(started.len(), 1);
    let work = s.run(started[0].id).unwrap();
    commit_file(&work, "file.txt", "card");
    commit_main(&repo, "file.txt", "main");
    s.end_run(work.id, "exit 0").unwrap();
    mv(&mut s, &Actor::Human, &card, Status::Review);
    s.send_to_agent(&Actor::Human, &card, RuleKind::Review, &config::Config::default()).unwrap();
    let task = s.task(&card).unwrap();
    let queued = s.runs(task.id).unwrap();
    assert_eq!(queued[0].rule, RuleKind::Review);
    assert_eq!(queued[0].state, RunState::Queued);

    let started = tick(&dir, &mut s);
    assert!(started.iter().all(|r| r.rule != RuleKind::Review), "no reviewer starts");
    let detail = s.task_detail(&card).unwrap();
    assert_eq!(detail.task.status, Status::Todo);
    let review = detail.runs.into_iter().find(|r| r.id == queued[0].id).unwrap();
    assert_eq!((review.state, review.reason.as_str()), (RunState::Cancelled, "the card left review"));
    let _ = std::fs::remove_dir_all(&dir);
}

fn ask(header: &str) -> Question {
    Question { header: header.into(), question: "Which?".into(), options: vec![], multi_select: false }
}

fn this() -> Answer {
    Answer { selected: vec![], other: Some("this".into()) }
}

#[test]
fn an_answer_with_nobody_waiting_returns_the_card_to_todo() {
    let mut s = setup(Workflow::default());
    let r = add(&mut s, "a").reference;
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    s.ask_human("claude", &r, &[ask("")]).unwrap();
    let err = s.ask_human("claude", &r, &[ask("")]).unwrap_err();
    assert!(err.to_string().contains("call wait_for_decision"), "{err}");
    let t = s.answer(&r, &[this()]).unwrap();
    assert_eq!((t.status, t.owner), (Status::Todo, None));
}

#[test]
fn an_answer_to_an_agent_that_waits_keeps_the_owner() {
    let mut s = setup(Workflow::default());
    let r = add(&mut s, "a").reference;
    mv(&mut s, &agent("claude"), &r, Status::Doing);
    s.ask_human("claude", &r, &[ask("")]).unwrap();
    let end = s.wait_for_decision(&r, Some(std::time::Duration::ZERO)).unwrap();
    assert_eq!(end, WaitEnd::Timeout);
    let t = s.answer(&r, &[this()]).unwrap();
    assert_eq!((t.status, t.owner.as_deref()), (Status::Doing, Some("claude")));
}

#[test]
fn next_task_skips_the_card_that_the_agent_returned() {
    let mut s = setup(Workflow::default());
    let r = add(&mut s, "a").reference;
    let pid = s.project("api").unwrap().id;
    assert!(s.next_task("claude", pid, "").unwrap().is_some());
    mv(&mut s, &agent("claude"), &r, Status::Todo);
    assert!(s.next_task("claude", pid, "").unwrap().is_none());
    s.update_task(&Actor::Human, &r, TaskUpdate { comment: Some("try".into()), ..Default::default() }).unwrap();
    assert!(s.next_task("claude", pid, "").unwrap().is_some());
}

#[test]
fn a_reviewer_asks_and_the_answer_returns_the_card_to_review() {
    let (mut s, task) = in_review(all_on());
    let r = task.reference;
    let run = claim(&mut s);
    assert!(s.ask_reviewer("reviewer", &r, run.id + 100, &[ask("")]).is_err());
    let t = s.ask_reviewer("reviewer", &r, run.id, &[ask("")]).unwrap();
    assert_eq!(t.status, Status::AwaitingHuman);
    s.settle_runs(|_| true).unwrap();
    assert_eq!(state(&s, &run), RunState::Running);
    // The process ends: the run waits and continues after the answer.
    s.end_run(run.id, "exit 0").unwrap();
    assert_eq!(state(&s, &run), RunState::Waiting);
    assert_eq!(s.answer(&r, &[this()]).unwrap().status, Status::Review);
    s.settle_runs(|_| false).unwrap();
    assert_eq!(state(&s, &run), RunState::Queued);
}

#[test]
fn a_verdict_during_a_question_waits_for_the_answer() {
    let (mut s, task) = in_review(Workflow { review_rounds: 1, ..all_on() });
    let r = task.reference;
    let run = claim(&mut s);
    s.ask_reviewer("reviewer", &r, run.id, &[ask("")]).unwrap();
    let t = s.review_task(&agent("reviewer"), &r, Verdict::Changes, "wrong", Some(run.id), &[]).unwrap();
    assert_eq!(t.status, Status::AwaitingHuman);
    s.end_run(run.id, "exit 0").unwrap();
    assert_eq!(s.answer(&r, &[this()]).unwrap().status, Status::Todo);
}

#[test]
fn an_archive_lists_what_waits_and_stops_the_runs() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    let run = claim(&mut s);
    assert_eq!(s.archive_pending("api").unwrap(), [format!("{r} has an active run")]);
    s.archive_project("api", true).unwrap();
    assert_eq!(state(&s, &run), RunState::Cancelled);
}

#[test]
fn unlink_is_blocked_while_a_run_is_active() {
    let mut s = setup(all_on());
    let r = add(&mut s, "a").reference;
    claim(&mut s);
    let err = s.unlink_repo("api", "path:/nowhere").unwrap_err();
    assert!(err.to_string().contains(&format!("{r} has an active run")), "{err}");
    s.archive_project("api", true).unwrap();
    s.unlink_repo("api", "path:/nowhere").unwrap();
    assert!(s.project("api").unwrap().repos.is_empty());
    assert!(s.unlink_repo("api", "path:/nowhere").is_err());
}
