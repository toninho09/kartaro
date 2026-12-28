//! The starts of agents in a project with the sandbox on, with fake agents. Without a working sandbox,
//! the tests say that they skip.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kartaro_core::config::{AgentCommands, Config, RunMode};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::platform::sandbox_ready;
use kartaro_core::worktree;
use kartaro_core::{
    Actor, AgentChoice, Concurrency, NewTask, Rule, Run, RunState, SandboxChange, Service, Status, Workflow,
};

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

/// A fake agent that works on its card with the MCP tools, from the claim of the dispatcher to the review. It writes what it
/// can and cannot do in `result` of its worktree. `@DATA@` is the data folder.
const CARD: &str = r##"data='@DATA@'
kartaro='@KARTARO@'
# As in the app: the agent has the data folder of the board in this variable.
export KARTARO_HOME="$data"
: > result
for file in kartaro.db config.toml gui.sock backups/copy runs/*.policy; do
  cat "$data/$file" > /dev/null 2>&1 && echo "read $file" >> result
  echo x 2> /dev/null > "$data/$file" && echo "wrote $file" >> result
done
ls "$data/runs" > /dev/null 2>&1 && echo "listed runs" >> result
"$kartaro" log api#1 x >> result 2>&1
ls "$data" >> result
send() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; sleep 0.5; }
call() { send "\"id\":$1,\"method\":\"tools/call\",\"params\":{\"name\":\"$2\",\"arguments\":$3}"; }
hello() {
  send '"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}'
  send '"method":"notifications/initialized"'
}
{ hello; call 2 get_task '{"id":"api#1"}'; } | "$kartaro" mcp > /tmp/claim
cat "$(grep -oE '/(dev/kartaro-files|private/tmp/kartaro-mcp-[0-9a-f]+/files)/[^ "\\]*' /tmp/claim | head -n 1)" >> result
echo work > work && git add work && git -c user.name=a -c user.email=a@a commit -qm work && echo committed >> result
{ hello; call 2 update_task "{\"id\":\"api#1\",\"status\":\"review\",\"code\":{\"commits\":[\"$(git rev-parse HEAD)\"]}}"; } | "$kartaro" mcp >> /tmp/claim
cp /tmp/claim replies
"##;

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

    /// `true` while a process has the folder of the test in its command.
    fn works(&self) -> bool {
        let commands = kartaro_core::platform::all_commands().unwrap_or_default();
        commands.contains(&*self.root.to_string_lossy())
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }
}

impl Drop for Setup {
    /// Stops the agents first: a conversation waits for a message with no end, so its processes stay after the test.
    fn drop(&mut self) {
        for run in self.svc.active_runs().unwrap_or_default() {
            let _ = self.svc.cancel_run(&Actor::Human, run.id);
        }
        let end = Instant::now() + Duration::from_secs(30);
        while self.works() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let works = self.works();
        let _ = fs::remove_dir_all(&self.root);
        assert!(!works || std::thread::panicking(), "a process of an agent still works");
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
    assert!(setup.svc.run(id).unwrap().sandbox);

    // "Continue" reads the choice again.
    setup.sandbox(false);
    setup.svc.retry_run(&Actor::Human, id, false).unwrap();
    dispatcher.tick(&mut setup.svc, &setup.config);
    setup.wait(id, |run| run.state == RunState::Failed);
    assert!(setup.exists("outside/headless"));
    assert!(!setup.svc.run(id).unwrap().sandbox);
}

#[test]
fn an_acp_agent_talks_through_the_sandbox() {
    let Some(mut setup) = Setup::new("acp", RunMode::Acp, ACP) else { return };
    let id = setup.dispatcher().tick(&mut setup.svc, &setup.config).started[0].0.id;
    setup.wait(id, |_| setup.exists("repo/inside"));
    assert!(!setup.exists("outside/acp"));
    assert!(setup.svc.run(id).unwrap().sandbox);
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

#[test]
fn an_agent_does_its_card_and_does_not_see_the_data_folder() {
    let Some(mut setup) = Setup::new("data", RunMode::Headless, "") else { return };
    let (repo, data) = (setup.root.join("repo"), setup.root.join("home"));
    let script = CARD.replace("@DATA@", data.to_str().unwrap()).replace("@KARTARO@", env!("CARGO_BIN_EXE_kartaro"));
    fs::write(repo.join("agent.sh"), script).unwrap();
    for args in [&["add", "agent.sh"][..], &["-c", "user.name=a", "-c", "user.email=a@a", "commit", "-qm", "a"]] {
        assert!(Command::new("git").current_dir(&repo).args(args).status().unwrap().success());
    }
    for file in ["config.toml", "gui.sock", "backups/copy"] {
        fs::create_dir_all(data.join(file).parent().unwrap()).unwrap();
        fs::write(data.join(file), "").unwrap();
    }
    fs::write(setup.root.join("shot.txt"), "the attachment\n").unwrap();
    setup.svc.add_attachment(&Actor::Human, "api#1", &setup.root.join("shot.txt")).unwrap();
    let mut workflow = setup.svc.workflow("api").unwrap();
    workflow.concurrency = Concurrency::Worktree;
    setup.svc.set_workflow(&Actor::Human, "api", workflow).unwrap();

    let id = setup.dispatcher().tick(&mut setup.svc, &setup.config).started[0].0.id;
    let run =
        setup.wait(id, |run| run.folder.as_ref().is_some_and(|folder| Path::new(folder).join("replies").exists()));
    let folder = PathBuf::from(run.folder.unwrap());
    assert!(folder.starts_with(data.join("worktrees")), "{}", folder.display());
    std::thread::sleep(Duration::from_millis(100));
    let result = fs::read_to_string(folder.join("result")).unwrap();
    let replies = fs::read_to_string(folder.join("replies")).unwrap();
    assert!(!result.contains("read ") && !result.contains("wrote ") && !result.contains("listed"), "{result}");
    assert!(result.contains("the sandbox hides the data folder of Kartaro"), "{result}");
    // On Linux the data folder has only the folder of the run. On macOS the agent cannot list it.
    let list = if cfg!(target_os = "linux") { "worktrees\n" } else { "" };
    assert!(result.contains(&format!("{list}the attachment\ncommitted\n")), "{result}\n{replies}");
    assert_eq!(result.contains("worktrees\n"), cfg!(target_os = "linux"), "{result}");
    assert_eq!(setup.svc.task("api#1").unwrap().status, Status::Review, "{replies}");
    assert!(fs::read(data.join("config.toml")).unwrap().is_empty());
}

/// Waits for a worktree that the test makes after its start, then removes the entries of git with no folder.
const PRUNE: &str = "touch up; while [ ! -e go ]; do sleep 0.05; done; git worktree prune -v; touch done\n";

#[test]
fn a_prune_in_the_sandbox_keeps_a_worktree_that_comes_later() {
    let Some(mut setup) = Setup::new("prune", RunMode::Headless, "") else { return };
    let (repo, data) = (setup.root.join("repo"), setup.root.join("home"));
    fs::write(repo.join("agent.sh"), PRUNE).unwrap();
    let git = |dir: &Path, args: &[&str]| {
        let mut git = Command::new("git");
        git.current_dir(dir).args(["-c", "user.name=a", "-c", "user.email=a@a"]).args(args);
        assert!(git.status().unwrap().success(), "git {args:?}");
    };
    git(&repo, &["checkout", "-qb", "main"]);
    git(&repo, &["add", "agent.sh"]);
    git(&repo, &["commit", "-qm", "a"]);
    let mut workflow = setup.svc.workflow("api").unwrap();
    workflow.concurrency = Concurrency::Worktree;
    setup.svc.set_workflow(&Actor::Human, "api", workflow).unwrap();

    let id = setup.dispatcher().tick(&mut setup.svc, &setup.config).started[0].0.id;
    let run = setup.wait(id, |run| run.folder.as_ref().is_some_and(|f| Path::new(f).join("up").exists()));
    let folder = PathBuf::from(run.folder.unwrap());
    let (later, _) = worktree::ensure(&repo, &data.join("worktrees"), "later", "main").unwrap();
    fs::write(folder.join("go"), "").unwrap();
    setup.wait(id, |_| folder.join("done").exists());
    git(&later, &["status", "--short"]);
    // Kartaro still removes its locked worktree.
    worktree::remove(&later).unwrap();
    assert!(!later.exists());
}
