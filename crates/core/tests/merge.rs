//! The merge of the branch of a card (P-34), with real git repositories.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use kartaro_core::merge::{self, MergeKind};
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
    let dir = std::env::temp_dir().join(format!("kartaro-merge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("repo")).unwrap();
    let dir = dir.canonicalize().unwrap();
    let repo = dir.join("repo");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "a@b.c"]);
    git(&repo, &["config", "user.name", "a"]);
    commit(&repo, "a", "one\n");
    (dir, repo)
}

/// A project whose card `api#1` is in review with a branch. The dispatcher starts no real agent.
fn project(dir: &Path, repo: &Path, base: &str) -> (Service, dispatch::Dispatcher, PathBuf) {
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.link_repo("api", &format!("path:{}", repo.display()), Some(repo)).unwrap();
    let work = Rule { enabled: true, headless: true, ..Default::default() };
    let wf = Workflow { work, concurrency: Concurrency::Worktree, base_branch: base.into(), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let mut d = dispatch::Dispatcher::new(dir.to_path_buf(), "/usr/bin/true".into(), true, None);
    let (run, _) = d.tick(&mut s, &config::Config::default()).unwrap().remove(0);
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
    dispatch::queue(s, "api").unwrap().into_iter().find(|c| c.reference == "api#2").unwrap().blocked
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
    let text = merge::conflict_comment("main", &p.conflicts);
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
    let prefs = s.merge_prefs("api").unwrap();
    assert_eq!((prefs.target.as_str(), prefs.kind), ("main", MergeKind::Squash));
    let changes = s.task_detail("api#1").unwrap().changes;
    assert!(changes.iter().any(|c| c.field == "merge" && c.new_value.starts_with("main (squash, ")));

    // The branch is not in the history of `main`, but the saved merge is.
    assert_eq!(blocked(&s), None);
    let started = d.tick(&mut s, &config::Config::default()).unwrap();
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
    assert!(d.tick(&mut s, &config::Config::default()).unwrap().is_empty());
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
