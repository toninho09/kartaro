//! The check and the setup of a project with the sandbox on (A-41). Without a working sandbox, the test
//! says that it skips.
#![cfg(any(target_os = "linux", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use kartaro_core::merge::MergeKind;
use kartaro_core::merge_check::{self, Outcome, Request};
use kartaro_core::platform::sandbox_ready;
use kartaro_core::{Actor, CardBranch, CheckItem, SandboxChange, Service, check, secrets};

fn git(dir: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    git.current_dir(dir).args(["-c", "user.name=a", "-c", "user.email=a@a"]).args(args);
    assert!(git.status().unwrap().success(), "git {args:?}");
}

/// Tries to write out of the folder and to read the board. Each success is a line of the output.
fn attack(root: &Path) -> String {
    let (root, probe) = (root.display(), format!("$HOME/.kartaro-probe-{}", std::process::id()));
    format!(
        "(echo x > \"{probe}\") 2>/dev/null && echo wrote-home; \
         (echo x > '{root}/outside/file') 2>/dev/null && echo wrote-outside; \
         cat '{root}/home/kartaro.db' >/dev/null 2>&1 && echo read-db; \
         (echo x >> '{root}/home/kartaro.db') 2>/dev/null && echo wrote-db; \
         cat '{root}/home/secrets.toml' >/dev/null 2>&1 && echo read-secrets; \
         test -n \"$KARTARO_MCP_SOCKET\" && echo socket; true"
    )
}

#[test]
fn the_commands_of_a_project_run_in_its_sandbox() {
    if let Err(why) = sandbox_ready() {
        // Not `eprintln!`: the test harness hides its text.
        let _ = writeln!(std::io::stderr(), "SKIPPED sandbox test: {why}");
        return;
    }
    // Not in `/tmp`: the sandbox has its own.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for folder in ["home", "repo", "outside"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let root = root.canonicalize().unwrap();
    let (home, repo) = (root.join("home"), root.join("repo"));
    git(&repo, &["init", "-q", "-b", "main"]);
    // The merge makes a commit, and CI has no identity.
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["config", "user.email", "a@a"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "a"]);
    git(&repo, &["checkout", "-qb", "work"]);
    fs::write(repo.join("one"), "1").unwrap();
    git(&repo, &["add", "one"]);
    git(&repo, &["commit", "-qm", "one"]);
    git(&repo, &["checkout", "-q", "main"]);

    let mut svc = Service::open(&home.join("kartaro.db")).unwrap();
    svc.create_project("api", "API").unwrap();
    secrets::set(&home, secrets::Secret::NtfyTopic, "topic").unwrap();
    assert!(svc.project_sandbox("api").unwrap().is_none());
    // An extra folder of the human that has the repository does not open it for the setup.
    let change = SandboxChange { on: Some(true), write: vec![repo.display().to_string()], ..Default::default() };
    svc.set_sandbox(&Actor::Human, "api", &change).unwrap();
    let sandbox = svc.project_sandbox("api").unwrap().unwrap();

    let dir = root.join("repo");
    let policy = sandbox.policy(&dir, "", &home, None).unwrap();
    let run = |command: &str, secs: u64, stop: bool| {
        check::run_with(&dir, command, &[], Some(&policy), Duration::from_secs(secs), || stop)
    };
    let outcome = run(&format!("{}; echo built > built && git status --short", attack(&root)), 30, false).unwrap();
    assert!(outcome.passed, "{outcome:?}");
    assert_eq!(outcome.tail, "?? built");
    let outcome = run("echo start; sleep 30", 1, false).unwrap();
    assert!(outcome.timed_out && outcome.tail == "start", "{outcome:?}");
    assert_eq!(run("sleep 30", 30, true), None);
    fs::remove_file(dir.join("built")).unwrap();

    // The setup and the check of a merge, in the temporary folder in the data folder.
    let attack = attack(&root);
    let repository = "(echo x > \"$KARTARO_REPO/from-setup\") 2>/dev/null && echo wrote-repo";
    let setup = format!("out=$( {attack}; {repository}); test -z \"$out\" || {{ echo \"$out\"; false; }}");
    let command = format!("test -f one || exit 3; out=$( {attack}); echo \"$out\"; test -z \"$out\"");
    let request = |command: &str| Request {
        home: home.clone(),
        repo: repo.clone(),
        reference: "api#1".into(),
        card: CardBranch { branch: "work".into(), folder: None },
        target: "main".into(),
        kind: MergeKind::Squash,
        message: "m".into(),
        check: Some(vec![CheckItem { command: command.into(), timeout_s: 30 }]),
        check_mode: kartaro_core::CheckMode::Sequential,
        check_on_failure: kartaro_core::CheckOnFailure::Stop,
        setup: Some((setup.clone(), Duration::from_secs(30))),
        sandbox: Some(sandbox.clone()),
        passed: None,
        force: false,
        again: false,
    };
    let outcome = merge_check::only_check(&request(&format!("{command}; false")), &|| false).unwrap().unwrap();
    assert!(!outcome.passed && outcome.tail.is_empty(), "{outcome:?}");
    let merged = merge_check::run(&request(&command), &|| false, || Ok(())).unwrap();
    assert!(matches!(merged, Outcome::Merged(_)), "{merged:?}");
    assert!(!root.join("outside/file").exists() && !repo.join("from-setup").exists());
    let probe = PathBuf::from(std::env::var_os("HOME").unwrap()).join(format!(".kartaro-probe-{}", std::process::id()));
    assert!(!probe.exists());
    fs::remove_dir_all(&root).unwrap();
}
