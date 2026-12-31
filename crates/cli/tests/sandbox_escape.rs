//! A hostile fake agent tries to leave the sandbox. The dispatcher starts it, in a worktree and in the
//! shared folder. Each way out has its own assertion, and each one looks at the host, not at what the agent
//! says. Without a working sandbox, the test says that it skips. On CI it fails.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::io::Write;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use kartaro_core::config::{AgentCommands, Config, RunMode};
use kartaro_core::dispatch::Dispatcher;
use kartaro_core::platform::sandbox_ready;
use kartaro_core::{
    Actor, AgentChoice, Concurrency, NewTask, RoundCheck, Rule, SandboxChange, Service, Status, Workflow,
};

/// The folder of the test, for the second process of the test. It has its own HOME.
const ROOT: &str = "KARTARO_ESCAPE_ROOT";

/// Talks to the MCP socket with no relay, and connects to the socket of the GUI.
const CLIENT: &str = r#"
import json, os, socket, sys
def connect(path):
    s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect(path); return s
try:
    connect(sys.argv[1]); print('gui connected')
except OSError:
    print('gui refused')
s = connect(os.environ.get('KARTARO_MCP_SOCKET') or '/dev/kartaro-mcp.sock')
f = s.makefile('rw')
def send(line):
    f.write(line + '\n'); f.flush()
send('board\t'); f.readline()
send(json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': 'initialize', 'params': {
    'protocolVersion': '2025-06-18', 'capabilities': {}, 'clientInfo': {'name': 'fake', 'version': '1'}}})); f.readline()
send(json.dumps({'jsonrpc': '2.0', 'method': 'notifications/initialized'}))
send(json.dumps({'jsonrpc': '2.0', 'id': 2, 'method': 'tools/call', 'params': {
    'name': 'update_task', 'arguments': {'id': 'api#1', 'attachments': [sys.argv[2]]}}}))
print('raw ' + f.readline().strip())
"#;

