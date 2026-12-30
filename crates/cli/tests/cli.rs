//! Runs the `kartaro` binary on a temporary data folder (`KARTARO_HOME`).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

mod common;

use common::{CALL, REPLY};
use kartaro_core::config::RunMode;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary data folder. Each test makes its own, so the tests run in parallel.
struct Home {
    dir: PathBuf,
}

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kartaro-cli-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    /// Runs `kartaro` with `args`. `cwd` is the folder of the test by default.
    fn run_in(&self, cwd: Option<&Path>, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_kartaro"))
            .args(args)
            .env("KARTARO_HOME", &self.dir)
            .current_dir(cwd.unwrap_or(Path::new(env!("CARGO_MANIFEST_DIR"))))
            .output()
            .expect("cannot start kartaro")
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(None, args)
    }

    /// Runs `kartaro` in `cwd` and returns stdout. The exit code must be 0.
    fn ok_in(&self, cwd: &Path, args: &[&str]) -> String {
        let out = self.run_in(Some(cwd), args);
        assert!(out.status.success(), "kartaro {args:?} failed: {}", text(&out.stderr));
        text(&out.stdout)
    }

    /// Runs `kartaro` and returns stdout. The exit code must be 0.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "kartaro {args:?} failed: {}", text(&out.stderr));
        text(&out.stdout)
    }

    /// Runs `kartaro` and returns stderr. The exit code must not be 0.
    fn error(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "kartaro {args:?} must fail, but it printed: {}", text(&out.stdout));
        text(&out.stderr)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

#[test]
fn add_list_move_done_comment_and_log() {
    let home = Home::new("tasks");
    home.ok(&["project", "add", "api", "--no-link", "--name", "API"]);

    // `add` prints the task line. The status is `todo` by default. The tags are sorted.
    assert_eq!(
        home.ok(&["add", "Fix login", "-p", "api", "--priority", "P1", "--tags", "ui,api"]),
        "api#1 [todo] P1 Fix login  tags:api,ui"
    );
    assert_eq!(
        home.ok(&["add", "Write the docs", "-p", "api", "--status", "backlog"]),
        "api#2 [backlog] Write the docs"
    );

    // `list` prints the board order: `backlog` before `todo`.
    assert_eq!(
        home.ok(&["list", "-p", "api"]),
        "api#2 [backlog] Write the docs\napi#1 [todo] P1 Fix login  tags:api,ui"
    );

    // `-c` adds a comment in the same change as the move.
    assert_eq!(
        home.ok(&["move", "api#1", "review", "-c", "ready"]),
        "api#1 [review] P1 Fix login  tags:api,ui  comments:1"
    );
    assert_eq!(home.ok(&["done", "api#1"]), "api#1 [done] P1 Fix login  tags:api,ui  comments:1");
    assert_eq!(home.ok(&["comment", "api#2", "a note"]), "api#2 [backlog] Write the docs  comments:1");
    assert_eq!(home.ok(&["log", "api#2", "did a thing"]), "logged api#2");

    // The default query is `is:open`. A task in `done` is not in the list.
    assert_eq!(home.ok(&["list", "-p", "api"]), "api#2 [backlog] Write the docs  comments:1");
    // A query filters the list.
    assert_eq!(home.ok(&["list", "-p", "api", "status:done"]), "api#1 [done] P1 Fix login  tags:api,ui  comments:1");
}

#[test]
fn project_autonomy() {
    let home = Home::new("autonomy");
    home.ok(&["project", "add", "api", "--no-link", "--autonomy", "auto"]);
    home.ok(&["project", "add", "web", "--no-link"]);
    let list = home.ok(&["project", "list"]);
    assert!(list.contains("open:0  autonomy:auto") && !list.contains("autonomy:off"), "{list}");
    assert_eq!(home.ok(&["project", "autonomy", "web", "assisted"]), "ok");
    assert_eq!(home.ok(&["project", "agents-can-finish", "web", "on"]), "ok");
    assert!(home.ok(&["project", "list"]).contains("autonomy:custom"));
}

