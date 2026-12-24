//! The revert of the merge of a card, with real git repositories.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::config::RunMode;
use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::merge::{self, MergeKind};
use kartaro_core::revert;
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

/// A repository with the branch `main` and the file `a`.
fn repo(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kartaro-revert-{name}-{}", std::process::id()));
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

/// A repository where Kartaro merged the branch `work` into `main`. Returns the merge commit.
fn merged(name: &str, kind: MergeKind) -> (PathBuf, PathBuf, String) {
    let (dir, repo) = repo(name);
    git(&repo, &["checkout", "-q", "-b", "work"]);
    commit(&repo, "a", "two\n");
    git(&repo, &["checkout", "-q", "main"]);
    let done = merge::merge(&repo, "work", "main", kind, "Title (api#1)").unwrap();
    (dir, repo, done.commit)
}

#[test]
fn the_revert_of_a_merge_and_of_a_squash() {
    for (name, kind) in [("merge", MergeKind::Merge), ("squash", MergeKind::Squash)] {
        let (dir, repo, m) = merged(name, kind);
        // A later commit in another file stays.
        commit(&repo, "local", "mine\n");
        let p = revert::preview(&repo, &m, "main").unwrap();
        assert_eq!((p.files, p.added, p.removed, p.reverted, p.conflicts.len()), (1, 1, 1, false, 0));
        assert_eq!(p.target_commit, git(&repo, &["rev-parse", "main"]));
        let msg = revert::message("Title", "api#1", &m);
        assert_eq!(msg, format!("Revert \"Title (api#1)\"\n\nThis reverts commit {m}."));
        let done = revert::revert(&repo, &m, "main", &msg).unwrap();
        assert_eq!((done.target.as_str(), done.commit.as_str()), ("main", git(&repo, &["rev-parse", "main"]).as_str()));
        // One parent: the tip of the target before the revert.
        assert_eq!(git(&repo, &["rev-list", "--parents", "-1", "main"]).split(' ').count(), 2);
        assert_eq!(git(&repo, &["log", "-1", "--format=%B"]), msg);
        assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
        assert_eq!(std::fs::read_to_string(repo.join("local")).unwrap(), "mine\n");
        // The code is gone: a second revert makes no commit.
        let again = revert::revert(&repo, &m, "main", "x").unwrap();
        assert_eq!(again.commit, done.commit);
        assert_eq!(git(&repo, &["rev-parse", "main"]), done.commit);
        assert!(revert::preview(&repo, &m, "main").unwrap().reverted);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_target_that_is_not_open_moves_with_update_ref() {
    let (dir, repo, m) = merged("target", MergeKind::Merge);
    git(&repo, &["checkout", "-q", "-b", "other"]);
    // `main` is open in no folder now: `update-ref` moves it, with the reflog text of a revert.
    let done = revert::revert(&repo, &m, "main", "rv").unwrap();
    assert_eq!(git(&repo, &["rev-parse", "main"]), done.commit);
    assert!(git(&repo, &["reflog", "show", "main", "--format=%gs"]).starts_with("kartaro: revert"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_target_open_in_a_folder_changes_its_files() {
    let (dir, repo) = repo("open");
    git(&repo, &["checkout", "-q", "-b", "dev"]);
    let folder = dir.join("wt");
    let path = folder.to_string_lossy().to_string();
    git(&repo, &["worktree", "add", path.as_str(), "main"]);
    git(&repo, &["checkout", "-q", "-b", "work"]);
    commit(&repo, "a", "two\n");
    let m = merge::merge(&repo, "work", "main", MergeKind::Merge, "Title (api#1)").unwrap().commit;
    let done = revert::revert(&repo, &m, "main", "rv").unwrap();
    assert_eq!(git(&repo, &["rev-parse", "main"]), done.commit);
    assert_eq!(std::fs::read_to_string(folder.join("a")).unwrap(), "one\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_local_change_in_the_same_file_changes_nothing() {
    let (dir, repo, m) = merged("local", MergeKind::Merge);
    // `main` is open in the main folder and has a change in the same file: git refuses.
    let before = git(&repo, &["rev-parse", "main"]);
    std::fs::write(repo.join("a"), "mine\n").unwrap();
    assert!(merge::has_changes(&repo));
    let e = revert::revert(&repo, &m, "main", "rv").unwrap_err().to_string();
    assert!(e.starts_with("main is open in"), "{e}");
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "mine\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_conflict_changes_nothing() {
    let (dir, repo, m) = merged("conflict", MergeKind::Merge);
    commit(&repo, "a", "three\n");
    let before = git(&repo, &["rev-parse", "main"]);
    let p = revert::preview(&repo, &m, "main").unwrap();
    assert_eq!((p.conflicts.as_slice(), p.reverted), (&["a".to_string()][..], false));
    assert!(revert::revert(&repo, &m, "main", "rv").is_err());
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_commit_that_is_not_in_the_target() {
    let (dir, repo, m) = merged("nope", MergeKind::Merge);
    git(&repo, &["checkout", "-q", "-b", "side"]);
    commit(&repo, "x", "x\n");
    let side = git(&repo, &["rev-parse", "side"]);
    let e = revert::preview(&repo, &side, "main").unwrap_err().to_string();
    assert_eq!(e, format!("{} is not in main", &side[..7]));
    assert!(revert::revert(&repo, &side, "main", "rv").is_err());
    let e = revert::preview(&repo, &m, "nothing").unwrap_err().to_string();
    assert_eq!(e, "no branch nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_rename_of_the_old_branch() {
    let (dir, repo, m) = merged("aside", MergeKind::Merge);
    let new = format!("work-reverted-{}", &m[..7]);
    let work = git(&repo, &["rev-parse", "main^2"]);
    // The new name exists already: no rename, an error.
    git(&repo, &["branch", &new]);
    assert!(revert::set_aside(&repo, "work", &m).is_err());
    git(&repo, &["branch", "-D", &new]);
    // A folder has the branch open: no rename, an error.
    revert::check_closed(&repo, "work", "api#1").unwrap();
    git(&repo, &["checkout", "-q", "work"]);
    let e = revert::check_closed(&repo, "work", "api#1").unwrap_err().to_string();
    assert_eq!(e, "the worktree of api#1 is still open; try again after it closes");
    assert!(revert::set_aside(&repo, "work", &m).is_err());
    assert_eq!(git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]), "work");
    git(&repo, &["checkout", "-q", "main"]);
    // The rename, and a second call after the branch is gone.
    revert::set_aside(&repo, "work", &m).unwrap();
    assert!(merge::branch_commit(&repo, "work").is_none());
    assert_eq!(git(&repo, &["rev-parse", &new]), work);
    revert::set_aside(&repo, "work", &m).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A service with the project `api`, linked to `repo`, and the worktree workflow on `main`.
fn service(dir: &Path, repo: &Path) -> Service {
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: "main".into(), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s
}

fn to_review(s: &mut Service) {
    let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    s.update_task(&Actor::Human, "api#1", up).unwrap();
}

#[test]
fn the_errors_of_a_revert() {
    let (dir1, repo1) = repo("errors");
    let mut s = service(&dir1, &repo1);
    s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "api#1 is not in done");
    let done = |s: &mut Service| {
        s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    };
    done(&mut s);
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "Kartaro did not merge api#1");

    // A merge with no new commit cannot be reverted.
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Todo), ..Default::default() }).unwrap();
    git(&repo1, &["checkout", "-q", "-b", "kartaro/api-1"]);
    commit(&repo1, "a", "two\n");
    git(&repo1, &["checkout", "-q", "main"]);
    let merged = merge::merge(&repo1, "kartaro/api-1", "main", MergeKind::Merge, "a (api#1)").unwrap();
    to_review(&mut s);
    s.finish_merge(&Actor::Human, "api#1", &merged, false).unwrap();
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() }).unwrap();
    let again = merge::merge(&repo1, "kartaro/api-1", "main", MergeKind::Merge, "a (api#1)").unwrap();
    assert!(!again.new_commit);
    s.finish_merge(&Actor::Human, "api#1", &again, false).unwrap();
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "the merge of api#1 has no commit to revert");
    let _ = std::fs::remove_dir_all(&dir1);

    // An active run blocks the revert.
    let (dir, repo) = repo("active");
    let mut s = service(&dir, &repo);
    s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    d.tick(&mut s, &config::Config::default()).started.remove(0);
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "an agent still works on api#1");
    s.settle_runs(|_| false).unwrap();
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "Kartaro did not merge api#1");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_squash_reverts_the_card_and_the_next_code_merges_again() {
    let (dir, repo) = repo("card");
    let mut s = service(&dir, &repo);
    s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let dep = NewTask { title: "b".into(), waits_on: vec!["api#1".into()], ..Default::default() };
    s.create_task(&Actor::Human, "api", dep).unwrap();
    s.update_task(
        &Actor::Agent("claude".into()),
        "api#1",
        TaskUpdate { status: Some(Status::Doing), ..Default::default() },
    )
    .unwrap();
    git(&repo, &["checkout", "-q", "-b", "kartaro/api-1"]);
    commit(&repo, "a", "two\n");
    git(&repo, &["checkout", "-q", "main"]);
    let merged = merge::merge(&repo, "kartaro/api-1", "main", MergeKind::Squash, "a (api#1)").unwrap();
    assert!(merged.new_commit);
    to_review(&mut s);
    s.finish_merge(&Actor::Human, "api#1", &merged, true).unwrap();
    let blocked = |s: &Service| {
        dispatch::queue(s, "api", &config::Config::default())
            .unwrap()
            .into_iter()
            .find(|c| c.reference == "api#2")
            .unwrap()
            .blocked
    };
    assert_eq!(blocked(&s), None);

    let card = s.can_revert("api#1").unwrap();
    assert_eq!(
        (card.branch.as_str(), card.target.as_str(), card.commit.as_str()),
        ("kartaro/api-1", "main", merged.commit.as_str())
    );
    assert_eq!((card.older, card.dependents), (0, vec!["api#2".to_string()]));
    let msg = revert::message("a", "api#1", &card.commit);
    let done = revert::revert(&repo, &card.commit, "main", &msg).unwrap();
    let e =
        s.finish_revert(&Actor::Agent("claude".into()), "api#1", card.merge_id, &done, None).unwrap_err().to_string();
    assert_eq!(e, "agents cannot revert a card");
    let e = s.finish_revert(&Actor::Human, "api#1", card.merge_id - 1, &done, None).unwrap_err().to_string();
    assert_eq!(e, "the last merge of api#1 changed; try again");
    revert::set_aside(&repo, "kartaro/api-1", &card.commit).unwrap();
    let task = s.finish_revert(&Actor::Human, "api#1", card.merge_id, &done, Some("the reason".into())).unwrap();
    assert_eq!((task.status.as_str(), task.owner.as_deref()), ("backlog", None));
    let detail = s.task_detail("api#1").unwrap();
    assert_eq!(detail.comment_list.last().unwrap().body, "the reason");
    assert!(detail.changes.iter().any(|c| {
        c.field == "revert" && c.old_value == "kartaro/api-1" && c.new_value == format!("main ({})", &done.commit[..7])
    }));
    assert_eq!(blocked(&s), Some("api#2 waits on api#1".into()));
    assert!(s.last_merge("api", 1).unwrap().is_none());
    // The revert keeps the old branch, even when the card is done again.
    s.update_task(&Actor::Human, "api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "api#1 is already reverted");
    assert!(s.old_branches().unwrap().is_empty());
    assert!(merge::branch_commit(&repo, &format!("kartaro/api-1-reverted-{}", &card.commit[..7])).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_next_work_start_on_a_new_branch_from_the_base() {
    for (name, kind) in [("next-merge", MergeKind::Merge), ("next-squash", MergeKind::Squash)] {
        let (dir, repo) = repo(name);
        let mut s = service(&dir, &repo);
        s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
        git(&repo, &["checkout", "-q", "-b", "kartaro/api-1"]);
        commit(&repo, "a", "two\n");
        git(&repo, &["checkout", "-q", "main"]);
        let merged = merge::merge(&repo, "kartaro/api-1", "main", kind, "a (api#1)").unwrap();
        to_review(&mut s);
        s.finish_merge(&Actor::Human, "api#1", &merged, true).unwrap();
        let card = s.can_revert("api#1").unwrap();
        let done = revert::revert(&repo, &card.commit, "main", "rv").unwrap();
        // The old branch stays under its new name, and the next work starts at the base.
        revert::set_aside(&repo, "kartaro/api-1", &card.commit).unwrap();
        s.finish_revert(&Actor::Human, "api#1", card.merge_id, &done, None).unwrap();
        assert!(merge::branch_commit(&repo, "kartaro/api-1").is_none());
        assert!(merge::branch_commit(&repo, &format!("kartaro/api-1-reverted-{}", &card.commit[..7])).is_some());
        let (folder, branch) = worktree::ensure(&repo, &dir.join("wt"), "api-1", "main").unwrap();
        assert_eq!(branch, "kartaro/api-1");
        assert_eq!(git(&folder, &["rev-parse", "HEAD"]), git(&repo, &["rev-parse", "main"]));
        assert_eq!(std::fs::read_to_string(folder.join("a")).unwrap(), "one\n");
        // A new commit merges into the target, and the card can then be reverted again.
        commit(&folder, "a", "three\n");
        to_review(&mut s);
        let next = merge::merge(&repo, "kartaro/api-1", "main", kind, "a again (api#1)").unwrap();
        assert!(next.new_commit);
        s.finish_merge(&Actor::Human, "api#1", &next, false).unwrap();
        assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "three\n");
        let again = s.can_revert("api#1").unwrap();
        assert_eq!((again.older, again.commit.as_str()), (0, next.commit.as_str()));
        assert!(again.merge_id > card.merge_id);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
