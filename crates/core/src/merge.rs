//! The merge of the branch of a card (P-34). Git calculates the result with no change to a
//! folder, so a conflict changes nothing.
//! Doc: docs/business-rules/code/merge.md

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::repo::{git, run};
use crate::{CardBranch, Error};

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
    /// `true` when this merge made a new commit.
    pub new_commit: bool,
    pub kind: MergeKind,
    pub check: MergeCheck,
}

/// The check of the merged code (P-42).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MergeCheck {
    /// The project has no check command, or the merge made no commit.
    #[default]
    None,
    Passed,
    /// The human merged after a failure.
    Failed,
}

impl MergeCheck {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeCheck::None => "",
            MergeCheck::Passed => "passed",
            MergeCheck::Failed => "failed",
        }
    }
}

/// A merge commit that is in no branch yet.
pub(crate) struct Prepared {
    pub merged: Merged,
    pub target_commit: String,
    /// The result has the same files as the branch.
    pub same_code: bool,
}

impl Prepared {
    /// The target already has the code: there is no new commit.
    pub fn done(&self) -> bool {
        self.merged.commit == self.target_commit
    }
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

/// `true` when the folder has changes with no commit. The git config of the user can hide the new files.
pub fn has_changes(folder: &Path) -> bool {
    git(folder, &["status", "--porcelain", "--untracked-files=normal"]).is_some_and(|s| !s.trim().is_empty())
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
    let (files, added, removed) = diff_counts(repo, &[&format!("{}...{}", p.target_commit, p.branch_commit)])?;
    p.files = files;
    p.added = added;
    p.removed = removed;
    Ok(p)
}

/// The preview for a card. The worktree must have no changes, because they would not be in the merge.
pub fn preview_card(repo: &Path, card: &CardBranch, target: &str) -> Result<Preview, Error> {
    if card.folder.as_ref().is_some_and(|f| f.is_dir() && has_changes(f)) {
        let text = "The worktree has changes with no commit. Commit or delete them first.";
        return Err(Error::Invalid(text.into()));
    }
    preview(repo, &card.branch, target)
}

/// The target that a merge dialog selects first: the last one, else the open branch, else the first.
pub fn default_target(targets: &[String], last: &str, current: Option<String>) -> String {
    let known = |t: &String| targets.contains(t);
    Some(last.to_string()).filter(known).or(current.filter(known)).or(targets.first().cloned()).unwrap_or_default()
}

/// The commit message that Kartaro suggests for the merge of a card.
pub fn message(title: &str, reference: &str) -> String {
    format!("{title} ({reference})")
}

/// Merges `branch` into `target`. An error leaves the target as it was.
pub fn merge(repo: &Path, branch: &str, target: &str, kind: MergeKind, message: &str) -> Result<Merged, Error> {
    let p = prepare(repo, branch, target, kind, message)?;
    apply(repo, &p)?;
    Ok(p.merged)
}

/// Makes the merge commit and changes no branch.
pub(crate) fn prepare(
    repo: &Path,
    branch: &str,
    target: &str,
    kind: MergeKind,
    message: &str,
) -> Result<Prepared, Error> {
    let p = preview(repo, branch, target)?;
    let done = |commit: String, same_code: bool, new_commit: bool| Prepared {
        merged: Merged {
            branch: branch.into(),
            branch_commit: p.branch_commit.clone(),
            target: target.into(),
            commit,
            new_commit,
            kind,
            check: MergeCheck::None,
        },
        target_commit: p.target_commit.clone(),
        same_code,
    };
    if p.merged {
        return Ok(done(p.target_commit.clone(), false, false));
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
    let branch_tree = run(repo, &["rev-parse", &format!("{}^{{tree}}", p.branch_commit)])?;
    Ok(done(commit, branch_tree.trim() == p.tree, true))
}

/// Merges `branch` into `target` with a merge commit, also when the code is already there.
/// An error leaves the target as it was.
pub(crate) fn merge_with_commit(repo: &Path, branch: &str, target: &str, message: &str) -> Result<Merged, Error> {
    let p = preview(repo, branch, target)?;
    if !p.conflicts.is_empty() {
        return Err(Error::Invalid(format!("{branch} has a conflict with {target}")));
    }
    if message.trim().is_empty() {
        return Err(Error::Invalid("the commit message is empty".into()));
    }
    let args = ["commit-tree", &p.tree, "-p", &p.target_commit, "-p", &p.branch_commit, "-m", message.trim()];
    let commit = run(repo, &args)?.trim().to_string();
    let branch_tree = run(repo, &["rev-parse", &format!("{}^{{tree}}", p.branch_commit)])?;
    let merged = Merged {
        branch: branch.into(),
        branch_commit: p.branch_commit.clone(),
        target: target.into(),
        commit,
        new_commit: true,
        kind: MergeKind::Merge,
        check: MergeCheck::None,
    };
    let prepared = Prepared { merged, target_commit: p.target_commit.clone(), same_code: branch_tree.trim() == p.tree };
    apply(repo, &prepared)?;
    Ok(prepared.merged)
}

/// The count of files and of added and removed lines in `git diff --numstat <args>`.
pub(crate) fn diff_counts(repo: &Path, args: &[&str]) -> Result<(usize, usize, usize), Error> {
    let stat = run(repo, &[&["diff", "--numstat"], args].concat())?;
    let mut counts = (0, 0, 0);
    for line in stat.lines() {
        // A binary file has "-" for its counts.
        let mut nums = line.split('\t').map(|n| n.parse::<usize>().unwrap_or(0));
        counts.0 += 1;
        counts.1 += nums.next().unwrap_or(0);
        counts.2 += nums.next().unwrap_or(0);
    }
    Ok(counts)
}

/// Moves a local branch from `old` to `commit`: `git merge --ff-only` in the folder that has it
/// open, else `update-ref` with the old commit.
pub(crate) fn move_branch(repo: &Path, branch: &str, old: &str, commit: &str, reflog: &str) -> Result<(), Error> {
    match open_in(repo, branch) {
        // Git refuses when the folder has a change in one of the files, or when the branch moved.
        Some(folder) => {
            // An autostash can leave conflict markers, and by default git replaces an ignored file.
            run(&folder, &["merge", "--ff-only", "--no-autostash", "--no-overwrite-ignore", "--quiet", commit])
                .map_err(|e| Error::Invalid(format!("{branch} is open in {} ({e})", folder.display())))?;
        }
        // The old commit makes git refuse when the branch moved.
        None => {
            run(repo, &["update-ref", "-m", reflog, &local(branch), commit, old])?;
        }
    }
    Ok(())
}

/// Moves the target to the merge commit.
pub(crate) fn apply(repo: &Path, p: &Prepared) -> Result<(), Error> {
    if p.done() {
        return Ok(());
    }
    move_branch(repo, &p.merged.target, &p.target_commit, &p.merged.commit, "kartaro: merge")
}

/// Deletes a merged branch, only when it is still at `commit` and no folder has it open.
pub fn delete_branch(repo: &Path, branch: &str, commit: &str) -> bool {
    let deleted = open_in(repo, branch).is_none() && git(repo, &["update-ref", "-d", &local(branch), commit]).is_some();
    if deleted {
        // `update-ref` keeps the config of the branch.
        let _ = git(repo, &["config", "--local", "--unset-all", &crate::worktree::base_key(branch)]);
    }
    deleted
}

/// The comment for the agent when a branch has a conflict. `owner` is `this card` or `the plan`.
pub fn conflict_comment(owner: &str, target: &str, files: &[String]) -> String {
    conflict_comment_into(owner, target, None, files)
}

/// The comment for the agent when a branch has a conflict, with the branch of the card for a plan that
/// shares one branch (P-152).
pub fn conflict_comment_into(owner: &str, target: &str, card: Option<&str>, files: &[String]) -> String {
    let files: Vec<String> = files.iter().map(|f| format!("- `{f}`")).collect();
    let branch = card.map_or_else(|| "the branch".to_string(), |card| format!("the branch `{card}`"));
    let keep = card.map_or_else(String::new, |_| format!(" The agent does not change `{target}`."));
    format!(
        "The branch of {owner} has a conflict with `{target}`. Merge `{target}` into {branch}, fix the conflict \
         and send the card to review again.{keep} The files:\n\n{}",
        files.join("\n")
    )
}