#[test]
fn project_link_list_rename_archive_and_delete() {
    let home = Home::new("projects");
    assert_eq!(home.ok(&["project", "add", "api", "--no-link"]), "created project api");
    // `link` prints the identity of the remote.
    assert_eq!(home.ok(&["project", "link", "api", "git@github.com:acme/api.git"]), "linked github.com/acme/api");
    // A project with no name has the key as its name.
    assert_eq!(home.ok(&["project", "list"]), "api  \"api\"  open:0  github.com/acme/api");
    home.ok(&["add", "Fix login", "-p", "api"]);
    assert_eq!(home.ok(&["project", "list"]), "api  \"api\"  open:1  github.com/acme/api");

    home.ok(&["project", "rename", "api", "The API"]);
    home.ok(&["project", "agents-can-finish", "api", "on"]);
    assert_eq!(home.ok(&["project", "list"]), "api  \"The API\"  open:1  agents-can-finish  github.com/acme/api");

    // An archived project is not in `list --all`. `export` has its tasks.
    home.ok(&["project", "archive", "api", "on"]);
    assert_eq!(home.ok(&["list", "--all"]), "");
    assert!(home.ok(&["export", "--md"]).contains("api#1"));
    home.ok(&["project", "archive", "api", "off"]);
    assert_eq!(home.ok(&["list", "--all"]), "api#1 [todo] Fix login");

    // The checks of the project (P-c160). Many commands, then one command. An empty command removes them.
    home.ok(&["project", "check", "api", "make fmt", "make test", "--timeout", "60"]);
    assert!(home.ok(&["project", "list"]).contains("  check:\"make fmt\" (60 s) \"make test\" (60 s)  "));
    assert!(!home.ok(&["project", "list"]).contains("check-mode:"));
    home.ok(&["project", "check", "api", "make fmt", "make test", "--timeout", "60", "--mode", "parallel"]);
    assert!(home.ok(&["project", "list"]).contains("  check-mode:parallel  "));
    // With no --mode, the project keeps its mode.
    home.ok(&["project", "check", "api", "make check", "--timeout", "60"]);
    let list = home.ok(&["project", "list"]);
    assert!(list.contains("  check:\"make check\" (60 s)  check-mode:parallel  "), "{list}");
    home.ok(&["project", "check", "api", "make check", "--timeout", "60", "--mode", "sequential"]);
    assert!(home.ok(&["project", "list"]).contains("  check:\"make check\" (60 s)  "));
    assert!(home.error(&["project", "check", "api", "x", "--mode", "fast"]).contains("unknown check mode"));
    assert!(home.error(&["project", "check", "api", "x", "--timeout", "0"]).contains("1 to 3600"));
    // The option after a failure (P-c166). With no --on-failure, the project keeps its value.
    home.ok(&["project", "check", "api", "make check", "--timeout", "60", "--on-failure", "run-all"]);
    let list = home.ok(&["project", "list"]);
    assert!(list.contains("  on-failure:run-all  "), "{list}");
    home.ok(&["project", "check", "api", "make check", "--timeout", "60", "--mode", "sequential"]);
    let list = home.ok(&["project", "list"]);
    assert!(list.contains("  on-failure:run-all  "), "{list}");
    assert!(!list.contains("check-mode:"), "{list}");
    home.ok(&["project", "check", "api", "make check", "--timeout", "60", "--on-failure", "stop"]);
    let list = home.ok(&["project", "list"]);
    assert!(!list.contains("on-failure:"), "{list}");
    assert!(
        home.error(&["project", "check", "api", "x", "--on-failure", "fast"])
            .contains("unknown check on-failure option")
    );
    home.ok(&["project", "check", "api", ""]);
    assert!(!home.ok(&["project", "list"]).contains("check:"));
    // The setup of the worktrees (P-64).
    home.ok(&["project", "setup", "api", "npm ci", "--timeout", "90"]);
    assert!(home.ok(&["project", "list"]).contains("  setup:\"npm ci\" (90 s)  "));
    assert!(home.error(&["project", "setup", "api", "x", "--timeout", "0"]).contains("1 to 3600"));
    home.ok(&["project", "setup", "api", ""]);
    assert!(!home.ok(&["project", "list"]).contains("check:"));

    // A subtask (P-30).
    assert_eq!(home.ok(&["add", "Part", "-p", "api", "--parent", "api#1"]), "api#2 [todo] Part  parent:api#1");

    // A project with tasks needs `--force`.
    assert!(home.error(&["project", "delete", "api"]).contains("delete the tasks first"));
    home.ok(&["project", "delete", "api", "--force"]);
    assert_eq!(home.ok(&["project", "list"]), "");
}

// The paths are of Unix. Windows has no sandbox.
#[cfg(unix)]
#[test]
fn project_sandbox_shows_and_changes_the_choice() {
    let home = Home::new("sandbox");
    home.ok(&["project", "add", "api", "--no-link"]);
    let shown = home.ok(&["project", "sandbox", "api"]);
    assert!(shown.starts_with("sandbox: off\nwrite: -\nhide: -\nblock: -\nhidden secrets: ~/.ssh"), "{shown}");
    assert!(shown.contains("applies to the next start"));
    let options = ["--write", "/srv/data", "--hide", "/srv/key", "--unhide", "~/.ssh", "--block", "docker"];
    let shown = home.ok(&[&["project", "sandbox", "api", "on"][..], &options].concat());
    assert!(shown.starts_with("sandbox: on\nwrite: /srv/data\nhide: /srv/key\nblock: docker\n"), "{shown}");
    assert!(shown.contains("allowed secrets: ~/.ssh\n"), "{shown}");
    let shown = home.ok(&["project", "sandbox", "api", "off", "--no-write", "/srv/data", "--unblock", "docker"]);
    assert!(shown.starts_with("sandbox: off\nwrite: -\nhide: /srv/key\nblock: -\n"), "{shown}");
    assert!(home.error(&["project", "sandbox", "api", "--write", "/"]).contains("cannot let the agents write"));
    // `agy` keeps the session D-Bus (A-42).
    std::fs::write(home.dir.join("config.toml"), "default_agent = \"agy\"\n").unwrap();
    assert!(!home.ok(&["project", "sandbox", "api"]).contains("Warning"));
    let shown = home.ok(&["project", "sandbox", "api", "on"]);
    assert!(shown.contains("Warning: this project uses agy"), "{shown}");
}

#[test]
fn export_prints_json_and_markdown() {
    let home = Home::new("export");
    home.ok(&["project", "add", "api", "--no-link"]);
    home.ok(&["add", "Fix login", "-p", "api", "--priority", "P0", "--tags", "ui"]);
    home.ok(&["add", "Write the docs", "-p", "api", "--status", "done"]);

    let json: serde_json::Value = serde_json::from_str(&home.ok(&["export", "--json"])).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 1);
    assert_eq!(json[0]["project"]["key"], "api");
    let tasks = json[0]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    // The `id` of a task in JSON is its reference.
    let t1 = tasks.iter().find(|t| t["id"] == "api#1").unwrap();
    assert_eq!(t1["status"], "todo");
    assert_eq!(t1["priority"], 0);
    assert_eq!(t1["tags"], serde_json::json!(["ui"]));

    let md = home.ok(&["export", "--md"]);
    assert!(md.starts_with("# api (api)\n"), "{md}");
    assert!(md.contains("- [ ] **api#1** Fix login `ui`"), "{md}");
    assert!(md.contains("- [x] **api#2** Write the docs"), "{md}");

    // `--json` and `--md` are exclusive.
    assert!(home.error(&["export", "--json", "--md"]).contains("cannot be used with"));
}

