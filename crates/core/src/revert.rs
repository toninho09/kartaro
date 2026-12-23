//! The revert of the merge of a card. Git calculates the result with no change to a folder, so a
//! conflict changes nothing. The revert adds one commit to the target: it rewrites no history.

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

/// Calculates the revert of `commit` against `target`. It changes no branch and no folder.
pub fn preview(repo: &Path, commit: &str, target: &str) -> Result<Preview, Error> {
    let target_commit =
        merge::branch_commit(repo, target).ok_or_else(|| Error::Invalid(format!("no branch {target}")))?;
    if !merge::is_ancestor(repo, commit, &target_commit) {
        return Err(Error::Invalid(format!("{} is not in {target}", short(commit))));
    }
    let mut p = Preview { target_commit, ..Default::default() };
    // Undo the merge against its first parent: a three-way merge of the target with the parent of
    // `commit`, with `commit` as the base.
    let parent = run(repo, &["rev-parse", &format!("{commit}^1")])?;
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.quotepath=false", "merge-tree", "--write-tree", "--name-only", "--no-messages"])
        .arg(format!("--merge-base={commit}"))
        .args([&p.target_commit, parent.trim()])
        .output()
        .map_err(|e| Error::Invalid(format!("cannot run git: {e}")))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines().filter(|l| !l.is_empty()).map(String::from);
    p.tree = lines.next().unwrap_or_default();
    // Exit 1 is a conflict. An old git does not know `--merge-base` and shows its usage.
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
            return Err(Error::Invalid(if old { "the revert needs git 2.40 or newer".into() } else { msg }));
        }
    }
    let target_tree = run(repo, &["rev-parse", &format!("{}^{{tree}}", p.target_commit)])?;
    p.reverted = p.conflicts.is_empty() && target_tree.trim() == p.tree;
    if p.conflicts.is_empty() {
        let (files, added, removed) = merge::diff_counts(repo, &[&p.target_commit, &p.tree])?;
        p.files = files;
        p.added = added;
        p.removed = removed;
    }
    Ok(p)
}

/// Reverts `commit` on `target`. An error leaves the target as it was.
pub fn revert(repo: &Path, commit: &str, target: &str, message: &str) -> Result<Reverted, Error> {
    let p = preview(repo, commit, target)?;
    if p.reverted {
        return Ok(Reverted { target: target.into(), commit: p.target_commit });
    }
    if !p.conflicts.is_empty() {
        return Err(Error::Invalid(format!("{target} has a conflict with the revert of {}", short(commit))));
    }
    if message.trim().is_empty() {
        return Err(Error::Invalid("the commit message is empty".into()));
    }
    let new = run(repo, &["commit-tree", &p.tree, "-p", &p.target_commit, "-m", message.trim()])?;
    let new = new.trim().to_string();
    merge::move_branch(repo, target, &p.target_commit, &new, "kartaro: revert")?;
    Ok(Reverted { target: target.into(), commit: new })
}

/// The commit message that Kartaro suggests for a revert.
pub fn message(title: &str, reference: &str, commit: &str) -> String {
    format!("Revert \"{title} ({reference})\"\n\nThis reverts commit {commit}.")
}

/// An error while a folder has the branch of a card open: the dispatcher can still use its worktree
/// for some seconds after the merge.
pub fn check_closed(repo: &Path, branch: &str, reference: &str) -> Result<(), Error> {
    match merge::open_in(repo, branch) {
        Some(_) => Err(Error::Invalid(format!("the worktree of {reference} is still open; try again after it closes"))),
        None => Ok(()),
    }
}

/// Renames the local branch of a card to `<branch>-reverted-<first 7 characters of commit>`, so the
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
