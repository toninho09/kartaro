//! The merge of the branch of a card (P-34). Git calculates the result with no change to a
//! folder, so a conflict changes nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::repo::{git, run};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeKind {
    /// A commit with two parents. It keeps the commits of the branch.
    #[default]
    Merge,
    /// One commit with all the changes.
    Squash,
}

impl MergeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeKind::Merge => "merge",
            MergeKind::Squash => "squash",
        }
    }
}

/// The last choice of a project in the merge dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MergePrefs {
    /// Empty = the current branch of the repository.
    pub target: String,
    pub kind: MergeKind,
}

/// What a merge brings to the target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub branch_commit: String,
    pub target_commit: String,
    pub commits: usize,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// The files with a conflict. Empty = the merge is possible.
    pub conflicts: Vec<String>,
    /// The target already has all the code of the branch.
    pub merged: bool,
    /// The files of the result.
    tree: String,
}

/// The result of a merge. `Service::finish_merge` saves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub branch: String,
    pub branch_commit: String,
    pub target: String,
    /// The new commit, or the commit of the target when it already had the code.
    pub commit: String,
    pub kind: MergeKind,
}

fn local(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

/// The commit of a local branch.
pub fn branch_commit(repo: &Path, branch: &str) -> Option<String> {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("{}^{{commit}}", local(branch))])
        .map(|s| s.trim().to_string())
}

/// The local branches that can be a target: all but the branches of the cards.
pub fn targets(repo: &Path) -> Vec<String> {
    let list = git(repo, &["for-each-ref", "--format=%(refname:lstrip=2)", "refs/heads"]).unwrap_or_default();
    list.lines().filter(|b| !b.starts_with("kartaro/")).map(String::from).collect()
}

/// The branch that is open in the folder.
pub fn current_branch(repo: &Path) -> Option<String> {
    git(repo, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map(|s| s.trim().to_string())
}

/// `true` when the folder has changes with no commit.
pub fn has_changes(folder: &Path) -> bool {
    git(folder, &["status", "--porcelain"]).is_some_and(|s| !s.trim().is_empty())
}

pub(crate) fn is_ancestor(repo: &Path, commit: &str, of: &str) -> bool {
    git(repo, &["merge-base", "--is-ancestor", commit, of]).is_some()
}

/// The folder that has the branch open.
pub(crate) fn open_in(repo: &Path, branch: &str) -> Option<PathBuf> {
    let list = git(repo, &["worktree", "list", "--porcelain"])?;
    let line = format!("branch {}", local(branch));
    list.split("\n\n")
        .find(|entry| entry.lines().any(|l| l == line))
        .and_then(|entry| entry.lines().next()?.strip_prefix("worktree "))
        .map(PathBuf::from)
        .filter(|folder| folder.is_dir())
}

/// Calculates the merge of `branch` into `target`. It changes no branch and no folder.
pub fn preview(repo: &Path, branch: &str, target: &str) -> Result<Preview, Error> {
    let commit = |b: &str| branch_commit(repo, b).ok_or_else(|| Error::Invalid(format!("no branch {b}")));
    let mut p = Preview { branch_commit: commit(branch)?, target_commit: commit(target)?, ..Default::default() };
    if is_ancestor(repo, &p.branch_commit, &p.target_commit) {
        p.merged = true;
        return Ok(p);
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.quotepath=false", "merge-tree", "--write-tree", "--name-only", "--no-messages"])
        .args([&p.target_commit, &p.branch_commit])
        .output()
        .map_err(|e| Error::Invalid(format!("cannot run git: {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().filter(|l| !l.is_empty()).map(String::from);
    p.tree = lines.next().unwrap_or_default();
    // Exit 1 is a conflict. An old git does not know `--write-tree` and shows its usage.
    match out.status.code() {
        Some(0) => {}
        Some(1) if !p.tree.is_empty() => {
            p.conflicts = lines.collect();
            p.conflicts.dedup();
        }
        _ => {
            let msg = String::from_utf8_lossy(&out.stderr);
            let msg = msg.lines().next().unwrap_or("git merge-tree failed").trim().to_string();
            let old = msg.starts_with("usage") || msg.contains("unknown option");
            return Err(Error::Invalid(if old { "the merge needs git 2.38 or newer".into() } else { msg }));
        }
    }
    // After a squash, the branch is not in the history of the target, but its code is.
    let target_tree = run(repo, &["rev-parse", &format!("{}^{{tree}}", p.target_commit)])?;
    p.merged = p.conflicts.is_empty() && target_tree.trim() == p.tree;
    let count = run(repo, &["rev-list", "--count", &format!("{}..{}", p.target_commit, p.branch_commit)])?;
    p.commits = count.trim().parse().unwrap_or(0);
    let stat = run(repo, &["diff", "--numstat", &format!("{}...{}", p.target_commit, p.branch_commit)])?;
    for line in stat.lines() {
        // A binary file has "-" for its counts.
        let mut counts = line.split('\t').map(|n| n.parse::<usize>().unwrap_or(0));
        p.files += 1;
        p.added += counts.next().unwrap_or(0);
        p.removed += counts.next().unwrap_or(0);
    }
    Ok(p)
}

/// Merges `branch` into `target`. An error leaves the target as it was.
pub fn merge(repo: &Path, branch: &str, target: &str, kind: MergeKind, message: &str) -> Result<Merged, Error> {
    let p = preview(repo, branch, target)?;
    let done = |commit: String| Merged {
        branch: branch.into(),
        branch_commit: p.branch_commit.clone(),
        target: target.into(),
        commit,
        kind,
    };
    if p.merged {
        return Ok(done(p.target_commit.clone()));
    }
    if !p.conflicts.is_empty() {
        return Err(Error::Invalid(format!("{branch} has a conflict with {target}")));
    }
    if message.trim().is_empty() {
        return Err(Error::Invalid("the commit message is empty".into()));
    }
    let mut args = vec!["commit-tree", &p.tree, "-p", &p.target_commit];
    if kind == MergeKind::Merge {
        args.extend(["-p", &p.branch_commit]);
    }
    args.extend(["-m", message.trim()]);
    let commit = run(repo, &args)?.trim().to_string();
    match open_in(repo, target) {
        // Git refuses when the folder has a change in one of the files, or when the target moved.
        Some(folder) => {
            run(&folder, &["merge", "--ff-only", "--quiet", &commit])
                .map_err(|e| Error::Invalid(format!("{target} is open in {} ({e})", folder.display())))?;
        }
        // The old commit makes git refuse when the target moved.
        None => {
            run(repo, &["update-ref", "-m", "kartaro: merge", &local(target), &commit, &p.target_commit])?;
        }
    }
    Ok(done(commit))
}

/// Deletes a merged branch, only when it is still at `commit` and no folder has it open.
pub fn delete_branch(repo: &Path, branch: &str, commit: &str) -> bool {
    open_in(repo, branch).is_none() && git(repo, &["update-ref", "-d", &local(branch), commit]).is_some()
}

/// The comment for the agent when a branch has a conflict.
pub fn conflict_comment(target: &str, files: &[String]) -> String {
    let files: Vec<String> = files.iter().map(|f| format!("- `{f}`")).collect();
    format!(
        "The branch of this card has a conflict with `{target}`. Merge `{target}` into the branch, fix the conflict \
         and send the card to review again. The files:\n\n{}",
        files.join("\n")
    )
}
