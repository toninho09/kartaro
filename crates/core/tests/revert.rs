//! The revert of the merge of a card, with real git repositories.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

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
    git(&repo, &["checkout", "-q", "work"]);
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