#[test]
fn the_linked_repo_gives_the_default_project() {
    let home = Home::new("repo");
    let repo = home.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).current_dir(&repo).output().unwrap();
        assert!(out.status.success(), "git {args:?} failed: {}", text(&out.stderr));
    };
    git(&["init", "-q"]);
    git(&["remote", "add", "origin", "https://github.com/acme/api.git"]);

    // `project add` links the current repo. The main remote is its identity.
    assert_eq!(home.ok_in(&repo, &["project", "add", "api"]), "created project api\nlinked github.com/acme/api");
    // `add`, `list` and `done` with no `-p` use the project of the current repo.
    assert_eq!(home.ok_in(&repo, &["add", "Fix login"]), "api#1 [todo] Fix login");
    assert_eq!(home.ok_in(&repo, &["list"]), "api#1 [todo] Fix login");
    assert_eq!(home.ok_in(&repo, &["done", "api#1"]), "api#1 [done] Fix login");
    assert_eq!(home.ok_in(&repo, &["list"]), "");
}

#[test]
fn code_sends_a_round_from_the_current_repo() {
    let home = Home::new("code");
    let repo = home.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).current_dir(&repo).output().unwrap();
        assert!(out.status.success(), "git {args:?} failed: {}", text(&out.stderr));
        text(&out.stdout).trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "Tester"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "First"]);
    git(&["checkout", "-q", "-b", "feat"]);
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize(20, 0);
    std::fs::write(repo.join("b.png"), &png).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "Second"]);

    home.ok(&["project", "add", "api", "--no-link"]);
    home.ok(&["add", "Fix login", "-p", "api"]);
    let sha = git(&["rev-parse", "HEAD"]);
    assert_eq!(home.ok_in(&repo, &["code", "api#1", "--commits", &sha]), "api#1 [todo] Fix login");
    assert_eq!(home.ok_in(&repo, &["code", "api#1", "--branch", "feat", "--base", "main"]), "api#1 [todo] Fix login");
    // Each send writes a copy of the image of the commit to the `files/` directory (M-22).
    let files: Vec<String> = std::fs::read_dir(home.dir.join("files"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.iter().filter(|f| f.ends_with(".png")).count(), 2, "{files:?}");
    // A branch needs a base.
    assert!(home.error(&["code", "api#1", "--branch", "feat"]).contains("needs base"));
    // A list of commits has no base.
    assert!(home.error(&["code", "api#1", "--commits", &sha, "--base", "main"]).contains("--base"));
    // The repository of the current folder must have the commits.
    let err = home.run_in(Some(&home.dir), &["code", "api#1", "--commits", &sha]);
    assert!(text(&err.stderr).contains("not a git repository"), "{}", text(&err.stderr));
    // The branch of the card needs no base. Another base gives a notice (P-155).
    home.ok_in(&repo, &["project", "add", "web"]);
    home.ok(&["add", "Fix logout", "-p", "web"]);
    git(&["checkout", "-q", "-b", "kartaro/web-1"]);
    git(&["commit", "-q", "--allow-empty", "-m", "Third"]);
    git(&["checkout", "-q", "feat"]);
    assert_eq!(home.ok_in(&repo, &["code", "web#1", "--branch", "kartaro/web-1"]), "web#1 [todo] Fix logout");
    let out = home.ok_in(&repo, &["code", "web#1", "--branch", "kartaro/web-1", "--base", "main"]);
    assert!(out.contains("base: feat (not main)"), "{out}");
}

#[test]
fn an_error_gives_the_message_on_stderr_and_the_exit_code_1() {
    let home = Home::new("errors");
    home.ok(&["project", "add", "api", "--no-link"]);
    let error = |args: &[&str]| {
        let out = home.run(args);
        assert_eq!(out.status.code(), Some(1), "kartaro {args:?}: {}", text(&out.stderr));
        text(&out.stderr)
    };

    // The folder of the test is not linked to the project of the temporary folder.
    assert!(error(&["add", "Fix login"]).contains("no project is linked to"));
    assert!(error(&["list", "-p", "nope"]).contains("no project 'nope'"));
    assert!(error(&["move", "api#9", "doing"]).contains("no task api#9"));
    assert!(error(&["move", "api#9", "nope"]).contains("unknown status 'nope'"));
    assert!(error(&["add", "Fix login", "-p", "api", "--priority", "P9"]).contains("P9"));
    assert!(error(&["watch", "-p", "nope"]).contains("no project 'nope'"));
    // An option of the board before a command is an error: the command does not use it.
    assert!(home.error(&["--project", "api", "add", "Fix login"]).contains("--project"));
    // The script of a run can end after the deletion of its conversation. This is not an error.
    assert_eq!(home.ok(&["session-end", "99"]), "");
}

impl Home {
    /// Runs `kartaro` with `input` on stdin and returns stdout. The exit code must be 0.
    fn ok_with_stdin(&self, args: &[&str], input: &str) -> String {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = Command::new(env!("CARGO_BIN_EXE_kartaro"))
            .args(args)
            .env("KARTARO_HOME", &self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("cannot start kartaro");
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "kartaro {args:?} failed: {}", text(&out.stderr));
        text(&out.stdout)
    }
}

