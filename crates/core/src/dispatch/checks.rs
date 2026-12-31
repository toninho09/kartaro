//! The process that checks the cards in review of one project: `kartaro check-exec`. A check
//! can take an hour, so it does not run in a step of the dispatcher.
//! Doc: docs/business-rules.md

use std::fs::TryLockError;

use super::*;
use crate::check::CheckOutcome;
use crate::lock::LockFile;
use crate::merge::MergeKind;
use crate::merge_check::Request;
use crate::service::PendingCheck;

/// The name of the lock file of the process.
pub(super) fn check_stem(key: &str) -> String {
    format!("check-{key}")
}

/// Each board that dispatches (the GUI or `kartaro work`) holds the shared lock of this file while it lives.
fn board_path(runs: &Path) -> PathBuf {
    runs.join("board.lock")
}

/// Takes the shared lock of the board. The caller keeps the file while it is open.
pub(super) fn hold_board(runs: &Path) -> std::io::Result<LockFile> {
    std::fs::create_dir_all(runs)?;
    let file = lock_file(runs, "board")?;
    // `board_open` holds the exclusive lock only for a moment.
    file.lock_shared()?;
    Ok(file)
}

/// `true` while a board holds its lock. The checks stop without a board, so no check command continues after
/// Kartaro closes.
fn board_open(runs: &Path) -> bool {
    let Ok(file) = File::open(board_path(runs)).map(LockFile::new) else { return false };
    matches!(file.try_lock(), Err(TryLockError::WouldBlock))
}

/// The next card that Kartaro can check. A card with a merge at work waits.
pub(super) fn next_check(svc: &Service, home: &Path, key: &str) -> Result<Option<PendingCheck>, Error> {
    Ok(svc.pending_checks(key)?.into_iter().find(|c| !merge_check::working(home, &c.reference)))
}

/// Checks the cards of a project, one after the other, until no card waits. Only one process works for each
/// project; a second one ends at once. With no open board, the check stops and the card waits.
pub fn exec_checks(svc: &mut Service, home: &Path, key: &str) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot start the check: {e}"));
    let runs = runs_dir(home);
    std::fs::create_dir_all(&runs).map_err(io)?;
    let lock = lock_file(&runs, &check_stem(key)).map_err(io)?;
    // The dispatcher holds the shared lock for a moment (`alive`). It starts this process again.
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let actor = Actor::Agent("kartaro".into());
    while board_open(&runs)
        && let Some(check) = next_check(svc, home, key)?
    {
        journal::info("check.start", &check.reference, check.commit.as_deref().unwrap_or_default());
        let result = match run_check(svc, home, &check) {
            Ok(Some(outcome)) => Ok(outcome),
            // The board closed, a merge stopped the check, or the card changed. The dispatcher starts the process again.
            Ok(None) => {
                journal::info("check.end", &check.reference, "stopped");
                return Ok(());
            }
            Err(e) => Err(e.to_string()),
        };
        let text = result.as_ref().map_or_else(|e| format!("error: {e}"), CheckOutcome::summary);
        if !svc.finish_check(&actor, &check, result)? {
            // The check is old: the card moved, got new code or has new commands. The dispatcher
            // starts this process again later, when the card still waits for a check.
            journal::info("check.end", &check.reference, "stopped");
            return Ok(());
        }
        journal::info("check.end", &check.reference, text);
    }
    Ok(())
}

fn run_check(svc: &Service, home: &Path, check: &PendingCheck) -> Result<Option<CheckOutcome>, Error> {
    let invalid = |text: &str| Error::Invalid(text.into());
    let repo = svc.repo_path(&check.project)?.ok_or_else(|| invalid("the repository folder does not exist"))?;
    let commit = check.commit.as_deref().ok_or_else(|| invalid("the code round has no commit"))?;
    let request = Request {
        home: home.into(),
        repo,
        reference: check.reference.clone(),
        card: check.card.clone(),
        target: String::new(),
        kind: MergeKind::Merge,
        message: String::new(),
        check: Some(check.checks.clone()),
        check_mode: check.check_mode,
        check_on_failure: check.check_on_failure,
        setup: svc.setup_for(&check.project)?,
        sandbox: svc.project_sandbox(&check.project)?,
        passed: None,
        force: false,
        again: true,
    };
    let runs = runs_dir(home);
    let stop = || !board_open(&runs) || !svc.check_is_current(check).unwrap_or(true);
    merge_check::check_commit(&request, commit, &stop)
}
