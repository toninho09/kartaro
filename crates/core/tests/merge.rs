//! The merge of the branch of a card (P-34), with real git repositories.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::config::RunMode;
use std::path::{Path, PathBuf};
use std::process::Command;

use std::sync::atomic::AtomicBool;

use kartaro_core::forge::{Delivery, ForgeKind, ForgeSettings};
use kartaro_core::merge::{self, MergeCheck, MergeKind};
use kartaro_core::merge_check::Outcome;
use kartaro_core::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
}

/// The lock that an open board holds.
fn open_board(home: &Path) -> std::fs::File {
    std::fs::create_dir_all(home.join("runs")).unwrap();
    let file = std::fs::File::create(home.join("runs/board.lock")).unwrap();
    file.lock_shared().unwrap();
    file
}

/// The check process, with an open board.
fn checks_with_board(s: &mut Service, home: &Path, key: &str) -> Result<(), Error> {
    let _board = open_board(home);
    dispatch::exec_checks(s, home, key)
}

/// A repository with the branch `main` and the file `a`.
fn repo(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kartaro-merge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("repo")).unwrap();
    let dir = platform::real_path(&dir).unwrap();
    let repo = dir.join("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    commit(&repo, "a", "one\n");
    (dir, repo)
}

/// A project whose card `api#1` is in review with a branch. The dispatcher starts no real agent.
fn project(dir: &Path, repo: &Path, base: &str) -> (Service, dispatch::Dispatcher, PathBuf) {
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: base.into(), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.to_path_buf(), platform::posix_program("true"), true, None);
    let (run, _) = d.tick(&mut s, &config::Config::default()).started.remove(0);
    let folder = PathBuf::from(run.folder.unwrap());
    let b = NewTask { title: "b".into(), waits_on: vec!["api#1".into()], ..Default::default() };
    s.create_task(&Actor::Human, "api", b).unwrap();
    (s, d, folder)
}

fn review(s: &mut Service) {
    let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
    s.settle_runs(|_| false).unwrap();
}

fn blocked(s: &Service) -> Option<String> {
    dispatch::queue(s, "api", &config::Config::default())
        .unwrap()
        .into_iter()
        .find(|c| c.reference == "api#2")
        .unwrap()
        .blocked
}

