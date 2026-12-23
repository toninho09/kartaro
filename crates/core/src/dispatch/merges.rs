//! The process of the merge queue of one project: `kartaro merge-exec` (P-67). A check can take an hour,
//! so the merges do not run in a step of the dispatcher.

use super::*;
use crate::merge::Preview;
use crate::merge_check::{Outcome, Request};
use crate::{QueuedMerge, check::CheckOutcome};

/// The name of the lock file of the queue.
pub(super) fn merge_stem(key: &str) -> String {
    format!("merge-{key}")
}

/// The next card that can merge. A card with an agent at work waits.
pub(super) fn next_merge(svc: &Service, home: &Path, key: &str) -> Result<Option<QueuedMerge>, Error> {
    let ready = |q: &QueuedMerge| {
        q.project == key
            && q.reason.is_empty()
            && svc.can_merge(&q.reference).is_ok()
            && !merge_check::working(home, &q.reference)
    };
    Ok(svc.merge_queue()?.into_iter().find(ready))
}

/// Merges the cards of the queue of a project, one after the other, until no card can merge. Only one
/// process works for each project; a second one ends at once.
pub fn exec_merges(svc: &mut Service, home: &Path, key: &str) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot start the merge queue: {e}"));
    let runs = runs_dir(home);
    std::fs::create_dir_all(&runs).map_err(io)?;
    let lock = lock_file(&runs, &merge_stem(key)).map_err(io)?;
    // The dispatcher holds the shared lock for a moment (`alive`). It starts this process again.
    if lock.try_lock().is_err() {
        return Ok(());
    }
    while let Some(q) = next_merge(svc, home, key)? {
        if !svc.begin_merge(q.id)? {
            continue;
        }
        journal::info("merge.start", &q.reference, format!("into {}", q.order.target));
        let end = merge_one(svc, home, &q);
        journal::info("merge.end", &q.reference, format!("{end:?}"));
        match end {
            End::Merged(merged) => {
                // The human can remove the card at the last moment. The code is in the target all the same.
                svc.finish_merge(&Actor::Human, &q.reference, &merged, q.order.delete_branch)?;
            }
            End::Conflict(p) => {
                let why = format!("conflict with {}", q.order.target);
                svc.return_merge(q.id, &why, &merge::conflict_comment("this card", &q.order.target, &p.conflicts))?;
            }
            End::Failed(outcome) => {
                svc.return_merge(
                    q.id,
                    &outcome.summary(),
                    &merge_check::comment("this card", &q.order.target, &outcome),
                )?;
            }
            // The human removed the card or moved it.
            End::Stopped => {}
            End::Error(e) => svc.hold_merge(q.id, &e)?,
        }
    }
    Ok(())
}

#[derive(Debug)]
enum End {
    Merged(merge::Merged),
    Conflict(Preview),
    Failed(CheckOutcome),
    Stopped,
    Error(String),
}

fn merge_one(svc: &Service, home: &Path, q: &QueuedMerge) -> End {
    let gone = || svc.still_queued(q.id).is_ok_and(|queued| !queued);
    let result = try_merge(svc, home, q, &gone);
    if gone() && !matches!(result, Ok(End::Merged(_))) {
        return End::Stopped;
    }
    result.unwrap_or_else(|e| End::Error(e.to_string()))
}

fn try_merge(svc: &Service, home: &Path, q: &QueuedMerge, gone: &dyn Fn() -> bool) -> Result<End, Error> {
    let repo =
        svc.repo_path(&q.project)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
    let card = svc
        .review_branches()?
        .remove(&q.task_id)
        .ok_or_else(|| Error::Invalid(format!("{} has no branch", q.reference)))?;
    let (branch, target) = (card.branch.clone(), &q.order.target);
    // A new commit during the check is not approved too.
    let approved = || match merge::branch_commit(&repo, &branch) {
        Some(commit) if commit == q.order.branch_commit => Ok(()),
        _ => Err(Error::Invalid(format!("{branch} changed after the approval; approve the card again"))),
    };
    approved()?;
    let preview = merge::preview_card(&repo, &card, target)?;
    if !preview.conflicts.is_empty() {
        return Ok(End::Conflict(preview));
    }
    let (check, passed) = svc.check_for_merge(&q.reference)?;
    let request = Request {
        home: home.into(),
        repo: repo.clone(),
        reference: q.reference.clone(),
        card,
        target: target.clone(),
        kind: q.order.kind,
        message: q.order.message.clone(),
        check,
        setup: svc.setup_for(&q.project)?,
        passed,
        force: false,
    };
    let allowed = || {
        if gone() {
            return Err(Error::Invalid(format!("{} left the merge queue", q.reference)));
        }
        svc.can_merge(&q.reference)?;
        approved()
    };
    match merge_check::run(&request, gone, allowed) {
        Ok(Outcome::Merged(merged)) => Ok(End::Merged(merged)),
        Ok(Outcome::Failed(outcome)) => Ok(End::Failed(outcome)),
        Ok(Outcome::Stopped) => Ok(End::Stopped),
        // The target can move during the check, and then the merge has a conflict.
        Err(e) => match merge::preview(&repo, &branch, target) {
            Ok(p) if !p.conflicts.is_empty() => Ok(End::Conflict(p)),
            _ => Err(e),
        },
    }
}
