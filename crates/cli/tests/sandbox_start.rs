//! The starts of agents in a project with the sandbox on, with fake agents. Without a working sandbox,
//! the tests say that they skip.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kartaro_core::config::{AgentCommands, Config, RunMode};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::platform::sandbox_ready;
use kartaro_core::{Actor, AgentChoice, NewTask, Rule, Run, RunState, SandboxChange, Service, Workflow};

/// Writes in the folder of the run and out of it.
const HEADLESS: &str = "echo x > inside; echo x > ../outside/headless; true\n";

/// The same through ACP: the messages go through stdin and stdout of the sandbox.
const ACP: &str = r#"while IFS= read -r line; do
  id=${line#*\"id\":}; id=${id%%,*}
  case "$line" in
    *'"initialize"'*) echo "{\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
    *'"session/new"'*) echo "{\"id\":$id,\"result\":{\"sessionId\":\"s\"}}" ;;
    *'"session/prompt"'*)
      echo x > inside; echo x > ../outside/acp
      echo "{\"id\":$id,\"result\":{\"stopReason\":\"end_turn\"}}" ;;
  esac
done
"#;

struct Setup {
    root: PathBuf,
    svc: Service,
    config: Config,
}

impl Setup {
    fn new(name: &str, mode: RunMode, agent: &str) -> Option<Self> {
        if let Err(why) = sandbox_ready() {
            // Not `eprintln!`: the test harness hides its text.
            let _ = writeln!(std::io::stderr(), "SKIPPED sandbox test {name}: {why}");
            return None;
        }
        // Not in `/tmp`: the sandbox has its own.
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("start-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for folder in ["home", "repo", "outside"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let repo = root.join("repo");
        assert!(Command::new("git").current_dir(&repo).args(["init", "-q"]).status().unwrap().success());
        fs::write(repo.join("agent.sh"), agent).unwrap();

        let mut config = Config::default();
        // A command with a variable and quotes: the shell in the sandbox reads it.
        let headless = "A='agent.sh' && /bin/sh \"$A\" {prompt}".to_string();
        let commands = AgentCommands { headless, acp: "/bin/sh agent.sh".into(), ..Default::default() };
        config.agent_commands.insert("fake".into(), commands);
        let mut svc = Service::open(&root.join("home/kartaro.db")).unwrap();
        svc.create_project("api", "API").unwrap();
        svc.link_repo("api", "path:/nowhere", Some(&repo)).unwrap();
        let work = Rule { enabled: true, mode: Some(mode), prompt: "go".into(), choice: AgentChoice::of("fake") };
        svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
        let mut setup = Self { root, svc, config };
        setup.sandbox(true);
        Some(setup)
    }

    fn sandbox(&mut self, on: bool) {
        let change = SandboxChange { on: Some(on), ..Default::default() };
        self.svc.set_sandbox(&Actor::Human, "api", &change).unwrap();
    }

    fn dispatcher(&self) -> Dispatcher {
        Dispatcher::new(self.root.join("home"), env!("CARGO_BIN_EXE_kartaro").into(), false, None)
    }

    /// Waits until `done` accepts the run.
    fn wait(&self, id: i64, done: impl Fn(&Run) -> bool) -> Run {
        let start = Instant::now();
        loop {
            let run = self.svc.run(id).unwrap();
            if done(&run) {
                return run;
            }
            assert!(start.elapsed() < Duration::from_secs(30), "{run:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn an_agent_writes_only_in_its_folders_and_a_change_applies_to_the_next_start() {
    let Some(mut setup) = Setup::new("headless", RunMode::Headless, HEADLESS) else { return };
    let mut dispatcher = setup.dispatcher();
    let id = dispatcher.tick(&mut setup.svc, &setup.config).started[0].0.id;
    setup.wait(id, |run| run.state == RunState::Failed);
    assert!(setup.exists("repo/inside"));
    assert!(!setup.exists("outside/headless"));
    assert!(setup.exists(&format!("home/runs/run-{id}.policy")));

    // "Continue" reads the choice again.
    setup.sandbox(false);
    setup.svc.retry_run(&Actor::Human, id, false).unwrap();
    dispatcher.tick(&mut setup.svc, &setup.config);
    setup.wait(id, |run| run.state == RunState::Failed);
    assert!(setup.exists("outside/headless"));
}

#[test]
fn an_acp_agent_talks_through_the_sandbox() {
    let Some(mut setup) = Setup::new("acp", RunMode::Acp, ACP) else { return };
    let id = setup.dispatcher().tick(&mut setup.svc, &setup.config).started[0].0.id;
    setup.wait(id, |_| setup.exists("repo/inside"));
    assert!(!setup.exists("outside/acp"));
}

#[test]
fn an_agent_does_not_start_when_the_sandbox_cannot() {
    let Some(mut setup) = Setup::new("refused", RunMode::Headless, HEADLESS) else { return };
    // The sandbox cannot protect a link.
    let hooks = setup.root.join("repo/.git/hooks");
    fs::remove_dir_all(&hooks).unwrap();
    std::os::unix::fs::symlink(setup.root.join("outside"), &hooks).unwrap();
    let tick = setup.dispatcher().tick(&mut setup.svc, &setup.config);
    assert!(tick.started.is_empty());
    let task = setup.svc.task("api#1").unwrap().id;
    let run = setup.svc.runs(task).unwrap().remove(0);
    assert_eq!(run.state, RunState::Failed);
    assert!(run.reason.contains("the sandbox of api is on, but it cannot start"), "{}", run.reason);
    assert!(!setup.exists("repo/inside"));
}
