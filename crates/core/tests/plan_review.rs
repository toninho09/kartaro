//! The loop of the review of a draft, with the dispatcher and a headless agent.
#![allow(clippy::unwrap_used)]

use kartaro_core::config::{self, Config};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::{
    Actor, AgentChoice, Answer, CardReviewers, DraftReviewSettings, DraftReviewState, PlanItem, PlanState, Question,
    Service, Verdict,
};

#[test]
fn the_dispatcher_starts_the_reviewer_and_the_planner_of_each_round() {
    let dir = std::env::temp_dir().join(format!("kartaro-plan-review-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let mut config = Config::default();
    let command = config::AgentCommands { headless: "exit 0 #{prompt}".into(), ..Default::default() };
    config.agent_commands.insert("claude".into(), command);
    // The tests must not start the ACP program of this computer.
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let exe = if cfg!(windows) { "cmd" } else { "true" };

    let agent = Actor::Agent("claude".into());
    let plan = s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
    let reviewer = CardReviewers { project: Some(vec![0]), members: vec![] };
    s.set_draft_review(&Actor::Human, plan, Some(&DraftReviewSettings { reviewer, rounds: 2 })).unwrap();
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    s.propose_plan(&agent, plan, None, &items).unwrap();

    let step = |s: &mut Service| {
        let tick = Dispatcher::new(dir.clone(), exe.into(), false, None).tick(s, &config);
        assert!(tick.errors.is_empty(), "{:?}", tick.errors);
        s.draft_reviews(plan).unwrap().pop().unwrap()
    };
    assert_eq!(step(&mut s).state, DraftReviewState::Reviewing);
    s.review_plan(&agent, plan, Verdict::Changes, "Split it", &[]).unwrap();
    assert_eq!(step(&mut s).state, DraftReviewState::Revising);
    s.revise_draft(&agent, plan, &[], &[], None).unwrap();
    let second = step(&mut s);
    assert_eq!((second.round, second.state), (2, DraftReviewState::Reviewing));
    s.review_plan(&agent, plan, Verdict::Approve, "", &[]).unwrap();
    assert_eq!(step(&mut s).state, DraftReviewState::Done);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A board with a plan with a review, and the config of a headless agent with the command `command`.
fn board(name: &str, command: &str) -> (std::path::PathBuf, Service, Config, i64) {
    let dir = std::env::temp_dir().join(format!("kartaro-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let mut config = Config::default();
    let commands = config::AgentCommands { headless: command.into(), ..Default::default() };
    config.agent_commands.insert("claude".into(), commands);
    config.agent_defaults.insert("claude".into(), config::AgentDefaults { acp: false, ..Default::default() });
    let plan = s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
    let reviewer = CardReviewers { project: Some(vec![0]), members: vec![] };
    s.set_draft_review(&Actor::Human, plan, Some(&DraftReviewSettings { reviewer, rounds: 2 })).unwrap();
    (dir, s, config, plan)
}

fn dispatcher(dir: &std::path::Path) -> Dispatcher {
    Dispatcher::new(dir.to_path_buf(), if cfg!(windows) { "cmd" } else { "true" }.into(), false, None)
}

#[test]
fn the_planner_starts_with_no_terminal_and_starts_again_with_the_answer() {
    let (dir, mut s, config, plan) = board("plan-answer", "exit 0 #{prompt}");
    dispatcher(&dir).start_planner(&mut s, &config, plan, "Make the plan").unwrap();
    let question = Question { question: "Which one?".into(), ..Default::default() };
    s.ask_plan_question("claude", plan, &[question]).unwrap();
    assert!(s.wait_for_plan_answer(plan, Some(std::time::Duration::ZERO)).unwrap().is_none());
    s.answer_plan(plan, &[Answer { selected: vec![], other: Some("The first".into()) }]).unwrap();
    // The first planner ends, then a step starts it again with the answer. The end of its process takes
    // some time, so the steps go on until the new script has the answer.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let tick = dispatcher(&dir).tick(&mut s, &config);
        assert!(tick.errors.is_empty(), "{:?}", tick.errors);
        let script = std::fs::read_dir(dir.join("runs"))
            .unwrap()
            .filter_map(|f| std::fs::read_to_string(f.unwrap().path()).ok())
            .collect::<String>();
        if script.contains("The first") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{script}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reviewer_that_cannot_start_stops_the_review() {
    let (dir, mut s, config, plan) = board("plan-no-repo", "exit 0 #{prompt}");
    s.link_repo("api", "path:/nowhere", Some(&dir.join("missing"))).unwrap();
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    s.propose_plan(&Actor::Agent("claude".into()), plan, None, &items).unwrap();
    dispatcher(&dir).tick(&mut s, &config);
    let last = s.draft_reviews(plan).unwrap().pop().unwrap();
    assert_eq!(last.state, DraftReviewState::Failed);
    assert!(!last.error.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_planner_that_cannot_start_again_fails_the_plan() {
    let (dir, mut s, config, plan) = board("plan-no-resume", "exit 0 #{prompt}");
    s.link_repo("api", "path:/nowhere", Some(&dir.join("missing"))).unwrap();
    let question = Question { question: "Which one?".into(), ..Default::default() };
    s.ask_plan_question("claude", plan, &[question]).unwrap();
    s.answer_plan(plan, &[Answer { selected: vec![], other: Some("The first".into()) }]).unwrap();
    dispatcher(&dir).tick(&mut s, &config);
    assert_eq!(s.plan(plan).unwrap().state, PlanState::Failed);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_headless_agent_that_ends_with_no_result_stops_the_loop() {
    let (dir, mut s, config, plan) = board("plan-ends", "exit 0 #{prompt}");
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    s.propose_plan(&Actor::Agent("claude".into()), plan, None, &items).unwrap();
    // The process of the agent needs some time to end.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while s.draft_reviews(plan).unwrap().pop().unwrap().state != DraftReviewState::Failed {
        assert!(std::time::Instant::now() < end, "{:?}", s.draft_reviews(plan));
        dispatcher(&dir).tick(&mut s, &config);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
