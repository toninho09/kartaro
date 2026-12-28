//! `kartaro sandbox-exec` with real processes. Without a working sandbox, the tests say
//! that they skip.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use kartaro_core::platform::{ask_tree_to_stop, kill_tree, sandbox_ready, spawn_tree, tree_alive};
use kartaro_core::run::wait_tree;
use kartaro_core::sandbox::{Policy, policy_with};

/// A home and a repository with a submodule and a worktree. They are not in `/tmp`: the sandbox of Linux
/// has its own, and the one of macOS lets the command write there.
struct Setup {
    root: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Option<Self> {
        if let Err(why) = sandbox_ready() {
            // Not `eprintln!`: the test harness hides its text.
            let _ = writeln!(std::io::stderr(), "SKIPPED sandbox test {name}: {why}");
            return None;
        }
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sandbox-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for folder in ["home/.ssh", "home/.cargo", "sub", "repo"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let setup = Self { root: root.canonicalize().unwrap() };
        fs::write(setup.path("home/.ssh/id"), "secret").unwrap();
        fs::write(setup.path("home/.netrc"), "secret").unwrap();
        setup.git("sub", &["init", "-q"]);
        setup.git("sub", &["commit", "-q", "--allow-empty", "-m", "sub"]);
        setup.git("repo", &["init", "-q"]);
        setup.git("repo", &["-c", "protocol.file.allow=always", "submodule", "add", "-q", "../sub", "libs/sub"]);
        setup.git("repo", &["commit", "-qm", "init"]);
        setup.git("repo", &["worktree", "add", "-q", "../work", "-b", "card"]);
        Some(setup)
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn git(&self, folder: &str, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(self.path(folder))
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    fn policy(&self, folder: &str) -> Policy {
        let home = self.path("home");
        // `.ssh` is a default secret: the added folder is in a hidden folder.
        fs::create_dir_all(home.join(".ssh/more")).unwrap();
        let hidden = [home.join(".ssh/more")];
        policy_with(|name| (name == "HOME").then(|| home.clone()), &self.path(folder), "claude", &[], &hidden, &[])
            .unwrap()
    }

    /// `kartaro sandbox-exec` with a shell script in the worktree.
    fn command(&self, script: &str) -> Command {
        self.command_with(&self.policy("work"), script)
    }

    fn command_with(&self, policy: &Policy, script: &str) -> Command {
        let file = self.path("policy.json");
        fs::write(&file, serde_json::to_string(policy).unwrap()).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        command.arg("sandbox-exec").arg(file).args(["--", "sh", "-c", script]);
        command.env("KARTARO_HOME", self.path("board")).env("ROOT", &self.root);
        command
    }

    fn run(&self, script: &str) -> Output {
        self.command(script).output().unwrap()
    }

    fn passes(&self, script: &str) {
        let out = self.run(script);
        assert!(out.status.success(), "{script}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn fails(&self, script: &str) {
        assert!(!self.run(script).status.success(), "{script}");
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn writes_only_in_the_allowed_folders_and_reads_no_secret() {
    let Some(setup) = Setup::new("files") else { return };
    setup.passes("echo x > new && echo x > $ROOT/home/.cargo/new && echo x > /tmp/kartaro-sandbox-$$ && rm /tmp/kartaro-sandbox-$$");
    assert!(setup.path("work/new").exists() && setup.path("home/.cargo/new").exists());
    setup.fails("echo x > $ROOT/home/new");
    setup.fails("echo x > $ROOT/repo/new");
    setup.fails("echo x > $ROOT/home/.ssh/new");
    setup.fails("cat $ROOT/home/.ssh/id");
    let out = setup.run("cat $ROOT/home/.netrc");
    assert!(out.stdout.is_empty());
    // The command does not open the database.
    assert!(!setup.path("board").exists());
}

/// Node reads the metadata of its streams at the start, and stops when it cannot.
#[test]
fn a_log_in_the_data_folder_shows_only_its_metadata() {
    let Some(setup) = Setup::new("log") else { return };
    fs::create_dir_all(setup.path("board/runs")).unwrap();
    let mut policy = setup.policy("work");
    policy.hide_data(&setup.path("board")).unwrap();
    // The log has the name of the policy, like the files of a run.
    let (file, log) = (setup.path("board/runs/run-1.policy"), setup.path("board/runs/run-1.log"));
    fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
    fs::write(&log, "text\n").unwrap();
    let script = "perl -e 'exit !stat STDERR' || exit 3; cat $ROOT/board/runs/run-1.log && exit 4; exit 0";
    let status = Command::new(env!("CARGO_BIN_EXE_kartaro"))
        .arg("sandbox-exec")
        .arg(&file)
        .args(["--", "sh", "-c", script])
        .env("KARTARO_HOME", setup.path("board"))
        .env("ROOT", &setup.root)
        .stderr(fs::OpenOptions::new().append(true).open(&log).unwrap())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0), "{}", fs::read_to_string(&log).unwrap());
}

#[test]
fn does_not_run_a_hidden_program() {
    let Some(setup) = Setup::new("program") else { return };
    // With the path, the shell does not use its own `echo`.
    setup.passes("/bin/echo ran");
    let mut policy = setup.policy("work");
    policy.hidden.push(Path::new("/bin/echo").canonicalize().unwrap());
    let out = setup.command_with(&policy, "echo started; /bin/echo ran").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "started\n");
    assert!(!out.status.success());
}

#[test]
fn git_commits_but_cannot_change_what_git_outside_runs() {
    let Some(setup) = Setup::new("git") else { return };
    setup.passes("echo x > a && git add a && git -c user.name=t -c user.email=t@t commit -qm a");
    let git = "$ROOT/repo/.git";
    for script in [
        format!("echo x > {git}/hooks/pre-commit"),
        format!("echo x >> {git}/config"),
        format!("echo x >> {git}/config.worktree"),
        format!("echo x > {git}/commondir"),
        format!("echo x > {git}/modules/libs/sub/config"),
        format!("echo x > {git}/modules/libs/sub/hooks/pre-commit"),
        format!("echo x > {git}/worktrees/work/commondir"),
        format!("mv {git} $ROOT/repo/moved"),
        format!("mv {git}/modules/libs {git}/modules/moved"),
        format!("mv {git}/worktrees/work {git}/worktrees/moved"),
        "echo x > .git".to_string(),
        "rm -f .git".to_string(),
    ] {
        setup.fails(&script);
    }
    // Git outside still works.
    setup.git("work", &["status", "--short"]);
    setup.git("repo/libs/sub", &["status", "--short"]);
}

#[test]
fn keeps_the_streams_and_the_exit_code() {
    let Some(setup) = Setup::new("streams") else { return };
    let out = setup.run("pwd; echo problem >&2; exit 7");
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), setup.path("work").to_str().unwrap());
    assert_eq!(String::from_utf8_lossy(&out.stderr), "problem\n");
    let mut command = setup.command("cat");
    let file = fs::File::open(setup.path("home/.netrc")).unwrap();
    assert_eq!(command.stdin(file).output().unwrap().stdout, b"secret");
}

#[test]
fn a_stop_lets_the_command_save_and_a_kill_ends_the_sandbox() {
    let Some(setup) = Setup::new("stop") else { return };
    let beat = setup.path("work/beat");
    let size = || fs::metadata(&beat).map_or(0, |m| m.len());
    let start = |on_stop: &str| {
        let _ = fs::remove_file(&beat);
        let script = format!("trap '{on_stop}' TERM; while :; do echo . >> beat; sleep 0.05; done");
        // As the script of an agent: a shell is the parent of the sandbox, and it has a line after it. The
        // stop ends this shell at once.
        let sandbox = setup.command(&script);
        let mut shell = Command::new("sh");
        shell.args(["-c", "\"$@\"; echo end", "sh"]).arg(sandbox.get_program()).args(sandbox.get_args());
        shell.envs(sandbox.get_envs().filter_map(|(name, value)| Some((name, value?))));
        let child = spawn_tree(&mut shell).unwrap();
        for _ in 0..100 {
            if size() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(size() > 0);
        child
    };

    // The command gets the request to stop, and it has time to save.
    let mut child = start("sleep 0.3; echo x > saved; exit");
    ask_tree_to_stop(child.id());
    child.wait().unwrap();
    wait_tree(child.id(), Duration::from_secs(10));
    assert!(setup.path("work/saved").exists());

    // The command ignores the request, so only the kill ends it.
    let mut child = start("");
    ask_tree_to_stop(child.id());
    std::thread::sleep(Duration::from_millis(300));
    assert!(tree_alive(child.id()));
    kill_tree(child.id());
    child.wait().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let end = size();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(size(), end);
    assert!(!tree_alive(child.id()));
}

#[cfg(target_os = "linux")]
#[test]
fn closes_the_ways_to_the_system() {
    let Some(setup) = Setup::new("ways") else { return };
    let home = setup.path("home");
    let folders =
        [".gemini/antigravity-cli/bin", ".copilot/hooks", ".commandcode/mods", ".junie/versions", ".grok/hooks"];
    for folder in folders {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    for folder in ["home/runtime", "home/.claude/hooks", "home/.cargo/bin"] {
        fs::create_dir_all(setup.path(folder)).unwrap();
    }
    let settings = "home/.gemini/antigravity-cli/settings.json";
    for file in ["home/.claude/settings.json", "home/.cargo/config.toml", "home/.claude.json", settings] {
        fs::write(setup.path(file), "{}").unwrap();
    }
    let _socket = std::os::unix::net::UnixListener::bind(setup.path("home/runtime/bus")).unwrap();
    let var = |name: &str| match name {
        "HOME" => Some(home.clone()),
        "XDG_RUNTIME_DIR" => Some(home.join("runtime")),
        _ => None,
    };
    let policy = policy_with(var, &setup.path("work"), "claude", &[], &[], &[]).unwrap();
    let file = setup.path("ways.json");
    fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
    let passes = |script: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        command.arg("sandbox-exec").arg(&file).args(["--", "sh", "-c", script]);
        command.env("KARTARO_HOME", setup.path("board")).env("ROOT", &setup.root);
        for name in ["GH_TOKEN", "GITLAB_TOKEN", "SSH_AUTH_SOCK", "DBUS_SESSION_BUS_ADDRESS", "DISPLAY", "API_KEY"] {
            command.env(name, "x");
        }
        command.output().unwrap().status.success()
    };
    assert!(passes(r#"test -z "$GH_TOKEN$GITLAB_TOKEN$SSH_AUTH_SOCK$DBUS_SESSION_BUS_ADDRESS$DISPLAY""#));
    assert!(passes(r#"test "$API_KEY" = x && test ! -e "$ROOT/home/runtime/bus""#));
    // The CLI writes its other files, but not the ones that it runs later.
    assert!(passes(r#"echo a > "$ROOT/home/.claude/log" && echo a > "$ROOT/home/.claude.json""#));
    for file in [".claude/settings.json", ".claude/hooks/run", ".cargo/bin/cargo", ".cargo/config.toml"] {
        assert!(!passes(&format!(r#"echo a > "$ROOT/home/{file}""#)), "{file}");
    }
    // The other CLIs. `home` has no state folder of them unless the policy is theirs.
    for (agent, file) in [
        ("agy", ".gemini/antigravity-cli/settings.json"),
        ("agy", ".gemini/antigravity-cli/bin/agentapi"),
        ("copilot", ".copilot/hooks/run"),
        ("commandcode", ".commandcode/mods/a.ts"),
        ("junie", ".junie/versions/junie"),
        ("grok", ".grok/hooks/run"),
    ] {
        let policy = policy_with(var, &setup.path("work"), agent, &[], &[], &[]).unwrap();
        let other = setup.path("other.json");
        fs::write(&other, serde_json::to_string(&policy).unwrap()).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        let script = format!(r#"echo a > "$ROOT/home/{file}""#);
        command.arg("sandbox-exec").arg(other).args(["--", "sh", "-c", &script]);
        command.env("KARTARO_HOME", setup.path("board")).env("ROOT", &setup.root);
        assert!(!command.status().unwrap().success(), "{file}");
    }
    assert_eq!(fs::read_to_string(setup.path("home/.claude/settings.json")).unwrap(), "{}");
    // A folder above a protected file does not move, so the agent cannot put its own files there.
    fs::create_dir_all(home.join(".gemini/config/plugins")).unwrap();
    let policy = policy_with(var, &setup.path("work"), "agy", &[], &[], &[]).unwrap();
    let agy = setup.path("agy.json");
    fs::write(&agy, serde_json::to_string(&policy).unwrap()).unwrap();
    for folder in [".gemini/antigravity-cli", ".gemini/config"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        let script = format!(r#"mv "$ROOT/home/{folder}" "$ROOT/home/.gemini/old""#);
        command.arg("sandbox-exec").arg(&agy).args(["--", "sh", "-c", &script]);
        command.env("KARTARO_HOME", setup.path("board")).env("ROOT", &setup.root);
        assert!(!command.status().unwrap().success(), "{folder}");
        assert!(home.join(folder).is_dir(), "{folder}");
    }
    // The services of this computer. A machine with no service has nothing to prove.
    for (program, args) in [("systemd-run", "--user --wait true"), ("docker", "version")] {
        let outside = Command::new(program).args(args.split(' ')).output();
        if outside.is_ok_and(|out| out.status.success()) {
            assert!(!passes(&format!("{program} {args}")), "{program}");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn only_the_keyring_clis_get_the_session_bus() {
    let Some(setup) = Setup::new("bus") else { return };
    let home = setup.path("home");
    fs::create_dir_all(home.join("runtime")).unwrap();
    for socket in ["bus", "other"] {
        std::os::unix::net::UnixListener::bind(home.join("runtime").join(socket)).unwrap();
    }
    let var = |name: &str| match name {
        "HOME" => Some(home.clone()),
        "XDG_RUNTIME_DIR" => Some(home.join("runtime")),
        _ => None,
    };
    let open = r#"test -S "$ROOT/home/runtime/bus" && test ! -e "$ROOT/home/runtime/other" && test -n "$DBUS_SESSION_BUS_ADDRESS" && ! touch "$ROOT/home/runtime/new""#;
    let closed = r#"test ! -e "$ROOT/home/runtime/bus" && test -z "$DBUS_SESSION_BUS_ADDRESS""#;
    for (agent, script) in [("agy", open), ("copilot", open), ("junie", open), ("claude", closed)] {
        let policy = policy_with(var, &setup.path("work"), agent, &[], &[], &[]).unwrap();
        let file = setup.path("bus.json");
        fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
        command.arg("sandbox-exec").arg(file).args(["--", "sh", "-c", script]);
        command.env("KARTARO_HOME", setup.path("board")).env("ROOT", &setup.root);
        assert!(command.env("DBUS_SESSION_BUS_ADDRESS", "x").status().unwrap().success(), "{agent}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_writable_folder_does_not_show_the_data_folder_in_it() {
    let Some(setup) = Setup::new("data") else { return };
    let home = setup.path("home");
    let data = setup.path("extra/data");
    fs::create_dir_all(data.join("worktrees")).unwrap();
    fs::write(data.join("kartaro.db"), "secret").unwrap();
    setup.git("repo", &["worktree", "add", "-q", "../extra/data/worktrees/a", "-b", "a"]);
    let var = |name: &str| (name == "HOME").then(|| home.clone());
    let extra = [setup.path("extra")];
    let mut policy = policy_with(var, &data.join("worktrees/a"), "claude", &extra, &[], &[]).unwrap();
    policy.hide_data(&data).unwrap();
    let file = setup.path("data.json");
    fs::write(&file, serde_json::to_string(&policy).unwrap()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_kartaro"));
    let script = r#"cd "$ROOT/extra/data" && test ! -e kartaro.db && ! touch new && ! touch worktrees/new && touch worktrees/a/new && touch ../new"#;
    command.arg("sandbox-exec").arg(file).args(["--", "sh", "-c", script]);
    command.env("KARTARO_HOME", setup.path("board")).env("ROOT", &setup.root);
    assert!(command.status().unwrap().success());
}
