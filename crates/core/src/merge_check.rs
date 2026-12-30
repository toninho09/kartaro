//! The check of a merge (P-42): the check command of the project runs on the merged code before the
//! target branch moves. Two cards can pass alone and fail together.
//!
//! The check uses the worktree of the card, because a new folder has no build files. The worktree
//! has the merge commit for this time, then its branch again. A lock file in `merges/` tells the
//! dispatcher about it, also after a crash.
//! Doc: docs/business-rules/code/merge.md

use std::fs::OpenOptions;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::check::{self, CheckOutcome};
use crate::journal::{self, OrLog};
use crate::lock::{self, LockFile};
use crate::merge::{self, MergeCheck, MergeKind, Merged};
use crate::repo::run as git;
use crate::{
    CardBranch, CheckCommand, CheckItem, CheckList, CheckMode, CheckOnFailure, Error, ProjectSandbox, worktree,
};

/// How many times a target that moves during the check starts the check again.
const TRIES: usize = 3;
/// The message of the changes in `git stash`.
const STASH: &str = "kartaro: changes during the check of a merge";
/// The part of the check output that goes in the comment for the agent.
const COMMENT_CHARS: usize = 6000;

pub struct Request {
    /// The data folder of Kartaro.
    pub home: PathBuf,
    pub repo: PathBuf,
    pub reference: String,
    pub card: CardBranch,
    pub target: String,
    pub kind: MergeKind,
    pub message: String,
    /// The ordered check commands. `None` = no check.
    pub check: Option<CheckList>,
    /// The mode of the check list (P-c165).
    pub check_mode: CheckMode,
    /// The option for a failed check command (P-c166).
    pub check_on_failure: CheckOnFailure,
    /// The setup command (P-64). It runs only in a temporary folder.
    pub setup: Option<CheckCommand>,
    /// The sandbox of the project, for the check and the setup (A-41).
    pub sandbox: Option<ProjectSandbox>,
    /// The check passed for this commit when the card went to review.
    pub passed: Option<String>,
    /// "Merge anyway": the check failed and the human merges all the same.
    pub force: bool,
    /// The check runs one more time when the time limit stops it (P-c156). Only the dispatcher sets it:
    /// in the GUI a human waits for the end of the check.
    pub again: bool,
}

#[derive(Debug)]
pub enum Outcome {
    Merged(Merged),
    /// The check failed. Nothing changed.
    Failed(CheckOutcome),
    /// The human stopped the check. Nothing changed.
    Stopped,
}

/// Merges the branch of a card when the check passes. `allowed` runs after the check: the card can
/// move while the check works.
pub fn run(r: &Request, stop: &dyn Fn() -> bool, allowed: impl Fn() -> Result<(), Error>) -> Result<Outcome, Error> {
    run_with_checks(r, stop, allowed, &mut |_| {})
}

/// Merges the branch of a card when the check passes. `ended` receives each check run that ends.
/// `allowed` runs after the check: the card can move while the check works.
pub fn run_with_checks(
    r: &Request,
    stop: &dyn Fn() -> bool,
    allowed: impl Fn() -> Result<(), Error>,
    ended: &mut dyn FnMut(&CheckOutcome),
) -> Result<Outcome, Error> {
    let mut lock = Lock::take(&r.home, &r.reference)?;
    for _ in 0..TRIES {
        let mut p = merge::prepare(&r.repo, &r.card.branch, &r.target, r.kind, &r.message)?;
        if !p.done() {
            p.merged.check = match &r.check {
                None => MergeCheck::None,
                Some(_) if r.force => MergeCheck::Failed,
                // The target has nothing new, so the merge has the code that passed.
                Some(_) if p.same_code && r.passed.as_ref() == Some(&p.merged.branch_commit) => MergeCheck::Passed,
                Some(commands) => {
                    match lock.check(r, &p.merged.commit, commands, stop, &|| allowed().is_ok())? {
                        None => {
                            // The human stopped the check. Between the two runs (P-c156), work that is not valid
                            // anymore stops it too: a card still in the queue gets the reason, so the merge does
                            // not run the check again for nothing.
                            if r.again && !stop() {
                                allowed()?;
                            }
                            return Ok(Outcome::Stopped);
                        }
                        Some(outcome) => {
                            ended(&outcome);
                            if !outcome.passed {
                                return Ok(Outcome::Failed(outcome));
                            }
                            MergeCheck::Passed
                        }
                    }
                }
            };
        }
        allowed()?;
        if merge::branch_commit(&r.repo, &r.target).as_ref() == Some(&p.target_commit) {
            merge::apply(&r.repo, &p)?;
            return Ok(Outcome::Merged(p.merged));
        }
    }
    Err(Error::Invalid(format!("{} changed during the check; try again", r.target)))
}

