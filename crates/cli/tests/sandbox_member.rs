//! An agent in the sandbox gets the variable of its member (P-133). Without a working sandbox, the test
//! says that it skips. On CI it fails.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use kartaro_core::config::{AgentCommands, Config, RunMode};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::platform::sandbox_ready;
use kartaro_core::*;

#[test]
fn an_agent_in_the_sandbox_gets_its_member() {
    if let Err(why) = sandbox_ready() {
        assert!(std::env::var_os("CI").is_none(), "CI must have the sandbox: {why}");
        // Not `eprintln!`: the test harness hides its text.
        let _ = writeln!(std::io::stderr(), "SKIPPED sandbox test member: {why}");
        return;
    }
    // Not in `/tmp`: the sandbox has its own.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("member-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (repo, data) = (root.join("repo"), root.join("data"));
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let repo = repo.canonicalize().unwrap();
    std::fs::write(repo.join("agent.sh"), "echo \"$KARTARO_MEMBER\" > member\nprintf '%s' \"$1\" > prompt\n").unwrap();

    let mut config = Config::default();
    let commands = AgentCommands { headless: "/bin/sh agent.sh {prompt}".into(), ..Default::default() };
    config.agent_commands.insert("fake".into(), commands);
    let mut svc = Service::open(&data.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&repo)).unwrap();
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("fake"), ..Default::default() };
    let ana = svc.create_member(&Actor::Human, "api", draft).unwrap();
    let choice = AgentChoice { member: Some(ana), ..Default::default() };
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), prompt: "go".into(), choice };
    svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let change = SandboxChange { on: Some(true), ..Default::default() };
    svc.set_sandbox(&Actor::Human, "api", &change).unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();

    let mut dispatcher = Dispatcher::new(data, env!("CARGO_BIN_EXE_kartaro").into(), false, None);
    let step = dispatcher.tick(&mut svc, &config);
    assert!(step.errors.is_empty(), "{:?}", step.errors);
    let start = Instant::now();
    while !std::fs::read_to_string(repo.join("prompt")).is_ok_and(|p| p.ends_with("go")) {
        assert!(start.elapsed() < Duration::from_secs(60), "{:?}", svc.run(step.started[0].0.id));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(std::fs::read_to_string(repo.join("member")).unwrap(), format!("{ana}\n"));
    let _ = std::fs::remove_dir_all(&root);
}
