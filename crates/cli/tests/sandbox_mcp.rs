//! The MCP of an agent in the sandbox (M-41), with real processes. Without a working sandbox, the tests
//! say that they skip.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kartaro_core::config::RunMode;
use kartaro_core::platform::sandbox_ready;
use kartaro_core::sandbox::{Policy, policy_with};
use kartaro_core::session;
use kartaro_core::{Actor, AgentChoice, Answer, MemberDraft, NewTask, Service, SessionOwner, Status, TaskUpdate};
use kartaro_mcp::SOCKET_VAR;
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};

struct Setup {
    root: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for folder in ["home/.ssh", "board", "repo"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let setup = Self { root: root.canonicalize().unwrap() };
        // A repository of its own: the folder is in the one of Kartaro.
        let git = Command::new("git").current_dir(setup.path("repo")).args(["init", "-q"]).status().unwrap();
        assert!(git.success());
        fs::write(setup.path("home/.ssh/id"), "secret").unwrap();
        fs::write(setup.path("repo/shot.txt"), "picture").unwrap();
        std::os::unix::fs::symlink(setup.path("home/.ssh/id"), setup.path("repo/link")).unwrap();
        let mut svc = setup.svc();
        svc.create_project("api", "API").unwrap();
        let repo = setup.path("repo");
        svc.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
        svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
        setup
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn svc(&self) -> Service {
        Service::open(&self.path("board/kartaro.db")).unwrap()
    }

    /// `kartaro mcp` in a real sandbox. The board is not writable there.
    async fn client(&self) -> RunningService<RoleClient, ClientConfig> {
        self.client_of(&[env!("CARGO_BIN_EXE_kartaro"), "mcp"]).await
    }

    /// `mcp` in a real sandbox.
    async fn client_of(&self, mcp: &[&str]) -> RunningService<RoleClient, ClientConfig> {
        let home = self.path("home");
        let var = |name: &str| (name == "HOME").then(|| home.clone());
        let policy = policy_with(var, &self.path("repo"), "claude", &[], &[], &[]).unwrap();
        let file = self.path("policy.json");
        fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
        let bin = env!("CARGO_BIN_EXE_kartaro");
        let mut command = tokio::process::Command::new(bin);
        command.arg("sandbox-exec").arg(file).arg("--").args(mcp);
        command.env("KARTARO_HOME", self.path("board")).stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.kill_on_drop(true).spawn().unwrap();
        let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
        tokio::spawn(async move { child.wait().await });
        let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1"));
        info.serve(io).await.unwrap()
    }

    /// `kartaro mcp-serve` for the process `sandbox`, and the path of its socket.
    fn server(&self, sandbox: u32, talk: Option<i64>, member: Option<i64>) -> (Child, PathBuf) {
        self.server_with(sandbox, talk, member, None)
    }

    /// `server` with `KARTARO_TOOLS`.
    fn server_with(
        &self,
        sandbox: u32,
        talk: Option<i64>,
        member: Option<i64>,
        tools: Option<&str>,
    ) -> (Child, PathBuf) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        command.args(["mcp-serve", "--sandbox", &sandbox.to_string()]);
        if let Some(talk) = talk {
            command.args(["--talk", &talk.to_string()]);
        }
        command
            .current_dir(self.path("repo"))
            .env("KARTARO_HOME", self.path("board"))
            .env_remove("KARTARO_TALK")
            .env_remove("KARTARO_TOOLS");
        match member {
            Some(id) => command.env("KARTARO_MEMBER", id.to_string()),
            None => command.env_remove("KARTARO_MEMBER"),
        };
        if let Some(tools) = tools {
            command.env("KARTARO_TOOLS", tools);
        }
        let mut child = command.stdout(Stdio::piped()).spawn().unwrap();
        let mut socket = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut socket).unwrap();
        (child, socket.trim().into())
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A process that stands for the sandbox of a server.
fn sleeper() -> Child {
    Command::new("sleep").arg("60").spawn().unwrap()
}

/// Waits for the end of a server after the end of its sandbox. A server that stays is an error, not a wait
/// with no limit.
fn ended(server: &mut Child) -> std::process::ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = server.try_wait().unwrap() {
            return status;
        }
        if start.elapsed() > Duration::from_secs(20) {
            server.kill().unwrap();
            server.wait().unwrap();
            panic!("the server did not end with its sandbox");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ready(name: &str) -> bool {
    runs(name, sandbox_ready())
}

/// `false` when this test is in a sandbox of macOS: a server cannot make its folder there.
fn serves(name: &str) -> bool {
    let folder = Path::new("/tmp").join(format!("kartaro-mcp-test-{name}-{}", std::process::id()));
    let made = fs::create_dir(&folder).and_then(|()| fs::remove_dir(&folder));
    runs(name, made.map_err(|e| format!("cannot make {}: {e}", folder.display())))
}

fn runs(name: &str, ready: Result<(), String>) -> bool {
    if let Err(why) = &ready {
        // Not `eprintln!`: the test harness hides its text.
        let _ = writeln!(std::io::stderr(), "SKIPPED sandbox test {name}: {why}");
    }
    ready.is_ok()
}

async fn call(client: &RunningService<RoleClient, ClientConfig>, tool: &'static str, args: Value) -> (bool, String) {
    let params = CallToolRequestParams::new(tool).with_arguments(args.as_object().unwrap().clone());
    let result = client.call_tool(params).await.unwrap();
    let text = result.content.iter().filter_map(|c| c.as_text()).map(|t| t.text.clone()).collect();
    (result.is_error == Some(true), text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_in_the_sandbox_works_on_the_board_through_the_socket() {
    if !ready("mcp") {
        return;
    }
    let setup = Setup::new("work");
    let client = setup.client().await;
    // A CLI can open more than one server.
    let second = setup.client().await;
    let (error, out) = call(&client, "next_task", json!({})).await;
    assert!(!error && out.contains("api#1"), "{out}");
    let (error, out) = call(&second, "get_task", json!({"id": "api#1"})).await;
    assert!(!error && out.contains("Work"), "{out}");

    let db = setup.path("board/kartaro.db");
    let human = std::thread::spawn(move || {
        let mut svc = Service::open(&db).unwrap();
        let start = Instant::now();
        while svc.task("api#1").unwrap().status != Status::AwaitingHuman {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        }
        // The call waits for a time.
        std::thread::sleep(Duration::from_secs(2));
        let answer = Answer { selected: vec![], other: Some("blue".into()) };
        svc.answer("api#1", &[answer]).unwrap();
    });
    let (error, out) =
        call(&client, "ask_human", json!({"id": "api#1", "questions": [{"question": "Which?"}], "timeout_s": 0})).await;
    assert!(!error && out.contains("blue"), "{out}");
    human.join().unwrap();

    // A secret is not readable in the sandbox, also through a link.
    for path in [setup.path("home/.ssh/id"), setup.path("repo/link")] {
        let (error, out) = call(&client, "update_task", json!({"id": "api#1", "attachments": [path]})).await;
        assert!(error && out.contains("cannot read"), "{out}");
    }
    let args = json!({"id": "api#1", "status": "review", "code": {"none": true}, "attachments": ["shot.txt"]});
    let (error, out) = call(&client, "update_task", args).await;
    assert!(!error, "{out}");
    let detail = setup.svc().task_detail("api#1").unwrap();
    assert_eq!(detail.task.status, Status::Review);
    assert_eq!(detail.attachments.len(), 1);
    assert_eq!(fs::read(&detail.attachments[0].file).unwrap(), b"picture");

    // The agent ends.
    second.cancel().await.unwrap();
    client.cancel().await.unwrap();
}

fn initialize() -> Value {
    json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params":
        {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "evil", "version": "1"}}})
}

/// Sends the lines to the socket and returns the reply of each request.
fn talk_to(socket: &Path, hello: &str, requests: &[Value]) -> Vec<Value> {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut replies = BufReader::new(stream.try_clone().unwrap()).lines();
    writeln!(stream, "{hello}\t").unwrap();
    if replies.next().is_none() {
        return Vec::new();
    }
    writeln!(stream, "{}", initialize()).unwrap();
    if replies.next().is_none() {
        return Vec::new();
    }
    writeln!(stream, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
    requests
        .iter()
        .map(|request| {
            writeln!(stream, "{request}").unwrap();
            serde_json::from_str(&replies.next().unwrap().unwrap()).unwrap()
        })
        .collect()
}

#[test]
fn the_server_has_my_memory_only_for_a_member_of_its_project() {
    if !serves("member") {
        return;
    }
    let setup = Setup::new("member");
    let mut svc = setup.svc();
    svc.create_project("web", "Web").unwrap();
    let draft = || MemberDraft { name: "Ana".into(), choice: AgentChoice::of("claude"), ..Default::default() };
    let own = svc.create_member(&Actor::Human, "api", draft()).unwrap();
    let other = svc.create_member(&Actor::Human, "web", draft()).unwrap();
    let add = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "my_memory", "arguments": {"add": "a trap"}}});
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    for (member, has) in [(None, false), (Some(other), false), (Some(own), true)] {
        let mut sandbox = sleeper();
        let (mut server, socket) = setup.server(sandbox.id(), None, member);
        let tools = talk_to(&socket, "board", std::slice::from_ref(&list))[0].to_string();
        assert_eq!(tools.contains("my_memory"), has, "{member:?}");
        if has {
            let reply = talk_to(&socket, "board", std::slice::from_ref(&add))[0].to_string();
            assert!(reply.contains("a trap"), "{reply}");
        }
        sandbox.kill().unwrap();
        sandbox.wait().unwrap();
        ended(&mut server);
    }
    assert_eq!(svc.member_notes(own).unwrap().len(), 1);
    assert!(svc.member_notes(other).unwrap().is_empty());
}

