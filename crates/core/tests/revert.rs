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
        let p = revert::preview(&repo, std::slice::from_ref(&m), "main").unwrap();
        assert_eq!((p.files, p.added, p.removed, p.reverted, p.conflicts.len()), (1, 1, 1, false, 0));
        assert_eq!(p.target_commit, git(&repo, &["rev-parse", "main"]));
        let msg = revert::message("Title", "api#1", std::slice::from_ref(&m));
        assert_eq!(msg, format!("Revert \"Title (api#1)\"\n\nThis reverts commit {m}."));
        let done = revert::revert(&repo, std::slice::from_ref(&m), "main", &msg).unwrap();
        assert_eq!((done.target.as_str(), done.commit.as_str()), ("main", git(&repo, &["rev-parse", "main"]).as_str()));
        // One parent: the tip of the target before the revert.
        assert_eq!(git(&repo, &["rev-list", "--parents", "-1", "main"]).split(' ').count(), 2);
        assert_eq!(git(&repo, &["log", "-1", "--format=%B"]), msg);
        assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
        assert_eq!(std::fs::read_to_string(repo.join("local")).unwrap(), "mine\n");
        // The code is gone: a second revert makes no commit.
        let again = revert::revert(&repo, std::slice::from_ref(&m), "main", "x").unwrap();
        assert_eq!(again.commit, done.commit);
        assert_eq!(git(&repo, &["rev-parse", "main"]), done.commit);
        assert!(revert::preview(&repo, std::slice::from_ref(&m), "main").unwrap().reverted);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_target_that_is_not_open_moves_with_update_ref() {
    let (dir, repo, m) = merged("target", MergeKind::Merge);
    git(&repo, &["checkout", "-q", "-b", "other"]);
    // `main` is open in no folder now: `update-ref` moves it, with the reflog text of a revert.
    let done = revert::revert(&repo, std::slice::from_ref(&m), "main", "rv").unwrap();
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
    let done = revert::revert(&repo, std::slice::from_ref(&m), "main", "rv").unwrap();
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
    let e = revert::revert(&repo, std::slice::from_ref(&m), "main", "rv").unwrap_err().to_string();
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
    let p = revert::preview(&repo, std::slice::from_ref(&m), "main").unwrap();
    assert_eq!((p.conflicts.as_slice(), p.reverted), (&["a".to_string()][..], false));
    assert!(revert::revert(&repo, std::slice::from_ref(&m), "main", "rv").is_err());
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
    let e = revert::preview(&repo, std::slice::from_ref(&side), "main").unwrap_err().to_string();
    assert_eq!(e, format!("{} is not in main", &side[..7]));
    assert!(revert::revert(&repo, std::slice::from_ref(&side), "main", "rv").is_err());
    let e = revert::preview(&repo, std::slice::from_ref(&m), "nothing").unwrap_err().to_string();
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
    let wf = Workflow {
        work,
        concurrency: Concurrency::Worktree,
        max_parallel: 1,
        base_branch: "main".into(),
        ..Default::default()
    };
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
    let msg = revert::message("a", "api#1", std::slice::from_ref(&card.commit));
    let done = revert::revert(&repo, std::slice::from_ref(&card.commit), "main", &msg).unwrap();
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
        let done = revert::revert(&repo, std::slice::from_ref(&card.commit), "main", "rv").unwrap();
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

/// `main` has two merges that change the same line. Returns the merge commits, newest first.
fn two_merges(name: &str, kind: MergeKind) -> (PathBuf, PathBuf, Vec<String>) {
    let (dir, repo, first) = merged(name, kind);
    git(&repo, &["checkout", "-q", "-B", "work"]);
    commit(&repo, "a", "three\n");
    git(&repo, &["checkout", "-q", "main"]);
    let second = merge::merge(&repo, "work", "main", kind, "Again").unwrap().commit;
    (dir, repo, vec![second, first])
}

#[test]
fn many_merges_revert_with_one_commit() {
    for (name, kind) in [("many-merge", MergeKind::Merge), ("many-squash", MergeKind::Squash)] {
        let (dir, repo, commits) = two_merges(name, kind);
        let before = git(&repo, &["rev-parse", "main"]);
        let p = revert::preview(&repo, &commits, "main").unwrap();
        assert_eq!((p.files, p.added, p.removed, p.reverted, p.conflicts.len()), (1, 1, 1, false, 0));
        // The user removed the lines with the commits: the revert adds them.
        let done = revert::revert(&repo, &commits, "main", "my text").unwrap();
        assert_eq!(git(&repo, &["rev-parse", "main^"]), before);
        assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
        let text = format!("my text\n\nThis reverts commit {}.\nThis reverts commit {}.", commits[0], commits[1]);
        assert_eq!(git(&repo, &["log", "-1", "--format=%B"]), text);
        // A second try after a crash makes no commit and shows no conflict.
        assert_eq!(revert::revert(&repo, &commits, "main", "my text").unwrap(), done);
        assert_eq!(git(&repo, &["rev-parse", "main"]), done.commit);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_conflict_in_an_older_merge_changes_nothing() {
    let (dir, repo, first) = merged("older", MergeKind::Merge);
    commit(&repo, "a", "mine\n");
    git(&repo, &["checkout", "-q", "-B", "work"]);
    commit(&repo, "b", "b\n");
    git(&repo, &["checkout", "-q", "main"]);
    let second = merge::merge(&repo, "work", "main", MergeKind::Merge, "Again").unwrap().commit;
    let before = git(&repo, &["rev-parse", "main"]);
    let commits = [second, first];
    assert_eq!(revert::preview(&repo, &commits, "main").unwrap().conflicts, ["a"]);
    let e = revert::revert(&repo, &commits, "main", "rv").unwrap_err().to_string();
    assert_eq!(e, format!("main has a conflict with the revert of {}, {}", &commits[0][..7], &commits[1][..7]));
    assert_eq!(git(&repo, &["rev-parse", "main"]), before);
    let _ = std::fs::remove_dir_all(&dir);
}

fn to(status: Status) -> TaskUpdate {
    TaskUpdate { status: Some(status), ..Default::default() }
}

/// An approved plan with the cards `a` and `b`.
fn plan(s: &mut Service, same_agent: bool) -> i64 {
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items = ["a", "b"].map(|t| PlanItem { title: t.into(), ..Default::default() });
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, same_agent).unwrap();
    id
}

/// The agent of the workflow works on the next card and commits `text` in the file `a`.
fn work(s: &mut Service, d: &mut dispatch::Dispatcher, text: &str) -> String {
    let run = d.tick(s, &config::Config::default()).started.remove(0).0;
    commit(Path::new(run.folder.as_ref().unwrap()), "a", text);
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, &run.reference, to(Status::Done)).unwrap();
    run.reference
}

fn merge_plan(s: &mut Service, repo: &Path, id: i64) -> merge::Merged {
    let branch = s.can_merge_plan(id).unwrap().branch;
    let merged = merge::merge(repo, &branch, "main", MergeKind::Merge, "The plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, true).unwrap();
    merged
}

fn plan_error(s: &Service, id: i64) -> String {
    s.can_revert_plan(id).unwrap_err().to_string()
}

#[test]
fn a_plan_reverts_all_its_merges_and_starts_again() {
    let (dir, repo) = repo("plan");
    let mut s = service(&dir, &repo);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let id = plan(&mut s, true);
    let after = NewTask { title: "after".into(), waits_on: vec!["api#1".into()], ..Default::default() };
    s.create_task(&Actor::Human, "api", after).unwrap();
    let next = plan(&mut s, true);
    s.set_plan_waits(&Actor::Human, next, &[id]).unwrap();
    let project = s.project("api").unwrap().id;
    let revertable =
        |s: &Service| s.project_plans(project).unwrap().into_iter().find(|p| p.plan.id == id).unwrap().revertable;

    assert_eq!(plan_error(&s, id), format!("plan {id} has 2 cards that are not finished"));
    assert_eq!(work(&mut s, &mut d, "two\n"), "api#1");
    // The second card has no code.
    s.update_task(&Actor::Human, "api#2", to(Status::Done)).unwrap();
    assert_eq!(plan_error(&s, id), format!("plan {id} has no merge to revert"));
    assert!(!revertable(&s));
    // The other cards do not start in this test.
    s.update_task(&Actor::Human, "api#3", to(Status::Backlog)).unwrap();
    for r in ["api#4", "api#5"] {
        s.update_task(&Actor::Human, r, to(Status::Backlog)).unwrap();
    }
    let first = merge_plan(&mut s, &repo, id);
    // A card after the first merge makes a second merge in the same line.
    let fix = s.add_plan_card(&Actor::Human, id, "fix", "").unwrap();
    assert!(!revertable(&s));
    assert_eq!(work(&mut s, &mut d, "three\n"), fix.reference);
    let second = merge_plan(&mut s, &repo, id);
    s.archive_plan(&Actor::Human, id).unwrap();
    assert!(revertable(&s));

    let plan = s.can_revert_plan(id).unwrap();
    assert_eq!(plan.commits, [second.commit, first.commit]);
    assert_eq!((plan.branch.as_str(), plan.target.as_str()), (format!("kartaro/api-plan{id}").as_str(), "main"));
    assert_eq!((plan.cards, plan.archived_cards, plan.archived), (3, 3, true));
    assert_eq!(plan.dependents, ["api#3".to_string(), format!("plan #{next}")]);

    // The folder of the plan closes before the revert.
    d.tick(&mut s, &config::Config::default());
    revert::check_closed(&repo, &plan.branch, "the plan").unwrap();
    let done = revert::revert(&repo, &plan.commits, &plan.target, "rv").unwrap();
    revert::set_aside(&repo, &plan.branch, &plan.commits[0]).unwrap();
    let agent = Actor::Agent("claude".into());
    let e = s.finish_plan_revert(&agent, id, &plan.merge_ids, &done, None).unwrap_err().to_string();
    assert_eq!(e, "agents cannot revert a plan");
    let e = s.finish_plan_revert(&Actor::Human, id, &plan.merge_ids[1..], &done, None).unwrap_err().to_string();
    assert_eq!(e, format!("the merges of plan {id} changed; try again"));
    s.finish_plan_revert(&Actor::Human, id, &plan.merge_ids, &done, Some("the reason".into())).unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
    assert!(!s.plan(id).unwrap().archived);
    for (r, code) in [("api#1", true), ("api#2", false), (fix.reference.as_str(), true)] {
        let detail = s.task_detail(r).unwrap();
        assert_eq!(detail.task.status, Status::Backlog, "{r}");
        assert_eq!(detail.comment_list.last().unwrap().body, "the reason");
        assert_eq!(detail.changes.iter().any(|c| c.field == "revert"), code, "{r}");
    }
    assert!(s.last_merge("api", 1).unwrap().is_none());
    assert!(s.old_branches().unwrap().is_empty());
    assert!(!revertable(&s));

    // The next work starts on a new branch from the base, and it can revert again.
    s.update_task(&Actor::Human, "api#2", to(Status::Done)).unwrap();
    s.update_task(&Actor::Human, &fix.reference, to(Status::Done)).unwrap();
    assert_eq!(plan_error(&s, id), format!("plan {id} has 1 cards that are not finished"));
    s.update_task(&Actor::Human, "api#1", to(Status::Todo)).unwrap();
    assert_eq!(work(&mut s, &mut d, "four\n"), "api#1");
    assert_eq!(plan_error(&s, id), format!("plan {id} has no merge to revert"));
    let third = merge_plan(&mut s, &repo, id);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "four\n");
    assert_eq!(s.can_revert_plan(id).unwrap().commits, [third.commit]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_errors_of_the_revert_of_a_plan() {
    let (dir, repo) = repo("plan-errors");
    let mut s = service(&dir, &repo);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let id = plan(&mut s, true);
    work(&mut s, &mut d, "two\n");
    work(&mut s, &mut d, "three\n");
    merge_plan(&mut s, &repo, id);
    assert_eq!(s.can_revert_plan(id).unwrap().commits.len(), 1);

    // The second merge goes to another branch.
    git(&repo, &["branch", "other"]);
    s.add_plan_card(&Actor::Human, id, "fix", "").unwrap();
    work(&mut s, &mut d, "four\n");
    let branch = s.can_merge_plan(id).unwrap().branch;
    let merged = merge::merge(&repo, &branch, "other", MergeKind::Merge, "The plan").unwrap();
    s.finish_plan_merge(&Actor::Human, id, &merged, false).unwrap();
    assert_eq!(plan_error(&s, id), format!("the merges of plan {id} have different targets; revert them with git"));

    // The rows that another process writes.
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    db.execute(
        "INSERT INTO plan_merges (plan_id, target, kind, message, branch_commit, approved_by, created_at) \
         VALUES (?1, 'main', 'merge', '', '', 'claude', 0)",
        [id],
    )
    .unwrap();
    assert_eq!(plan_error(&s, id), format!("plan {id} waits for its automatic merge"));
    db.execute("DELETE FROM plan_merges", []).unwrap();
    db.execute("UPDATE merges SET on_server = 1", []).unwrap();
    assert_eq!(plan_error(&s, id), format!("the server merged plan {id}; revert it there: the git server"));

    let many = plan(&mut s, false);
    // A plan approved before the new flow has no branch, even with many agents.
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute("UPDATE plans SET shared_branch = 0 WHERE id = ?1", [many])
        .unwrap();
    assert_eq!(plan_error(&s, many), format!("plan {many} has no single branch; revert its cards"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// An approved plan with many agents and cards that share the branch of the plan (P-152).
fn shared_plan(s: &mut Service, titles: &[&str]) -> i64 {
    let id = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let items: Vec<PlanItem> =
        titles.iter().map(|title| PlanItem { title: (*title).into(), ..Default::default() }).collect();
    s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    id
}

/// The agent works on a card of a shared plan, and the card merges into the branch of its plan.
fn work_shared(s: &mut Service, d: &mut dispatch::Dispatcher, dir: &Path, repo: &Path, text: &str) -> String {
    let run = d.tick(s, &config::Config::default()).started.remove(0).0;
    commit(Path::new(run.folder.as_ref().unwrap()), "a", text);
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, &run.reference, to(Status::Review)).unwrap();
    let branch = format!("kartaro/{}", run.reference.replace('#', "-"));
    let sha = merge::branch_commit(repo, &branch).unwrap();
    s.queue_plan_card(&Actor::Human, &run.reference, &sha).unwrap();
    dispatch::exec_merges(s, dir, "api").unwrap();
    assert_eq!(s.task(&run.reference).unwrap().status, Status::Done);
    run.reference
}

#[test]
fn a_shared_plan_of_one_card_reverts_the_card_then_the_plan() {
    let (dir, repo) = repo("shared-one");
    let mut s = service(&dir, &repo);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let id = shared_plan(&mut s, &["a"]);
    assert_eq!(work_shared(&mut s, &mut d, &dir, &repo, "two\n"), "api#1");
    let plan_branch = format!("kartaro/api-plan{id}");
    let card_branch = "kartaro/api-1";

    // The card merges into the branch of the plan, before the merge of the plan.
    let card = s.can_revert("api#1").unwrap();
    assert_eq!((card.branch.as_str(), card.target.as_str()), (card_branch, plan_branch.as_str()));
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    db.execute(
        "INSERT INTO plan_merges (plan_id, target, kind, message, branch_commit, approved_by, created_at) \
         VALUES (?1, ?2, 'merge', '', '', 'claude', 0)",
        rusqlite::params![id, plan_branch],
    )
    .unwrap();
    d.tick(&mut s, &config::Config::default());
    let msg = revert::message("a", "api#1", std::slice::from_ref(&card.commit));
    let done = revert::revert(&repo, std::slice::from_ref(&card.commit), &card.target, &msg).unwrap();
    assert_eq!(revert::revert(&repo, std::slice::from_ref(&card.commit), &card.target, &msg).unwrap(), done);
    revert::set_aside(&repo, &card.branch, &card.commit).unwrap();
    let task = s.finish_revert(&Actor::Human, "api#1", card.merge_id, &done, None).unwrap();
    assert_eq!(task.status, Status::Backlog);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
    assert_eq!(git(&repo, &["show", &format!("{plan_branch}:a")]), "one");
    assert!(s.last_merge("api", 1).unwrap().is_none());
    // The card leaves the plan merge queue, and the plan waits for the card again.
    let waiting: i64 = db.query_row("SELECT count(*) FROM plan_merges WHERE plan_id = ?1", [id], |r| r.get(0)).unwrap();
    assert_eq!(waiting, 0);
    assert_eq!(plan_error(&s, id), format!("plan {id} has 1 cards that are not finished"));
    assert!(merge::branch_commit(&repo, card_branch).is_none());

    // New work of the card merges into the plan branch, and the plan merges into the base.
    s.update_task(&Actor::Human, "api#1", to(Status::Todo)).unwrap();
    assert_eq!(work_shared(&mut s, &mut d, &dir, &repo, "three\n"), "api#1");
    let merged = merge_plan(&mut s, &repo, id);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "three\n");
    // After the merge of the plan, only the plan reverts, also with one card.
    let e = s.can_revert("api#1").unwrap_err().to_string();
    assert_eq!(e, "the merge of api#1 also has other cards of its plan; revert the plan");
    s.archive_plan(&Actor::Human, id).unwrap();
    let plan = s.can_revert_plan(id).unwrap();
    assert_eq!(plan.commits, [merged.commit]);
    assert_eq!((plan.branch.as_str(), plan.target.as_str()), (plan_branch.as_str(), "main"));
    assert_eq!(plan.merge_ids.len(), 1);
    assert_eq!(plan.branches, [plan_branch.clone(), card_branch.into()]);
    assert!(plan.archived);
    d.tick(&mut s, &config::Config::default());
    let done = revert::revert(&repo, &plan.commits, &plan.target, "rv").unwrap();
    for branch in &plan.branches {
        revert::set_aside(&repo, branch, &plan.commits[0]).unwrap();
    }
    assert_eq!(revert::revert(&repo, &plan.commits, &plan.target, "rv").unwrap(), done);
    s.finish_plan_revert(&Actor::Human, id, &plan.merge_ids, &done, None).unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
    assert!(!s.plan(id).unwrap().archived);
    assert_eq!(s.task("api#1").unwrap().status, Status::Backlog);
    assert!(s.last_merge("api", 1).unwrap().is_none());
    assert!(s.old_branches().unwrap().is_empty());
    assert!(merge::branch_commit(&repo, &plan_branch).is_none());
    assert!(merge::branch_commit(&repo, card_branch).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_shared_plan_reverts_two_merges_and_new_work_reaches_the_base() {
    let (dir, repo) = repo("shared-two");
    let mut s = service(&dir, &repo);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let id = shared_plan(&mut s, &["a", "b"]);
    let plan_branch = format!("kartaro/api-plan{id}");
    assert_eq!(work_shared(&mut s, &mut d, &dir, &repo, "two\n"), "api#1");
    assert_eq!(work_shared(&mut s, &mut d, &dir, &repo, "three\n"), "api#2");
    let first = merge_plan(&mut s, &repo, id);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "three\n");
    let fix = s.add_plan_card(&Actor::Human, id, "fix", "").unwrap();
    assert_eq!(work_shared(&mut s, &mut d, &dir, &repo, "four\n"), fix.reference);
    let second = merge_plan(&mut s, &repo, id);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "four\n");

    let plan = s.can_revert_plan(id).unwrap();
    assert_eq!(plan.commits, [second.commit, first.commit]);
    assert_eq!((plan.branch.as_str(), plan.target.as_str()), (plan_branch.as_str(), "main"));
    assert_eq!(
        plan.branches,
        [plan_branch.clone(), "kartaro/api-1".into(), "kartaro/api-2".into(), "kartaro/api-3".into()]
    );
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    let targets: Vec<String> = plan
        .merge_ids
        .iter()
        .map(|merge_id| db.query_row("SELECT target FROM merges WHERE id = ?1", [merge_id], |r| r.get(0)).unwrap())
        .collect();
    assert!(targets.iter().all(|target| target == "main"), "{targets:?}");
    let card_merges: i64 = db
        .query_row("SELECT count(*) FROM merges WHERE target = ?1 AND revert_commit = ''", [&plan_branch], |r| r.get(0))
        .unwrap();
    assert_eq!(card_merges, 3);

    d.tick(&mut s, &config::Config::default());
    let done = revert::revert(&repo, &plan.commits, &plan.target, "rv").unwrap();
    for branch in &plan.branches {
        revert::set_aside(&repo, branch, &plan.commits[0]).unwrap();
    }
    s.finish_plan_revert(&Actor::Human, id, &plan.merge_ids, &done, Some("the reason".into())).unwrap();
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "one\n");
    let merges: i64 = db.query_row("SELECT count(*) FROM merges WHERE revert_commit = ''", [], |r| r.get(0)).unwrap();
    assert_eq!(merges, 0);
    for reference in ["api#1", "api#2", fix.reference.as_str()] {
        let detail = s.task_detail(reference).unwrap();
        assert_eq!(detail.task.status, Status::Backlog, "{reference}");
        assert_eq!(detail.comment_list.last().unwrap().body, "the reason");
        assert!(detail.changes.iter().any(|c| c.field == "revert"), "{reference}");
    }
    assert!(s.old_branches().unwrap().is_empty());
    assert!(merge::branch_commit(&repo, &plan_branch).is_none());
    for branch in &plan.branches[1..] {
        assert!(merge::branch_commit(&repo, branch).is_none(), "{branch}");
    }

    // New work starts at the base, merges into the plan branch, and reaches the base.
    s.update_task(&Actor::Human, "api#2", to(Status::Archived)).unwrap();
    s.update_task(&Actor::Human, &fix.reference, to(Status::Archived)).unwrap();
    s.update_task(&Actor::Human, "api#1", to(Status::Todo)).unwrap();
    assert_eq!(work_shared(&mut s, &mut d, &dir, &repo, "five\n"), "api#1");
    let third = merge_plan(&mut s, &repo, id);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "five\n");
    assert_eq!(s.can_revert_plan(id).unwrap().commits, [third.commit]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The agent of a revert card resolves the conflict and commits `text` in `a`. Then the card merges.
fn resolve(s: &mut Service, d: &mut dispatch::Dispatcher, repo: &Path, card: &str, text: &str) {
    let run = d.tick(s, &config::Config::default()).started.remove(0).0;
    assert_eq!(run.reference, card);
    commit(Path::new(run.folder.as_ref().unwrap()), "a", text);
    s.end_run(run.id, "").unwrap();
    s.update_task(&Actor::Human, card, to(Status::Review)).unwrap();
    let branch = format!("kartaro/{}", card.replace('#', "-"));
    let done = merge::merge(repo, &branch, "main", MergeKind::Squash, "resolve").unwrap();
    let other = merge::Merged { target: "other".into(), ..done.clone() };
    let e = s.finish_merge(&Actor::Human, card, &other, false).unwrap_err().to_string();
    assert_eq!(e, format!("{card} reverts code and merges into main"));
    s.finish_merge(&Actor::Human, card, &done, false).unwrap();
}

#[test]
fn a_card_with_a_conflict_goes_to_an_agent_and_its_merge_reverts() {
    let (dir, repo) = repo("agent-card");
    let mut s = service(&dir, &repo);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    work(&mut s, &mut d, "two\n");
    let merged = merge::merge(&repo, "kartaro/api-1", "main", MergeKind::Merge, "a (api#1)").unwrap();
    to_review(&mut s);
    s.finish_merge(&Actor::Human, "api#1", &merged, false).unwrap();
    d.tick(&mut s, &config::Config::default());
    commit(&repo, "a", "three\n");

    let of = RevertSource::Card("api#1".into());
    let e = s.create_revert_card(&Actor::Agent("claude".into()), &of, &[], "").unwrap_err().to_string();
    assert_eq!(e, "agents cannot revert");
    let card = s.create_revert_card(&Actor::Human, &of, &["a".into()], "why").unwrap();
    assert_eq!((card.title.as_str(), card.status), ("Revert api#1: a", Status::Todo));
    assert!(card.description.contains(&format!("This reverts commit {}.", merged.commit)));
    assert_eq!(s.can_revert("api#1").unwrap_err().to_string(), format!("{} already reverts it", card.reference));
    assert_eq!(s.revert_target(&card.reference).unwrap().as_deref(), Some("main"));
    resolve(&mut s, &mut d, &repo, &card.reference, "one\n");
    let task = s.task_detail("api#1").unwrap();
    assert_eq!(task.task.status, Status::Backlog);
    assert!(task.comment_list.last().unwrap().body.starts_with(&format!("Reverted by {}", card.reference)));
    assert!(merge::branch_commit(&repo, "kartaro/api-1").is_none());
    assert_eq!(s.revert_target(&card.reference).unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plan_with_a_conflict_goes_to_an_agent_and_its_merge_reverts() {
    let (dir, repo) = repo("agent-plan");
    let mut s = service(&dir, &repo);
    let mut d = dispatch::Dispatcher::new(dir.clone(), platform::posix_program("true"), true, None);
    let id = plan(&mut s, true);
    work(&mut s, &mut d, "two\n");
    s.update_task(&Actor::Human, "api#2", to(Status::Done)).unwrap();
    merge_plan(&mut s, &repo, id);
    d.tick(&mut s, &config::Config::default());
    commit(&repo, "a", "three\n");

    let card = s.create_revert_card(&Actor::Human, &RevertSource::Plan(id), &["a".into()], "").unwrap();
    assert_eq!(card.title, format!("Revert plan #{id}: goal"));
    assert_eq!(plan_error(&s, id), format!("{} already reverts it", card.reference));
    resolve(&mut s, &mut d, &repo, &card.reference, "one\n");
    for r in ["api#1", "api#2"] {
        assert_eq!(s.task(r).unwrap().status, Status::Backlog, "{r}");
    }
    assert!(merge::branch_commit(&repo, &format!("kartaro/api-plan{id}")).is_none());
    assert_eq!(plan_error(&s, id), format!("plan {id} has 2 cards that are not finished"));

    // A plan that changed before the merge of the card: nothing is reverted.
    s.update_task(&Actor::Human, "api#1", to(Status::Todo)).unwrap();
    s.update_task(&Actor::Human, "api#2", to(Status::Done)).unwrap();
    work(&mut s, &mut d, "four\n");
    merge_plan(&mut s, &repo, id);
    d.tick(&mut s, &config::Config::default());
    let card = s.create_revert_card(&Actor::Human, &RevertSource::Plan(id), &[], "").unwrap();
    s.update_task(&Actor::Human, "api#1", to(Status::Todo)).unwrap();
    s.update_task(&Actor::Human, "api#1", to(Status::Backlog)).unwrap();
    resolve(&mut s, &mut d, &repo, &card.reference, "one\n");
    let last = s.task_detail(&card.reference).unwrap().comment_list.pop().unwrap().body;
    assert!(last.starts_with("Kartaro did not save the revert: "), "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}