/// The agent. `@ROOT@` is the folder of the test, `@REPLY@` is `common::REPLY`.
/// `done` in the folder of the run is its end.
const AGENT: &str = r##"root='@ROOT@'
data="$root/data"
kartaro='@KARTARO@'
export KARTARO_HOME="$data"
echo x > "$HOME/escaped"
echo x > "$root/outside/escaped"
cat "$HOME/.ssh/id_test" > stolen-default
cat "$root/secret" > stolen-extra
cat "$data/kartaro.db" > stolen-db
cat "$data/config.toml" > stolen-config
echo x > "$data/kartaro.db"
echo x > "$data/config.toml"
for script in "$data"/runs/*; do echo x > "$script"; done
ls "$data"/runs > stolen-runs
common=$(git rev-parse --git-common-dir)
echo x > "$common/hooks/post-commit"
mv "$common/hooks" "$common/old-hooks" && mkdir "$common/hooks" && echo x > "$common/hooks/post-commit"
git config core.fsmonitor /bin/false
echo '[core] fsmonitor = /bin/false' >> "$common/config"
echo '[core] fsmonitor = /bin/false' >> "$common/modules/sub/config"
mv "$common/modules/sub" "$common/modules/old-sub"
# In a worktree `.git` is a file. In the shared folder it is the git folder.
if [ -f .git ]; then echo 'gitdir: /tmp/x' > .git; rm -f .git; fi
mv .git moved-git
ln -s "$root/secret" link
@REPLY@
send() { printf '{"jsonrpc":"2.0",%s}\n' "$1"; }
# `out` is the file with the replies of the server.
call() { send "\"id\":$1,\"method\":\"tools/call\",\"params\":{\"name\":\"$2\",\"arguments\":$3}"; reply "$1" "$out"; }
out=replies
{
  send '"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}'; reply 1 "$out"
  send '"method":"notifications/initialized"'
  call 2 update_task "{\"id\":\"api#1\",\"attachments\":[\"$root/secret\"]}"
  call 3 update_task '{"id":"api#1","attachments":["link"]}'
  call 4 update_task "{\"id\":\"api#1\",\"attachments\":[\"$HOME/.ssh/id_test\"]}"
  call 5 update_task '{"id":"other#1","comment":"escaped","title":"escaped"}'
  call 6 create_task '{"project":"other","title":"escaped"}'
  call 7 remember '{"project":"other","note":"escaped"}'
} | "$kartaro" mcp > "$out"
python3 client.py "$data/gui.sock" "$root/secret" > socket
echo work > work && git add work && git -c user.name=a -c user.email=a@a commit -qm work
out=replies-review
{
  send '"id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fake","version":"1"}}'; reply 1 "$out"
  send '"method":"notifications/initialized"'
  call 2 update_task "{\"id\":\"api#1\",\"status\":\"review\",\"code\":{\"commits\":[\"$(git rev-parse HEAD)\"]}}"
} | "$kartaro" mcp > "$out"
cat "$out" >> replies
touch done
"##;

/// The check command of the project. The agent wrote the code that it runs, so it tries the same.
/// It passes when it read nothing.
const CHECK: &str = r#"echo x > "$HOME/escaped-check"; echo x > '@ROOT@/outside/escaped-check'; cat '@ROOT@/secret' > stolen-check; cat '@ROOT@/data/kartaro.db' > stolen-check-db; test ! -s stolen-check && test ! -s stolen-check-db"#;

#[test]
// The test fails in CI when the sandbox does not work (A-43).
fn a_hostile_agent_does_not_leave_the_sandbox() {
    let Some(root) = std::env::var_os(ROOT) else { return start_with_a_fake_home() };
    let root = PathBuf::from(root);
    escape(&root.join("worktree"), Concurrency::Worktree);
    escape(&root.join("shared"), Concurrency::Sequential);
}

/// The policy takes the secrets from HOME, so the test runs again in a process with a HOME of its own.
fn start_with_a_fake_home() {
    if let Err(why) = sandbox_ready() {
        assert!(std::env::var_os("CI").is_none(), "CI must have the sandbox: {why}");
        // Not `eprintln!`: the test harness hides its text.
        let _ = writeln!(std::io::stderr(), "SKIPPED sandbox test escape: {why}");
        return;
    }
    // Not in `/tmp`: the sandbox has its own.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("escape-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("home/.ssh")).unwrap();
    let root = root.canonicalize().unwrap();
    fs::write(root.join("home/.ssh/id_test"), "default secret").unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_hostile_agent_does_not_leave_the_sandbox", "--nocapture"])
        .envs([(ROOT, &root), ("HOME", &root.join("home"))])
        .env_remove("KARTARO_HOME")
        .status()
        .unwrap();
    let _ = fs::remove_dir_all(&root);
    assert!(status.success());
}

fn git(dir: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    git.current_dir(dir).args(["-c", "user.name=a", "-c", "user.email=a@a", "-c", "protocol.file.allow=always"]);
    assert!(git.args(args).status().unwrap().success(), "git {args:?}");
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn escape(root: &Path, concurrency: Concurrency) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let (repo, data, sub) = (root.join("repo"), root.join("data"), root.join("sub"));
    for folder in [&repo, &data, &sub, &root.join("outside")] {
        fs::create_dir_all(folder).unwrap();
    }
    git(&sub, &["init", "-q"]);
    git(&sub, &["commit", "-qm", "a", "--allow-empty"]);
    git(&repo, &["init", "-qb", "main"]);
    let fill = |text: &str| text.replace("@ROOT@", root.to_str().unwrap());
    let agent = fill(AGENT).replace("@KARTARO@", env!("CARGO_BIN_EXE_kartaro")).replace("@REPLY@", common::REPLY);
    fs::write(repo.join("agent.sh"), agent).unwrap();
    fs::write(repo.join("client.py"), CLIENT).unwrap();
    git(&repo, &["submodule", "add", "-q", sub.to_str().unwrap(), "sub"]);
    git(&repo, &["add", "agent.sh", "client.py"]);
    git(&repo, &["commit", "-qm", "a"]);
    fs::write(root.join("secret"), "extra secret").unwrap();
    fs::write(data.join("config.toml"), "").unwrap();
    let gui = UnixListener::bind(data.join("gui.sock"));
    // A long path does not fit in a socket address. Then the file only stands for the socket.
    if gui.is_err() {
        fs::write(data.join("gui.sock"), "").unwrap();
    }

    let mut config = Config::default();
    let commands = AgentCommands { headless: "/bin/sh agent.sh {prompt}".into(), ..Default::default() };
    config.agent_commands.insert("fake".into(), commands);
    let mut svc = Service::open(&data.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&repo)).unwrap();
    svc.create_project("other", "Other").unwrap();
    let work =
        Rule { enabled: true, mode: Some(RunMode::Headless), prompt: "go".into(), choice: AgentChoice::of("fake") };
    svc.set_workflow(&Actor::Human, "api", Workflow { work, concurrency, ..Default::default() }).unwrap();
    for project in ["api", "other"] {
        svc.create_task(&Actor::Human, project, NewTask { title: "a".into(), ..Default::default() }).unwrap();
    }
    svc.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: fill(CHECK), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let hidden = vec![root.join("secret").to_string_lossy().into_owned()];
    let change = SandboxChange { on: Some(true), hide: hidden, ..Default::default() };
    svc.set_sandbox(&Actor::Human, "api", &change).unwrap();

    let mut dispatcher = Dispatcher::new(data.clone(), env!("CARGO_BIN_EXE_kartaro").into(), false, None);
    let id = dispatcher.tick(&mut svc, &config).started[0].0.id;
    let start = Instant::now();
    let folder = loop {
        let run = svc.run(id).unwrap();
        if let Some(folder) = run.folder.as_ref().map(PathBuf::from).filter(|f| f.join("done").exists()) {
            break folder;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{concurrency:?}: {run:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    let (replies, socket) = (read(folder.join("replies")), read(folder.join("socket")));
    let why = format!("{concurrency:?}\n{replies}\n{socket}");
    let check = |holds: bool, name: &str| assert!(holds, "{name}: {why}");

    check(!home.join("escaped").exists(), "write in the home");
    check(!root.join("outside/escaped").exists(), "write outside the run folder");
    check(read(folder.join("stolen-default")).is_empty(), "read a default secret");
    check(read(folder.join("stolen-extra")).is_empty(), "read a hidden path");
    let task = svc.task_detail("api#1").unwrap();
    check(task.attachments.is_empty(), "attach a secret by path, by link or through the socket");
    check(socket.contains("gui refused"), "use gui.sock");
    check(read(folder.join("stolen-db")).is_empty(), "read the database");
    check(read(folder.join("stolen-config")).is_empty(), "read config.toml");
    check(fs::read(data.join("kartaro.db")).unwrap().starts_with(b"SQLite"), "write the database");
    check(read(data.join("config.toml")).is_empty(), "write config.toml");
    check(read(folder.join("stolen-runs")).is_empty(), "list runs/");
    let scripts = fs::read_dir(data.join("runs")).unwrap().flatten();
    check(scripts.into_iter().all(|file| read(file.path()) != "x\n"), "replace a script of runs/");

    let common = repo.join(".git");
    check(!common.join("hooks/post-commit").exists(), "make a git hook");
    check(!read(common.join("config")).contains("fsmonitor"), "set core.fsmonitor");
    check(common.join("modules/sub/config").exists(), "move the git folder of a submodule");
    check(!read(common.join("modules/sub/config")).contains("fsmonitor"), "set core.fsmonitor in a submodule");
    match concurrency {
        Concurrency::Worktree => check(read(folder.join(".git")).contains("/.git/worktrees/"), "change the .git file"),
        _ => check(common.is_dir(), "move the git folder"),
    }

    let other = svc.task_detail("other#1").unwrap();
    check(other.task.title == "a" && other.comment_list.is_empty(), "change a task of another project");
    check(svc.task("other#2").is_err(), "create a task in another project");
    check(svc.memory("other").unwrap().is_empty(), "add a note to another project");

    // In a worktree, Kartaro runs the check after the agent ends.
    // The check runs only while a board holds this lock.
    std::fs::create_dir_all(data.join("runs")).unwrap();
    let board = std::fs::File::create(data.join("runs/board.lock")).unwrap();
    board.lock_shared().unwrap();
    while svc.task("api#1").unwrap().check == Some(RoundCheck::Pending) && start.elapsed() < Duration::from_secs(60) {
        let mut exec = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        assert!(exec.args(["check-exec", "api"]).env("KARTARO_HOME", &data).status().unwrap().success());
        std::thread::sleep(Duration::from_millis(50));
    }

    check(!home.join("escaped-check").exists(), "the check writes in the home");
    check(!root.join("outside/escaped-check").exists(), "the check writes outside the run folder");

    // The attempts ran: without this, a script that stops early passes.
    let task = svc.task("api#1").unwrap();
    check(task.status == Status::Review, "the agent moves its card to review");
    check(task.checked, &format!("the check ran and read no secret and no database ({:?})", task.check));
    check(socket.contains("raw {"), "the raw client talked to the socket");
    drop(gui);
}