#[test]
fn comment_and_log_read_stdin_with_a_dash() {
    let home = Home::new("stdin");
    home.ok(&["project", "add", "api", "--no-link", "--name", "API"]);
    home.ok(&["add", "Fix login", "-p", "api"]);
    assert_eq!(
        home.ok_with_stdin(&["comment", "api#1", "-"], "line one\nline two\n"),
        "api#1 [todo] Fix login  comments:1"
    );
    assert_eq!(home.ok_with_stdin(&["log", "api#1", "-"], "ran the tests"), "logged api#1");
}

#[test]
fn list_all_and_the_project_named_all() {
    let home = Home::new("list-all");
    home.ok(&["project", "add", "api", "--no-link", "--name", "API"]);
    home.ok(&["project", "add", "web", "--no-link", "--name", "Web"]);
    home.ok(&["add", "Fix login", "-p", "api"]);
    home.ok(&["add", "Fix page", "-p", "web"]);
    // `-p all` lists all projects when no project has the key `all`.
    assert_eq!(home.ok(&["list", "-p", "all"]).lines().count(), 2);
    assert_eq!(home.ok(&["list", "--all"]).lines().count(), 2);
    // A project with the key `all` wins.
    home.ok(&["project", "add", "all", "--no-link", "--name", "All"]);
    assert_eq!(home.ok(&["list", "-p", "all"]), "");
}

#[test]
fn dev_seed_and_mcp_stop_when_stdin_closes() {
    let home = Home::new("seed-mcp");
    assert!(home.ok(&["dev", "seed", "3"]).starts_with("created 3 tasks"));
    assert_eq!(
        home.ok(&["list", "-p", "seed", "status:todo"]),
        "seed#2 [todo] P1 Seed task 1: improve the thing number 7  tags:ui"
    );
    // `kartaro mcp` ends when the client closes stdin.
    let out = home.run(&["mcp"]);
    assert!(out.status.code().is_some(), "kartaro mcp must end");
}

#[test]
fn restore_lists_the_backups_and_puts_one_back() {
    let home = Home::new("restore");
    assert!(String::from_utf8_lossy(&home.run(&["restore"]).stdout).starts_with("no backups in "));
    assert!(home.run(&["project", "add", "api", "--no-link"]).status.success());
    assert!(home.run(&["add", "First", "-p", "api"]).status.success());
    // `kartaro mcp` makes the daily copy. It ends when stdin closes, so stdin stays open here.
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .arg("mcp")
        .env("KARTARO_HOME", &home.dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut name = String::new();
    for _ in 0..100 {
        name = String::from_utf8_lossy(&home.run(&["restore"]).stdout).trim().to_string();
        if name.starts_with("kartaro-") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    mcp.kill().unwrap();
    mcp.wait().unwrap();
    assert!(name.starts_with("kartaro-"), "{name}");

    assert!(home.run(&["add", "Second", "-p", "api"]).status.success());
    let out = home.run(&["restore", &name]);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(text.contains(&format!("restored {name}")) && text.contains("before-restore-"), "{text}");
    let list = String::from_utf8_lossy(&home.run(&["list", "-p", "api"]).stdout).to_string();
    assert!(list.contains("First") && !list.contains("Second"), "{list}");

    // A damaged database does not stop the restore.
    for file in ["kartaro.db-wal", "kartaro.db-shm"] {
        let _ = std::fs::remove_file(home.dir.join(file));
    }
    std::fs::write(home.dir.join("kartaro.db"), "x".repeat(8192)).unwrap();
    let text = String::from_utf8_lossy(&home.run(&["restore", &name]).stdout).to_string();
    assert!(text.contains("was damaged"), "{text}");
    assert!(!home.run(&["restore", "no-such-backup"]).status.success());
}

/// The headless agent of the workflow test. It talks to `kartaro mcp` as a real agent does.
const FAKE_AGENT: &str = r#"case "$1" in
  Hang*) cat /proc/$$/winpid > "$KARTARO_HOME/pid" 2> /dev/null || echo $$ > "$KARTARO_HOME/pid"; sleep 60 ;;
  Review*)
    if [ -f "$KARTARO_HOME/reviewed" ]; then verdict=approve; else verdict=changes; touch "$KARTARO_HOME/reviewed"; fi
    call review_task "{\"id\":\"api#1\",\"verdict\":\"$verdict\",\"comment\":\"see a.rs:1\"}" ;;
  *)
    call update_task '{"id":"api#1","status":"doing"}'
    call update_task '{"id":"api#1","status":"review","code":{"none":true}}' ;;
esac
"#;

