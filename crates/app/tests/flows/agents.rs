use kartaro_app::agents::{Launcher, RunTarget, Started, TerminalJob};
use kartaro_core::config::AgentCommands;
use kartaro_core::prompts::PromptKind;
use kartaro_core::session::{self, Stores};

use super::*;

/// The agent CLI `claude` is a program that does nothing. A conversation continues only with a command
/// that starts with the name of the agent.
fn config(b: &Bench) -> Config {
    let program = b.dir.join("claude");
    std::fs::copy(platform::posix_program("true"), &program).unwrap();
    let command = format!("{} {{prompt}}", program.display());
    let commands = AgentCommands { terminal: command.clone(), headless: command, acp: program.display().to_string() };
    let mut config = Config::default();
    config.agent_commands.insert("claude".into(), commands);
    config
}

fn launcher<'a>(b: &Bench, config: &'a Config) -> Launcher<'a> {
    Launcher { home: b.dir.clone(), exe: platform::posix_program("true"), config }
}

fn job(started: Started) -> TerminalJob {
    match started {
        Started::Terminal(job) => job,
        other => panic!("not a terminal: {other:?}"),
    }
}

/// The text of the script that the terminal runs.
fn script(job: &TerminalJob) -> String {
    std::fs::read_to_string(job.program.1.last().unwrap_or(&job.program.0)).unwrap()
}

/// The agent ends. A real `claude` writes the file of its conversation, and only then it can continue.
fn end_conversation(b: &mut Bench, id: i64) -> String {
    let s = b.s.session(id).unwrap();
    let stores = Stores { claude: b.dir.join("conversations"), ..Stores::from_env() };
    std::fs::create_dir_all(stores.claude.join("api")).unwrap();
    std::fs::write(stores.claude.join(format!("api/{}.jsonl", s.session)), "").unwrap();
    session::finish(&mut b.s, &stores, &s, None).unwrap();
    s.session
}

#[test]
fn a_card_runs_in_a_terminal_and_continues() {
    let mut b = Bench::new("agent");
    b.card("Title");
    b.s.set_project_instructions(&Actor::Human, "api", "Use tabs.").unwrap();
    let config = config(&b);
    let l = launcher(&b, &config);
    let first = job(l.run(&mut b.s, RunTarget::Task("api#1"), "claude", RunMode::Kartaro).unwrap());
    assert_eq!((first.title.as_str(), first.folder.as_path()), ("claude api#1", b.repo.as_path()));
    assert_eq!((first.project.as_str(), first.reference.as_deref()), ("api", Some("api#1")));
    let text = script(&first);
    assert!(text.contains("Work on api#1") && text.contains("Use tabs."), "{text}");
    let id = first.conversation.unwrap();
    // It runs, so it cannot open again.
    assert!(l.resume(&mut b.s, "api#1").unwrap().is_none());

    first.failed(&mut b.s);
    assert!(!b.s.session(id).unwrap().running);
    // The agent did not start, so it has no conversation.
    assert!(l.resume(&mut b.s, "api#1").unwrap().is_none());

    let second = job(l.run(&mut b.s, RunTarget::Task("api#1"), "claude", RunMode::Kartaro).unwrap());
    let id = second.conversation.unwrap();
    let session = end_conversation(&mut b, id);
    let again = job(l.resume(&mut b.s, "api#1").unwrap().unwrap());
    assert_eq!((again.conversation, again.title.as_str()), (Some(id), "claude api#1"));
    assert!(script(&again).contains(&session), "{}", script(&again));
}

#[test]
fn a_project_runs_with_no_prompt_and_no_conversation() {
    let mut b = Bench::new("agent-project");
    let config = config(&b);
    let l = launcher(&b, &config);
    let job = job(l.run(&mut b.s, RunTarget::Project("api"), "claude", RunMode::Kartaro).unwrap());
    assert_eq!((job.title.as_str(), job.reference.as_deref(), job.conversation), ("claude api", None, None));
    job.failed(&mut b.s);
    let error = l.run(&mut b.s, RunTarget::Project("api"), "claude", RunMode::Acp).unwrap_err().to_string();
    assert_eq!(error, "A conversation needs a card");
    b.s.create_project("web", "Web").unwrap();
    let error = l.run(&mut b.s, RunTarget::Project("web"), "claude", RunMode::Kartaro).unwrap_err().to_string();
    assert_eq!(error, "Link the repository folder first");
}

