//! The git worktree of a card (P-33): a folder and a branch for each card, so that agents work at
//! the same time in one repository.

use std::path::{Path, PathBuf};

use crate::Error;
use crate::repo::{git, run};

/// The branch of a card, for example `kartaro/api-12`.
pub fn branch(key: &str, number: i64) -> String {
    format!("kartaro/{key}-{number}")
}

fn has_branch(repo: &Path, branch: &str) -> bool {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_some()
}

/// Returns the worktree of the card in `root`. A new worktree starts at the `HEAD` of `repo`, or
/// at the branch of the card when it exists.
pub fn ensure(repo: &Path, root: &Path, key: &str, number: i64) -> Result<(PathBuf, String), Error> {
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
        run(repo, &["worktree", "add", "-b", &branch, &path, "HEAD"])?;
    }
    Ok((folder, branch))
}

/// The first branch of `cards` that is not in the `HEAD` of `repo`. A deleted branch is merged.
pub fn unmerged(repo: &Path, cards: &[(String, i64)]) -> Option<String> {
    cards
        .iter()
        .map(|(key, number)| branch(key, *number))
        .find(|b| has_branch(repo, b) && git(repo, &["merge-base", "--is-ancestor", b, "HEAD"]).is_none())
}

/// Removes the worktree. Git refuses when it has changes without a commit. The branch stays.
pub fn remove(folder: &Path) -> Result<(), Error> {
    let main = git(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .ok_or_else(|| Error::Invalid(format!("{} is not a git worktree", folder.display())))?;
    run(Path::new(main.trim()), &["worktree", "remove", &folder.to_string_lossy()]).map(|_| ())
}