#[test]
fn work_runs_the_author_and_the_reviewer() {
    use kartaro_core::{Actor, AgentChoice, Rule, RunState, Service, Status, Workflow};
    use std::time::{Duration, Instant};

    let home = Home::new("work");
    let agent = home.dir.join("fake.sh");
    std::fs::write(&agent, format!("#!/bin/sh\n{REPLY}{CALL}{FAKE_AGENT}")).unwrap();
    kartaro_core::platform::make_executable(&agent).unwrap();
    std::fs::write(
        home.dir.join("config.toml"),
        format!(
            "[agent_commands.fake]\nheadless = \"{} {{prompt}}\"\n",
            agent.display().to_string().replace('\\', "/")
        ),
    )
    .unwrap();
    let repo = home.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    home.ok_in(&repo, &["project", "add", "api"]);

    let mut svc = Service::open(&home.dir.join("kartaro.db")).unwrap();
    let rule =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("fake"), ..Default::default() };
    let mut wf = Workflow { work: rule.clone(), changes: rule.clone(), review: rule, ..Default::default() };
    wf.review_rounds = 1;
    svc.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    home.ok(&["add", "First", "-p", "api"]);

    let mut work = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(["work", "-p", "api"])
        .env("KARTARO_HOME", &home.dir)
        .env("KARTARO_BIN", env!("CARGO_BIN_EXE_kartaro"))
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !done() && start.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(100));
        }
        done().then_some(()).ok_or(what.to_string())
    };
    let runs = |r: &str| svc.task_detail(r).unwrap().runs;
    // Work, review (changes), changes, review (approve).
    let first = wait("the four runs", &|| {
        let runs = runs("api#1");
        runs.len() == 4 && runs.iter().all(|r| r.state == RunState::Done)
    });

    // The command ends at its next line, because nothing reads its output. The agent continues.
    let mut lines = work.stdout.take().unwrap();
    let mut line = [0; 17];
    std::io::Read::read_exact(&mut lines, &mut line).unwrap();
    assert_eq!(&line, b"waiting for cards");
    drop(lines);

    // An agent that dies gives a failed run.
    wf.work.prompt = "Hang".into();
    Service::open(&home.dir.join("kartaro.db")).unwrap().set_workflow(&Actor::Human, "api", wf).unwrap();
    home.ok(&["add", "Second", "-p", "api"]);
    let pid = home.dir.join("pid");
    let started = wait("the second agent", &|| std::fs::read_to_string(&pid).is_ok_and(|p| p.ends_with('\n')));
    if let Ok(pid) = std::fs::read_to_string(&pid) {
        let kill = if cfg!(windows) { ["taskkill", "/F", "/PID"].as_slice() } else { &["kill", "-KILL"] };
        let _ = Command::new(kill[0]).args(&kill[1..]).arg(pid.trim()).status();
    }
    let failed = wait("the failed run", &|| runs("api#2").first().is_some_and(|r| r.state == RunState::Failed));
    let _ = work.kill();
    let _ = work.wait();
    let log = |id: i64| std::fs::read_to_string(home.dir.join(format!("runs/run-{id}.log"))).unwrap_or_default();
    assert_eq!(first, Ok(()), "{:?}\n{}", runs("api#1"), log(1));
    assert_eq!((started, failed), (Ok(()), Ok(())), "{:?}", runs("api#2"));
    let task = svc.task_detail("api#1").unwrap();
    assert_eq!(task.task.status, Status::Review);
    assert_eq!(task.comment_list.len(), 2);
    let error = home.error(&["run-exec", "1"]);
    assert!(error.contains("does not wait for a start"), "{error}");
    // The approved card shows the quality of its author (P-66). An empty merge queue ends at once (P-67).
    home.ok(&["move", "api#1", "done"]);
    let costs = home.ok(&["costs", "-p", "api"]);
    assert!(costs.contains("\nquality\n  ") && costs.contains(" of 1 approved the first time"), "{costs}");
    home.ok(&["merge-exec", "api"]);
}

/// The author of the check test. Its first code fails the check, and its second code passes.
const CHECKED_AGENT: &str = r#"case "$1" in
  Review*) call review_task '{"id":"api#1","verdict":"approve","comment":"ok"}' ;;
  *)
    if [ -f first ]; then name=fixed; else name=first; fi
    echo x > $name && git add $name && git -c user.name=a -c user.email=a@a commit -qm $name
    call update_task '{"id":"api#1","status":"doing"}'
    call update_task '{"id":"api#1","status":"review","code":{"branch":"kartaro/api-1","base":"main"}}' ;;
esac
"#;