#[test]
fn a_headless_run_writes_its_log_on_the_card() {
    let mut b = Bench::new("agent-headless");
    b.card("Title");
    let config = config(&b);
    let l = launcher(&b, &config);
    let started = l.run(&mut b.s, RunTarget::Task("api#1"), "claude", RunMode::Headless).unwrap();
    assert!(matches!(started, Started::Background));
    let logs = format!("{:?}", b.s.task_detail("api#1").unwrap().logs);
    assert!(logs.contains("run of claude started (headless), log: "), "{logs}");
    // A start with an error ends its conversation: `runs` is not a folder.
    b.card("Other");
    let bad = Launcher { home: b.repo.join("a"), ..launcher(&b, &config) };
    assert!(bad.run(&mut b.s, RunTarget::Task("api#2"), "claude", RunMode::Headless).is_err());
    let open = b.s.unfinished_sessions().unwrap();
    let task = b.s.task("api#2").unwrap().id;
    assert!(open.iter().all(|s| s.owner != SessionOwner::Task(task)));
}

#[test]
fn a_conversation_of_a_card_starts() {
    let mut b = Bench::new("agent-talk");
    b.card("Title");
    let config = config(&b);
    let l = launcher(&b, &config);
    let started = l.run(&mut b.s, RunTarget::Task("api#1"), "claude", RunMode::Acp).unwrap();
    let Started::Talk(id) = started else { panic!("not a conversation") };
    assert!(b.s.session(id).unwrap().acp);
}

#[test]
fn the_agent_of_a_plan_starts_and_continues() {
    let mut b = Bench::new("agent-plan");
    let mut config = config(&b);
    let plan = b.s.start_plan(&Actor::Human, "api", "The goal", AgentChoice::of("claude")).unwrap();
    let l = launcher(&b, &config);
    assert!(matches!(l.plan(&mut b.s, &plan, PromptKind::Plan, false).unwrap(), Started::Talk(_)));

    config.agent_defaults.entry("claude".into()).or_default().acp = false;
    let l = launcher(&b, &config);
    let plan = b.s.start_plan(&Actor::Human, "api", "The goal", AgentChoice::of("claude")).unwrap();
    let first = job(l.plan(&mut b.s, &plan, PromptKind::Plan, false).unwrap());
    // The end of its terminal ends the conversation, so the job has none.
    assert_eq!((first.title.as_str(), first.reference.as_deref(), first.conversation), ("claude plan api", None, None));
    assert!(script(&first).contains("The goal"));
    let id = b.s.last_session(SessionOwner::Plan(plan.id)).unwrap().unwrap().id;
    let session = end_conversation(&mut b, id);
    let again = job(l.plan(&mut b.s, &plan, PromptKind::PlanContinue, true).unwrap());
    assert!(script(&again).contains(&session));
    std::fs::rename(&b.repo, b.dir.join("moved")).unwrap();
    assert!(l.plan(&mut b.s, &plan, PromptKind::Plan, false).is_err());
}

#[test]
fn a_conversation_of_a_project_starts_and_continues() {
    let mut b = Bench::new("agent-chat");
    let config = config(&b);
    let l = launcher(&b, &config);
    let choice = AgentChoice::of("claude");
    let id = l.chat(&mut b.s, "api", &choice, true, "Hello").unwrap();
    assert_eq!(b.s.session(id).unwrap().title, "Hello");
    kartaro_core::session::end(&mut b.s, id).unwrap();
    l.continue_chat(&mut b.s, id, "Again").unwrap();
    assert!(b.s.session(id).unwrap().running);
    assert!(l.chat(&mut b.s, "none", &choice, true, "Hello").is_err());
}

#[test]
fn a_request_goes_to_the_open_conversation_of_a_plan_or_starts_its_agent() {
    let mut b = Bench::new("agent-ask-plan");
    let config = config(&b);
    let l = launcher(&b, &config);
    let start = |b: &mut Bench| b.s.start_plan(&Actor::Human, "api", "The goal", AgentChoice::of("claude")).unwrap();
    let plan = start(&mut b);
    let Started::Talk(id) = l.ask_plan(&mut b.s, &plan, PromptKind::Plan, false).unwrap() else { panic!("no talk") };
    let before = b.s.acp_requests(id).unwrap().len();
    let again = l.ask_plan(&mut b.s, &plan, PromptKind::PlanChanges, true).unwrap();
    assert!(matches!(again, Started::Talk(same) if same == id));
    assert_eq!(b.s.acp_requests(id).unwrap().len(), before + 1);

    // The start has an error, so the plan ends with its reason.
    let plan = start(&mut b);
    std::fs::rename(&b.repo, b.dir.join("moved")).unwrap();
    let error = l.ask_plan(&mut b.s, &plan, PromptKind::Plan, false).unwrap_err().to_string();
    let failed = b.s.plan(plan.id).unwrap();
    assert_eq!((failed.state, failed.reason), (kartaro_core::PlanState::Failed, error));
}