/// Runs the check on the merge of the branch and its target, and changes no branch. It is for a merge on
/// the server (P-92). `None`: the human stopped the check.
pub fn only_check(r: &Request, stop: &dyn Fn() -> bool) -> Result<Option<CheckOutcome>, Error> {
    let passed = || CheckOutcome { name: "check", passed: true, exit: Some(0), ..Default::default() };
    let Some(commands) = &r.check else { return Ok(Some(passed())) };
    let mut lock = Lock::take(&r.home, &r.reference)?;
    let p = merge::prepare(&r.repo, &r.card.branch, &r.target, r.kind, &r.message)?;
    if p.done() || r.force || (p.same_code && r.passed.as_ref() == Some(&p.merged.branch_commit)) {
        return Ok(Some(passed()));
    }
    lock.check(r, &p.merged.commit, commands, stop, &|| !stop())
}

/// Runs the check of the project on `commit`, the code of a card in review, and changes no branch
/// (P-d20261229-2). A merge of the card stops this check. `None`: the check stopped, or a merge works.
pub fn check_commit(r: &Request, commit: &str, stop: &dyn Fn() -> bool) -> Result<Option<CheckOutcome>, Error> {
    let Some(commands) = &r.check else { return Ok(None) };
    let mut lock = match Lock::take(&r.home, &r.reference) {
        Ok(lock) => lock,
        Err(_) if working(&r.home, &r.reference) => return Ok(None),
        Err(e) => return Err(e),
    };
    let marker = marker_path(&r.home, &r.reference);
    std::fs::write(&marker, "").map_err(|e| Error::Invalid(format!("cannot start the check: {e}")))?;
    let stop = || !marker.exists() || stop();
    let result = lock.check(r, commit, commands, &stop, &|| !stop());
    let _ = std::fs::remove_file(&marker);
    result
}

/// The comment for the agent when the check after the move to review failed.
pub fn check_comment(outcome: &CheckOutcome) -> String {
    format!(
        "The code fails the check of the project. Run the check, fix the code and send the card to review again.\n\n{}",
        report_block(outcome)
    )
}

/// The end of the report, in a code block.
fn report_block(outcome: &CheckOutcome) -> String {
    let report = check::log_text(outcome, COMMENT_CHARS);
    format!("````\n{report}\n````")
}

/// The worktree that the check can use: it is at the branch of the card and has no changes.
pub fn usable(card: &CardBranch) -> Option<&Path> {
    let folder = card.folder.as_deref().filter(|f| f.is_dir())?;
    (merge::current_branch(folder).as_ref() == Some(&card.branch) && !merge::has_changes(folder)).then_some(folder)
}

/// The comment for the agent when the check of the merge failed. `owner` is `this card` or `the plan`.
pub fn comment(owner: &str, target: &str, outcome: &CheckOutcome) -> String {
    comment_into(owner, target, None, outcome)
}

/// The comment for the agent when the check of the merge failed, with the branch of the card for a plan
/// that shares one branch (P-152).
pub fn comment_into(owner: &str, target: &str, card: Option<&str>, outcome: &CheckOutcome) -> String {
    let branch = card.map_or_else(|| "the branch".to_string(), |card| format!("the branch `{card}`"));
    let keep = card.map_or_else(String::new, |_| format!(" The agent does not change `{target}`."));
    format!(
        "The branch of {owner} has no conflict with `{target}`, but the merged code fails the check of the project. \
         Merge `{target}` into {branch}, run the check, fix the code and send the card to review again.{keep}\n\n{}",
        report_block(outcome)
    )
}

fn folder(home: &Path) -> PathBuf {
    home.join("merges")
}

fn lock_path(home: &Path, reference: &str) -> PathBuf {
    folder(home).join(format!("{}.lock", reference.replace('#', "-")))
}

/// The file that exists while the check of a card in review holds the lock. A merge deletes it to stop the check.
fn marker_path(home: &Path, reference: &str) -> PathBuf {
    lock_path(home, reference).with_extension("check")
}

/// `true` while a merge or a check of the card works. An agent must not start in the worktree.
pub fn working(home: &Path, reference: &str) -> bool {
    lock::held(&lock_path(home, reference))
}

/// The longest time that a merge waits for the end of a check in review.
const CHECK_STOP: Duration = Duration::from_secs(20);

/// The lock of one merge. The file has the folder to restore, or no text.
struct Lock {
    file: LockFile,
    home: PathBuf,
    name: String,
}