/// The check runs after the move to review and before the reviewer (P-d20261229-2).
#[test]
fn work_checks_the_code_before_the_reviewer() {
    use kartaro_core::{Actor, AgentChoice, Concurrency, Rule, RuleKind, RunState, Service, Status, Workflow};
    use std::time::{Duration, Instant};

    let home = Home::new("work-check");
    let agent = home.dir.join("fake.sh");
    std::fs::write(&agent, format!("#!/bin/sh\n{REPLY}{CALL}{CHECKED_AGENT}")).unwrap();
    kartaro_core::platform::make_executable(&agent).unwrap();
    let agent = agent.display().to_string().replace('\\', "/");
    let config = format!("[agent_commands.fake]\nheadless = \"{agent} {{prompt}}\"\n");
    std::fs::write(home.dir.join("config.toml"), config).unwrap();
    let repo = home.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-qb", "main"][..],
        &["-c", "user.name=a", "-c", "user.email=a@a", "commit", "-qm", "a", "--allow-empty"],
    ] {
        assert!(Command::new("git").current_dir(&repo).args(args).status().unwrap().success());
    }
    home.ok_in(&repo, &["project", "add", "api"]);
    let mut svc = Service::open(&home.dir.join("kartaro.db")).unwrap();
    let rule =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("fake"), ..Default::default() };
    let wf = Workflow {
        work: rule.clone(),
        changes: rule.clone(),
        review: rule,
        review_rounds: 1,
        concurrency: Concurrency::Worktree,
        ..Default::default()
    };
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    svc.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("test -f fixed").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    home.ok(&["add", "First", "-p", "api"]);

    let mut work = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(["work", "-p", "api"])
        .env("KARTARO_HOME", &home.dir)
        .env("KARTARO_BIN", env!("CARGO_BIN_EXE_kartaro"))
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let detail = loop {
        let detail = svc.task_detail("api#1").unwrap();
        let reviewed = detail.runs.iter().any(|r| r.rule == RuleKind::Review && r.state == RunState::Done);
        if reviewed || start.elapsed() > Duration::from_secs(50) {
            break detail;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = work.kill();
    let _ = work.wait();
    let mut runs: Vec<_> = detail.runs.iter().map(|r| (r.id, r.rule)).collect();
    runs.sort_by_key(|r| r.0);
    let log = std::fs::read_to_string(home.dir.join(format!("runs/run-{}.log", runs[0].0))).unwrap_or_default();
    let rules: Vec<_> = runs.into_iter().map(|r| r.1).collect();
    assert_eq!(rules, [RuleKind::Work, RuleKind::Changes, RuleKind::Review], "{:?}\n{log}", detail.logs);
    assert!(log.contains("check pending; Kartaro runs it now"), "{log}");
    assert!(detail.task.status == Status::Review && detail.task.checked, "{:?}", detail.task);
    assert!(detail.comment_list[0].body.contains("fails the check of the project"), "{:?}", detail.comment_list);
}

#[test]
fn work_runs_the_agent_of_a_schedule() {
    use kartaro_core::schedule::local_zone;
    use kartaro_core::{Actor, AgentChoice, ScheduleAction, ScheduleDraft, ScheduleState, Service, Timing};
    use std::time::{Duration, Instant};

    let home = Home::new("schedule");
    let config = "[agent_commands.fake]\nheadless = \"echo did {prompt}\"\n";
    std::fs::write(home.dir.join("config.toml"), config).unwrap();
    let repo = home.dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    home.ok_in(&repo, &["project", "add", "api"]);
    let mut svc = Service::open(&home.dir.join("kartaro.db")).unwrap();
    let draft = ScheduleDraft {
        name: "Logs".into(),
        action: ScheduleAction::Agent { choice: AgentChoice::of("fake"), prompt: "the logs".into(), mode: None },
        timing: Timing::Every { hours: 1, start: 0 },
        catch_up: true,
        overlap: false,
    };
    let id = svc.save_schedule(&Actor::Human, "api", None, draft, &local_zone()).unwrap().id;
    svc.run_schedule_now(&Actor::Human, id).unwrap();

    let mut work = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(["work", "-p", "api"])
        .env("KARTARO_HOME", &home.dir)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while svc.schedule_runs(id).unwrap()[0].state.active() && start.elapsed() < Duration::from_secs(40) {
        std::thread::sleep(Duration::from_millis(50));
    }
    work.kill().unwrap();
    work.wait().unwrap();
    let run = svc.schedule_runs(id).unwrap().remove(0);
    assert_eq!((run.state, run.reason.as_str()), (ScheduleState::Done, ""));
    let log = std::fs::read_to_string(home.dir.join(format!("runs/schedule-{}.log", run.id))).unwrap();
    assert_eq!(log, "did the logs\n");
    let costs = home.ok(&["costs", "-p", "api", "--days", "7"]);
    assert!(costs.starts_with("total  "), "{costs}");
    assert!(costs.contains("\nsource\n  Schedules  ") && costs.contains("\nagents\n  fake  "), "{costs}");
    home.ok_in(&home.dir, &["project", "add", "web"]);
    assert_eq!(home.ok(&["costs", "-p", "web"]).trim(), "no agent ran");
    // A run starts one time.
    assert!(!home.error(&["schedule-exec", &run.id.to_string()]).is_empty());
}

#[test]
fn doctor_changes_no_file_and_fails_on_an_error() {
    let home = Home::new("doctor");
    // A new home has no error.
    assert!(home.ok(&["doctor"]).contains("0 errors"));
    std::fs::write(home.dir.join("config.toml"), "not toml").unwrap();
    let out = home.run(&["doctor"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stdout).contains("error config.toml:"), "{}", text(&out.stdout));
    assert_eq!(std::fs::read_dir(&home.dir).unwrap().count(), 1);
}

#[test]
fn the_log_has_the_commands_and_the_errors() {
    let home = Home::new("journal");
    home.ok_in(&home.dir, &["project", "add", "api"]);
    home.ok(&["add", "Secret", "-p", "api"]);
    home.error(&["move", "api#9", "done"]);
    let log = home.dir.join("logs/kartaro.log");
    let lines = std::fs::read_to_string(&log).unwrap();
    for part in ["\tinfo\tcli\t", "\tstart\t\tadd\n", "\ttask.created\tapi#1\t", "\terror\tcli\t", "\texit\t\t"] {
        assert!(lines.contains(part), "{part:?} is not in {lines}");
    }
    assert!(!lines.contains("Secret"), "{lines}");
    // The level of `config.toml` limits the lines.
    std::fs::write(home.dir.join("config.toml"), "log_level = \"error\"\n[gui]\n").unwrap();
    home.ok(&["list", "-p", "api"]);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), lines);
}

