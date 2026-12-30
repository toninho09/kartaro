//! The git worktree of a card (P-33): a folder and a branch for each card, so that agents work at
//! the same time in one repository.
//! Doc: docs/business-rules/workflow/worktrees.md

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::check::{self, CheckOutcome};
use crate::merge::{branch_commit, current_branch, has_changes, is_ancestor};
use crate::repo::{git, run};
use crate::sandbox::Policy;
use crate::{CardMerge, CheckCommand, Error};

/// The branch of a worktree, for example `kartaro/api-12`. `name` comes from `Service::card_worktree`.
pub fn branch(name: &str) -> String {
    format!("kartaro/{name}")
}

fn has_branch(repo: &Path, branch: &str) -> bool {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_some()
}

/// The git name of the base of the worktrees. An empty `base` is the `HEAD` of the repository.
fn base_ref(base: &str) -> String {
    if base.is_empty() { "HEAD".into() } else { format!("refs/heads/{base}") }
}

/// The git config key that has the base of `branch` (P-155). It follows the branch in a rename.
pub(crate) fn base_key(branch: &str) -> String {
    format!("branch.{branch}.kartaroBase")
}

/// Saves the name of the base of a new branch (P-155). An empty `base` is the open branch of the
/// repository. An error does not stop the start: `Service::code_base` has other sources.
fn save_base(repo: &Path, branch: &str, base: &str) {
    let name = if base.is_empty() { current_branch(repo) } else { Some(base.to_string()) };
    let key = base_key(branch);
    let _ = match name {
        Some(name) => git(repo, &["config", "--local", "--replace-all", &key, &name]),
        // A detached HEAD has no name. Remove the value of an old branch with the same name.
        None => git(repo, &["config", "--local", "--unset-all", &key]),
    };
}

/// The base that Kartaro saved when it made `branch` (P-155).
pub(crate) fn saved_base(repo: &Path, branch: &str) -> Option<String> {
    git(repo, &["config", "--local", "--get", &base_key(branch)]).map(|s| s.trim().to_string())
}

/// Why the worktrees cannot start at `base`.
pub fn base_error(repo: &Path, base: &str) -> Option<String> {
    (!base.is_empty() && !has_branch(repo, base)).then(|| format!("the base branch {base} does not exist"))
}

/// The commit of the base of the worktrees. An empty `base` is the `HEAD` of the repository.
pub(crate) fn base_commit(repo: &Path, base: &str) -> Option<String> {
    if base.is_empty() {
        git(repo, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).map(|s| s.trim().to_string())
    } else {
        branch_commit(repo, base)
    }
}

/// The git folder that all the worktrees of a repository share.
// decisions (A-32)
pub(crate) fn git_dir(dir: &Path) -> Option<PathBuf> {
    let path = git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    std::fs::canonicalize(path.trim()).ok()
}

/// An error when `name` has old work that no run of the project made, for example of a deleted project with
/// the same key (P-100). A new card must not start on it.
pub(crate) fn check_unused(repo: &Path, root: &Path, name: &str, base: &str) -> Result<(), Error> {
    let (branch, folder) = (branch(name), root.join(name));
    if folder.join(".git").exists() && has_changes(&folder) {
        return Err(Error::Invalid(format!(
            "{} has changes of an old card with the same number; save them, then remove the folder",
            folder.display()
        )));
    }
    if branch_commit(repo, &branch).is_some_and(|tip| !is_ancestor(repo, &tip, &base_ref(base))) {
        return Err(Error::Invalid(format!(
            "the branch {branch} has commits of an old card with the same number; rename or delete the branch"
        )));
    }
    Ok(())
}

/// Returns the worktree `name` of a card or a plan in `root`. A new worktree starts at the branch `base`,
/// or at its own branch when it exists.
pub fn ensure(repo: &Path, root: &Path, name: &str, base: &str) -> Result<(PathBuf, String), Error> {
    let branch = branch(name);
    let folder = root.join(name);
    if folder.join(".git").exists() {
        // An old project with the same key, or an old clone, can have a folder with this name.
        if git_dir(&folder).is_none_or(|dir| Some(dir) != git_dir(repo)) {
            return Err(Error::Invalid(format!(
                "{} is not a worktree of this repository. If the repository moved, run `git worktree repair` with this \
                 folder. Else move the folder",
                folder.display()
            )));
        }
        lock(repo, &folder);
        return Ok((folder, branch));
    }
    std::fs::create_dir_all(root).map_err(|e| Error::Invalid(format!("cannot make {}: {e}", root.display())))?;
    // Git keeps the entry of a folder that the user deleted.
    unlock(repo, &folder);
    run(repo, &["worktree", "prune"])?;
    let path = folder.to_string_lossy();
    if has_branch(repo, &branch) {
        run(repo, &["worktree", "add", "--lock", &path, &branch])?;
    } else {
        run(repo, &["worktree", "add", "--lock", "-b", &branch, &path, &base_ref(base)])?;
        save_base(repo, &branch, base);
    }
    Ok((folder, branch))
}