impl Lock {
    fn take(home: &Path, reference: &str) -> Result<Self, Error> {
        let io = |e: std::io::Error| Error::Invalid(format!("cannot start the merge: {e}"));
        std::fs::create_dir_all(folder(home)).map_err(io)?;
        let path = lock_path(home, reference);
        let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path).map_err(io)?;
        let file = LockFile::new(file);
        // `working` can hold the shared lock for a moment. A check in review needs more time to stop.
        let start = Instant::now();
        let mut limit = Duration::from_millis(200);
        while start.elapsed() < limit {
            if file.try_lock().is_ok() {
                let mut lock = Self { file, home: home.into(), name: reference.replace('#', "-") };
                return match lock.recover()? {
                    Some(kept) => Err(kept_error(&kept)),
                    None => Ok(lock),
                };
            }
            if std::fs::remove_file(marker_path(home, reference)).is_ok() {
                limit = CHECK_STOP;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(Error::Invalid(format!("a merge of {reference} works already")))
    }

    fn write(&mut self, text: &str) -> Result<(), Error> {
        let io = |e: std::io::Error| Error::Invalid(format!("cannot save the state of the merge: {e}"));
        self.file.set_len(0).map_err(io)?;
        self.file.rewind().map_err(io)?;
        self.file.write_all(text.as_bytes()).map_err(io)?;
        self.file.sync_all().map_err(io)
    }

    /// Runs the check list on `commit`. When the time limit stops a command and `r.again` is set,
    /// `valid` decides if the check runs one more time on the same commit (P-c156): the human can move
    /// the card, or the work can change, between the two runs. `None` when the human stopped it or
    /// `valid` gave `false`.
    fn check(
        &mut self,
        r: &Request,
        commit: &str,
        commands: &[CheckItem],
        stop: &dyn Fn() -> bool,
        valid: &dyn Fn() -> bool,
    ) -> Result<Option<CheckOutcome>, Error> {
        let first = self.once(r, commit, commands, stop)?;
        if !r.again || !first.as_ref().is_some_and(|o| o.timed_out) {
            return Ok(first);
        }
        if !valid() {
            return Ok(None);
        }
        let summary = first.as_ref().map(CheckOutcome::summary).unwrap_or_default();
        journal::info("check.again", &self.name, format!("{summary}; the check runs again"));
        let Some(mut second) = self.once(r, commit, commands, stop)? else { return Ok(None) };
        second.timed_out_again = second.timed_out;
        Ok(Some(second))
    }

    /// Runs the check list on `commit` one time. `None` when the human stopped it.
    fn once(
        &mut self,
        r: &Request,
        commit: &str,
        commands: &[CheckItem],
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<CheckOutcome>, Error> {
        let own = usable(&r.card).map(Path::to_path_buf);
        let (dir, branch) = match own {
            Some(dir) => (dir, r.card.branch.as_str()),
            None => (folder(&self.home).join(&self.name), ""),
        };
        self.write(&format!("{}\n{}\n{branch}\n{commit}", r.repo.display(), dir.display()))?;
        let path = dir.to_string_lossy();
        let ready = if branch.is_empty() {
            // Locked like the worktrees of the cards (M-43).
            worktree::unlock(&r.repo, &dir);
            git(&r.repo, &["worktree", "prune"])
                .and_then(|_| git(&r.repo, &["worktree", "add", "-q", "--lock", "--detach", &path, commit]))
        } else {
            git(&dir, &["checkout", "-q", "--no-overwrite-ignore", "--detach", commit])
        };
        let outcome = ready.and_then(|_| {
            if branch.is_empty()
                && let Some(setup) = &r.setup
            {
                let sandbox = r.sandbox.as_ref().map(|s| s.policy(&dir, "", &r.home, Some(&r.repo))).transpose()?;
                match worktree::set_up(&r.repo, &dir, setup, sandbox.as_ref(), stop)? {
                    None => return Ok(None),
                    Some(o) if !o.passed => return Err(Error::Invalid(o.report())),
                    Some(_) => {}
                }
            }
            let sandbox = r.sandbox.as_ref().map(|s| s.policy(&dir, "", &r.home, None)).transpose()?;
            Ok(check::run_commands(&dir, commands, r.check_mode, r.check_on_failure, sandbox.as_ref(), stop))
        });
        let restored = restore(&r.repo, &dir, branch, commit);
        if restored.is_ok() {
            self.write("")?;
        }
        let outcome = outcome?;
        match restored? {
            // The merge does not have these commits, so the card must not finish without the human.
            Some(kept) => Err(kept_error(&kept)),
            None => Ok(outcome),
        }
    }

    /// Restores the folder after a crash during the check. Gives the branch of `keep_commits`.
    fn recover(&mut self) -> Result<Option<String>, Error> {
        let mut text = String::new();
        let read = self.file.rewind().and_then(|_| self.file.read_to_string(&mut text));
        read.map_err(|e| Error::Invalid(format!("cannot read the state of the merge: {e}")))?;
        let mut lines = text.lines();
        if let (Some(repo), Some(dir)) = (lines.next(), lines.next()) {
            let (branch, commit) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""));
            let kept = restore(Path::new(repo), Path::new(dir), branch, commit)?;
            self.write("")?;
            if let Some(kept) = &kept {
                journal::warn("merge.recover", &self.name, kept_error(kept));
            }
            return Ok(kept);
        }
        Ok(None)
    }
}