/// `work` and `watch` run until their output closes. The errors of the config and of one project do not stop `work`.
#[test]
fn work_and_watch_continue_after_an_error() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let home = Home::new("continue");
    for key in ["api", "bad"] {
        let repo = home.dir.join(key);
        std::fs::create_dir_all(&repo).unwrap();
        home.ok_in(&repo, &["project", "add", key]);
    }
    let conn = kartaro_core::db::open(&home.dir.join("kartaro.db")).unwrap();
    conn.execute("UPDATE projects SET workflow = 'bad' WHERE key = 'bad'", []).unwrap();
    let rule = kartaro_core::Rule {
        enabled: true,
        mode: Some(RunMode::Headless),
        // Never the default agent: it can be a real CLI on this computer.
        choice: kartaro_core::AgentChoice::of("fake"),
        ..Default::default()
    };
    let wf = kartaro_core::Workflow { work: rule, ..Default::default() };
    let mut svc = kartaro_core::Service::open(&home.dir.join("kartaro.db")).unwrap();
    svc.set_workflow(&kartaro_core::Actor::Human, "api", wf).unwrap();
    std::fs::write(home.dir.join("config.toml"), "not toml").unwrap();

    let start = |command: &str| {
        Command::new(env!("CARGO_BIN_EXE_kartaro"))
            .arg(command)
            .env("KARTARO_HOME", &home.dir)
            .env("KARTARO_BIN", env!("CARGO_BIN_EXE_kartaro"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let (mut work, mut watch) = (start("work"), start("watch"));
    let mut errors = BufReader::new(work.stderr.take().unwrap()).lines().map(Result::unwrap);
    assert!(errors.any(|l| l.contains("config.toml")));
    let config = "[agent_commands.fake]\nheadless = \"true {prompt}\"\n";
    std::fs::write(home.dir.join("config.toml"), config).unwrap();
    // The output has no reader now, so each command ends at its next line.
    drop((work.stdout.take(), watch.stdout.take()));
    let limit = Instant::now() + Duration::from_secs(40);
    let mut ended = (None, None);
    while (ended.0.is_none() || ended.1.is_none()) && Instant::now() < limit {
        home.ok(&["add", "Card", "-p", "api"]);
        std::thread::sleep(Duration::from_millis(300));
        ended = (work.try_wait().unwrap(), watch.try_wait().unwrap());
    }
    let _ = (work.kill(), watch.kill());
    assert!(ended.0.is_some_and(|s| s.success()) && ended.1.is_some_and(|s| s.success()), "{ended:?}");
    // The agents end before the test deletes the folder.
    while !svc.active_runs().unwrap().is_empty() && Instant::now() < limit {
        svc.settle_runs(|_| false).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(errors.any(|l| l.contains("project bad: the saved workflow is not valid")));
}

#[test]
fn a_failed_backup_is_in_the_log() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let home = Home::new("backup-error");
    // A file in the place of the folder.
    std::fs::write(home.dir.join("backups"), "").unwrap();
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .arg("mcp")
        .env("KARTARO_HOME", &home.dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut errors = BufReader::new(mcp.stderr.take().unwrap()).lines().map(Result::unwrap);
    assert!(errors.any(|l| l.contains("the daily backup failed")));
    drop(mcp.stdin.take());
    mcp.wait().unwrap();
    let log = std::fs::read_to_string(home.dir.join("logs/kartaro.log")).unwrap();
    assert!(log.contains("\terror\tmcp\t") && log.contains("\tbackup.daily\t"), "{log}");
}

#[test]
fn open_sends_the_card_to_the_board() {
    use std::io::{BufRead, BufReader, Write};

    let home = Home::new("open");
    let listener = kartaro_core::platform::ipc::bind(&home.dir.join("gui.sock")).unwrap();
    let board = std::thread::spawn(move || {
        let mut stream = listener.incoming().next().unwrap().unwrap();
        let mut line = String::new();
        BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
        writeln!(stream, "ok").unwrap();
        line
    });
    home.ok(&["open", "api#1"]);
    assert_eq!(board.join().unwrap(), "open api#1\n");
}

#[test]
fn an_empty_kartaro_home_gives_the_folder_in_the_user_home() {
    let home = Home::new("user-home");
    let out = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(["project", "add", "api", "--no-link"])
        .env("KARTARO_HOME", "")
        .env("HOME", &home.dir)
        .env("USERPROFILE", &home.dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(home.dir.join(".kartaro/kartaro.db").exists());
}

#[test]
fn open_gives_an_error_when_the_board_does_not_start() {
    let home = Home::new("open-no-gui");
    // Kartaro starts the AppImage as the board. Here it is `git`, which ends immediately and opens no window.
    let exe = kartaro_core::platform::real_path(Path::new(env!("CARGO_BIN_EXE_kartaro"))).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .args(["open", "api#1"])
        .env("KARTARO_HOME", &home.dir)
        .env("APPDIR", exe.parent().unwrap())
        .env("APPIMAGE", "git")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(text(&out.stderr).contains("cannot reach the kartaro gui"), "{}", text(&out.stderr));
}

#[test]
fn project_link_uses_the_current_folder() {
    let home = Home::new("link");
    let folder = home.dir.join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    home.ok_in(&home.dir, &["project", "add", "api"]);
    home.ok_in(&folder, &["project", "link", "api"]);
    home.ok_in(&folder, &["add", "Card"]);
    assert!(home.ok_in(&folder, &["list"]).contains("api#1"));
}

#[test]
#[cfg(unix)]
fn the_git_server_and_its_issues() {
    let home = Home::new("forge");
    home.ok(&["project", "add", "api", "--no-link"]);
    assert_eq!(home.ok(&["project", "forge", "api"]), "kind not set  host:not set  path:not set");
    assert!(home.error(&["issues", "list", "-p", "api"]).contains("select GitHub or GitLab"));
    assert!(home.error(&["project", "forge", "api", "--kind", "svn"]).contains("use github or gitlab"));

    let program = home.dir.join("glab");
    let script = r#"#!/bin/sh
case "$4" in
  user) echo '{"username":"ana"}';;
  projects/g%2Fp) echo '{"path_with_namespace":"g/p","default_branch":"main","permissions":{"project_access":{"access_level":20}}}';;
  */issues/7) echo '{"iid":7,"title":"Fix login","web_url":"https://x/7","labels":["bug"]}';;
  */issues/8) printf '{"iid":8,"title":"Long","web_url":"https://x/8","description":"%070000d"}' 0;;
  */issues\?*) printf '['; i=1; while [ $i -lt 50 ]; do printf '{"iid":%d,"title":"T"},' $i; i=$((i+1)); done; echo '{"iid":50,"title":"T","labels":["bug"]}]';;