#[test]
fn a_merge_commit_and_a_squash_into_an_open_branch() {
    let (dir, repo) = repo("kinds");
    for (branch, kind, parents) in [("one", MergeKind::Merge, 3), ("two", MergeKind::Squash, 2)] {
        git(&repo, &["checkout", "-q", "-b", branch]);
        commit(&repo, branch, "x\ny\n");
        commit(&repo, "a", &format!("one\n{branch}\n"));
        git(&repo, &["checkout", "-q", "main"]);
        // A change in another file stays.
        std::fs::write(repo.join("local"), "mine").unwrap();
        let p = merge::preview(&repo, branch, "main").unwrap();
        assert_eq!((p.commits, p.files, p.merged, p.conflicts.len()), (2, 2, false, 0));
        assert!(p.added >= 3, "{p:?}");
        assert!(merge::merge(&repo, branch, "main", kind, " ").is_err());
        let done = merge::merge(&repo, branch, "main", kind, "Title (api#1)").unwrap();
        assert_eq!(git(&repo, &["rev-parse", "main"]), done.commit);
        assert_eq!(git(&repo, &["rev-list", "--parents", "-1", "main"]).split(' ').count(), parents);
        assert_eq!(git(&repo, &["log", "-1", "--format=%s"]), "Title (api#1)");
        assert!(std::fs::read_to_string(repo.join("a")).unwrap().contains(branch));
        assert_eq!(git(&repo, &["status", "--porcelain"]), "?? local");
        // The same merge again finds the code in the target and makes no commit.
        let again = merge::merge(&repo, branch, "main", kind, "x").unwrap();
        assert_eq!(again.commit, done.commit);
        std::fs::remove_file(repo.join("local")).unwrap();
    }
    assert_eq!(merge::targets(&repo), ["main", "one", "two"]);
    assert_eq!(merge::current_branch(&repo).as_deref(), Some("main"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_target_that_is_not_open_and_a_local_change() {
    let (dir, repo) = repo("target");
    git(&repo, &["branch", "develop"]);
    git(&repo, &["checkout", "-q", "-b", "work"]);
    commit(&repo, "a", "two\n");
    let done = merge::merge(&repo, "work", "develop", MergeKind::Merge, "m").unwrap();
    assert_eq!(git(&repo, &["rev-parse", "develop"]), done.commit);
    assert_eq!(merge::current_branch(&repo).as_deref(), Some("work"));

    // `main` is open and has a change in the same file: git refuses and nothing changes.
    git(&repo, &["checkout", "-q", "main"]);
    let before = git(&repo, &["rev-parse", "main"]);
    std::fs::write(repo.join("a"), "mine").unwrap();
    assert!(merge::has_changes(&repo));
    let e = merge::merge(&repo, "work", "main", MergeKind::Merge, "m").unwrap_err().to_string();
    assert!(e.starts_with("main is open in"), "{e}");
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "mine");
    assert!(merge::preview(&repo, "work", "nothing").is_err());

    // A branch that is open, or that has another commit, stays.
    assert!(!merge::delete_branch(&repo, "main", &before));
    assert!(!merge::delete_branch(&repo, "work", &before));
    assert!(merge::delete_branch(&repo, "work", &git(&repo, &["rev-parse", "work"])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The git config of the user does not change what a merge does with the files of the user.
#[test]
fn a_merge_keeps_the_files_of_the_user() {
    let (dir, repo) = repo("user-files");
    git(&repo, &["config", "merge.autostash", "true"]);
    git(&repo, &["config", "status.showUntrackedFiles", "no"]);
    let before = git(&repo, &["rev-parse", "main"]);
    git(&repo, &["checkout", "-q", "-b", "work"]);
    commit(&repo, "a", "two\n");
    git(&repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join("a"), "mine\n").unwrap();
    assert!(merge::merge(&repo, "work", "main", MergeKind::Merge, "m").is_err());
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "mine\n");
    assert_eq!(git(&repo, &["stash", "list"]), "");
    git(&repo, &["checkout", "-q", "a"]);

    // The branch adds a file that the user has and that git ignores.
    git(&repo, &["checkout", "-q", "-b", "env"]);
    commit(&repo, ".env", "theirs\n");
    git(&repo, &["checkout", "-q", "main"]);
    std::fs::write(repo.join(".git/info/exclude"), ".env\n").unwrap();
    std::fs::write(repo.join(".env"), "secret\n").unwrap();
    assert!(merge::merge(&repo, "env", "main", MergeKind::Merge, "m").is_err());
    assert_eq!(std::fs::read_to_string(repo.join(".env")).unwrap(), "secret\n");
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);

    // A new file that the agent did not add to git.
    let tree = dir.join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "card", &tree.to_string_lossy()]);
    std::fs::write(tree.join("forgotten"), "x").unwrap();
    assert!(merge::has_changes(&tree));
    assert!(worktree::remove(&tree).is_err());
    assert!(tree.join("forgotten").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_conflict_changes_nothing() {
    let (dir, repo) = repo("conflict");
    git(&repo, &["checkout", "-q", "-b", "work"]);
    commit(&repo, "a", "two\n");
    git(&repo, &["checkout", "-q", "main"]);
    commit(&repo, "a", "three\n");
    let before = git(&repo, &["rev-parse", "main"]);
    let p = merge::preview(&repo, "work", "main").unwrap();
    assert_eq!((p.conflicts.as_slice(), p.merged), (&["a".to_string()][..], false));
    assert!(merge::merge(&repo, "work", "main", MergeKind::Merge, "m").is_err());
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    let text = merge::conflict_comment("this card", "main", &p.conflicts);
    assert!(text.contains("`main`") && text.contains("- `a`"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_squash_finishes_the_card_and_starts_the_next() {
    let (dir, repo) = repo("card");
    let (mut s, mut d, folder) = project(&dir, &repo, "");
    commit(&folder, "a", "two\n");
    assert!(s.can_merge("api#1").is_err());
    assert!(s.review_branches().unwrap().is_empty());
    review(&mut s);
    s.can_merge("api#1").unwrap();
    let id = s.task("api#1").unwrap().id;
    let card = s.review_branches().unwrap().remove(&id).unwrap();
    assert_eq!((card.branch.as_str(), card.folder.as_ref()), ("kartaro/api-1", Some(&folder)));
    assert_eq!(s.merge_prefs("api").unwrap(), merge::MergePrefs::default());

    let merged = merge::merge(&repo, &card.branch, "main", MergeKind::Squash, "a (api#1)").unwrap();
    assert!(s.finish_merge(&Actor::Agent("claude".into()), "api#1", &merged, true).is_err());
    let task = s.finish_merge(&Actor::Human, "api#1", &merged, true).unwrap();
    assert_eq!(task.status, Status::Done);
    assert!(s.finish_merge(&Actor::Human, "api#1", &merged, true).is_err());
    // A second merge that keeps the branch replaces the choice of the first merge.
    let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", to(Status::Review)).unwrap();
    s.finish_merge(&Actor::Human, "api#1", &merged, false).unwrap();
    assert!(s.old_branches().unwrap().is_empty());
    s.update_task(&Actor::Human, "api#1", to(Status::Review)).unwrap();
    s.finish_merge(&Actor::Human, "api#1", &merged, true).unwrap();
    assert_eq!(s.old_branches().unwrap().len(), 1);
    assert_eq!(s.merge_prefs("api").unwrap().target, "main");
    // The method of one merge does not change the option of the project (P-d20261231-2).
    assert_eq!(s.workflow("api").unwrap().merge_kind, MergeKind::Merge);
    let changes = s.task_detail("api#1").unwrap().changes;
    assert!(changes.iter().any(|c| c.field == "merge" && c.new_value.starts_with("main (squash, ")));

    // The branch is not in the history of `main`, but the saved merge is.
    assert_eq!(blocked(&s), None);
    let started = d.tick(&mut s, &config::Config::default()).started;
    assert_eq!(started[0].0.reference, "api#2");
    assert!(!folder.exists());
    assert!(merge::branch_commit(&repo, "kartaro/api-1").is_none());
    assert!(s.old_branches().unwrap().is_empty());
    let next = PathBuf::from(started[0].0.folder.clone().unwrap());
    assert_eq!(std::fs::read_to_string(next.join("a")).unwrap(), "two\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_base_branch_decides_where_the_code_must_be() {
    let (dir, repo) = repo("base");
    git(&repo, &["branch", "develop"]);
    commit(&repo, "only-main", "x");
    let (mut s, mut d, folder) = project(&dir, &repo, " develop ");
    assert!(!folder.join("only-main").exists(), "the worktree starts at develop");
    commit(&folder, "a", "two\n");
    review(&mut s);
    // The merge goes to `main`, so `develop` does not have the code.
    let merged = merge::merge(&repo, "kartaro/api-1", "main", MergeKind::Squash, "a").unwrap();
    s.finish_merge(&Actor::Human, "api#1", &merged, true).unwrap();
    assert_eq!(blocked(&s).as_deref(), Some("merge main first"));
    // A new commit after the merge keeps the branch.
    commit(&folder, "a", "three\n");
    assert_eq!(blocked(&s).as_deref(), Some("merge kartaro/api-1 first"));
    assert!(d.tick(&mut s, &config::Config::default()).started.is_empty());
    assert!(!folder.exists());
    assert!(merge::branch_commit(&repo, "kartaro/api-1").is_some());
    assert!(s.old_branches().unwrap().is_empty());

    git(&repo, &["branch", "-D", "kartaro/api-1"]);
    git(&repo, &["branch", "-f", "develop", "main"]);
    assert_eq!(blocked(&s), None);
    // The user removed the merge commit from the history: the saved merge does not stop the card.
    git(&repo, &["reset", "-q", "--hard", "HEAD~1"]);
    git(&repo, &["branch", "-f", "develop", "main"]);
    assert_eq!(blocked(&s), None);
    git(&repo, &["branch", "-D", "develop"]);
    assert_eq!(blocked(&s).as_deref(), Some("the base branch develop does not exist"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two cards that pass alone and fail together: the check needs at most one of the files.
const CHECK: &str = "touch built; if [ -f one ] && [ -f two ]; then echo both; exit 7; fi";

fn request(dir: &Path, repo: &Path, folder: Option<PathBuf>, command: &str) -> merge_check::Request {
    merge_check::Request {
        home: dir.into(),
        repo: repo.into(),
        reference: "api#1".into(),
        card: CardBranch { branch: "work".into(), folder },
        target: "main".into(),
        kind: MergeKind::Squash,
        message: "m".into(),
        check: Some(vec![CheckItem { command: command.into(), timeout_s: 20 }]),
        check_mode: kartaro_core::CheckMode::Sequential,
        check_on_failure: kartaro_core::CheckOnFailure::Stop,
        setup: None,
        sandbox: None,
        passed: None,
        force: false,
        again: false,
    }
}

/// `main` has the file `two`, the worktree `tree` of the branch `work` has the file `one`.
fn pair(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let (dir, repo) = repo(name);
    let tree = dir.join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "work", &tree.to_string_lossy()]);
    commit(&tree, "one", "1");
    commit(&repo, "two", "2");
    (dir, repo, tree)
}

fn run_merge(r: &merge_check::Request) -> Result<merge_check::Outcome, Error> {
    merge_check::run(r, &|| false, || Ok(()))
}

#[test]
fn the_check_of_the_merged_code_stops_a_merge() {
    let (dir, repo, tree) = pair("check");
    let before = git(&repo, &["rev-parse", "main"]);
    for folder in [Some(tree.clone()), None] {
        let r = request(&dir, &repo, folder, CHECK);
        let Outcome::Failed(outcome) = run_merge(&r).unwrap() else { panic!("the check must fail") };
        assert_eq!((outcome.exit, outcome.tail.as_str()), (Some(7), "both"));
        let text = merge_check::comment("this card", "main", &outcome);
        assert!(text.contains("`main`") && text.contains("exit 7") && text.contains("both"), "{text}");
        assert_eq!(git(&repo, &["rev-parse", "main"]), before);
        assert_eq!(merge::current_branch(&tree).as_deref(), Some("work"));
        assert_eq!(git(&tree, &["status", "--porcelain"]), "");
        assert!(!dir.join("merges/api-1").exists());
        assert!(!merge_check::working(&dir, "api#1"));
    }
    // The commit passed alone, but the target has new code: the check runs all the same.
    let mut r = request(&dir, &repo, Some(tree.clone()), CHECK);
    r.passed = Some(git(&tree, &["rev-parse", "HEAD"]));
    assert!(matches!(run_merge(&r).unwrap(), Outcome::Failed(_)));
    // The card moved during the check.
    r.check = Some(vec![CheckItem { command: "true".into(), timeout_s: 20 }]);
    let moved = || Err(Error::Invalid("moved".into()));
    assert!(merge_check::run(&r, &|| false, moved).is_err());
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);

    r.check = Some(vec![CheckItem { command: CHECK.into(), timeout_s: 20 }]);
    r.force = true;
    let Outcome::Merged(m) = run_merge(&r).unwrap() else { panic!("the human merges anyway") };
    assert_eq!((m.check, git(&repo, &["rev-parse", "main"])), (MergeCheck::Failed, m.commit));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_check_command_that_fails_keeps_the_target() {
    let (dir, repo, tree) = pair("second-check");
    let before = git(&repo, &["rev-parse", "main"]);
    let ran = dir.join("ran");
    let third = dir.join("third");
    let mut r = request(&dir, &repo, Some(tree), "true");
    r.check = Some(vec![
        CheckItem { command: format!("echo first >> '{}'", ran.display()), timeout_s: 20 },
        CheckItem { command: "echo broken; exit 4".into(), timeout_s: 20 },
        CheckItem { command: format!("touch '{}'", third.display()), timeout_s: 20 },
    ]);
    let Outcome::Failed(outcome) = run_merge(&r).unwrap() else { panic!("the second command must fail") };
    assert_eq!((outcome.exit, outcome.tail.as_str()), (Some(4), "broken"));
    assert_eq!(
        outcome.commands.iter().map(|c| c.state).collect::<Vec<_>>(),
        [
            kartaro_core::check::CommandState::Passed,
            kartaro_core::check::CommandState::Failed(4),
            kartaro_core::check::CommandState::NotRun
        ]
    );
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "first\n");
    assert!(!third.exists());
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_target_that_moves_during_the_check_is_checked_again() {
    let (dir, repo, tree) = pair("moves");
    // The first check adds a commit to `main`.
    let command = format!(
        "echo x >> {0}/count; [ -f {0}/moved ] || {{ touch {0}/moved; cd {1} && git commit -q --allow-empty -m new; }}",
        dir.display(),
        repo.display()
    )
    .replace('\\', "/");
    let r = request(&dir, &repo, Some(tree.clone()), &command);
    let Outcome::Merged(m) = run_merge(&r).unwrap() else { panic!("the second check passes") };
    assert_eq!(m.check, MergeCheck::Passed);
    assert_eq!(std::fs::read_to_string(dir.join("count")).unwrap(), "x\nx\n");
    assert_eq!(git(&repo, &["log", "-1", "--format=%s", "main~1"]), "new");
    // The code is there already: no check runs.
    assert!(matches!(run_merge(&r).unwrap(), Outcome::Merged(m) if m.check == MergeCheck::None));
    assert_eq!(std::fs::read_to_string(dir.join("count")).unwrap(), "x\nx\n");
    // A target that always moves gives an error.
    commit(&tree, "more", "1");
    let command = format!("cd {} && git commit -q --allow-empty -m new", repo.display()).replace('\\', "/");
    let e = run_merge(&request(&dir, &repo, Some(tree), &command)).unwrap_err().to_string();
    assert!(e.contains("changed during the check"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_commit_during_the_check_is_not_lost() {
    let (dir, repo, tree) = pair("late");
    let before = git(&repo, &["rev-parse", "main"]);
    // An agent commits in the worktree while the check works.
    let r = request(
        &dir,
        &repo,
        Some(tree.clone()),
        "echo 3 > late && git add late && git commit -q -m late && echo x > other",
    );
    let e = run_merge(&r).unwrap_err().to_string();
    let kept = git(&repo, &["for-each-ref", "--format=%(refname:short)", "refs/heads/work-kept-*"]);
    assert!(!kept.is_empty() && e.contains(&kept), "{e}");
    assert_eq!(git(&repo, &["show", &format!("{kept}:late")]), "3");
    assert_eq!(merge::current_branch(&tree).as_deref(), Some("work"));
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    assert_eq!(std::fs::read_to_string(dir.join("merges/api-1.lock")).unwrap(), "");

    // A crash during the check: the next merge stops too, and the one after it works.
    git(&tree, &["checkout", "-q", "--detach"]);
    commit(&tree, "after", "4");
    let state = format!("{}\n{}\nwork\n{before}", repo.display(), tree.display());
    std::fs::write(dir.join("merges/api-1.lock"), state).unwrap();
    let r = request(&dir, &repo, Some(tree.clone()), "true");
    assert!(run_merge(&r).unwrap_err().to_string().contains("work-kept-"));
    assert_eq!(merge::current_branch(&tree).as_deref(), Some("work"));
    assert!(matches!(run_merge(&r).unwrap(), Outcome::Merged(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stop_and_a_crash_restore_the_worktree() {
    let (dir, repo, tree) = pair("stop");
    let before = git(&repo, &["rev-parse", "main"]);
    let r = request(&dir, &repo, Some(tree.clone()), "touch built; sleep 30");
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let work = s.spawn(|| merge_check::run(&r, &|| stop.load(std::sync::atomic::Ordering::Relaxed), || Ok(())));
        while !tree.join("built").exists() && !work.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(merge_check::working(&dir, "api#1"));
        // Only one merge of a card works at a time.
        assert!(run_merge(&r).unwrap_err().to_string().contains("works already"));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(work.join().unwrap().unwrap(), Outcome::Stopped));
    });
    assert_eq!(merge::current_branch(&tree).as_deref(), Some("work"));
    assert!(!tree.join("built").exists());

    // The state of a crash: the worktree has no branch, and the user made a file.
    git(&tree, &["checkout", "-q", "--detach"]);
    std::fs::write(tree.join("mine"), "x").unwrap();
    let state = format!("{}\n{}\nwork", repo.display(), tree.display());
    std::fs::write(dir.join("merges/api-1.lock"), state).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    assert!(d.tick(&mut s, &config::Config::default()).errors.is_empty());
    assert_eq!(merge::current_branch(&tree).as_deref(), Some("work"));
    assert!(git(&repo, &["stash", "list"]).contains("changes during the check of a merge"));
    assert_eq!(std::fs::read_to_string(dir.join("merges/api-1.lock")).unwrap(), "");
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_commit_that_passed_on_the_way_to_review_is_not_checked_again() {
    let (dir, repo) = repo("passed");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("false").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    commit(&folder, "one", "1");
    let tip = git(&folder, &["rev-parse", "HEAD"]);
    let spec = CodeSpec::Branch { branch: "kartaro/api-1".into(), base: "main".into() };
    let code = Some(CodeChange::Round(repo::snapshot(&folder, &spec).unwrap()));
    let up = TaskUpdate { status: Some(Status::Review), code, check: Some(3), ..Default::default() };
    s.update_task(&Actor::Agent("claude".into()), "api#1", up).unwrap();
    s.settle_runs(|_| false).unwrap();
    let (check, passed) = s.check_for_merge("api#1").unwrap();
    assert_eq!((check.as_ref().map(|c| c[0].command.as_str()), passed.as_ref()), (Some("false"), Some(&tip)));
    let card = CardBranch { branch: "kartaro/api-1".into(), folder: Some(folder) };
    let r = merge_check::Request { card, check, passed, ..request(&dir, &repo, None, "") };
    let Outcome::Merged(m) = run_merge(&r).unwrap() else { panic!("the check passed already") };
    assert_eq!(m.check, MergeCheck::Passed);
    s.finish_merge(&Actor::Human, "api#1", &m, false).unwrap();
    let changes = s.task_detail("api#1").unwrap().changes;
    assert!(changes.iter().any(|c| c.field == "merge" && c.new_value.ends_with(", check passed)")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_of_the_check_commands_makes_the_merge_run_the_new_list() {
    let (dir, repo) = repo("list-change");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "false".into(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    commit(&folder, "one", "1");
    let spec = CodeSpec::Branch { branch: "kartaro/api-1".into(), base: "main".into() };
    let code = Some(CodeChange::Round(repo::snapshot(&folder, &spec).unwrap()));
    let up = TaskUpdate { status: Some(Status::Review), code, check: Some(3), ..Default::default() };
    s.update_task(&Actor::Agent("claude".into()), "api#1", up).unwrap();
    s.settle_runs(|_| false).unwrap();
    let (_, passed) = s.check_for_merge("api#1").unwrap();
    assert!(passed.is_some());

    // The human adds a command that fails. The old pass is no longer valid.
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "true".into(), timeout_s: 60 }, CheckItem { command: "exit 7".into(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let task = s.task("api#1").unwrap();
    assert_eq!(task.status, Status::Review);
    assert_eq!(s.task_detail("api#1").unwrap().rounds.last().unwrap().check_secs, None);
    let (check, passed) = s.check_for_merge("api#1").unwrap();
    assert_eq!(passed, None);
    assert_eq!(check.unwrap().iter().map(|c| c.command.as_str()).collect::<Vec<_>>(), ["true", "exit 7"]);
    let before = git(&repo, &["rev-parse", "main"]);
    let card = CardBranch { branch: "kartaro/api-1".into(), folder: Some(folder) };
    let r = merge_check::Request {
        card,
        check: s.check_for_merge("api#1").unwrap().0,
        passed,
        ..request(&dir, &repo, None, "")
    };
    assert!(matches!(run_merge(&r).unwrap(), Outcome::Failed(_)));
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    assert_eq!(s.task("api#1").unwrap().status, Status::Review);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_same_commands_and_a_time_limit_keep_the_passed_check() {
    let (dir, repo) = repo("list-same");
    let (mut s, _, folder) = project(&dir, &repo, "");
    let command = "false".to_string();
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: command.clone(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    commit(&folder, "one", "1");
    let tip = git(&folder, &["rev-parse", "HEAD"]);
    let spec = CodeSpec::Branch { branch: "kartaro/api-1".into(), base: "main".into() };
    let code = Some(CodeChange::Round(repo::snapshot(&folder, &spec).unwrap()));
    let up = TaskUpdate { status: Some(Status::Review), code, check: Some(3), ..Default::default() };
    s.update_task(&Actor::Agent("claude".into()), "api#1", up).unwrap();
    s.settle_runs(|_| false).unwrap();

    // A save with the same commands changes nothing.
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command, timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    assert_eq!(s.task_detail("api#1").unwrap().rounds.last().unwrap().check_secs, Some(3));
    assert_eq!(s.check_for_merge("api#1").unwrap().1, Some(tip.clone()));
    // A change of only the time limit changes nothing.
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "false".into(), timeout_s: 120 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    assert_eq!(s.task_detail("api#1").unwrap().rounds.last().unwrap().check_secs, Some(3));
    // A change of only the option for a failure keeps the passed check too.
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "false".into(), timeout_s: 120 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::RunAll,
    )
    .unwrap();
    assert_eq!(s.project("api").unwrap().check_on_failure, CheckOnFailure::RunAll);
    assert_eq!(s.task_detail("api#1").unwrap().rounds.last().unwrap().check_secs, Some(3));
    // A change of only the mode keeps the passed check too.
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "false".into(), timeout_s: 120 }],
        CheckMode::Parallel,
        CheckOnFailure::RunAll,
    )
    .unwrap();
    assert_eq!(s.project("api").unwrap().check_mode, CheckMode::Parallel);
    assert_eq!(s.task_detail("api#1").unwrap().rounds.last().unwrap().check_secs, Some(3));
    let (check, passed) = s.check_for_merge("api#1").unwrap();
    assert_eq!(passed, Some(tip));
    let card = CardBranch { branch: "kartaro/api-1".into(), folder: Some(folder) };
    let r = merge_check::Request { card, check, passed, ..request(&dir, &repo, None, "") };
    let Outcome::Merged(m) = run_merge(&r).unwrap() else { panic!("the check passed already") };
    assert_eq!(m.check, MergeCheck::Passed);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_of_the_check_commands_during_the_check_after_the_move_runs_the_new_list() {
    let (dir, repo) = repo("later-list-change");
    let (mut s, _, folder) = project(&dir, &repo, "");
    let old_marker = dir.join("old-ran");
    let release = dir.join("release");
    let new_marker = dir.join("new-ran");
    let old_cmd =
        format!("touch '{}'; while [ ! -f '{}' ]; do sleep 0.05; done", old_marker.display(), release.display());
    let new_cmd = format!("touch '{}'", new_marker.display());
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: old_cmd.clone(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));

    std::thread::scope(|scope| {
        let work = scope.spawn(|| {
            let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
            checks_with_board(&mut s, &dir, "api").unwrap();
        });
        while !old_marker.exists() && !work.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!work.is_finished());
        s.set_check(
            &Actor::Human,
            "api",
            &[CheckItem { command: new_cmd.clone(), timeout_s: 60 }],
            kartaro_core::CheckMode::Sequential,
            kartaro_core::CheckOnFailure::Stop,
        )
        .unwrap();
        std::fs::write(&release, "go").unwrap();
    });
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));
    // The dispatcher starts the check process again for the pending card.
    checks_with_board(&mut s, &dir, "api").unwrap();
    let task = s.task("api#1").unwrap();
    assert_eq!((task.status, task.checked, task.check), (Status::Review, true, None));
    assert!(new_marker.exists(), "the new check list did not run");
    let d = s.task_detail("api#1").unwrap();
    assert!(d.logs.iter().any(|l| l.body.contains(&new_cmd)), "{:?}", d.logs);
    assert!(!d.logs.iter().any(|l| l.body.contains(&old_cmd)), "{:?}", d.logs);
    assert!(d.rounds.last().unwrap().check_secs.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_finished_card_keeps_the_passed_check_after_the_commands_change() {
    let (dir, repo) = repo("finished-list");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "false".into(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    commit(&folder, "one", "1");
    let spec = CodeSpec::Branch { branch: "kartaro/api-1".into(), base: "main".into() };
    let code = Some(CodeChange::Round(repo::snapshot(&folder, &spec).unwrap()));
    let up = TaskUpdate { status: Some(Status::Review), code, check: Some(3), ..Default::default() };
    s.update_task(&Actor::Agent("claude".into()), "api#1", up).unwrap();
    s.settle_runs(|_| false).unwrap();
    let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", done).unwrap();
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "true".into(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let d = s.task_detail("api#1").unwrap();
    assert_eq!(d.task.status, Status::Done);
    assert_eq!(d.rounds.last().unwrap().check_secs, Some(3));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_old_changes_of_a_check_go_away() {
    let (dir, repo) = repo("stashes");
    let stash = |name: &str, message: &str, days: i64| {
        std::fs::write(repo.join(name), "x").unwrap();
        let date = format!("{} +0000", kartaro_core::now() - days * 86400);
        let mut git = Command::new("git");
        git.arg("-C").arg(&repo).args(["stash", "push", "-q", "-u", "-m", message]);
        assert!(git.env("GIT_COMMITTER_DATE", date).status().unwrap().success());
    };
    let ours = "kartaro: changes during the check of a merge";
    stash("a1", ours, 9);
    stash("a2", "mine", 9);
    stash("a3", ours, 8);
    stash("a4", ours, 2);
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", "path:/nowhere", Some(&repo)).unwrap();
    let mut tick = |days| {
        let config = config::Config { merge_stash_days: days, ..Default::default() };
        dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None).tick(&mut s, &config);
        git(&repo, &["stash", "list", "--format=%gs"]).lines().count()
    };
    assert_eq!(tick(0), 4, "0 keeps all the entries");
    assert_eq!(tick(7), 2);
    let list = git(&repo, &["stash", "list", "--format=%gs"]);
    assert!(list.contains("mine") && list.contains(ours), "{list}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cards_that_change_the_same_files_have_a_conflict() {
    let (dir, repo) = repo("between-cards");
    commit(&repo, "long", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
    let (mut s, _, first) = project(&dir, &repo, "main");
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf.clone()).unwrap();
    let c = s.create_task(&Actor::Human, "api", NewTask { title: "c".into(), ..Default::default() }).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let config = config::Config::default();
    let run = d.tick(&mut s, &config).started.into_iter().find(|(r, _)| r.task_id == c.id).unwrap().0;
    let second = PathBuf::from(run.folder.unwrap());
    for r in ["api#1", "api#3"] {
        let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
        s.update_task(&Actor::Human, r, up).unwrap();
    }
    let a = s.task("api#1").unwrap().id;
    // A new detector looks at once.
    let look = |s: &Service| conflicts::Detector::default().look(s).unwrap().clone();
    assert!(look(&s).is_empty());

    // The same file with no commit: a weak warning on both cards.
    std::fs::write(first.join("long"), "ONE\n2\n3\n4\n5\n6\n7\n8\n9\n").unwrap();
    std::fs::write(second.join("long"), "1\n2\n3\n4\n5\n6\n7\n8\nNINE\n").unwrap();
    let found = look(&s);
    assert_eq!(found[&a][0].text(), "Changes the same files as api#3: long");
    assert_eq!(found[&c.id][0].reference, "api#1");
    // With commits, git merges the two parts of the file.
    for folder in [&first, &second] {
        git(folder, &["commit", "-q", "-a", "-m", "x"]);
    }
    assert!(!look(&s)[&a][0].real);
    commit(&first, "a", "two\n");
    commit(&second, "a", "three\n");
    let mut detector = conflicts::Detector::default();
    assert_eq!(detector.look(&s).unwrap()[&a][0].text(), "Conflicts with api#3: a");
    // The result stays for some time.
    let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
    s.update_task(&Actor::Human, "api#3", done).unwrap();
    assert!(!detector.look(&s).unwrap().is_empty());
    assert!(look(&s).is_empty());
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Parallel, ..wf }).unwrap();
    assert!(look(&s).is_empty());
    let many = conflicts::Conflict { reference: "api#9".into(), files: vec!["f".into(); 5], real: true };
    assert_eq!(many.text(), "Conflicts with api#9: f, f, f and 2 more");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The temporary folder of a check has no build files, so the setup runs there too (P-64).
#[test]
fn the_setup_runs_in_the_temporary_folder_of_a_check() {
    let (dir, repo, _) = pair("merge-setup");
    let limit = std::time::Duration::from_secs(20);
    let mut r = request(&dir, &repo, None, "test -f ready");
    r.setup = Some(("exit 4".into(), limit));
    let before = git(&repo, &["rev-parse", "main"]);
    assert!(run_merge(&r).unwrap_err().to_string().starts_with("setup failed (exit 4"));
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    r.setup = Some(("touch ready".into(), limit));
    assert!(matches!(run_merge(&r).unwrap(), Outcome::Merged(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

fn order(repo: &Path, card: i64) -> MergeOrder {
    MergeOrder {
        target: "main".into(),
        kind: MergeKind::Merge,
        message: format!("card {card}"),
        delete_branch: true,
        branch_commit: merge::branch_commit(repo, &format!("kartaro/api-{card}")).unwrap(),
    }
}

/// A project with `n` cards in review. The branch of card `i` adds the file `f<i>`.
fn queue_of(name: &str, n: i64) -> (PathBuf, PathBuf, Service, dispatch::Dispatcher) {
    let (dir, repo) = repo(name);
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, max_parallel: 9, ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    for i in 1..=n {
        s.create_task(&Actor::Human, "api", NewTask { title: format!("t{i}"), ..Default::default() }).unwrap();
    }
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    d.tick(&mut s, &config::Config::default());
    for i in 1..=n {
        commit(&dir.join(format!("worktrees/api-{i}")), &format!("f{i}"), "x\n");
        let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
        s.update_task(&Actor::Human, &format!("api#{i}"), up).unwrap();
    }
    s.settle_runs(|_| false).unwrap();
    (dir, repo, s, d)
}

fn status(s: &Service, card: i64) -> Status {
    s.task(&format!("api#{card}")).unwrap().status
}

/// The queue merges one card after the other. A card that does not fit goes back to `todo` (P-67).
#[test]
fn the_queue_merges_the_cards_in_order() {
    let (dir, repo, mut s, _d) = queue_of("queue", 4);
    // Card 2 changes the same file as card 1. The cards 1 and 3 pass alone and fail together.
    commit(&dir.join("worktrees/api-2"), "f1", "other\n");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem {
            command: ("if [ -f f1 ] && [ -f f3 ]; then echo both; exit 7; fi").to_string(),
            timeout_s: 20,
        }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let agent = Actor::Agent("claude".into());
    assert!(s.queue_merge(&agent, "api#1", &order(&repo, 1)).is_err());
    assert!(s.unqueue_merge(&agent, "api#1").is_err());
    let empty = MergeOrder { message: " ".into(), ..order(&repo, 1) };
    assert!(s.queue_merge(&Actor::Human, "api#1", &empty).is_err());
    for i in 1..=4 {
        s.queue_merge(&Actor::Human, &format!("api#{i}"), &order(&repo, i)).unwrap();
    }
    let names: Vec<_> = s.merge_queue().unwrap().into_iter().map(|q| q.reference).collect();
    assert_eq!(names, ["api#1", "api#2", "api#3", "api#4"]);
    let from = s.last_seq().unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!([1, 2, 3, 4].map(|i| status(&s, i)), [Status::Done, Status::Todo, Status::Todo, Status::Done]);
    assert!(s.merge_queue().unwrap().is_empty());
    assert!(repo.join("f1").exists() && repo.join("f4").exists() && !repo.join("f3").exists());
    let comments = |r: &str| s.task_detail(r).unwrap().comment_list.pop().unwrap().body;
    assert!(comments("api#2").contains("has a conflict with `main`"));
    assert!(comments("api#3").contains("both"));
    let changes = s.task_detail("api#2").unwrap().changes;
    assert!(changes.iter().any(|c| c.field == "merge" && c.new_value == "not merged: conflict with main"));
    let events = s.events_since(from).unwrap().unwrap();
    assert_eq!(events.iter().filter(|e| e.kind == "merge.failed").count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The merge queue runs the check list with the mode of the project (P-c165).
#[test]
fn the_queue_merge_uses_the_parallel_mode() {
    let (dir, repo, mut s, _d) = queue_of("queue-parallel", 1);
    let (a, b) = (dir.join("a"), dir.join("b"));
    let commands = [
        CheckItem {
            command: format!("touch '{}'; while [ ! -f '{}' ]; do sleep 0.05; done", a.display(), b.display()),
            timeout_s: 10,
        },
        CheckItem {
            command: format!("touch '{}'; while [ ! -f '{}' ]; do sleep 0.05; done", b.display(), a.display()),
            timeout_s: 10,
        },
    ];
    s.set_check(&Actor::Human, "api", &commands, CheckMode::Parallel, kartaro_core::CheckOnFailure::Stop).unwrap();
    s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(status(&s, 1), Status::Done);
    let d = s.task_detail("api#1").unwrap();
    let logs: Vec<_> = d.logs.iter().filter(|l| l.body.starts_with("check ")).collect();
    assert_eq!(logs.len(), 1, "{:?}", d.logs);
    assert!(logs[0].body.starts_with("check passed\n✓ touch '"), "{}", logs[0].body);
    assert!(!logs[0].body.contains("not run") && !logs[0].body.contains("stopped"), "{}", logs[0].body);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pass and a failure of the queue check each add one work log entry with all commands (P-c162).
#[test]
fn the_queue_logs_each_check_run_with_all_commands() {
    let (dir, repo, mut s, _d) = queue_of("queue-logs", 2);
    s.set_check(
        &Actor::Human,
        "api",
        &[
            CheckItem { command: "test ! -f f2".into(), timeout_s: 20 },
            CheckItem { command: "echo after".into(), timeout_s: 20 },
        ],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    for i in 1..=2 {
        s.queue_merge(&Actor::Human, &format!("api#{i}"), &order(&repo, i)).unwrap();
    }
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!([status(&s, 1), status(&s, 2)], [Status::Done, Status::Todo]);

    let d1 = s.task_detail("api#1").unwrap();
    let logs1: Vec<_> = d1.logs.iter().filter(|l| l.body.starts_with("check ")).collect();
    assert_eq!(logs1.len(), 1, "{:?}", d1.logs);
    assert!(logs1[0].body.starts_with("check passed\n✓ test ! -f f2: passed ("), "{}", logs1[0].body);
    assert!(logs1[0].body.contains("\n✓ echo after: passed ("), "{}", logs1[0].body);
    assert_eq!((logs1[0].author_kind.as_str(), logs1[0].author.as_str()), ("agent", "kartaro"));

    let d2 = s.task_detail("api#2").unwrap();
    let logs2: Vec<_> = d2.logs.iter().filter(|l| l.body.starts_with("check ")).collect();
    assert_eq!(logs2.len(), 1, "{:?}", d2.logs);
    assert!(logs2[0].body.starts_with("check failed\n✗ test ! -f f2: failed (exit 1, "), "{}", logs2[0].body);
    assert!(logs2[0].body.contains("\n– echo after: not run"), "{}", logs2[0].body);
    assert_eq!((logs2[0].author_kind.as_str(), logs2[0].author.as_str()), ("agent", "kartaro"));
    let comment = &d2.comment_list.last().unwrap().body;
    assert!(comment.contains("✗ test ! -f f2: failed") && comment.contains("– echo after: not run"), "{comment}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A check that passed on the way to review does not add a second entry (P-c162).
#[test]
fn a_passed_check_before_the_merge_does_not_log_again() {
    let (dir, repo) = repo("queue-passed");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command: "exit 7".into(), timeout_s: 20 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    commit(&folder, "one", "1");
    let tip = git(&folder, &["rev-parse", "HEAD"]);
    let spec = CodeSpec::Branch { branch: "kartaro/api-1".into(), base: "main".into() };
    let code = Some(CodeChange::Round(repo::snapshot(&folder, &spec).unwrap()));
    let up = TaskUpdate { status: Some(Status::Review), code, check: Some(3), ..Default::default() };
    s.update_task(&Actor::Agent("claude".into()), "api#1", up).unwrap();
    s.settle_runs(|_| false).unwrap();
    let order = MergeOrder {
        target: "main".into(),
        kind: MergeKind::Merge,
        message: "m".into(),
        delete_branch: true,
        branch_commit: tip,
    };
    s.queue_merge(&Actor::Human, "api#1", &order).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(status(&s, 1), Status::Done);
    let logs = s.task_detail("api#1").unwrap().logs;
    assert!(
        logs.iter().all(|l| !l.body.starts_with("check passed") && !l.body.starts_with("check failed")),
        "{logs:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A check that ended before the merge was refused still adds its entry (P-c162).
#[test]
fn a_passed_check_before_a_refused_merge_is_logged() {
    let (dir, repo, mut s, _d) = queue_of("queue-refused", 2);
    let branch = "kartaro/api-1";
    let old = git(&repo, &["rev-parse", branch]);
    let tree = git(&repo, &["rev-parse", &format!("{old}^{{tree}}")]);
    let command = format!(
        "new=$(git -C '{0}' commit-tree '{1}' -p '{2}' -m changed) && git -C '{0}' update-ref refs/heads/{3} $new",
        repo.display(),
        tree,
        old,
        branch
    );
    s.set_check(
        &Actor::Human,
        "api",
        &[CheckItem { command, timeout_s: 20 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(status(&s, 1), Status::Review);
    let queue = s.merge_queue().unwrap();
    assert_eq!(queue.len(), 1, "{queue:?}");
    assert!(queue[0].reason.contains("changed after the approval"), "{}", queue[0].reason);
    let logs: Vec<_> =
        s.task_detail("api#1").unwrap().logs.into_iter().filter(|l| l.body.starts_with("check passed")).collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(logs[0].body.contains(": passed ("), "{}", logs[0].body);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An approval is for one code and one stay in `review` (P-67).
#[test]
fn the_queue_does_not_merge_code_that_nobody_approved() {
    let (dir, repo, mut s, mut d) = queue_of("queue-old", 3);
    for i in 1..=3 {
        s.queue_merge(&Actor::Human, &format!("api#{i}"), &order(&repo, i)).unwrap();
    }
    commit(&dir.join("worktrees/api-1"), "late", "x");
    std::fs::write(dir.join("worktrees/api-2/dirty"), "x").unwrap();
    let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
    s.update_task(&Actor::Human, "api#3", to(Status::Todo)).unwrap();
    s.update_task(&Actor::Human, "api#3", to(Status::Review)).unwrap();
    assert_eq!(s.merge_queue().unwrap().len(), 2, "the old approval of api#3 is not valid");
    let before = git(&repo, &["rev-parse", "main"]);
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    let reasons: Vec<_> = s.merge_queue().unwrap().into_iter().map(|q| q.reason).collect();
    assert!(reasons[0].contains("changed after the approval"), "{reasons:?}");
    assert!(reasons[1].contains("changes with no commit"), "{reasons:?}");
    assert_eq!([1, 2, 3].map(|i| status(&s, i)), [Status::Review; 3]);
    // The queue does not try these cards again, so the dispatcher has no work for them.
    assert_eq!(d.tick(&mut s, &config::Config::default()).errors, Vec::<String>::new());
    // A new approval replaces the old one.
    s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(status(&s, 1), Status::Done);
    s.unqueue_merge(&Actor::Human, "api#2").unwrap();
    assert!(s.merge_queue().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Remove from queue" stops the check. A second process does nothing. A crash after the merge loses nothing.
#[test]
fn a_removal_a_second_process_and_a_crash_of_the_queue() {
    let (dir, repo, mut s, _d) = queue_of("queue-stop", 2);
    let began = dir.join("began");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: format!("touch '{}'; sleep 30", began.display()), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).unwrap();
    let start = std::time::Instant::now();
    std::thread::scope(|t| {
        let work = t.spawn(|| {
            let mut own = Service::open(&dir.join("kartaro.db")).unwrap();
            dispatch::exec_merges(&mut own, &dir, "api").unwrap();
        });
        while !began.exists() && !work.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(s.merge_queue().unwrap()[0].working);
        assert!(s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).is_err());
        s.queue_merge(&Actor::Human, "api#2", &order(&repo, 2)).unwrap();
        dispatch::exec_merges(&mut s, &dir, "api").unwrap();
        assert_eq!(status(&s, 2), Status::Review, "the first process has the queue");
        s.unqueue_merge(&Actor::Human, "api#2").unwrap();
        s.unqueue_merge(&Actor::Human, "api#1").unwrap();
        work.join().unwrap();
    });
    assert!(start.elapsed() < std::time::Duration::from_secs(25));
    assert_eq!(status(&s, 1), Status::Review);
    assert!(
        s.task_detail("api#1").unwrap().logs.iter().all(|l| !l.body.starts_with("check ")),
        "a stopped check must add no entry"
    );

    // The human moves the card during its check. The old approval does not hold the project.
    std::fs::remove_file(&began).unwrap();
    s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).unwrap();
    std::thread::scope(|t| {
        let work = t.spawn(|| {
            let mut own = Service::open(&dir.join("kartaro.db")).unwrap();
            dispatch::exec_merges(&mut own, &dir, "api").unwrap();
        });
        while !began.exists() && !work.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
        s.update_task(&Actor::Human, "api#1", to(Status::Backlog)).unwrap();
        work.join().unwrap();
        s.update_task(&Actor::Human, "api#1", to(Status::Review)).unwrap();
    });
    assert!(
        s.task_detail("api#1").unwrap().logs.iter().all(|l| !l.body.starts_with("check ")),
        "a stop of the card must add no entry"
    );
    let host = |delivery| ForgeSettings {
        kind: Some(ForgeKind::GitLab),
        host: "gitlab.com".into(),
        path: "g/api".into(),
        delivery,
        ..Default::default()
    };
    s.set_forge(&Actor::Human, "api", host(Delivery::Request)).unwrap();
    s.set_forge(&Actor::Human, "api", host(Delivery::Local)).unwrap();

    // The state of a crash between the merge and its save: the code is in `main`, the card is in the queue.
    s.queue_merge(&Actor::Human, "api#1", &order(&repo, 1)).unwrap();
    merge::merge(&repo, "kartaro/api-1", "main", MergeKind::Merge, "m").unwrap();
    let merged = git(&repo, &["rev-parse", "main"]);
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!((status(&s, 1), git(&repo, &["rev-parse", "main"])), (Status::Done, merged));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The digest has the work of the agents and of the queue, not the moves of the human (P-68).
#[test]
fn the_digest_shows_what_happened_in_a_time() {
    let (dir, repo, mut s, _d) = queue_of("digest", 5);
    let start = now() - 60;
    let end = now() + 60;
    assert!(s.digest(start - 100, start).unwrap().is_empty());
    let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
    let agent = Actor::Agent("claude".into());
    // Card 1 merges in the queue, card 2 has a conflict, the human moves card 3, an agent sends card 4 to review.
    commit(&dir.join("worktrees/api-2"), "f1", "other\n");
    for i in 1..=2 {
        s.queue_merge(&Actor::Human, &format!("api#{i}"), &order(&repo, i)).unwrap();
    }
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    s.update_task(&Actor::Human, "api#3", to(Status::Done)).unwrap();
    s.update_task(&Actor::Human, "api#4", to(Status::Todo)).unwrap();
    s.update_task(&agent, "api#4", to(Status::Doing)).unwrap();
    let sent = TaskUpdate { code: Some(CodeChange::None), ..to(Status::Review) };
    s.update_task(&agent, "api#4", sent).unwrap();
    // The run of card 6 fails.
    s.create_task(&Actor::Human, "api", NewTask { title: "t6".into(), ..Default::default() }).unwrap();
    let c = s.run_candidates("api").unwrap().into_iter().find(|c| c.reference == "api#6").unwrap();
    let run = s.claim_run(&c, &config::Config::default()).unwrap().unwrap();
    s.end_run(run.id, "exit 1").unwrap();
    s.settle_runs(|_| false).unwrap();

    let d = s.digest(start, end).unwrap();
    let refs = |l: &[DigestItem]| l.iter().map(|i| i.reference.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(refs(&d.finished), ["api#1"]);
    assert_eq!(refs(&d.failed), ["api#6", "api#2"]);
    assert_eq!(d.failed[1].detail, "not merged: conflict with main");
    assert_eq!(refs(&d.review), ["api#4"]);
    assert!(d.text().starts_with("1 finished · 2 failed · 1 to review"), "{}", d.text());
    assert!(s.digest(end, end + 60).unwrap().is_empty());
    // A solved failure goes away. An archived project is not in the digest.
    s.update_task(&Actor::Human, "api#2", to(Status::Review)).unwrap();
    assert_eq!(refs(&s.digest(start, end).unwrap().failed), ["api#6"]);
    s.archive_project("api", true).unwrap();
    assert!(s.digest(start, end).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The agent of the workflow finished the card `r`: the card has a commit and is in Done.
fn finish_card(s: &mut Service, d: &mut dispatch::Dispatcher, r: &str, file: &str, text: &str) -> Run {
    let (run, _) = d.tick(s, &config::Config::default()).started.remove(0);
    assert_eq!(run.reference, r);
    commit(Path::new(run.folder.as_ref().unwrap()), file, text);
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    assert!(s.review_branches().unwrap().is_empty(), "the branch merges with the plan");
    assert!(s.can_merge(r).unwrap_err().to_string().ends_with("merges with its plan"));
    s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    run
}

#[test]
fn a_plan_with_one_agent_has_one_branch_and_one_merge() {
    let (dir, repo) = repo("plan");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = [
        PlanItem { title: "a".into(), ..Default::default() },
        PlanItem { title: "b".into(), waits_on: vec![1], ..Default::default() },
    ];
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    let after = NewTask { title: "after".into(), waits_on: vec!["api#2".into()], ..Default::default() };
    s.create_task(&Actor::Human, "api", after).unwrap();
    assert!(s.can_merge_plan(id).unwrap_err().to_string().contains("2 cards that are not finished"));
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let config = config::Config::default();
    let branch = format!("kartaro/api-plan{id}");

    // The second card depends on the first one. It needs no merge, and has the same folder and branch.
    let a = finish_card(&mut s, &mut d, "api#1", "b", "one\n");
    let folder = PathBuf::from(a.folder.clone().unwrap());
    assert_eq!(a.branch.as_deref(), Some(branch.as_str()));
    let b = finish_card(&mut s, &mut d, "api#2", "c", "two\n");
    assert_eq!((&b.folder, &b.branch), (&a.folder, &a.branch));
    assert!(folder.join("b").is_file());
    let detail = s.task_detail("api#2").unwrap();
    assert_eq!(detail.plan.unwrap().branch, Some(branch.clone()));
    // A card out of the plan waits for the merge of the plan.
    let blocked = |s: &Service| dispatch::queue(s, "api", &config).unwrap().remove(0).blocked;
    assert_eq!(blocked(&s), Some(format!("merge {branch} first")));

    // A code round with the branch would show all the cards.
    let spec = CodeSpec::Branch { branch: branch.clone(), base: "main".into() };
    let snap = kartaro_core::repo::snapshot(&repo, &spec).unwrap();
    let up = TaskUpdate { code: Some(CodeChange::Round(snap)), ..Default::default() };
    let error = s.update_task(&Actor::Human, "api#2", up).unwrap_err().to_string();
    assert_eq!(error, "send code with commits: the branch has all the cards of the plan");

    // A conflict makes a new card for the same agent. The merge waits for it.
    let card = s.can_merge_plan(id).unwrap();
    assert_eq!(card.branch, branch);
    let project = s.task("api#1").unwrap().project_id;
    let open = |s: &Service| s.project_plans(project).unwrap().remove(0).merge.is_some();
    assert!(open(&s));
    commit(&repo, "b", "other\n");
    let preview = merge::preview(&repo, &branch, "main").unwrap();
    assert_eq!(preview.conflicts, ["b"]);
    let text = merge::conflict_comment("the plan", "main", &preview.conflicts);
    let fix = s.add_plan_card(&Actor::Human, id, "Fix the merge of the plan", &text).unwrap();
    assert!(!open(&s));
    assert!(s.finish_plan_merge(&Actor::Human, id, &merged_none(&branch), true).is_err());
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    assert_eq!((run.reference.as_str(), run.folder.as_ref()), (fix.reference.as_str(), a.folder.as_ref()));
    assert!(s.can_merge_plan(id).is_err());
    let _ = Command::new("git").arg("-C").arg(&folder).args(["merge", "-q", "main"]).output().unwrap();
    commit(&folder, "b", "both\n");
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, &fix.reference, TaskUpdate { status: Some(Status::Done), ..Default::default() })
        .unwrap();

    // One squash has all the cards. An agent cannot merge.
    let (check, passed) = s.check_for_plan_merge(id).unwrap();
    assert_eq!((check, passed), (None, None));
    let merged = merge::merge(&repo, &branch, "main", MergeKind::Squash, "The plan").unwrap();
    assert!(s.finish_plan_merge(&Actor::Agent("claude".into()), id, &merged, true).is_err());
    s.finish_plan_merge(&Actor::Human, id, &merged, true).unwrap();
    assert!(!open(&s));
    assert!(repo.join("c").is_file());
    assert_eq!(s.last_merge("api", 1).unwrap(), s.last_merge("api", 2).unwrap());
    // The folder and the branch go away, and the card that waited starts in its own worktree.
    let started = d.tick(&mut s, &config).started;
    assert_eq!(started[0].0.branch.as_deref(), Some("kartaro/api-3"));
    assert!(!folder.exists());
    d.tick(&mut s, &config);
    assert_eq!(merge::branch_commit(&repo, &branch), None);
    assert!(s.old_branches().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The result of a merge that did not occur.
fn merged_none(branch: &str) -> merge::Merged {
    merge::Merged {
        branch: branch.into(),
        branch_commit: "x".into(),
        target: "main".into(),
        commit: "x".into(),
        new_commit: false,
        kind: MergeKind::Merge,
        check: MergeCheck::None,
    }
}

#[test]
fn a_card_of_a_plan_needs_its_dependency_in_the_branch_of_the_plan() {
    let (dir, repo) = repo("plan-base");
    // `api#1` has its own worktree.
    let (mut s, mut d, folder) = project(&dir, &repo, "main");
    s.update_task(&Actor::Human, "api#2", TaskUpdate { status: Some(Status::Backlog), ..Default::default() }).unwrap();
    commit(&folder, "own", "x\n");
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = ["a", "b"].map(|t| PlanItem { title: t.into(), ..Default::default() });
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    let run = finish_card(&mut s, &mut d, "api#3", "b", "one\n");
    let plan = PathBuf::from(run.folder.unwrap());
    let up = TaskUpdate { waits_on: Some(vec!["api#1".into()]), ..Default::default() };
    s.update_task(&Actor::Human, "api#4", up).unwrap();
    review(&mut s);
    let merged = merge::merge(&repo, "kartaro/api-1", "main", MergeKind::Merge, "one").unwrap();
    s.finish_merge(&Actor::Human, "api#1", &merged, false).unwrap();
    let blocked = |s: &Service| dispatch::queue(s, "api", &config::Config::default()).unwrap().remove(0).blocked;
    assert_eq!(blocked(&s), Some(format!("merge main into kartaro/api-plan{id} first")));
    // The folder stays while the plan has a card that is not finished.
    assert!(d.tick(&mut s, &config::Config::default()).started.is_empty());
    assert!(plan.is_dir());
    git(&plan, &["merge", "-q", "main"]);
    let (next, _) = d.tick(&mut s, &config::Config::default()).started.remove(0);
    assert_eq!((next.reference.as_str(), next.folder.map(PathBuf::from)), ("api#4", Some(plan)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_waits_for_the_merge_of_the_other_plan() {
    for same_agent in [true, false] {
        let (dir, repo) = repo(&format!("plan-waits-{same_agent}"));
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        s.create_project("api", "API").unwrap();
        s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
        let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
        let wf =
            Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
        s.set_workflow(&Actor::Human, "api", wf).unwrap();
        let mut plan = |title: &str| {
            let id = s.start_plan(&Actor::Human, "api", title, AgentChoice::of("claude")).unwrap().id;
            let items = [PlanItem { title: title.into(), ..Default::default() }];
            s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
            s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, same_agent).unwrap();
            id
        };
        let (first, second) = (plan("a"), plan("b"));
        s.set_plan_waits(&Actor::Human, second, &[first]).unwrap();
        let config = config::Config::default();
        let blocked = |s: &Service| {
            let list = dispatch::queue(s, "api", &config).unwrap();
            let id = s.task("api#2").unwrap().id;
            list.into_iter().find(|c| c.task_id == id).unwrap().blocked
        };
        assert_eq!(blocked(&s), Some(format!("api#2 waits on plan #{first}")));

        let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        let (run, _) = d.tick(&mut s, &config).started.remove(0);
        assert_eq!(run.reference, "api#1");
        let progress = s
            .project_plans(s.task("api#1").unwrap().project_id)
            .unwrap()
            .into_iter()
            .find(|p| p.plan.id == first)
            .unwrap();
        let plan_branch = format!("kartaro/api-plan{first}");
        let expected_branch = if same_agent { None } else { Some(plan_branch.clone()) };
        assert_eq!(progress.branch, expected_branch);
        commit(Path::new(run.folder.as_ref().unwrap()), "b", "one\n");
        s.end_run(run.id, "").unwrap();
        let branch = run.branch.unwrap();
        let done = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        if same_agent {
            s.update_task(&Actor::Human, "api#1", done).unwrap();
            assert_eq!(blocked(&s), Some(format!("merge {branch} first")));
            merge::merge(&repo, &branch, "main", MergeKind::Merge, "one").unwrap();
        } else {
            merge::merge(&repo, &branch, &plan_branch, MergeKind::Merge, "one").unwrap();
            s.update_task(&Actor::Human, "api#1", done).unwrap();
            assert_eq!(blocked(&s), Some(format!("merge {plan_branch} first")));
            merge::merge(&repo, &plan_branch, "main", MergeKind::Merge, "one").unwrap();
        }
        assert_eq!(blocked(&s), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A card of a plan with many agents merges into the branch of the plan (P-152). The target and type
/// are fixed. The prefs of the project do not change. A conflict names both branches.
#[test]
fn a_card_of_a_plan_with_many_agents_merges_into_the_branch_of_the_plan() {
    let (dir, repo) = repo("plan-shared");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow {
        work,
        concurrency: Concurrency::Worktree,
        max_parallel: 9,
        base_branch: "main".into(),
        // A card of the plan has a merge commit all the same.
        merge_kind: MergeKind::Squash,
        ..Default::default()
    };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = ["a", "b"].map(|title| PlanItem { title: title.into(), ..Default::default() });
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute("UPDATE projects SET merge_prefs = '{\"target\":\"main\"}' WHERE key = 'api'", [])
        .unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let config = config::Config::default();
    let started = d.tick(&mut s, &config).started;
    assert_eq!(started.len(), 2);
    for (run, text) in started.iter().zip(["one-from-1\n", "one-from-2\n"]) {
        commit(Path::new(run.0.folder.as_ref().unwrap()), "a", text);
        s.end_run(run.0.id, "").unwrap();
    }
    for r in ["api#1", "api#2"] {
        s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    }
    let plan_branch = format!("kartaro/api-plan{id}");
    let commit = merge::branch_commit(&repo, "kartaro/api-1").unwrap();
    let bad = MergeOrder {
        target: "main".into(),
        kind: MergeKind::Merge,
        message: "m".into(),
        delete_branch: true,
        branch_commit: commit.clone(),
    };
    let e = s.queue_merge(&Actor::Human, "api#1", &bad).unwrap_err().to_string();
    assert_eq!(e, format!("api#1 merges into the branch of its plan: {plan_branch}"));
    let squash = MergeOrder { target: plan_branch.clone(), kind: MergeKind::Squash, ..bad };
    let e = s.queue_merge(&Actor::Human, "api#1", &squash).unwrap_err().to_string();
    assert_eq!(e, "api#1 merges into the branch of its plan with a merge commit");
    assert!(s.can_merge("api#1").is_ok());
    assert!(s.queue_plan_card(&Actor::Agent("claude".into()), "api#1", &commit).is_err());
    s.queue_plan_card(&Actor::Human, "api#1", &commit).unwrap();
    let commit2 = merge::branch_commit(&repo, "kartaro/api-2").unwrap();
    s.queue_plan_card(&Actor::Human, "api#2", &commit2).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!([status(&s, 1), status(&s, 2)], [Status::Done, Status::Todo]);
    let last = s.last_merge("api", 1).unwrap().unwrap();
    assert_eq!(last.target, plan_branch);
    assert!(merge::branch_commit(&repo, &plan_branch).is_some());
    assert!(!std::fs::read_to_string(repo.join("a")).unwrap().contains("one-from-1"));
    assert_eq!(s.merge_prefs("api").unwrap().target, "main");
    let body = s.task_detail("api#2").unwrap().comment_list.pop().unwrap().body;
    assert!(body.contains(&format!("`{plan_branch}`")), "{body}");
    assert!(body.contains("`kartaro/api-2`"), "{body}");
    assert!(body.contains(&format!("The agent does not change `{plan_branch}`.")), "{body}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A failed check sends a card of a plan with many agents to `todo`. The comment names both branches
/// and tells the agent not to change the branch of the plan (P-152).
#[test]
fn the_check_of_a_card_of_a_plan_with_many_agents_names_both_branches() {
    let (dir, repo) = repo("plan-shared-check");
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("echo failed-check; exit 7").to_string(), timeout_s: 20 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let config = config::Config::default();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    commit(Path::new(run.folder.as_ref().unwrap()), "b", "one\n");
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let commit = merge::branch_commit(&repo, "kartaro/api-1").unwrap();
    s.queue_plan_card(&Actor::Human, "api#1", &commit).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(status(&s, 1), Status::Todo);
    let plan_branch = format!("kartaro/api-plan{id}");
    let body = s.task_detail("api#1").unwrap().comment_list.pop().unwrap().body;
    assert!(body.contains("failed-check") && body.contains("exit 7"), "{body}");
    assert!(body.contains(&format!("`{plan_branch}`")), "{body}");
    assert!(body.contains("`kartaro/api-1`"), "{body}");
    assert!(body.contains(&format!("The agent does not change `{plan_branch}`.")), "{body}");
    assert!(merge::branch_commit(&repo, &plan_branch).is_some());
    assert!(!repo.join("b").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project with a plan with many agents (P-152). The approval sets the flow.
fn shared_setup(dir: &Path, repo: &Path, titles: &[&str], parallel: i64) -> (Service, dispatch::Dispatcher, i64) {
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow {
        work,
        concurrency: Concurrency::Worktree,
        max_parallel: parallel,
        base_branch: "main".into(),
        ..Default::default()
    };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items: Vec<PlanItem> = titles.iter().map(|t| PlanItem { title: (*t).into(), ..Default::default() }).collect();
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    let d = dispatch::Dispatcher::new(dir.to_path_buf(), platform::posix_program("true"), true, None);
    (s, d, id)
}

fn branch_of(reference: &str) -> String {
    format!("kartaro/{}", reference.replace('#', "-"))
}

fn review_and_merge_card(
    s: &mut Service,
    d: &mut dispatch::Dispatcher,
    dir: &Path,
    repo: &Path,
    reference: &str,
    file: &str,
    text: &str,
) {
    let run =
        d.tick(s, &config::Config::default()).started.into_iter().find(|(r, _)| r.reference == reference).unwrap().0;
    let folder = PathBuf::from(run.folder.unwrap());
    commit(&folder, file, text);
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, reference, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let sha = merge::branch_commit(repo, &branch_of(reference)).unwrap();
    s.queue_plan_card(&Actor::Human, reference, &sha).unwrap();
    dispatch::exec_merges(s, dir, "api").unwrap();
    assert_eq!(status(s, s.task(reference).unwrap().number), Status::Done);
}

#[test]
fn a_shared_plan_waits_for_its_cards_its_agents_and_its_code() {
    let (dir, repo_path) = repo("shared-check");
    let (mut s, mut d, id) = shared_setup(&dir, &repo_path, &["a", "b"], 9);
    let config = config::Config::default();
    assert!(s.can_merge_plan(id).unwrap_err().to_string().contains("2 cards that are not finished"));
    let started = d.tick(&mut s, &config).started;
    assert_eq!(started.len(), 2);
    // A card in done without a merge into the plan branch stops the merge, and the error names it.
    let run = started.iter().find(|(r, _)| r.reference == "api#1").unwrap().0.clone();
    let other = started.iter().find(|(r, _)| r.reference == "api#2").unwrap().0.clone();
    s.end_run(other.id, "").unwrap();
    let folder = PathBuf::from(run.folder.clone().unwrap());
    commit(&folder, "one", "1\n");
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let spec = CodeSpec::Branch { branch: branch_of("api#1"), base: "main".into() };
    let snap = repo::snapshot(&repo_path, &spec).unwrap();
    let up = TaskUpdate { code: Some(CodeChange::Round(snap)), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    s.update_task(&Actor::Human, "api#2", TaskUpdate { status: Some(Status::Archived), ..Default::default() }).unwrap();
    let e = s.can_merge_plan(id).unwrap_err().to_string();
    assert!(e.contains("api#1") && e.contains("not in the branch of the plan"), "{e}");
    let plan_branch = format!("kartaro/api-plan{id}");
    let progress = s.project_plans(s.task("api#1").unwrap().project_id).unwrap().remove(0);
    assert_eq!(progress.branch.as_deref(), Some(plan_branch.as_str()));
    assert_eq!(progress.merge_blocked, e);
    assert_eq!(s.shared_plan_branch_of("api#1").unwrap().as_deref(), Some(plan_branch.as_str()));
    // The base of the code of a card is the branch of the plan (P-155).
    assert_eq!(s.code_base("api#1", &branch_of("api#1")).unwrap().as_deref(), Some(plan_branch.as_str()));
    // A round sent as commits has no branch. The worktree of the card gives the branch.
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let sha = merge::branch_commit(&repo_path, &branch_of("api#1")).unwrap();
    let snap = repo::snapshot(&folder, &CodeSpec::Commits(vec![sha])).unwrap();
    let up = TaskUpdate { code: Some(CodeChange::Round(snap)), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    let e = s.can_merge_plan(id).unwrap_err().to_string();
    assert_eq!(e, "the code of api#1 is not in the branch of the plan");

    // An archived card does not stop the merge.
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Archived), ..Default::default() }).unwrap();
    assert!(s.can_merge_plan(id).is_ok());

    // An active agent stops the merge.
    let (dir2, repo2) = repo("shared-active");
    let (mut s2, mut d2, id2) = shared_setup(&dir2, &repo2, &["a"], 1);
    let _ = d2.tick(&mut s2, &config);
    // The workflow refuses done while an agent works. Set the status directly to test the plan check.
    rusqlite::Connection::open(dir2.join("kartaro.db"))
        .unwrap()
        .execute(
            "UPDATE tasks SET status = 'done' WHERE project_id = (SELECT id FROM projects WHERE key = 'api') AND number = 1",
            [],
        )
        .unwrap();
    let e = s2.can_merge_plan(id2).unwrap_err().to_string();
    assert_eq!(e, format!("an agent still works on plan {id2}"));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[test]
fn a_shared_plan_merge_includes_archived_cards_and_waits_for_card_merges() {
    let (dir, repo) = repo("shared-merge");
    let (mut s, mut d, id) = shared_setup(&dir, &repo, &["a", "b"], 9);
    let config = config::Config::default();
    let started = d.tick(&mut s, &config).started;
    for (i, run) in started.iter().enumerate() {
        let (run, file, text) = (&run.0, ["one", "two"][i], ["1\n", "2\n"][i]);
        commit(Path::new(run.folder.as_ref().unwrap()), file, text);
        s.end_run(run.id, "").unwrap();
    }
    for r in ["api#1", "api#2"] {
        s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    }
    let plan_branch = format!("kartaro/api-plan{id}");
    let sha1 = merge::branch_commit(&repo, &branch_of("api#1")).unwrap();
    s.queue_plan_card(&Actor::Human, "api#1", &sha1).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(s.can_merge_plan(id).unwrap_err().to_string(), format!("plan {id} has 1 cards that are not finished"));
    let sha2 = merge::branch_commit(&repo, &branch_of("api#2")).unwrap();
    s.queue_plan_card(&Actor::Human, "api#2", &sha2).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    s.update_task(&Actor::Human, "api#2", TaskUpdate { status: Some(Status::Archived), ..Default::default() }).unwrap();
    let branch = s.can_merge_plan(id).unwrap();
    assert_eq!(branch.branch, plan_branch);
    assert!(branch.folder.is_none());
    let merged = merge::merge(&repo, &plan_branch, "main", MergeKind::Merge, "the plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, false).unwrap();
    assert!(repo.join("one").is_file() && repo.join("two").is_file());
    for n in [1, 2] {
        assert_eq!(s.last_merge("api", n).unwrap().unwrap().target, "main");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_merge_logs_the_check_on_each_card() {
    let (dir, repo) = repo("plan-check-log");
    let (mut s, mut d, id) = shared_setup(&dir, &repo, &["a", "b"], 9);
    let config = config::Config::default();
    let started = d.tick(&mut s, &config).started;
    for (i, run) in started.iter().enumerate() {
        let (run, file, text) = (&run.0, ["one", "two"][i], ["1\n", "2\n"][i]);
        commit(Path::new(run.folder.as_ref().unwrap()), file, text);
        s.end_run(run.id, "").unwrap();
    }
    for r in ["api#1", "api#2"] {
        s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    }
    for r in ["api#1", "api#2"] {
        let sha = merge::branch_commit(&repo, &branch_of(r)).unwrap();
        s.queue_plan_card(&Actor::Human, r, &sha).unwrap();
    }
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!([status(&s, 1), status(&s, 2)], [Status::Done, Status::Done]);
    s.set_check(
        &Actor::Human,
        "api",
        &[
            CheckItem { command: "test -f one".into(), timeout_s: 20 },
            CheckItem { command: "echo plan-ok".into(), timeout_s: 20 },
        ],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let plan_branch = format!("kartaro/api-plan{id}");
    let commit = merge::branch_commit(&repo, &plan_branch).unwrap();
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute(
            "INSERT INTO plan_merges (plan_id, target, kind, message, branch_commit, approved_by, created_at) \
             VALUES (?1, 'main', 'merge', 'plan', ?2, '', ?3)",
            rusqlite::params![id, commit, now()],
        )
        .unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert!(repo.join("one").is_file() && repo.join("two").is_file());
    for r in ["api#1", "api#2"] {
        let logs: Vec<_> =
            s.task_detail(r).unwrap().logs.into_iter().filter(|l| l.body.starts_with("check ")).collect();
        assert_eq!(logs.len(), 1, "{r}: {logs:?}");
        assert!(logs[0].body.starts_with("check passed\n✓ test -f one: passed ("), "{}", logs[0].body);
        assert!(logs[0].body.contains("\n✓ echo plan-ok: passed ("), "{}", logs[0].body);
        assert_eq!((logs[0].author_kind.as_str(), logs[0].author.as_str()), ("agent", "kartaro"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_squash_after_the_plan_merge_recreates_the_plan_branch_without_a_conflict() {
    let (dir, repo) = repo("shared-squash");
    let (mut s, mut d, id) = shared_setup(&dir, &repo, &["a"], 1);
    let config = config::Config::default();
    review_and_merge_card(&mut s, &mut d, &dir, &repo, "api#1", "shared", "old\n");
    let plan_branch = format!("kartaro/api-plan{id}");
    let merged = merge::merge(&repo, &plan_branch, "main", MergeKind::Squash, "the plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, false).unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("shared")).unwrap(), "old\n");

    // An old card starts again in its own branch, made again from the base branch.
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Todo), ..Default::default() }).unwrap();
    let (run, _) = d.tick(&mut s, &config).started.remove(0);
    assert_eq!(run.reference, "api#1");
    assert_eq!(run.branch.as_deref(), Some(branch_of("api#1").as_str()));
    let folder = PathBuf::from(run.folder.unwrap());
    commit(&folder, "reopened", "yes\n");
    commit(&folder, "again", "yes\n");
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let sha = merge::branch_commit(&repo, &branch_of("api#1")).unwrap();
    s.queue_plan_card(&Actor::Human, "api#1", &sha).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    assert_eq!(status(&s, 1), Status::Done);

    // A new card starts from the current base branch too, and has no false conflict.
    let next = s.add_plan_card(&Actor::Human, id, "next", "").unwrap();
    let queue = dispatch::queue(&s, "api", &config).unwrap();
    let c = queue.iter().find(|c| c.reference == next.reference).unwrap();
    assert!(c.blocked.is_none(), "{:?} status {:?}", c.blocked, s.task(&next.reference).unwrap().status);
    let started = d.tick(&mut s, &config).started;
    assert!(!started.is_empty(), "no start; blocked {:?}", dispatch::queue(&s, "api", &config).unwrap());
    let (run, _) = started.into_iter().next().unwrap();
    assert_eq!(run.reference, next.reference);
    let folder = PathBuf::from(run.folder.unwrap());
    commit(&folder, "new", "new\n");
    commit(&folder, "shared", "new\n");
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, &next.reference, TaskUpdate { status: Some(Status::Review), ..Default::default() })
        .unwrap();
    let sha = merge::branch_commit(&repo, &branch_of(&next.reference)).unwrap();
    s.queue_plan_card(&Actor::Human, &next.reference, &sha).unwrap();
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    let merged = merge::merge(&repo, &plan_branch, "main", MergeKind::Squash, "the plan again").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, false).unwrap();
    assert!(repo.join("again").is_file() && repo.join("new").is_file());
    assert_eq!(std::fs::read_to_string(repo.join("shared")).unwrap(), "new\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_shared_plan_branch_with_extra_commits_stays_and_the_card_waits() {
    let (dir, repo) = repo("shared-extra");
    let (mut s, mut d, id) = shared_setup(&dir, &repo, &["a"], 1);
    let config = config::Config::default();
    review_and_merge_card(&mut s, &mut d, &dir, &repo, "api#1", "one", "old\n");
    let plan_branch = format!("kartaro/api-plan{id}");
    let merged = merge::merge(&repo, &plan_branch, "main", MergeKind::Squash, "the plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, true).unwrap();
    let tmp = dir.join("extra");
    git(&repo, &["worktree", "add", "-q", tmp.to_str().unwrap(), &plan_branch]);
    commit(&tmp, "extra", "x\n");
    let extra = git(&repo, &["rev-parse", &plan_branch]);
    git(&repo, &["worktree", "remove", "--force", tmp.to_str().unwrap()]);
    let next = s.add_plan_card(&Actor::Human, id, "next", "").unwrap();
    assert!(d.tick(&mut s, &config).started.is_empty());
    let queue = dispatch::queue(&s, "api", &config).unwrap();
    let c = queue.into_iter().find(|c| c.reference == next.reference).unwrap();
    let reason = c.blocked.unwrap();
    assert!(reason.contains(&plan_branch) && reason.contains("after the last merge of the plan"), "{reason}");
    assert_eq!(git(&repo, &["rev-parse", &plan_branch]), extra);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_external_dependency_waits_for_the_merge_of_the_plan() {
    let (dir, repo) = repo("shared-ext");
    let (mut s, mut d, id) = shared_setup(&dir, &repo, &["a"], 1);
    let config = config::Config::default();
    let ext = NewTask { title: "ext".into(), waits_on: vec!["api#1".into()], ..Default::default() };
    s.create_task(&Actor::Human, "api", ext).unwrap();
    review_and_merge_card(&mut s, &mut d, &dir, &repo, "api#1", "one", "old\n");
    let blocked = |s: &Service| {
        dispatch::queue(s, "api", &config).unwrap().into_iter().find(|c| c.reference == "api#2").unwrap().blocked
    };
    assert!(blocked(&s).is_some());
    let plan_branch = format!("kartaro/api-plan{id}");
    let merged = merge::merge(&repo, &plan_branch, "main", MergeKind::Merge, "the plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, false).unwrap();
    assert_eq!(blocked(&s), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cards_reopened_after_the_plan_merge_start_in_the_same_tick() {
    let (dir, repo) = repo("shared-reopen");
    let (mut s, mut d, id) = shared_setup(&dir, &repo, &["a", "b"], 9);
    let config = config::Config::default();
    let started = d.tick(&mut s, &config).started;
    assert_eq!(started.len(), 2);
    for (i, (run, _)) in started.iter().enumerate() {
        let folder = PathBuf::from(run.folder.clone().unwrap());
        commit(&folder, ["one", "two"][i], ["1\n", "2\n"][i]);
        s.end_run(run.id, "").unwrap();
    }
    for r in ["api#1", "api#2"] {
        s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    }
    for r in ["api#1", "api#2"] {
        let sha = merge::branch_commit(&repo, &branch_of(r)).unwrap();
        s.queue_plan_card(&Actor::Human, r, &sha).unwrap();
    }
    dispatch::exec_merges(&mut s, &dir, "api").unwrap();
    let plan_branch = format!("kartaro/api-plan{id}");
    let merged = merge::merge(&repo, &plan_branch, "main", MergeKind::Merge, "the plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, false).unwrap();
    for r in ["api#1", "api#2"] {
        s.update_task(&Actor::Human, r, TaskUpdate { status: Some(Status::Todo), ..Default::default() }).unwrap();
    }
    let mut next: Vec<String> = d.tick(&mut s, &config).started.into_iter().map(|(r, _)| r.reference).collect();
    next.sort();
    assert_eq!(next, ["api#1", "api#2"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The author of `api#1` commits `file`, sends its code to review and ends.
fn send(s: &mut Service, folder: &Path, file: &str) {
    commit(folder, file, "1");
    let spec = CodeSpec::Branch { branch: "kartaro/api-1".into(), base: "main".into() };
    let code = Some(CodeChange::Round(repo::snapshot(folder, &spec).unwrap()));
    let up = TaskUpdate { status: Some(Status::Review), code, ..Default::default() };
    let author = Actor::Agent("claude".into());
    assert_eq!(s.check_for(&author, "api#1", &up).unwrap(), None);
    s.update_task(&author, "api#1", up).unwrap();
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));
}

/// Turns on the rules `changes` and `review`.
fn all_rules(s: &mut Service) {
    let mut wf = s.workflow("api").unwrap();
    let rule = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    (wf.changes, wf.review, wf.max_runs) = (rule.clone(), rule, 20);
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
}

fn candidate(s: &Service) -> Candidate {
    let queue = dispatch::queue(s, "api", &config::Config::default()).unwrap();
    queue.into_iter().find(|c| c.reference == "api#1").unwrap()
}

#[test]
fn the_check_runs_after_the_move_and_before_the_reviewer() {
    let (dir, repo) = repo("later");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("test -f one").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    send(&mut s, &folder, "one");
    // The author still works in the worktree: the check waits.
    checks_with_board(&mut s, &dir, "api").unwrap();
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));
    s.settle_runs(|_| false).unwrap();
    assert_eq!(candidate(&s).blocked.as_deref(), Some("waits for the check"));
    // A step of the dispatcher starts the process of the check, not the reviewer.
    let mut tick = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    assert!(tick.tick(&mut s, &config::Config::default()).started.is_empty());
    // A second process for the same project ends at once.
    let lock = std::fs::File::create(dispatch::runs_dir(&dir).join("check-api.lock")).unwrap();
    lock.try_lock().unwrap();
    checks_with_board(&mut s, &dir, "api").unwrap();
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));
    // Not only a drop: a process that another test starts can hold a copy of the file for a moment.
    lock.unlock().unwrap();

    checks_with_board(&mut s, &dir, "api").unwrap();
    let task = s.task("api#1").unwrap();
    assert_eq!((task.status, task.checked, task.check), (Status::Review, true, None));
    let d = s.task_detail("api#1").unwrap();
    assert_eq!(d.logs.len(), 1, "{:?}", d.logs);
    assert!(d.logs[0].body.starts_with("check passed\n✓ test -f one: passed ("), "{:?}", d.logs);
    assert_eq!(d.logs[0].author, "kartaro");
    assert_eq!(candidate(&s).blocked, None);
    // The merge does not check the same commit again.
    assert_eq!(s.check_for_merge("api#1").unwrap().1, Some(git(&folder, &["rev-parse", "HEAD"])));
    assert_eq!(merge::current_branch(&folder).as_deref(), Some("kartaro/api-1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_check_returns_the_card_and_the_third_one_stops_it() {
    let (dir, repo) = repo("later-fails");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("echo broken; exit 3").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    for n in 1..=3 {
        send(&mut s, &folder, &format!("f{n}"));
        s.settle_runs(|_| false).unwrap();
        checks_with_board(&mut s, &dir, "api").unwrap();
        let d = s.task_detail("api#1").unwrap();
        assert_eq!(d.task.status, Status::Todo);
        assert!(matches!(&d.task.check, Some(RoundCheck::Failed(text)) if text.starts_with("check failed (exit 3, ")));
        assert_eq!(d.comment_list.len(), n);
        assert!(d.comment_list.last().unwrap().body.contains("broken"));
        assert!(d.comment_list.last().unwrap().body.starts_with("The code fails the check of the project."));
        assert!(d.comment_list.last().unwrap().body.contains("✗ echo broken; exit 3: failed (exit 3, "));
        assert_eq!(d.logs.len(), n, "{:?}", d.logs);
        assert!(
            d.logs
                .iter()
                .filter(|l| l.body.starts_with("check failed\n✗ echo broken; exit 3: failed (exit 3, "))
                .count()
                == n
        );
        assert!(d.logs.iter().all(|l| l.author == "kartaro"));
        let mut tick = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        let started = tick.tick(&mut s, &config::Config::default()).started;
        assert_eq!(started.iter().any(|(r, _)| r.task_id == d.task.id && r.rule == RuleKind::Changes), n < 3, "{n}");
    }
    let stopped = "check failed 3 times; select Run check again on the card";
    let c = candidate(&s);
    assert_eq!((c.blocked.as_deref(), c.at_limit), (Some(stopped), true));
    let id = s.task("api#1").unwrap().id;
    assert_eq!(s.stalled_cards().unwrap().get(&id).map(String::as_str), Some(stopped));

    // A move by the human starts the count again.
    for status in [Status::Backlog, Status::Todo] {
        s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(status), ..Default::default() }).unwrap();
    }
    assert_eq!(candidate(&s).blocked, None);
    assert!(s.stalled_cards().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    let again = s.rerun_check(&Actor::Human, "api#1").unwrap();
    assert_eq!((again.status, again.check), (Status::Review, Some(RoundCheck::Pending)));
    assert!(s.rerun_check(&Actor::Human, "api#1").is_err());
}

#[test]
fn a_check_after_the_move_with_two_failures_returns_the_card_one_time() {
    let (dir, repo) = repo("later-two-fails");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[
            CheckItem { command: "echo first-fail; exit 2".into(), timeout_s: 60 },
            CheckItem { command: "echo second-fail; exit 3".into(), timeout_s: 60 },
        ],
        CheckMode::Sequential,
        CheckOnFailure::RunAll,
    )
    .unwrap();
    all_rules(&mut s);
    for n in 1..=3 {
        send(&mut s, &folder, &format!("f{n}"));
        s.settle_runs(|_| false).unwrap();
        checks_with_board(&mut s, &dir, "api").unwrap();
        let d = s.task_detail("api#1").unwrap();
        assert_eq!(d.task.status, Status::Todo);
        assert_eq!(d.comment_list.len(), n, "{:?}", d.comment_list);
        assert_eq!(d.logs.len(), n, "{:?}", d.logs);
        let comment = &d.comment_list.last().unwrap().body;
        assert!(comment.contains("✗ echo first-fail; exit 2: failed (exit 2, "), "{comment}");
        assert!(comment.contains("✗ echo second-fail; exit 3: failed (exit 3, "), "{comment}");
        assert!(comment.contains("\necho first-fail; exit 2\nfirst-fail"), "{comment}");
        assert!(comment.contains("\necho second-fail; exit 3\nsecond-fail"), "{comment}");
        let log = &d.logs.last().unwrap().body;
        assert!(log.contains("✗ echo first-fail; exit 2: failed (exit 2, "), "{log}");
        assert!(log.contains("✗ echo second-fail; exit 3: failed (exit 3, "), "{log}");
        assert!(log.contains("first-fail") && log.contains("second-fail"), "{log}");
        if n < 3 {
            assert!(s.stalled_cards().unwrap().is_empty(), "{n}: {:?}", s.stalled_cards());
        }
        let mut tick = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        let started = tick.tick(&mut s, &config::Config::default()).started;
        assert_eq!(started.iter().any(|(r, _)| r.task_id == d.task.id && r.rule == RuleKind::Changes), n < 3, "{n}");
        if n == 3 {
            let c = candidate(&s);
            assert_eq!(c.blocked.as_deref(), Some("check failed 3 times; select Run check again on the card"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
// Windows has no signals.
#[cfg_attr(windows, ignore = "the test stops the check with a signal")]
fn a_check_that_cannot_run_keeps_the_card_in_review() {
    let (dir, repo) = repo("later-error");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("kill -9 $$").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    checks_with_board(&mut s, &dir, "api").unwrap();
    let task = s.task("api#1").unwrap();
    assert_eq!(task.status, Status::Review);
    assert!(matches!(task.check, Some(RoundCheck::Error(_))), "{:?}", task.check);
    let d = s.task_detail("api#1").unwrap();
    assert_eq!(d.logs.len(), 1, "{:?}", d.logs);
    assert!(d.logs[0].body.starts_with("check failed\n✗ kill -9 $$: cannot run"), "{:?}", d.logs);
    let c = candidate(&s);
    assert!(c.at_limit && c.blocked.as_deref().unwrap().starts_with("cannot run the check: "), "{:?}", c.blocked);
    assert!(s.stalled_cards().unwrap().contains_key(&task.id));

    assert!(s.rerun_check(&Actor::Agent("claude".into()), "api#1").is_err());
    let again = s.rerun_check(&Actor::Human, "api#1").unwrap();
    assert_eq!((again.status, again.check), (Status::Review, Some(RoundCheck::Pending)));

    // A new command starts the check again. No command ends it.
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("true").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));
    let away = dir.join("away");
    std::fs::rename(&repo, &away).unwrap();
    checks_with_board(&mut s, &dir, "api").unwrap();
    let check = s.task("api#1").unwrap().check.unwrap();
    assert_eq!(check.text(), "cannot run the check: the repository folder does not exist");
    std::fs::rename(&away, &repo).unwrap();
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("").to_string(), timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    assert_eq!(s.task("api#1").unwrap().check, None);
    assert_eq!(candidate(&s).blocked, None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A change during the check stops it, and its result changes nothing.
#[test]
fn an_approval_new_code_and_a_merge_stop_the_check() {
    let (dir, repo) = repo("later-stop");
    let (mut s, _, folder) = project(&dir, &repo, "");
    let marker = dir.join("runs-now");
    let command = format!("touch '{}'; sleep 30", marker.display());
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command, timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    let during = |act: &mut dyn FnMut()| {
        let _ = std::fs::remove_file(&marker);
        std::thread::scope(|scope| {
            let work = scope.spawn(|| {
                let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
                checks_with_board(&mut s, &dir, "api").unwrap();
            });
            while !marker.exists() && !work.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(!work.is_finished());
            act();
        });
    };

    // A merge by the human takes the lock from the check. The check waits for its next turn.
    let start = std::time::Instant::now();
    during(&mut || {
        let r = request(&dir, &repo, None, "exit 7");
        let r = merge_check::Request { card: CardBranch { branch: "kartaro/api-1".into(), folder: None }, ..r };
        assert!(matches!(run_merge(&r).unwrap(), Outcome::Failed(_)));
    });
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));

    // The approval by the human.
    during(&mut || {
        let up = TaskUpdate { status: Some(Status::Done), ..Default::default() };
        s.update_task(&Actor::Human, "api#1", up).unwrap();
    });
    let task = s.task("api#1").unwrap();
    assert_eq!((task.status, task.checked, task.check), (Status::Done, false, None));
    assert!(start.elapsed() < std::time::Duration::from_secs(25), "the checks did not stop");
    assert_eq!(merge::current_branch(&folder).as_deref(), Some("kartaro/api-1"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The close of the board stops the check, and the card waits for the next board.
#[test]
fn a_check_stops_when_the_board_closes() {
    let (dir, repo) = repo("later-board");
    let (mut s, _, folder) = project(&dir, &repo, "");
    let marker = dir.join("runs-now");
    let command = format!("touch '{}'; sleep 30", marker.display());
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command, timeout_s: 60 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    // No board: the check does not start.
    dispatch::exec_checks(&mut s, &dir, "api").unwrap();
    assert!(!marker.exists());

    let board = open_board(&dir);
    let start = std::time::Instant::now();
    std::thread::scope(|scope| {
        let work = scope.spawn(|| {
            let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
            dispatch::exec_checks(&mut s, &dir, "api").unwrap();
        });
        while !marker.exists() && !work.is_finished() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!work.is_finished());
        drop(board);
    });
    assert!(start.elapsed() < std::time::Duration::from_secs(25), "the check did not stop");
    assert_eq!(s.task("api#1").unwrap().check, Some(RoundCheck::Pending));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The command is slow only the first time that it runs. The marker is outside the worktree.
fn slow_once(dir: &Path, name: &str) -> String {
    let ran = dir.join(name);
    format!("test -f '{}' || {{ touch '{}'; sleep 30; }}", ran.display(), ran.display())
}

#[test]
fn a_check_that_passes_the_time_limit_runs_one_more_time() {
    let (dir, repo) = repo("later-again");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: slow_once(&dir, "ran"), timeout_s: 1 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    checks_with_board(&mut s, &dir, "api").unwrap();
    let task = s.task("api#1").unwrap();
    assert_eq!((task.status, task.checked, task.check), (Status::Review, true, None));
    assert_eq!(candidate(&s).blocked, None);
    assert!(s.task_detail("api#1").unwrap().comment_list.is_empty());
    assert_eq!(merge::current_branch(&folder).as_deref(), Some("kartaro/api-1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_time_limits_return_the_card_one_time() {
    let (dir, repo) = repo("later-twice");
    let (mut s, _, folder) = project(&dir, &repo, "");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("sleep 30").to_string(), timeout_s: 1 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    for n in 1..=3 {
        send(&mut s, &folder, &format!("t{n}"));
        s.settle_runs(|_| false).unwrap();
        checks_with_board(&mut s, &dir, "api").unwrap();
        let d = s.task_detail("api#1").unwrap();
        assert_eq!(d.task.status, Status::Todo);
        assert!(matches!(&d.task.check, Some(RoundCheck::Failed(text)) if text.starts_with("check timed out after")));
        assert_eq!(d.comment_list.len(), n);
        let body = &d.comment_list.last().unwrap().body;
        assert!(body.contains("passed the time limit two times"), "{body}");
        // The two runs are one failure in the work log and for the count.
        assert_eq!(d.logs.len(), n, "{:?}", d.logs);
        assert!(
            d.logs.iter().filter(|l| l.body.starts_with("check failed\n✗ sleep 30: timed out after ")).count() == n
        );
        // Only the third failure stops the card: the two runs are one failure.
        let stopped = "check failed 3 times; select Run check again on the card";
        let blocked = candidate(&s).blocked;
        assert_eq!(blocked.as_deref() == Some(stopped), n == 3, "{n}: {blocked:?}");
        // The rule `changes` starts the author again, then the author sends the card a new time.
        let mut tick = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
        tick.tick(&mut s, &config::Config::default());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_result_of_the_second_run_counts() {
    let (dir, repo) = repo("later-second");
    let (mut s, _, folder) = project(&dir, &repo, "");
    let ran = dir.join("ran");
    let command = format!(
        "if test -f '{}'; then echo broken; exit 3; else touch '{}'; sleep 30; fi",
        ran.display(),
        ran.display()
    );
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command, timeout_s: 1 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    checks_with_board(&mut s, &dir, "api").unwrap();
    let d = s.task_detail("api#1").unwrap();
    assert_eq!(d.task.status, Status::Todo);
    assert!(matches!(&d.task.check, Some(RoundCheck::Failed(text)) if text.starts_with("check failed (exit 3, ")));
    assert_eq!(d.comment_list.len(), 1);
    let body = &d.comment_list[0].body;
    assert!(body.contains("broken") && !body.contains("two times"), "{body}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_check_that_fails_does_not_run_again() {
    let (dir, repo) = repo("later-once");
    let (mut s, _, folder) = project(&dir, &repo, "");
    let ran = dir.join("ran");
    s.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem {
            command: format!("echo x >> '{}'; echo broken; exit 3", ran.display()),
            timeout_s: 1,
        }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    all_rules(&mut s);
    send(&mut s, &folder, "one");
    s.settle_runs(|_| false).unwrap();
    checks_with_board(&mut s, &dir, "api").unwrap();
    let d = s.task_detail("api#1").unwrap();
    assert_eq!(d.task.status, Status::Todo);
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "x\n");
    assert!(d.comment_list[0].body.contains("broken"));
    let _ = std::fs::remove_dir_all(&dir);
}
