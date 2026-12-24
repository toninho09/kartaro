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
    assert!(svc.retry_run(&Actor::Agent("claude".into()), run.id, false).is_err());
    svc.retry_run(&Actor::Human, run.id, false).unwrap();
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
    session::prepare(&mut svc, SessionOwner::Run(run.id), "agy", "agy -p {prompt}", RunMode::Headless, &dir, false)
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

/// The time of an open question does not count (P-83).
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