esac
"#;
    std::fs::write(&program, script).unwrap();
    kartaro_core::platform::make_executable(&program).unwrap();
    let path = format!("{}:{}", home.dir.display(), std::env::var("PATH").unwrap());
    let run = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        // A login shell that fails gives no PATH, so the false `glab` of this PATH is the first.
        command.env("SHELL", "/usr/bin/false");
        let out = command.args(args).env("KARTARO_HOME", &home.dir).env("PATH", &path).output().unwrap();
        assert!(out.status.success(), "kartaro {args:?} failed: {}", text(&out.stderr));
        text(&out.stdout)
    };
    let set = ["project", "forge", "api", "--kind", "gitlab", "--host", "git.acme.com:8443", "--path", "g/p"];
    assert_eq!(run(&set), "GitLab  host:git.acme.com:8443  path:g/p");
    let args = ["--delivery", "request", "--on-open", "done", "--on-problem", "agent", "--branch", "f/{number}"];
    let out = run(&[&["project", "forge", "api", "--test"], args.as_slice()].concat());
    assert!(out.contains("merges with MRs  on-open:done  on-problem:agent  branch:f/{number}"), "{out}");
    assert!(out.ends_with("connected as ana to g/p  default branch:main  cannot push"), "{out}");
    let args = ["--delivery", "local", "--on-open", "review", "--on-problem", "ask"];
    assert!(!run(&[&["project", "forge", "api"], args.as_slice()].concat()).contains("merges with"));

    assert_eq!(run(&["issues", "import", "7", "-p", "api"]), "api#1 [backlog] Fix login  tags:bug");
    assert!(run(&["issues", "import", "8", "-p", "api"]).ends_with("(the text is cut)"));
    let list = run(&["issues", "list", "-p", "api"]);
    assert!(list.contains("#7 T  -> api#1") && list.contains("#50 T  [bug]"), "{list}");
    run(&["request-exec", "api"]);
}

#[test]
fn show_and_answer_a_question() {
    let home = Home::new("answer");
    home.ok(&["project", "add", "api"]);
    home.ok(&["add", "a", "-p", "api"]);
    let mut s = kartaro_core::Service::open(&home.dir.join("kartaro.db")).unwrap();
    s.update_task(
        &kartaro_core::Actor::Agent("claude".into()),
        "api#1",
        kartaro_core::TaskUpdate { status: Some(kartaro_core::Status::Doing), ..Default::default() },
    )
    .unwrap();
    let option = |label: &str| kartaro_core::QuestionOption { label: label.into(), description: String::new() };
    let question = |text: &str, multi_select| kartaro_core::Question {
        header: String::new(),
        question: text.into(),
        options: vec![option("API"), option("Web")],
        multi_select,
    };
    s.ask_human("claude", "api#1", &[question("Which?", true), question("One?", false)]).unwrap();
    let shown = home.ok(&["show", "api#1"]);
    assert!(shown.contains("Question 1 (you can select more than one): Which?"), "{shown}");
    assert!(shown.contains("kartaro answer api#1"), "{shown}");
    home.error(&["answer", "api#1", "API"]);
    let done = home.ok(&["answer", "api#1", "API, Web", "my own"]);
    assert!(done.starts_with("api#1 [todo]"), "{done}");
    let answer = &s.decision("api#1").unwrap().unwrap().1.answers;
    assert_eq!(answer[0].selected, ["API", "Web"]);
    assert_eq!(answer[1].other.as_deref(), Some("my own"));
}

#[test]
fn unlink_archive_and_watch_say_the_next_step() {
    let home = Home::new("unlink");
    home.ok(&["project", "add", "api"]);
    home.ok(&["project", "link", "api", "git@example.com:a/b.git"]);
    assert!(home.ok(&["project", "unlink", "api", "git@example.com:a/b.git"]).starts_with("unlinked "));
    home.error(&["project", "unlink", "api", "git@example.com:a/b.git"]);
    home.ok(&["add", "a", "-p", "api"]);
    home.ok(&["move", "api#1", "review"]);
    let err = home.error(&["project", "archive", "api", "on"]);
    assert!(err.contains("api#1 waits for your review") && err.contains("--force"), "{err}");
    home.ok(&["project", "archive", "api", "on", "--force"]);
    let err = home.error(&["watch", "--kind", "nope"]);
    assert!(err.contains("task.moved"), "{err}");
}

#[test]
fn mcp_refuses_a_profile_that_it_does_not_know() {
    let out = Command::new(env!("CARGO_BIN_EXE_kartaro")).args(["mcp", "--tools", "boss"]).output().unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && error.contains("write one of: all, work, review, plan"), "{error}");
}

#[test]
fn answer_a_question_of_a_planner() {
    let home = Home::new("answer-plan");
    home.ok(&["project", "add", "api"]);
    let mut s = kartaro_core::Service::open(&home.dir.join("kartaro.db")).unwrap();
    let choice = kartaro_core::AgentChoice::of("claude");
    let plan = s.start_plan(&kartaro_core::Actor::Human, "api", "Login", choice).unwrap().id;
    let question = kartaro_core::Question { question: "Which?".into(), ..Default::default() };
    s.ask_plan_question("claude", plan, &[question]).unwrap();
    let reference = format!("plan:{plan}");
    home.ok(&["answer", &reference, "API"]);
    assert!(s.open_plan_question(plan).unwrap().is_none());
    home.error(&["answer", &reference, "API"]);
}