/// Puts `dir` back at `branch`, or removes it when it was only for the check. A change can be from the
/// check, or from a user or an agent that worked in the folder at the same time. It goes in the stash
/// of git, so no work is lost. New commits after the checked `commit` get a branch: the function returns its name.
fn restore(repo: &Path, dir: &Path, branch: &str, commit: &str) -> Result<Option<String>, Error> {
    if !dir.is_dir() {
        return Ok(None);
    }
    if branch.is_empty() {
        // The second `--force` removes a locked worktree.
        return git(repo, &["worktree", "remove", "--force", "--force", &dir.to_string_lossy()]).map(|_| None);
    }
    if merge::has_changes(dir) {
        git(dir, &["stash", "push", "-q", "-u", "-m", STASH])?;
    }
    let mut kept = None;
    if merge::current_branch(dir).is_none() {
        kept = keep_commits(dir, branch, commit)?;
        git(dir, &["checkout", "-q", branch])?;
    }
    Ok(kept)
}

fn kept_error(kept: &str) -> Error {
    Error::Invalid(format!(
        "the worktree got new commits during the check, so the merge stopped; they are in the branch {kept}"
    ))
}

/// Makes a branch at the HEAD of `dir` when no branch or tag has this commit and it is not the checked
/// `commit`. Else git deletes the commits that a user or an agent made during the check.
fn keep_commits(dir: &Path, branch: &str, commit: &str) -> Result<Option<String>, Error> {
    let head = git(dir, &["rev-parse", "HEAD"])?.trim().to_string();
    // The state file of an older version has no commit.
    if commit.is_empty() || head == commit {
        return Ok(None);
    }
    // Not `refs/stash`: `restore` made an entry on this commit, and the dispatcher deletes it later.
    let refs = ["for-each-ref", "--count=1", "--contains", &head, "refs/heads", "refs/tags", "refs/remotes"];
    if !git(dir, &refs)?.trim().is_empty() {
        return Ok(None);
    }
    let name = format!("{branch}-kept-{}", &head[..head.len().min(7)]);
    git(dir, &["branch", "--no-track", &name, &head])?;
    Ok(Some(name))
}

/// Restores the folders of the merges that a crash stopped. The dispatcher calls it. A folder that
/// git cannot restore stays in the list for the next call.
pub(crate) fn recover(home: &Path) {
    for entry in std::fs::read_dir(folder(home)).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "lock") || entry.metadata().is_ok_and(|m| m.len() == 0) {
            continue;
        }
        let Some(file) = OpenOptions::new().read(true).write(true).open(&path).or_log("merge.recover") else {
            continue;
        };
        let file = LockFile::new(file);
        if file.try_lock().is_ok() {
            Lock { file, home: home.into(), name: String::new() }.recover().or_log("merge.recover");
        }
    }
}

/// Deletes the entries of `restore` in `git stash` that are older than `before`. The other entries
/// are from the user and stay.
pub(crate) fn drop_stashes(repo: &Path, before: i64) {
    let list = git(repo, &["stash", "list", "--format=%H %ct %gs"]).or_log("stash.list").unwrap_or_default();
    // The last entry first, so the numbers of the others do not change.
    for (i, line) in list.lines().enumerate().collect::<Vec<_>>().into_iter().rev() {
        let mut words = line.splitn(3, ' ');
        let (Some(sha), Some(time), Some(text)) = (words.next(), words.next(), words.next()) else { continue };
        if !text.ends_with(&format!(": {STASH}")) || time.parse::<i64>().is_ok_and(|t| t >= before) {
            continue;
        }
        // A new entry of the user moves the numbers.
        let entry = format!("stash@{{{i}}}");
        if git(repo, &["rev-parse", &entry]).is_ok_and(|now| now.trim() == sha) {
            git(repo, &["stash", "drop", "-q", &entry]).or_log("stash.drop");
        }
    }
}