#[test]
fn the_server_opens_no_path_and_ends_with_the_sandbox() {
    if !serves("server") {
        return;
    }
    let setup = Setup::new("server");
    let mut svc = setup.svc();
    let owner = SessionOwner::Task(svc.task("api#1").unwrap().id);
    let repo = setup.path("repo");
    session::prepare(&mut svc, owner, "claude", "claude", RunMode::Kartaro, &repo, false, None).unwrap();
    let session = svc.last_session(owner).unwrap().unwrap().id;
    let mut sandbox = sleeper();
    let (mut server, socket) = setup.server(sandbox.id(), Some(session), None);
    let folder = socket.parent().unwrap().to_path_buf();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&folder).unwrap().permissions()) & 0o777, 0o700);

    let update = |args: Value| json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "update_task", "arguments": args}});
    let path = update(json!({"id": "api#1", "comment": "x", "attachments": [setup.path("home/.ssh/id")]}));
    let bad = update(json!({"id": "api#1", "comment": "x", "files": [{"name": "a", "data": "zz"}]}));
    let replies = talk_to(&socket, "board", &[path, bad]);
    assert!(replies[0].to_string().contains("opens no file path"), "{}", replies[0]);
    assert!(replies[1].to_string().contains("is not valid"), "{}", replies[1]);
    let detail = svc.task_detail("api#1").unwrap();
    assert!(detail.attachments.is_empty() && detail.comment_list.is_empty());

    // The conversation comes from outside: the client only says which tools it needs.
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let tools = talk_to(&socket, "talk", std::slice::from_ref(&list))[0].to_string();
    assert!(!tools.contains("next_task"), "{tools}");
    assert!(talk_to(&socket, "board", std::slice::from_ref(&list))[0].to_string().contains("next_task"));
    assert!(talk_to(&socket, "other", &[list]).is_empty());

    // The relay, as in the sandbox: it reads the file and reports a file that it cannot read.
    let mut relay = Command::new(env!("CARGO_BIN_EXE_kartaro"));
    relay.arg("mcp").current_dir(&repo).env("KARTARO_HOME", setup.path("board")).env(SOCKET_VAR, &socket);
    let mut relay = relay.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = relay.stdin.take().unwrap();
    let mut replies = BufReader::new(relay.stdout.take().unwrap()).lines();
    let mut send = |message: Value| {
        writeln!(input, "{message}").unwrap();
        match message.get("id") {
            Some(_) => replies.next().unwrap().unwrap(),
            None => String::new(),
        }
    };
    send(initialize());
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let out = send(update(json!({"id": "api#1", "attachments": ["no-such-file"]})));
    assert!(out.contains("cannot read"), "{out}");
    let out = send(update(json!({"id": "api#1", "attachments": ["shot.txt"]})));
    assert!(!out.contains("\"isError\":true"), "{out}");
    assert_eq!(svc.task_detail("api#1").unwrap().attachments.len(), 1);
    drop(input);
    assert!(relay.wait().unwrap().success());

    // A client that goes away in the middle of a wait.
    let mut stream = UnixStream::connect(&socket).unwrap();
    let mut replies = BufReader::new(stream.try_clone().unwrap()).lines();
    writeln!(stream, "board\t\n{}", initialize()).unwrap();
    assert_eq!(replies.next().unwrap().unwrap(), "ok");
    replies.next().unwrap().unwrap();
    writeln!(stream, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
    let wait = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "wait_for_tasks", "arguments": {"ids": ["api#1"], "timeout_s": 0}}});
    writeln!(stream, "{wait}").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    stream.shutdown(std::net::Shutdown::Both).unwrap();
    drop((stream, replies));
    sandbox.kill().unwrap();
    sandbox.wait().unwrap();
    assert!(ended(&mut server).success());
    assert!(!folder.exists());
}