/// An error when `target` cannot be the target branch of a plan (P-d20261230). It can be a new branch.
pub(crate) fn check_target(repo: &Path, target: &str) -> Result<(), Error> {
    if target.starts_with("kartaro/") {
        return Err(Error::Invalid("the branches kartaro/… are for the cards and the plans".into()));
    }
    if target.starts_with('-') || git(repo, &["check-ref-format", &format!("refs/heads/{target}")]).is_none() {
        return Err(Error::Invalid(format!("'{target}' is not a valid branch name")));
    }
    Ok(())
}

/// Makes the target branch of a plan at `base` when it does not exist (P-d20261230).
pub(crate) fn ensure_target(repo: &Path, target: &str, base: &str) -> Result<(), Error> {
    if has_branch(repo, target) {
        return Ok(());
    }
    if let Some(e) = base_error(repo, base) {
        return Err(Error::Invalid(e));
    }
    run(repo, &["branch", target, &base_ref(base)])?;
    Ok(())
}

/// Returns the branch `branch(name)`. A new branch starts at `base`. The branch of a plan has no
/// worktree (P-152).
pub(crate) fn ensure_branch(repo: &Path, name: &str, base: &str) -> Result<String, Error> {
    let branch = branch(name);
    if !has_branch(repo, &branch) {
        run(repo, &["branch", &branch, &base_ref(base)])?;
        save_base(repo, &branch, base);
    }
    Ok(branch)
}

/// The file in the git folder of a worktree that has the setup command that passed. It goes away with
/// the worktree.
const SETUP_MARK: &str = "kartaro-setup";

/// Runs the setup command in the worktree (P-64). It does not run again when the same command passed
/// there. `None`: `stop` ended the command.
pub(crate) fn set_up(
    repo: &Path,
    folder: &Path,
    (command, limit): &CheckCommand,
    sandbox: Option<&Policy>,
    stop: impl Fn() -> bool,
) -> Result<Option<CheckOutcome>, Error> {
    let mark = run(folder, &["rev-parse", "--path-format=absolute", "--git-path", SETUP_MARK])?;
    let mark = Path::new(mark.trim());
    if std::fs::read_to_string(mark).is_ok_and(|done| done == *command) {
        return Ok(Some(CheckOutcome { name: "setup", passed: true, exit: Some(0), ..Default::default() }));
    }
    let outcome = check::run_with(folder, command, &[("KARTARO_REPO", repo.as_os_str())], sandbox, *limit, stop);
    let outcome = outcome.map(|o| CheckOutcome { name: "setup", ..o });
    if outcome.as_ref().is_some_and(|o| o.passed) {
        // The command can write in the git folder. A link that it left at `mark` must not move this write.
        let _ = std::fs::remove_file(mark);
        let file = std::fs::File::options().write(true).create_new(true).open(mark);
        file.and_then(|mut file| file.write_all(command.as_bytes()))
            .map_err(|e| Error::Invalid(format!("cannot save the setup: {e}")))?;
    }
    Ok(outcome)
}

/// The branch that must go into `base` before the code of a finished card is there. `None` when it
/// is there. A deleted branch with no saved merge is merged.
pub fn unmerged(repo: &Path, name: &str, merge: Option<&CardMerge>, base: &str) -> Option<String> {
    let (branch, base) = (branch(name), base_ref(base));
    let tip = branch_commit(repo, &branch);
    if tip.as_ref().is_some_and(|tip| is_ancestor(repo, tip, &base)) {
        return None;
    }
    // A squash is not in the history of the branch, so the saved merge tells where the code is.
    match merge.filter(|m| tip.as_ref().is_none_or(|tip| *tip == m.branch_commit)) {
        Some(m) if is_ancestor(repo, &m.commit, &base) => None,
        // The commit left its target: the user changed the history, so the merge tells nothing.
        Some(m) if is_ancestor(repo, &m.commit, &format!("refs/heads/{}", m.target)) => Some(m.target.clone()),
        // The server merged it, and the local branch does not have it yet (P-93).
        Some(m) if m.on_server => Some(format!("{} from the server", m.target)),
        _ => tip.map(|_| branch),
    }
}

/// A lock keeps `git worktree prune` away from the git data of the worktree. A sandbox does not show the
/// folders of the other worktrees, so a `prune` of its agent would remove them (M-43). An error means that
/// the worktree has a lock already.
fn lock(repo: &Path, folder: &Path) {
    let _ = run(repo, &["worktree", "lock", &folder.to_string_lossy()]);
}

/// An error means that the worktree has no lock, or that there is no worktree.
pub(crate) fn unlock(repo: &Path, folder: &Path) {
    let _ = run(repo, &["worktree", "unlock", &folder.to_string_lossy()]);
}

/// Removes the worktree. Git refuses when it has changes without a commit. The branch stays.
pub fn remove(folder: &Path) -> Result<(), Error> {
    let main = git(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .ok_or_else(|| Error::Invalid(format!("{} is not a git worktree", folder.display())))?;
    let main = Path::new(main.trim());
    // The git config of the user can hide the new files from this check.
    let config = "status.showUntrackedFiles=normal";
    unlock(main, folder);
    let removed = run(main, &["-c", config, "worktree", "remove", &folder.to_string_lossy()]).map(|_| ());
    removed.inspect_err(|_| lock(main, folder))
}
