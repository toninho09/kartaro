use super::exec::*;
use super::logs::last_line;
use super::*;
use crate::config::RunMode;

#[test]
fn the_time_limit_stops_an_agent_and_frees_the_slot() {
    let dir = std::env::temp_dir().join(format!("kartaro-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(runs_dir(&dir)).unwrap();
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = crate::Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { work, ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let config = Config::default();
    let c = svc.run_candidates("api").unwrap().remove(0);
    let run = svc.claim_run(&c, &config).unwrap().unwrap();
    std::fs::write(platform::script_path(&runs_dir(&dir), &run_stem(run.id)), "sleep 60\n").unwrap();
    let start = Instant::now();
    exec_run(&mut svc, &dir, run.id, Duration::from_millis(600)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(30));
    let run = svc.run(run.id).unwrap();
    assert_eq!((run.state, run.reason.as_str()), (RunState::Failed, "stopped after 0 min (time limit)"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Starts a headless run with an open conversation and lets the process stop.
fn stopped_with_session(name: &str, file: bool) -> (PathBuf, Service, Run) {
    let dir = std::env::temp_dir().join(format!("kartaro-stopped-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = crate::Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { work, ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let c = svc.run_candidates("api").unwrap().remove(0);
    let run = svc.claim_run(&c, &Config::default()).unwrap().unwrap();
    assert!(svc.begin_run(run.id).unwrap());
    svc.open_session(SessionOwner::Run(run.id), "claude", None, "s1", &dir).unwrap();
    svc.settle_runs(|_| false).unwrap();
    let open = svc.last_session(SessionOwner::Run(run.id)).unwrap().unwrap();
    if file {
        std::fs::create_dir_all(dir.join("projects/-api")).unwrap();
        std::fs::write(dir.join("projects/-api/s1.jsonl"), "").unwrap();
    }
    let mut stores = Stores::from_env();
    stores.claude = dir.join("projects");
    session::finish(&mut svc, &stores, &open, None).unwrap();
    let ended = svc.run(run.id).unwrap();
    (dir, svc, ended)
}

#[test]
fn a_stopped_headless_run_retries_after_its_conversation_ends() {
    let (dir, mut svc, failed) = stopped_with_session("retry-file", true);
    assert_eq!((failed.state, failed.retried), (RunState::Failed, false));
    assert!(failed.can_continue);
    svc.retry_stopped_runs().unwrap();
    let queued = svc.run(failed.id).unwrap();
    assert_eq!(
        (queued.id, queued.state, queued.reason.as_str(), queued.retried),
        (failed.id, RunState::Queued, "the agent stopped; one automatic retry", true)
    );
    assert_eq!(svc.runs(failed.task_id).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stopped_headless_run_without_a_conversation_file_stays_failed() {
    let (dir, mut svc, failed) = stopped_with_session("retry-missing", false);
    assert_eq!((failed.state, failed.retried), (RunState::Failed, false));
    assert!(!failed.can_continue);
    svc.retry_stopped_runs().unwrap();
    let failed = svc.run(failed.id).unwrap();
    assert_eq!(
        (failed.state, failed.reason.as_str(), failed.retried),
        (RunState::Failed, "the agent process stopped", false)
    );
    assert_eq!(svc.runs(failed.task_id).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_run_waits_for_the_usage_limit_of_its_agent() {
    let dir = std::env::temp_dir().join(format!("kartaro-usage-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("kartaro.db");
    let mut svc = Service::open(&file).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = crate::Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = crate::Workflow { work, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    for title in ["a", "b", "c"] {
        svc.create_task(&Actor::Human, "api", crate::NewTask { title: title.into(), ..Default::default() }).unwrap();
    }
    let other = crate::TaskUpdate { agent: Some(Some(AgentChoice::of("pi"))), ..Default::default() };
    svc.update_task(&Actor::Human, "api#3", other).unwrap();
    let config = Config::default();
    let reasons = |svc: &Service| -> Vec<String> {
        queue(svc, "api", &config).unwrap().into_iter().map(|c| c.blocked.unwrap_or_default()).collect()
    };
    let start = |svc: &mut Service| {
        let c = queue(svc, "api", &config).unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
        let run = svc.claim_run(&c, &config).unwrap().unwrap();
        assert!(svc.begin_run(run.id).unwrap());
        run
    };
    let run = start(&mut svc);
    let until = crate::now() + 3600;
    assert!(!svc.wait_for_limit(run.id, run.started_at - 1, until).unwrap(), "an old process");
    assert!(svc.wait_for_limit(run.id, run.started_at, until).unwrap());
    let waiting = svc.run(run.id).unwrap();
    assert_eq!((waiting.state, waiting.resume_at), (RunState::Queued, Some(until)));
    assert!(waiting.reason.starts_with("claude: usage limit until "), "{}", waiting.reason);
    assert!(!waiting.retried, "a usage limit does not spend the automatic retry (P-c158)");
    // The shared folder can have changes, so the slot is not free.
    assert_eq!(reasons(&svc), [waiting.reason.as_str(), "waits for a free slot", "waits for a free slot"]);
    // With more slots, the cards of the same agent wait too. The other agent starts.
    let parallel = crate::Workflow { concurrency: Concurrency::Parallel, ..wf.clone() };
    svc.set_workflow(&Actor::Human, "api", parallel).unwrap();
    assert_eq!(reasons(&svc), [waiting.reason.as_str(), waiting.reason.as_str(), ""]);

    // After the reset, the same run starts, also with one slot.
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    let past = |sql: &str| rusqlite::Connection::open(&file).unwrap().execute(sql, []).unwrap();
    past("UPDATE runs SET resume_at = 1");
    past("UPDATE agent_limits SET until = 1");
    let again = start(&mut svc);
    assert_eq!((again.id, again.resume_at), (run.id, None));

    // The human starts it now, before the reset. An agent cannot.
    assert!(svc.wait_for_limit(run.id, again.started_at, until).unwrap());
    assert!(svc.retry_run(&Actor::Agent("claude".into()), run.id, None).is_err());
    svc.retry_run(&Actor::Human, run.id, None).unwrap();
    assert_eq!(start(&mut svc).id, run.id);

    // A run in a worktree has its own folder, so its slot is free.
    svc.set_run_folder(run.id, &dir, Some("kartaro/api-1")).unwrap();
    let started = svc.run(run.id).unwrap().started_at;
    assert!(svc.wait_for_limit(run.id, started, until).unwrap());
    assert_eq!(reasons(&svc)[2], "");
    // A card that is done has no run to wait.
    svc.update_task(
        &Actor::Human,
        "api#1",
        crate::TaskUpdate { status: Some(crate::Status::Done), ..Default::default() },
    )
    .unwrap();
    svc.settle_runs(|_| false).unwrap();
    assert!(!svc.wait_for_limit(run.id, started, until).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project with a claude author, a claude reviewer and the reserve agent codex.
fn with_reserve(name: &str, concurrency: Concurrency) -> (PathBuf, Service, crate::Workflow, Config) {
    let dir = std::env::temp_dir().join(format!("kartaro-reserve-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let rule = crate::Rule {
        enabled: true,
        mode: Some(RunMode::Headless),
        choice: AgentChoice::of("claude"),
        ..Default::default()
    };
    let wf = crate::Workflow {
        work: rule.clone(),
        changes: rule.clone(),
        review: rule,
        concurrency,
        reserve: AgentChoice { model: " m1 ".into(), ..AgentChoice::of("codex") },
        ..Default::default()
    };
    svc.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    (dir, svc, wf, Config::default())
}

fn add_card(svc: &mut Service) {
    svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
}

/// Starts the next card and makes the conversation of its agent, as `Dispatcher::start` does.
fn start_next(svc: &mut Service, config: &Config, dir: &Path, session: &str) -> Run {
    let c = queue(svc, "api", config).unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
    let run = svc.claim_run(&c, config).unwrap().unwrap();
    assert!(svc.begin_run(run.id).unwrap());
    svc.open_session(SessionOwner::Run(run.id), &run.choice.agent, None, session, dir).unwrap();
    svc.run(run.id).unwrap()
}

fn end_session(svc: &mut Service, run: &Run, session: &str) {
    let id = svc.last_session(SessionOwner::Run(run.id)).unwrap().unwrap().id;
    svc.save_session(id, session, None, None, true).unwrap();
}

fn move_card(svc: &mut Service, actor: &Actor, status: crate::Status) {
    let up = crate::TaskUpdate {
        status: Some(status),
        code: matches!(status, crate::Status::Review).then_some(crate::CodeChange::None),
        ..Default::default()
    };
    svc.update_task(actor, "api#1", up).unwrap();
}

#[test]
fn the_reserve_agent_continues_a_run_at_its_limit() {
    let (dir, mut svc, _, config) = with_reserve("run", Concurrency::Sequential);
    let (claude, codex) = (Actor::Agent("claude".into()), Actor::Agent("codex".into()));
    add_card(&mut svc);
    let run = start_next(&mut svc, &config, &dir, "s1");
    svc.set_run_folder(run.id, &dir, Some("kartaro/api-1")).unwrap();
    move_card(&mut svc, &claude, crate::Status::Doing);
    end_session(&mut svc, &run, "s1");
    assert!(svc.wait_for_limit(run.id, run.started_at, crate::now() + 3600).unwrap());
    assert!(svc.run(run.id).unwrap().can_continue);

    let c = queue(&svc, "api", &config).unwrap().remove(0);
    assert!(c.blocked.is_none() && c.from.is_none());
    let next = svc.claim_run(&c, &config).unwrap().unwrap();
    assert_eq!((next.id, next.choice.text().as_str(), next.resume_at), (run.id, "codex (m1)", None));
    assert_eq!((next.folder.as_deref(), next.branch.as_deref()), (dir.to_str(), Some("kartaro/api-1")));
    assert!(!next.can_continue, "the conversation of claude is lost");
    // The prompt tells the new agent to look at the work that is done.
    let prompt = run_prompt(&svc, &config, &next, &c, None, false).unwrap();
    assert!(prompt.contains(config.prompt(PromptKind::Resume)), "{prompt}");
    let detail = svc.task_detail("api#1").unwrap();
    assert_eq!(detail.task.owner, None);
    let line = &detail.logs.last().unwrap().body;
    assert!(line.starts_with("claude: usage limit until "), "{line}");
    assert!(line.ends_with("; codex continues with a new conversation"), "{line}");

    // The new agent takes the card and finishes it.
    assert!(svc.begin_run(run.id).unwrap());
    svc.open_session(SessionOwner::Run(run.id), "codex", None, "s2", &dir).unwrap();
    let up = crate::TaskUpdate { status: Some(crate::Status::Doing), ..Default::default() };
    assert_eq!(svc.update_task(&codex, "api#1", up).unwrap().owner.as_deref(), Some("codex"));
    move_card(&mut svc, &codex, crate::Status::Review);
    end_session(&mut svc, &next, "s2");
    svc.settle_runs(|_| false).unwrap();

    // The reviewer is at its limit too: the same CLI reviews in its own conversation.
    let c = queue(&svc, "api", &config).unwrap().remove(0);
    assert_eq!((c.rule, c.choice.agent.as_str()), (crate::RuleKind::Review, "codex"));
    assert!(c.from.is_none() && c.replaces.is_some());
    let review = start_next(&mut svc, &config, &dir, "s3");
    svc.review_task(&codex, "api#1", crate::Verdict::Changes, "fix", None, &[]).unwrap();
    end_session(&mut svc, &review, "s3");
    svc.settle_runs(|_| false).unwrap();
    move_card(&mut svc, &Actor::Human, crate::Status::Todo);

    // After the reset, the changes stay with the author, never with the conversation of the reviewer.
    let sql = "UPDATE agent_limits SET until = 1";
    rusqlite::Connection::open(dir.join("kartaro.db")).unwrap().execute(sql, []).unwrap();
    let wf = svc.workflow("api").unwrap();
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { concurrency: Concurrency::Worktree, ..wf }).unwrap();
    let c = svc.start_candidates("api", &config).unwrap().remove(0);
    assert_eq!((c.rule, c.choice.agent.as_str()), (crate::RuleKind::Changes, "codex"));
    assert_eq!(c.from.unwrap().session, "s2");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reviewer_at_its_limit_gives_the_run_to_the_reserve_agent() {
    let (dir, mut svc, _, config) = with_reserve("review", Concurrency::Sequential);
    add_card(&mut svc);
    move_card(&mut svc, &Actor::Human, crate::Status::Review);
    let run = start_next(&mut svc, &config, &dir, "s1");
    assert_eq!(run.rule, crate::RuleKind::Review);
    end_session(&mut svc, &run, "s1");
    assert!(svc.wait_for_limit(run.id, run.started_at, crate::now() + 3600).unwrap());
    let next = start_next(&mut svc, &config, &dir, "s2");
    assert_eq!((next.id, next.choice.agent.as_str()), (run.id, "codex"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_card_starts_with_the_reserve_agent_only_during_the_limit() {
    let (dir, mut svc, wf, mut config) = with_reserve("new", Concurrency::Parallel);
    for _ in 0..2 {
        add_card(&mut svc);
    }
    let first = |svc: &Service, config: &Config| queue(svc, "api", config).unwrap().remove(0);
    let waits = |c: Candidate| c.blocked.is_some_and(|b| b.starts_with("claude: usage limit until "));
    assert!(first(&svc, &config).replaces.is_none());
    svc.set_agent_limit("claude", crate::now() + 3600).unwrap();
    // The reserve agent is off, not installed, or at its limit.
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { reserve: AgentChoice::default(), ..wf.clone() }).unwrap();
    assert!(waits(first(&svc, &config)));
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    config.missing_agents = vec!["codex".into()];
    assert!(waits(first(&svc, &config)));
    config.missing_agents.clear();
    svc.set_agent_limit("codex", crate::now() + 60).unwrap();
    assert!(waits(first(&svc, &config)));

    svc.set_agent_limit("codex", 1).unwrap();
    let run = start_next(&mut svc, &config, &dir, "s1");
    assert_eq!(run.choice.agent, "codex");
    let line = svc.task_detail(&run.reference).unwrap().logs.pop().unwrap().body;
    assert!(line.ends_with("; codex starts"), "{line}");
    // The reserve agent reaches its own limit: its run waits for its own reset.
    assert!(svc.wait_for_limit(run.id, run.started_at, crate::now() + 3600).unwrap());
    let list = queue(&svc, "api", &config).unwrap();
    let own = list.into_iter().find(|c| c.resume == Some(run.id)).unwrap();
    assert!(own.blocked.unwrap().starts_with("codex: usage limit until "));

    svc.set_agent_limit("claude", 1).unwrap();
    let c = queue(&svc, "api", &config).unwrap().into_iter().find(|c| c.blocked.is_none()).unwrap();
    assert_eq!((c.choice.agent.as_str(), c.replaces), ("claude", None));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_reserve_agent_keeps_the_slot_and_the_budget() {
    let (dir, mut svc, wf, config) = with_reserve("slot", Concurrency::Sequential);
    let off = crate::Workflow { reserve: AgentChoice { model: "m1".into(), ..Default::default() }, ..wf.clone() };
    svc.set_workflow(&Actor::Human, "api", off).unwrap();
    assert_eq!(svc.workflow("api").unwrap().reserve, AgentChoice::default());
    assert!(svc.set_workflow(&Actor::Agent("codex".into()), "api", wf.clone()).is_err());
    assert_eq!(serde_json::from_str::<crate::Workflow>("{}").unwrap().reserve, AgentChoice::default());
    for _ in 0..2 {
        add_card(&mut svc);
    }
    let run = start_next(&mut svc, &config, &dir, "s1");
    assert!(svc.wait_for_limit(run.id, run.started_at, crate::now() + 3600).unwrap());
    assert!(queue(&svc, "api", &config).unwrap().iter().all(|c| c.blocked.is_some()));

    // The human selects the reserve agent during the wait. The run has the only slot.
    svc.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    let list = queue(&svc, "api", &config).unwrap();
    let blocked: Vec<_> = list.iter().map(|c| c.blocked.as_deref()).collect();
    assert_eq!(blocked, [None, Some("waits for a free slot")]);

    // The budget of the card stops the reserve agent too.
    let sql = "UPDATE agent_sessions SET input = 100, output = 100";
    rusqlite::Connection::open(dir.join("kartaro.db")).unwrap().execute(sql, []).unwrap();
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { card_tokens: 10, ..wf }).unwrap();
    let blocked = queue(&svc, "api", &config).unwrap().remove(0).blocked.unwrap();
    assert!(blocked.starts_with("card budget"), "{blocked}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn custom_review_and_changes_prompts_get_the_instruction_of_kartaro_once() {
    use crate::prompts::PromptKind;
    use crate::prompts::custom_instruction;
    let (dir, mut svc, wf, config) = with_reserve("custom-instruction", Concurrency::Sequential);
    svc.set_project_instructions(&Actor::Human, "api", "Keep it short.").unwrap();
    let custom = "My own check of {ref}\n\n{project_instructions}";
    let rule = crate::Rule { prompt: custom.into(), ..wf.review.clone() };
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { review: rule, ..wf }).unwrap();
    add_card(&mut svc);
    move_card(&mut svc, &Actor::Human, crate::Status::Review);
    let c = queue(&svc, "api", &config).unwrap().remove(0);
    assert_eq!(c.rule, crate::RuleKind::Review);
    let run = svc.claim_run(&c, &config).unwrap().unwrap();
    let prompt = run_prompt(&svc, &config, &run, &c, None, false).unwrap();
    let instruction = custom_instruction(PromptKind::Review).unwrap();
    assert!(prompt.starts_with("My own check of api#1\n\nInstructions of the project:\nKeep it short."), "{prompt}");
    assert_eq!(prompt.matches(instruction).count(), 1, "{prompt}");
    assert!(prompt.ends_with(&format!("\n\n{instruction}")), "{prompt}");

    // The changes prompt gets its instruction too, unless the text has it already.
    let changes = custom_instruction(PromptKind::Changes).unwrap();
    let mut changes_run = run;
    changes_run.rule = crate::RuleKind::Changes;
    changes_run.prompt = "Handle {ref}".into();
    let prompt = run_prompt(&svc, &config, &changes_run, &c, None, false).unwrap();
    assert!(prompt.starts_with("Handle api#1"), "{prompt}");
    assert_eq!(prompt.matches(changes).count(), 1, "{prompt}");
    changes_run.prompt = format!("Handle {{ref}}\n\n{changes}");
    let prompt = run_prompt(&svc, &config, &changes_run, &c, None, false).unwrap();
    assert_eq!(prompt.matches(changes).count(), 1, "{prompt}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_prompt_of_a_plan_card_names_the_id_argument() {
    let (dir, mut svc, _, config) = with_reserve("plan-prompt", Concurrency::Sequential);
    let plan = svc.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("claude")).unwrap().id;
    let items = [crate::PlanItem { title: "a".into(), ..Default::default() }];
    svc.propose_plan(&Actor::Agent("claude".into()), plan, None, &items).unwrap();
    svc.approve_plan(&Actor::Human, plan, "", &items, crate::Status::Todo, false).unwrap();
    let c = queue(&svc, "api", &config).unwrap().remove(0);
    let run = svc.claim_run(&c, &config).unwrap().unwrap();
    let prompt = run_prompt(&svc, &config, &run, &c, None, false).unwrap();
    assert!(prompt.contains(&format!("propose_plan_change with id {} ", run.reference)), "{prompt}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_reserve_agent_does_the_work_of_a_schedule() {
    let (dir, mut svc, wf, mut config) = with_reserve("schedule", Concurrency::Sequential);
    let off = crate::Rule::default();
    let wf = crate::Workflow { work: off.clone(), changes: off.clone(), review: off, ..wf };
    svc.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    // A CLI with a command of the user counts as installed, also on a computer with no Codex.
    let command = crate::config::AgentCommands { headless: "codex exec {prompt}".into(), ..Default::default() };
    config.agent_commands.insert("codex".into(), command);
    // The choice of the user shows Codex, also on a computer where it is not connected.
    config.shown_agents = vec!["codex".into()];
    crate::config::save(&dir, &config).unwrap();
    let action = crate::ScheduleAction::Agent {
        choice: AgentChoice::of("agy"),
        prompt: "Look at the logs".into(),
        mode: Some(RunMode::Headless),
    };
    let draft = crate::ScheduleDraft {
        name: "Hourly".into(),
        action,
        timing: crate::Timing::Every { hours: 1, start: 0 },
        catch_up: false,
        overlap: false,
    };
    let id = svc.save_schedule(&Actor::Human, "api", None, draft, &schedule::local_zone()).unwrap().id;
    let dispatcher = Dispatcher::new(dir.clone(), "/no/such/kartaro".into(), false, None);
    let runs = runs_dir(&dir);
    // Starts the agent of the schedule, which writes its limit and fails.
    let reach_limit = |svc: &mut Service| {
        svc.run_schedule_now(&Actor::Human, id).unwrap();
        let run = svc.claim_schedule_run("api", &config).unwrap().unwrap();
        assert_eq!(run.choice.agent, "agy");
        let _ = dispatcher.start_schedule(svc, &config, &run);
        let text = "echo 'quota reached. Resets in 1h0m5s.' >&2; exit 3\n";
        std::fs::write(platform::script_path(&runs, &schedule_stem(run.id)), text).unwrap();
        exec_schedule(svc, &dir, run.id).unwrap();
        svc.schedule_run(run.id).unwrap()
    };
    let run = reach_limit(&mut svc);
    assert_eq!((run.state, run.ended_at), (ScheduleState::Queued, None));
    assert!(run.reason.starts_with("agy: usage limit until "), "{}", run.reason);

    // The same run starts again with the reserve agent, which knows that there is work in the folder.
    let next = svc.claim_schedule_run("api", &config).unwrap().unwrap();
    assert_eq!((next.id, next.choice.text().as_str()), (run.id, "codex (m1)"));
    let _ = dispatcher.start_schedule(&mut svc, &config, &next);
    let script = std::fs::read_to_string(platform::script_path(&runs, &schedule_stem(run.id))).unwrap();
    assert!(script.contains("codex exec") && script.contains("Another agent started this work"), "{script}");
    assert!(svc.begin_schedule_run(run.id).unwrap());
    svc.end_schedule_run(run.id, None).unwrap();

    // During the limit, a new start uses the reserve agent from the start.
    svc.run_schedule_now(&Actor::Human, id).unwrap();
    let new = svc.claim_schedule_run("api", &config).unwrap().unwrap();
    assert_eq!((new.choice.agent.as_str(), new.folder), ("codex", None));
    svc.cancel_schedule_run(&Actor::Human, new.id).unwrap();

    // With no reserve agent, a new start waits, and an agent that reaches its limit fails (rule 23).
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { reserve: AgentChoice::default(), ..wf }).unwrap();
    svc.run_schedule_now(&Actor::Human, id).unwrap();
    assert!(svc.claim_schedule_run("api", &config).unwrap().is_none());
    let waiting = svc.schedule_runs(id).unwrap().remove(0);
    svc.cancel_schedule_run(&Actor::Human, waiting.id).unwrap();
    svc.set_agent_limit("agy", 1).unwrap();
    let run = reach_limit(&mut svc);
    assert_eq!(run.state, ScheduleState::Failed);
    assert!(run.reason.starts_with("agy: usage limit until "), "{}", run.reason);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_output_of_a_failed_agent_gives_its_limit() {
    let dir = std::env::temp_dir().join(format!("kartaro-output-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(runs_dir(&dir)).unwrap();
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let agent = |model: &str| AgentChoice { model: model.into(), ..AgentChoice::of("agy") };
    let work = crate::Rule { enabled: true, mode: Some(RunMode::Headless), choice: agent("m1"), ..Default::default() };
    let wf = crate::Workflow { work, concurrency: Concurrency::Parallel, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    for model in ["m1", "m1", "m2"] {
        let task = svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() });
        let other = crate::TaskUpdate { agent: Some(Some(agent(model))), ..Default::default() };
        svc.update_task(&Actor::Human, &task.unwrap().reference, other).unwrap();
    }
    let config = Config::default();
    let c = queue(&svc, "api", &config).unwrap().remove(0);
    let run = svc.claim_run(&c, &config).unwrap().unwrap();
    session::prepare(
        &mut svc,
        SessionOwner::Run(run.id),
        "agy",
        "agy -p {prompt}",
        RunMode::Headless,
        &dir,
        false,
        None,
    )
    .unwrap();
    // The text of an older start does not count.
    std::fs::write(log_path(&dir, run.id), "quota reached. Resets in 90h.\n").unwrap();
    let text = "echo 'AGY_ERROR: {\"short_error\":\"Individual quota reached. Resets in 1h0m5s.\"}' >&2; exit 3\n";
    std::fs::write(platform::script_path(&runs_dir(&dir), &run_stem(run.id)), text).unwrap();
    exec_run(&mut svc, &dir, run.id, Duration::ZERO).unwrap();
    let run = svc.run(run.id).unwrap();
    assert_eq!(run.state, RunState::Queued);
    assert!(run.reason.starts_with("agy m1: usage limit until "), "{}", run.reason);
    assert!(run.resume_at.is_some_and(|at| at < crate::now() + 3700));
    // The other model has its own limit.
    let blocked: Vec<bool> = queue(&svc, "api", &config).unwrap().iter().map(|c| c.blocked.is_some()).collect();
    assert_eq!(blocked, [true, true, false]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_run_with_no_sign_of_work_is_quiet() {
    let dir = std::env::temp_dir().join(format!("kartaro-quiet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(runs_dir(&dir)).unwrap();
    let file = dir.join("kartaro.db");
    let mut svc = Service::open(&file).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = crate::Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { work, ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let c = svc.run_candidates("api").unwrap().remove(0);
    let run = svc.claim_run(&c, &Config::default()).unwrap().unwrap();
    svc.begin_run(run.id).unwrap();
    let quiet = |svc: &Service, minutes| quiet_runs(svc, &dir, minutes).unwrap().contains_key(&run.id);
    assert!(!quiet(&svc, 15));
    let sql = |text: &str| rusqlite::Connection::open(&file).unwrap().execute_batch(text).unwrap();
    sql("UPDATE runs SET started_at = 1; UPDATE tasks SET updated_at = 1; UPDATE events SET created_at = 1;");
    assert!(quiet(&svc, 15) && !quiet(&svc, 0));
    std::fs::write(log_path(&dir, run.id), "x").unwrap();
    assert!(!quiet(&svc, 15));
    std::fs::remove_file(log_path(&dir, run.id)).unwrap();
    sql("UPDATE tasks SET status = 'awaiting_human'");
    assert!(!quiet(&svc, 15));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_timer_does_not_count_the_wait_for_the_human() {
    let timer = WorkTimer::new(Duration::from_millis(40));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!timer.tick(|| true));
    std::thread::sleep(Duration::from_millis(60));
    assert!(timer.tick(|| false) && timer.over());
    let none = WorkTimer::new(Duration::ZERO);
    assert!(!none.tick(|| false) && !none.over());
}

#[test]
fn last_line_drops_the_terminal_codes() {
    assert_eq!(last_line("one\n\u{1b}[32mRunning tests\u{1b}[0m\n\n").as_deref(), Some("Running tests"));
    assert_eq!(last_line("10%\r55%\r").as_deref(), Some("55%"));
    assert_eq!(last_line("\u{1b}]0;title\u{7}a\u{1b}]8;;x\u{1b}\\b\tc").as_deref(), Some("ab c"));
    assert_eq!(last_line(" \n\u{1b}[0m"), None);
    assert_eq!(last_line(&"é".repeat(500)), Some("é".repeat(200)));
}

#[test]
fn an_orphan_stops_only_when_no_process_holds_the_lock() {
    let home = std::env::temp_dir().join(format!("kartaro-stop-orphan-{}", std::process::id()));
    let runs = runs_dir(&home);
    std::fs::create_dir_all(&runs).unwrap();
    for (stem, stop) in
        [(run_stem(1), stop_orphan as fn(&Path, i64)), (schedule_stem(1), stop_schedule_orphan as fn(&Path, i64))]
    {
        let file = platform::script_path(&runs, &stem);
        std::fs::write(&file, "sleep 30\ntrue\n").unwrap();
        let mut child = platform::spawn_tree(Command::new(platform::posix_program("sh")).arg(&file)).unwrap();
        std::fs::write(pid_file(&file), child.id().to_string()).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !alive(&runs, &stem) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        // The process of the run holds the lock, so it stops the agent itself.
        let lock = lock_file(&runs, &stem).unwrap();
        lock.lock().unwrap();
        stop(&home, 1);
        assert!(child.try_wait().unwrap().is_none() && pid_file(&file).exists());
        drop(lock);
        // The thread collects the end of the child, as the system does for a real orphan.
        let wait = std::thread::spawn(move || child.wait().unwrap());
        stop(&home, 1);
        assert!(!wait.join().unwrap().success() && !pid_file(&file).exists());
    }
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn an_agent_without_its_run_process_is_alive() {
    let dir = std::env::temp_dir().join(format!("kartaro-orphan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = platform::script_path(&dir, "run-1");
    std::fs::write(&file, "sleep 30\ntrue\n").unwrap();
    assert!(!alive(&dir, "run-1"));
    let mut child = platform::spawn_tree(Command::new(platform::posix_program("sh")).arg(&file)).unwrap();
    std::fs::write(pid_file(&file), child.id().to_string()).unwrap();
    // `ps` shows the command of the parent until the shell starts.
    let end = Instant::now() + Duration::from_secs(5);
    while !alive(&dir, "run-1") && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(alive(&dir, "run-1"));
    // The same ID with a different command is not the agent.
    std::fs::write(pid_file(&platform::script_path(&dir, "run-2")), child.id().to_string()).unwrap();
    assert!(!alive(&dir, "run-2"));
    platform::kill_tree(child.id());
    child.wait().unwrap();
    assert!(!alive(&dir, "run-1"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn last_output_reads_the_end_of_the_log() {
    let dir = std::env::temp_dir().join(format!("kartaro-last-output-{}", std::process::id()));
    std::fs::create_dir_all(runs_dir(&dir)).unwrap();
    assert_eq!(last_output(&dir, 1), None);
    std::fs::write(log_path(&dir, 1), "").unwrap();
    assert_eq!(last_output(&dir, 1), None);
    std::fs::write(log_path(&dir, 1), "é".repeat(9000) + "\nend\n").unwrap();
    assert_eq!(last_output(&dir, 1).as_deref(), Some("end"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The time of an open question does not count.
#[cfg(unix)]
#[test]
fn a_question_stops_the_time_of_a_conversation() {
    const AGENT: &str = r#"while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
    *'"session/new"'*) echo "{\"id\":$id,\"result\":{\"sessionId\":\"s\"}}" ;;
    *'"session/prompt"'*) echo '{"id":"q","method":"session/request_permission","params":{"toolCall":{"title":"Which?"},"options":[{"optionId":"a","name":"A","kind":"allow_once"},{"optionId":"b","name":"B","kind":"allow_once"}]}}' ;;
  esac
done
"#;
    let dir = std::env::temp_dir().join(format!("kartaro-question-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("agent.sh"), AGENT).unwrap();
    let mut config = Config::default();
    let acp = format!("/bin/sh {}", dir.join("agent.sh").display());
    config.agent_commands.insert("fake".into(), crate::config::AgentCommands { acp, ..Default::default() });
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let choice = crate::AgentChoice::of("fake");
    let work = crate::Rule { enabled: true, mode: Some(RunMode::Acp), prompt: "go".into(), choice };
    svc.set_workflow(&Actor::Human, "api", crate::Workflow { work, ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let id = Dispatcher::new(dir.clone(), "true".into(), false, None).tick(&mut svc, &config).started[0].0.id;

    let process = std::thread::spawn({
        let dir = dir.clone();
        move || {
            let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
            exec_run(&mut svc, &dir, id, Duration::from_millis(1500)).unwrap();
        }
    });
    let start = Instant::now();
    let question = loop {
        let session = svc.last_session(SessionOwner::Run(id)).unwrap().unwrap().id;
        if let Some(r) = svc.acp_requests(session).unwrap().first() {
            break r.id;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no question");
        std::thread::sleep(Duration::from_millis(20));
    };
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(svc.run(id).unwrap().state, RunState::Running);
    // The agent does nothing after the answer, so the limit ends it.
    svc.answer_question(question, &[crate::Answer { selected: vec!["A".into()], other: None }]).unwrap();
    process.join().unwrap();
    let run = svc.run(id).unwrap();
    assert_eq!((run.state, run.reason.as_str()), (RunState::Failed, "stopped after 0 min (time limit)"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One step of the dispatcher starts the two reviewers. Each fake agent ends only when it sees that the
/// other one works.
#[cfg(unix)]
#[test]
fn the_dispatcher_runs_parallel_reviewers_at_the_same_time() {
    let dir = std::env::temp_dir().join(format!("kartaro-parallel-review-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let review = crate::Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let second = crate::Reviewer {
        name: "second".into(),
        choice: AgentChoice::of("codex"),
        mode: Some(RunMode::Headless),
        ..Default::default()
    };
    let wf = crate::Workflow {
        review,
        extra_reviewers: vec![second],
        review_order: crate::ReviewOrder::Parallel,
        concurrency: Concurrency::Parallel,
        ..Default::default()
    };
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    svc.create_task(&Actor::Human, "api", crate::NewTask { title: "a".into(), ..Default::default() }).unwrap();
    move_card(&mut svc, &Actor::Human, crate::Status::Review);
    let program = crate::platform::posix_program("true");
    let tick = Dispatcher::new(dir.clone(), program, false, None).tick(&mut svc, &Config::default());
    assert!(tick.errors.is_empty(), "{:?}", tick.errors);
    let runs = svc.active_runs().unwrap();
    assert_eq!(runs.iter().map(|r| r.reviewer).collect::<Vec<_>>(), [0, 1]);
    for (own, other) in [(runs[0].id, runs[1].id), (runs[1].id, runs[0].id)] {
        let script = format!(
            "touch '{0}/works-{own}'\nwhile [ ! -e '{0}/works-{other}' ]; do sleep 0.05; done\n",
            dir.display()
        );
        std::fs::write(platform::script_path(&runs_dir(&dir), &run_stem(own)), script).unwrap();
    }
    let start = Instant::now();
    std::thread::scope(|scope| {
        for run in &runs {
            let dir = &dir;
            scope.spawn(move || {
                let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
                exec_run(&mut svc, dir, run.id, Duration::from_secs(20)).unwrap();
            });
        }
    });
    assert!(start.elapsed() < Duration::from_secs(20), "the agents did not work at the same time");
    for run in runs {
        assert!(svc.run(run.id).unwrap().reason.contains("exit 0"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn two_starts_run_the_setup_of_a_worktree_one_time() {
    let dir = std::env::temp_dir().join(format!("kartaro-one-setup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(std::process::Command::new("git").args(["init", "-q"]).arg(&dir).status().unwrap().success());
    let command = ("sleep 0.5; echo x >> setups".to_string(), Duration::from_secs(20));
    let start = |stop: bool| one_setup(&dir, &dir, &dir, &command, None, || stop).unwrap();
    std::thread::scope(|scope| {
        let both = [scope.spawn(|| start(false)), scope.spawn(|| start(false))];
        for one in both {
            assert!(one.join().unwrap().unwrap().passed);
        }
    });
    assert_eq!(std::fs::read_to_string(dir.join("setups")).unwrap(), "x\n");
    // A stopped run does not wait for the other one.
    let name = dir.file_name().unwrap().to_string_lossy();
    let held = std::fs::File::open(runs_dir(&dir).join(format!("setup-{name}.lock"))).unwrap();
    held.lock().unwrap();
    assert!(start(true).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn an_approved_plan_request_starts_or_resumes_its_agent() {
    const AGENT: &str = r#"while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"protocolVersion\":1,\"agentCapabilities\":{\"sessionCapabilities\":{\"resume\":{}}}}}" ;;
    *'"session/new"'*) echo new >> calls; echo "{\"id\":$id,\"result\":{\"sessionId\":\"planner\"}}" ;;
    *'"session/resume"'*) echo resume >> calls; echo "{\"id\":$id,\"result\":{}}" ;;
    *'"session/prompt"'*'Check the plan'*) echo prompt >> calls; echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
"#;
    let dir = std::env::temp_dir().join(format!("kartaro-plan-change-dispatch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("agent.sh"), AGENT).unwrap();
    let mut config = Config::default();
    let acp = format!("/bin/sh {}", dir.join("agent.sh").display());
    config.agent_commands.insert("pi".into(), crate::config::AgentCommands { acp, ..Default::default() });
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let dispatcher = Dispatcher::new(dir.clone(), "true".into(), false, None);
    let choice = AgentChoice::of("pi");
    let plan = svc.start_plan(&Actor::Human, "api", "Goal", choice.clone()).unwrap().id;
    let chat = svc.open_chat("api", &choice, "Goal", &dir).unwrap();
    let actor = Actor::agent("pi").unwrap();
    let chat_plan = svc.start_chat_plan(&actor, chat, "Chat goal").unwrap().id;
    svc.save_talk_id(chat, "planner").unwrap();
    let items = [crate::plan::PlanItem { title: "Keep this card".into(), ..Default::default() }];
    for id in [plan, chat_plan] {
        svc.propose_plan(&actor, id, None, &items).unwrap();
        svc.approve_plan(&Actor::Human, id, "", &items, crate::Status::Todo, false).unwrap();
    }
    svc.end_talk(chat).unwrap();
    let ended = svc.session(chat).unwrap();
    session::finish(&mut svc, &Stores::from_env(), &ended, Some(crate::now())).unwrap();
    for (id, owner) in
        [(plan, SessionOwner::Plan(plan)), (plan, SessionOwner::Plan(plan)), (chat_plan, SessionOwner::Chat(chat))]
    {
        svc.request_plan_change(&Actor::Human, id, "Check the plan").unwrap();
        dispatcher.start_plan_changes(&mut svc, &config, "api").unwrap();
        let request = svc.plan_change_request(id).unwrap().unwrap();
        assert_eq!(request.state, crate::PlanChangeRequestState::Running, "{request:?}");
        let session = svc.last_session(owner).unwrap().unwrap();
        exec_talk_with(&mut svc, &dir, session.id, Duration::from_millis(10)).unwrap();
        let request = svc.plan_change_request(id).unwrap().unwrap();
        assert_eq!(request.state, crate::PlanChangeRequestState::Failed, "{request:?}");
        assert!(request.error.contains("without a proposal"), "{request:?}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("calls")).unwrap(), "new\nprompt\nresume\nprompt\nresume\nprompt\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A planner with no ACP runs headless. The end of its process ends the request.
#[cfg(unix)]
#[test]
fn an_approved_plan_request_runs_a_headless_agent() {
    let dir = std::env::temp_dir().join(format!("kartaro-plan-change-headless-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("agent.sh"), "printf '%s' \"$*\" > prompt.tmp && mv prompt.tmp prompt\n").unwrap();
    let mut config = Config::default();
    config.agent_defaults.insert("claude".into(), crate::config::AgentDefaults { acp: false, ..Default::default() });
    let headless = format!("/bin/sh {} {{prompt}}", dir.join("agent.sh").display());
    config.agent_commands.insert("claude".into(), crate::config::AgentCommands { headless, ..Default::default() });
    let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    let dispatcher = Dispatcher::new(dir.clone(), "true".into(), false, None);
    let plan = svc.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("claude")).unwrap().id;
    let items = [crate::plan::PlanItem { title: "Keep this card".into(), ..Default::default() }];
    svc.propose_plan(&Actor::agent("claude").unwrap(), plan, None, &items).unwrap();
    svc.approve_plan(&Actor::Human, plan, "", &items, crate::Status::Todo, false).unwrap();
    let request = |svc: &mut Service| {
        svc.request_plan_change(&Actor::Human, plan, "Check the plan").unwrap();
        dispatcher.start_plan_changes(svc, &config, "api").unwrap();
        let request = svc.plan_change_request(plan).unwrap().unwrap();
        (request.state, request.error)
    };

    let (state, error) = request(&mut svc);
    assert_eq!(
        (state, error.as_str()),
        (crate::PlanChangeRequestState::Failed, "the repository folder does not exist")
    );

    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let (state, error) = request(&mut svc);
    assert_eq!((state, error.as_str()), (crate::PlanChangeRequestState::Running, ""));
    let mut session = svc.last_session(SessionOwner::Plan(plan)).unwrap().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !dir.join("prompt").exists() {
        assert!(Instant::now() < end, "the agent did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The agent started. Do not wait for the time that a new process has to save its ID.
    session.started_at = 0;
    while svc.plan_change_request(plan).unwrap().unwrap().state == crate::PlanChangeRequestState::Running {
        assert!(Instant::now() < end, "the request did not end");
        std::thread::sleep(Duration::from_millis(20));
        settle_session(&mut svc, &dir, &session).unwrap();
    }
    let ended = svc.plan_change_request(plan).unwrap().unwrap();
    assert_eq!(ended.state, crate::PlanChangeRequestState::Failed);
    assert!(ended.error.contains("without a proposal"), "{ended:?}");
    let prompt = std::fs::read_to_string(dir.join("prompt")).unwrap();
    assert!(prompt.contains("Request: Check the plan"), "{prompt}");
    let _ = std::fs::remove_dir_all(&dir);
}