/// The profile of the agent comes from its server outside the sandbox; `--tools` of the client wins.
#[test]
fn the_socket_gives_the_tools_of_the_profile() {
    if !serves("profile") {
        return;
    }
    let setup = Setup::new("profile");
    let mut sandbox = sleeper();
    let (mut server, socket) = setup.server_with(sandbox.id(), None, None, Some("review"));
    let tools = |hello: &str| {
        let mut stream = UnixStream::connect(&socket).unwrap();
        let mut replies = BufReader::new(stream.try_clone().unwrap()).lines();
        writeln!(stream, "{hello}\t\n{}", initialize()).unwrap();
        assert_eq!(replies.next().unwrap().unwrap(), "ok");
        replies.next().unwrap().unwrap();
        writeln!(stream, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
        writeln!(stream, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
        let reply = replies.next().unwrap().unwrap();
        stream.shutdown(std::net::Shutdown::Both).unwrap();
        reply
    };
    let review = tools("board");
    assert!(review.contains("\"review_task\"") && !review.contains("\"next_task\""), "{review}");
    let all = tools("board:all");
    assert!(all.contains("\"next_task\""), "{all}");

    // The relay sends `--tools`.
    let mut relay = Command::new(env!("CARGO_BIN_EXE_kartaro"));
    relay.args(["mcp", "--tools", "plan"]).current_dir(setup.path("repo"));
    relay.env("KARTARO_HOME", setup.path("board")).env(SOCKET_VAR, &socket);
    let mut relay = relay.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = relay.stdin.take().unwrap();
    let mut replies = BufReader::new(relay.stdout.take().unwrap()).lines();
    writeln!(input, "{}", initialize()).unwrap();
    replies.next().unwrap().unwrap();
    writeln!(input, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
    writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
    let plan = replies.next().unwrap().unwrap();
    assert!(plan.contains("\"propose_plan\"") && !plan.contains("\"review_task\""), "{plan}");
    drop(input);
    assert!(relay.wait().unwrap().success());
    sandbox.kill().unwrap();
    sandbox.wait().unwrap();
    assert!(ended(&mut server).success());
}

/// Some CLIs, such as Grok through ACP, start their MCP servers with none of our variables.
#[tokio::test]
async fn mcp_finds_its_server_with_no_variable() {
    if !ready("no-variable") {
        return;
    }
    let (setup, other) = (Setup::new("no-variable"), Setup::new("no-variable-other"));
    let title = TaskUpdate { title: Some("Other".into()), ..Default::default() };
    other.svc().update_task(&Actor::Human, "api#1", title).unwrap();
    let home = format!("HOME={}", setup.path("home").display());
    let mcp = ["/usr/bin/env", "-i", &home, "PATH=/usr/bin:/bin", env!("CARGO_BIN_EXE_kartaro"), "mcp"];
    // Two sandboxes at the same time: each one finds its own server.
    let (own, others) = tokio::join!(setup.client_of(&mcp), other.client_of(&mcp));
    for (client, name) in [(&own, "Work"), (&others, "Other")] {
        let (_, reply) = call(client, "get_task", json!({"id": "api#1"})).await;
        assert!(reply.contains(name), "{reply}");
    }
    // Outside a sandbox, no process uses the server of an agent.
    #[cfg(target_os = "macos")]
    assert_eq!(kartaro_core::platform::sandbox_socket(), None);
    assert!(!setup.path("home/.kartaro").exists());
}

#[test]
fn a_sandbox_that_cannot_start_says_why() {
    if !serves("fails") {
        return;
    }
    let setup = Setup::new("fails");
    let run = |dir: PathBuf| {
        // A path with a NUL byte: the system refuses to start the sandbox.
        let policy = Policy { dir, writable: vec!["/a\0".into()], talk: Some(1), ..Policy::default() };
        let file = setup.path("policy.json");
        fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        command.arg("sandbox-exec").arg(file).args(["--", "true"]).env("KARTARO_HOME", setup.path("board"));
        let out = command.output().unwrap();
        assert!(!out.status.success());
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let out = run(setup.path("repo"));
    assert!(out.contains("nul byte"), "{out}");
    let out = run(setup.path("no-such-folder"));
    assert!(out.contains("cannot start the MCP server"), "{out}");
}

#[test]
fn the_relay_ends_with_an_error_when_the_server_stops() {
    if !serves("lost") {
        return;
    }
    let setup = Setup::new("lost");
    let mut sandbox = sleeper();
    let (mut server, socket) = setup.server(sandbox.id(), None, None);
    let mut relay = Command::new(env!("CARGO_BIN_EXE_kartaro"));
    relay.arg("mcp").env("KARTARO_HOME", setup.path("board")).env(SOCKET_VAR, &socket);
    let mut relay = relay.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // It stays open.
    let mut input = relay.stdin.take().unwrap();
    writeln!(input, "{}", initialize()).unwrap();
    BufReader::new(relay.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    server.kill().unwrap();
    server.wait().unwrap();
    let start = Instant::now();
    while relay.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "the relay did not end");
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = relay.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("closed"));
    sandbox.kill().unwrap();
    sandbox.wait().unwrap();
    // A killed server cannot remove its folder.
    fs::remove_dir_all(socket.parent().unwrap()).unwrap();
}

#[test]
fn mcp_with_another_data_folder_does_not_use_the_server() {
    if !serves("other") {
        return;
    }
    let setup = Setup::new("other");
    let mut sandbox = sleeper();
    let (mut server, socket) = setup.server(sandbox.id(), None, None);
    let mut own = Command::new(env!("CARGO_BIN_EXE_kartaro"));
    own.arg("mcp").current_dir(setup.path("repo")).env("KARTARO_HOME", setup.path("own")).env(SOCKET_VAR, &socket);
    let mut own = own.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = own.stdin.take().unwrap();
    writeln!(input, "{}", initialize()).unwrap();
    BufReader::new(own.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    assert!(setup.path("own/kartaro.db").exists());
    drop(input);
    assert!(own.wait().unwrap().success());
    sandbox.kill().unwrap();
    sandbox.wait().unwrap();
    assert!(ended(&mut server).success());
}

#[test]
fn the_server_has_the_project_of_the_policy() {
    if !serves("project") {
        return;
    }
    let setup = Setup::new("project");
    setup.svc().create_project("web", "Web").unwrap();
    let mut sandbox = sleeper();
    // The folder is linked to `api`, but the start of the agent says `web`.
    let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
    command.args(["mcp-serve", "--sandbox", &sandbox.id().to_string(), "--project", "web"]);
    command.current_dir(setup.path("repo")).env("KARTARO_HOME", setup.path("board"));
    let mut server = command.stdout(Stdio::piped()).spawn().unwrap();
    let mut socket = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut socket).unwrap();
    let get = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "get_task", "arguments": {"id": "api#1"}}});
    let reply = talk_to(Path::new(socket.trim()), "board", &[get])[0].to_string();
    assert!(reply.contains("can only use the project web"), "{reply}");
    sandbox.kill().unwrap();
    sandbox.wait().unwrap();
    assert!(ended(&mut server).success());
}
