//! The git worktree of a card (P-33): a folder and a branch for each card, so that agents work at
//! the same time in one repository.

use std::path::{Path, PathBuf};

use crate::merge::{branch_commit, is_ancestor};
use crate::repo::{git, run};
use crate::{CardMerge, Error};

/// The branch of a card, for example `kartaro/api-12`.
pub fn branch(key: &str, number: i64) -> String {
    format!("kartaro/{key}-{number}")
}

fn has_branch(repo: &Path, branch: &str) -> bool {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_some()
}

/// The git name of the base of the worktrees. An empty `base` is the `HEAD` of the repository.
fn base_ref(base: &str) -> String {
    if base.is_empty() { "HEAD".into() } else { format!("refs/heads/{base}") }
}

/// Why the worktrees cannot start at `base`.
pub fn base_error(repo: &Path, base: &str) -> Option<String> {
    (!base.is_empty() && !has_branch(repo, base)).then(|| format!("the base branch {base} does not exist"))
}

/// Returns the worktree of the card in `root`. A new worktree starts at the branch `base`, or at
/// the branch of the card when it exists.
pub fn ensure(repo: &Path, root: &Path, key: &str, number: i64, base: &str) -> Result<(PathBuf, String), Error> {
    let branch = branch(key, number);
    let folder = root.join(format!("{key}-{number}"));
    if folder.join(".git").exists() {
        return Ok((folder, branch));
    }
    std::fs::create_dir_all(root).map_err(|e| Error::Invalid(format!("cannot make {}: {e}", root.display())))?;
    // Git keeps the entry of a folder that the user deleted.
    run(repo, &["worktree", "prune"])?;
    let path = folder.to_string_lossy();
    if has_branch(repo, &branch) {
        run(repo, &["worktree", "add", &path, &branch])?;
    } else {
        run(repo, &["worktree", "add", "-b", &branch, &path, &base_ref(base)])?;
    }
    Ok((folder, branch))
}

/// The branch that must go into `base` before the code of a finished card is there. `None` when it
/// is there. A deleted branch with no saved merge is merged.
pub fn unmerged(repo: &Path, key: &str, number: i64, merge: Option<&CardMerge>, base: &str) -> Option<String> {
    let (branch, base) = (branch(key, number), base_ref(base));
    let tip = branch_commit(repo, &branch);
    if tip.as_ref().is_some_and(|tip| is_ancestor(repo, tip, &base)) {
        return None;
    }
    // A squash is not in the history of the branch, so the saved merge tells where the code is.
    match merge.filter(|m| tip.as_ref().is_none_or(|tip| *tip == m.branch_commit)) {
        Some(m) if is_ancestor(repo, &m.commit, &base) => None,
        // The commit left its target: the user changed the history, so the merge tells nothing.
        Some(m) if is_ancestor(repo, &m.commit, &format!("refs/heads/{}", m.target)) => Some(m.target.clone()),
        _ => tip.map(|_| branch),
    }
}

/// Removes the worktree. Git refuses when it has changes without a commit. The branch stays.
pub fn remove(folder: &Path) -> Result<(), Error> {
    let main = git(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .ok_or_else(|| Error::Invalid(format!("{} is not a git worktree", folder.display())))?;
    run(Path::new(main.trim()), &["worktree", "remove", &folder.to_string_lossy()]).map(|_| ())
}
