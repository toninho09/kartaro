//! The revert of the merges of a card or a plan. Git calculates the result with no change to a folder, so a
//! conflict changes nothing. The revert adds one commit to the target: it rewrites no history.
//! Doc: docs/business-rules/code/queue-revert.md

use std::path::Path;
use std::process::Command;

use crate::Error;
use crate::merge;
use crate::repo::run;

/// What a revert brings to the target.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub target_commit: String,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// The files with a conflict. Empty = the revert is possible.
    pub conflicts: Vec<String>,
    /// The target has no code of the merge any more, for example after a manual revert.
    pub reverted: bool,
    /// The files of the result.
    tree: String,
}

/// The result of a revert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reverted {
    pub target: String,
    /// The new commit, or the commit of the target when it was reverted already.
    pub commit: String,
}

/// The first 7 characters of a commit.
fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// The line in the commit message that names a reverted commit.
fn revert_line(commit: &str) -> String {
    format!("This reverts commit {commit}.")
}

/// Undoes `commit` against its first parent in `ours`: a three-way merge of `ours` with the parent of
/// `commit`, with `commit` as the base. Gives the tree of the result and the files with a conflict.
fn undo(repo: &Path, commit: &str, ours: &str) -> Result<(String, Vec<String>), Error> {
    let parent = run(repo, &["rev-parse", &format!("{commit}^1")])?;
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.quotepath=false", "merge-tree", "--write-tree", "--name-only", "--no-messages"])
        .arg(format!("--merge-base={commit}"))
        .args([ours, parent.trim()])
        .output()
        .map_err(|e| Error::Invalid(format!("cannot run git: {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().filter(|l| !l.is_empty()).map(String::from);
    let tree = lines.next().unwrap_or_default();
    // Exit 1 is a conflict. An old git does not know `--merge-base` and shows its usage.
    match out.status.code() {
        Some(0) => Ok((tree, Vec::new())),
        Some(1) if !tree.is_empty() => {
            let mut conflicts: Vec<String> = lines.collect();
            conflicts.dedup();
            Ok((tree, conflicts))
        }
        _ => {
            let msg = String::from_utf8_lossy(&out.stderr);
            let msg = msg.lines().next().unwrap_or("git merge-tree failed").trim().to_string();
            let old = msg.starts_with("usage") || msg.contains("unknown option");
            Err(Error::Invalid(if old { "the revert needs git 2.40 or newer".into() } else { msg }))
        }
    }
}

/// `true` when the last commit of the target is the revert of all the `commits`. After a crash, a
/// second revert of many commits can give a conflict that is not real.
fn tip_reverts(repo: &Path, commits: &[String], target_commit: &str) -> Result<bool, Error> {
    let text = run(repo, &["log", "-1", "--no-show-signature", "--format=%B", target_commit])?;
    Ok(commits.iter().all(|c| text.lines().any(|l| l.trim() == revert_line(c))))
}

/// Calculates the revert of `commits`, newest first, against `target`. It changes no branch and no
/// folder. It stops at the first commit with a conflict.
pub fn preview(repo: &Path, commits: &[String], target: &str) -> Result<Preview, Error> {
    let target_commit =
        merge::branch_commit(repo, target).ok_or_else(|| Error::Invalid(format!("no branch {target}")))?;
    if let Some(commit) = commits.iter().find(|c| !merge::is_ancestor(repo, c, &target_commit)) {
        return Err(Error::Invalid(format!("{} is not in {target}", short(commit))));
    }
    let target_tree = run(repo, &["rev-parse", &format!("{target_commit}^{{tree}}")])?.trim().to_string();
    let mut p = Preview { tree: target_tree.clone(), target_commit, ..Default::default() };
    if commits.len() > 1 && tip_reverts(repo, commits, &p.target_commit)? {
        p.reverted = true;
        return Ok(p);
    }
    let mut ours = p.target_commit.clone();
    for (i, commit) in commits.iter().enumerate() {
        if i > 0 {
            // `merge-tree` needs a commit. No branch has this one.
            ours = run(repo, &["commit-tree", &p.tree, "-m", "kartaro: revert"])?.trim().to_string();
        }
        (p.tree, p.conflicts) = undo(repo, commit, &ours)?;
        if !p.conflicts.is_empty() {
            return Ok(p);
        }
    }
    p.reverted = target_tree == p.tree;
    (p.files, p.added, p.removed) = merge::diff_counts(repo, &[&p.target_commit, &p.tree])?;
    Ok(p)
}

/// Reverts `commits`, newest first, on `target` with one commit. An error leaves the target as it was.
pub fn revert(repo: &Path, commits: &[String], target: &str, message: &str) -> Result<Reverted, Error> {
    let p = preview(repo, commits, target)?;
    if p.reverted {
        return Ok(Reverted { target: target.into(), commit: p.target_commit });
    }
    if !p.conflicts.is_empty() {
        let names: Vec<&str> = commits.iter().map(|c| short(c)).collect();
        return Err(Error::Invalid(format!("{target} has a conflict with the revert of {}", names.join(", "))));
    }
    let mut message = message.trim().to_string();
    if message.is_empty() {
        return Err(Error::Invalid("the commit message is empty".into()));
    }
    if commits.len() > 1 {
        // `tip_reverts` needs these lines, also when the user removed them.
        let missing: Vec<String> =
            commits.iter().map(|c| revert_line(c)).filter(|line| !message.lines().any(|l| l.trim() == line)).collect();
        if !missing.is_empty() {
            message = format!("{message}\n\n{}", missing.join("\n"));
        }
    }
    let new = run(repo, &["commit-tree", &p.tree, "-p", &p.target_commit, "-m", &message])?;
    let new = new.trim().to_string();
    merge::move_branch(repo, target, &p.target_commit, &new, "kartaro: revert")?;
    Ok(Reverted { target: target.into(), commit: new })
}

/// The commit message that Kartaro suggests for a revert.
pub fn message(title: &str, reference: &str, commits: &[String]) -> String {
    let lines: Vec<String> = commits.iter().map(|c| revert_line(c)).collect();
    format!("Revert \"{title} ({reference})\"\n\n{}", lines.join("\n"))
}

/// An error while a folder has the branch of a card open: the dispatcher can still use its worktree
/// for some seconds after the merge.
pub fn check_closed(repo: &Path, branch: &str, reference: &str) -> Result<(), Error> {
    match merge::open_in(repo, branch) {
        Some(_) => Err(Error::Invalid(format!("the worktree of {reference} is still open; try again after it closes"))),
        None => Ok(()),
    }
}

/// Renames the local branch of a card or a plan to `<branch>-reverted-<first 7 characters of commit>`, so the
/// next work of the card starts on a new branch and git does not see it as merged.
pub fn set_aside(repo: &Path, branch: &str, commit: &str) -> Result<(), Error> {
    if merge::branch_commit(repo, branch).is_none() {
        // The rename can run again after a crash: a branch that is gone is not an error.
        return Ok(());
    }
    let new = format!("{branch}-reverted-{}", short(commit));
    if let Some(folder) = merge::open_in(repo, branch) {
        return Err(Error::Invalid(format!("{branch} is open in {}; close the folder first", folder.display())));
    }
    if merge::branch_commit(repo, &new).is_some() {
        return Err(Error::Invalid(format!("the branch {new} exists already")));
    }
    run(repo, &["branch", "-m", branch, &new])?;
    Ok(())
}
