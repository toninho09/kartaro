//! The process of the merge queue of one project: `kartaro merge-exec` (P-67). A check can take an hour,
//! so the merges do not run in a step of the dispatcher.
//! Doc: docs/business-rules/code/queue-revert.md

use super::*;
use crate::merge::{MergeKind, Preview};
use crate::merge_check::{Outcome, Request};
use crate::service::PlanMerge;
use crate::{CardBranch, CheckList, MergeOrder, QueuedMerge, RequestOf, check::CheckOutcome};

/// The name of the lock file of the queue.
pub(crate) fn merge_stem(key: &str) -> String {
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
    loop {
        if let Some(q) = next_merge(svc, home, key)? {
            merge_card(svc, home, &q)?;
        } else if let Some(q) = next_plan_merge(svc, home, key)? {
            merge_plan(svc, home, &q)?;
        } else {
            return Ok(());
        }
    }
}

fn merge_card(svc: &mut Service, home: &Path, q: &QueuedMerge) -> Result<(), Error> {
    if !svc.begin_merge(q.id)? {
        return Ok(());
    }
    journal::info("merge.start", &q.reference, format!("into {}", q.order.target));
    let end = match card_job(svc, q) {
        Ok(job) => merge_one(svc, home, &job),
        Err(e) => End::Error(e.to_string()),
    };
    journal::info("merge.end", &q.reference, format!("{end:?}"));
    match end {
        End::Merged(merged) => {
            // The human can remove the card at the last moment. The code is in the target all the same.
            svc.finish_approved_merge(&q.actor(), &q.reference, &merged, q.order.delete_branch)?;
        }
        End::Conflict(p) => {
            let why = format!("conflict with {}", q.order.target);
            let card = if svc.shared_plan_branch_of(&q.reference)?.is_some() {
                svc.review_branches()?.remove(&q.task_id).map(|c| c.branch)
            } else {
                None
            };
            let comment = merge::conflict_comment_into("this card", &q.order.target, card.as_deref(), &p.conflicts);
            svc.return_merge(q.id, &why, &comment)?;
        }
        End::Failed(outcome) => {
            let card = if svc.shared_plan_branch_of(&q.reference)?.is_some() {
                svc.review_branches()?.remove(&q.task_id).map(|c| c.branch)
            } else {
                None
            };
            let comment = merge_check::comment_into("this card", &q.order.target, card.as_deref(), &outcome);
            svc.return_merge(q.id, &outcome.summary(), &comment)?;
        }
        // The human removed the card or moved it.
        End::Stopped => {}
        End::Error(e) => svc.hold_merge(q.id, &e)?,
    }
    svc.forget_merge(q.id)
}

/// The next plan that can merge (P-84).
pub(super) fn next_plan_merge(svc: &Service, home: &Path, key: &str) -> Result<Option<PlanMerge>, Error> {
    let ready = |q: &PlanMerge| {
        q.project == key
            && q.reason.is_empty()
            && svc.can_merge_plan(q.plan_id).is_ok()
            && !merge_check::working(home, &q.name())
    };
    Ok(svc.plan_merges()?.into_iter().find(ready))
}

fn merge_plan(svc: &mut Service, home: &Path, q: &PlanMerge) -> Result<(), Error> {
    journal::info("merge.start", &q.name(), format!("into {}", q.order.target));
    let end = match plan_job(svc, q) {
        Ok(job) => merge_one(svc, home, &job),
        Err(e) => End::Error(e.to_string()),
    };
    journal::info("merge.end", &q.name(), format!("{end:?}"));
    match end {
        End::Merged(merged) => {
            let delete = svc.workflow(&q.project)?.delete_branch;
            svc.finish_approved_plan_merge(&q.actor(), q.plan_id, &merged, delete)?;
        }
        End::Conflict(p) => {
            let text = merge::conflict_comment("the plan", &q.order.target, &p.conflicts);
            svc.return_plan_merge(q, &format!("conflict with {}", q.order.target), &text)?;
        }
        End::Failed(outcome) => {
            let text = merge_check::comment("the plan", &q.order.target, &outcome);
            svc.return_plan_merge(q, &outcome.summary(), &text)?;
        }
        End::Stopped => {}
        End::Error(e) => svc.stop_plan_merge(q, &e)?,
    }
    Ok(())
}

/// Puts the automatic approvals of a project in the merge queue (P-84). A card with no branch of its own
/// goes to `done` at once.
pub(super) fn approve_cards(svc: &mut Service, key: &str) -> Result<(), Error> {
    for a in svc.auto_approvals(key)? {
        let Some(branch) = a.branch.clone() else {
            svc.finish_approval(&a)?;
            continue;
        };
        let message = merge::message(&a.title, &a.reference);
        let order = match svc.shared_plan_branch_of(&a.reference)? {
            Some(target) => {
                let commit = seen_commit(svc, key, &branch.branch, a.commit.clone())?;
                let delete_branch = svc.workflow(key)?.delete_branch;
                MergeOrder { target, kind: MergeKind::Merge, message, delete_branch, branch_commit: commit }
            }
            None => {
                let base = svc.card_base(svc.task(&a.reference)?.id)?;
                let mut order = approved_order(svc, key, base, &branch.branch, a.commit.clone(), message)?;
                if svc.card_target(&a.reference)?.is_some_and(|t| t.merge_commit) {
                    order.kind = MergeKind::Merge;
                }
                order
            }
        };
        svc.queue_approval(&a, &order)?;
    }
    for p in svc.auto_plans(key)? {
        let title: String = p.goal.lines().next().unwrap_or_default().chars().take(PLAN_TITLE_CHARS).collect();
        let message = merge::message(&title, &format!("plan {}", p.plan_id));
        let order = approved_order(svc, key, svc.plan_base(p.plan_id)?, &p.branch, p.commit, message)?;
        svc.queue_plan_merge(p.plan_id, &order)?;
    }
    Ok(())
}

/// The part of the goal of a plan in the commit message.
const PLAN_TITLE_CHARS: usize = 72;

/// The merge of an automatic approval: into `base`, with the method and the deletion of the
/// branch that the project selects. `commit` is the code that the reviewer read. Newer code does not merge.
fn approved_order(
    svc: &Service,
    key: &str,
    base: String,
    branch: &str,
    commit: Option<String>,
    message: String,
) -> Result<MergeOrder, Error> {
    let target = svc.automatic_target(key, base)?;
    let wf = svc.workflow(key)?;
    let branch_commit = seen_commit(svc, key, branch, commit)?;
    Ok(MergeOrder { target, kind: wf.merge_kind, message, delete_branch: wf.delete_branch, branch_commit })
}

/// The commit of the branch that the reviewer saw. Newer code does not merge.
fn seen_commit(svc: &Service, key: &str, branch: &str, commit: Option<String>) -> Result<String, Error> {
    if let Some(commit) = commit {
        return Ok(commit);
    }
    let repo = svc.repo_path(key)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
    Ok(merge::branch_commit(&repo, branch).unwrap_or_default())
}

#[derive(Debug)]
enum End {
    Merged(merge::Merged),
    Conflict(Preview),
    Failed(CheckOutcome),
    Stopped,
    Error(String),
}

/// What the queue merges: a card or a plan.
struct Job {
    of: JobOf,
    project: String,
    /// The reference of the card, or the name of the worktree of the plan.
    reference: String,
    order: MergeOrder,
    card: CardBranch,
    check: Option<CheckList>,
    passed: Option<String>,
}

enum JobOf {
    /// The ID in the queue and the ID of the task.
    Card {
        queue: i64,
        task: i64,
    },
    Plan(PlanMerge),
}

impl JobOf {
    fn request_of(&self) -> RequestOf {
        match self {
            JobOf::Card { task, .. } => RequestOf::Card(*task),
            JobOf::Plan(q) => RequestOf::Plan(q.plan_id),
        }
    }
}

impl Job {
    /// `true` when the approval is not valid anymore.
    fn gone(&self, svc: &Service) -> bool {
        let queued = match &self.of {
            JobOf::Card { queue, .. } => svc.still_queued(*queue),
            JobOf::Plan(q) => svc.plan_still_queued(q),
        };
        queued.is_ok_and(|queued| !queued)
    }

    fn can_merge(&self, svc: &Service) -> Result<(), Error> {
        match &self.of {
            JobOf::Card { .. } => svc.can_merge(&self.reference),
            JobOf::Plan(q) => svc.can_merge_plan(q.plan_id).map(|_| ()),
        }
    }
}

fn card_job(svc: &Service, q: &QueuedMerge) -> Result<Job, Error> {
    let card = svc
        .review_branches()?
        .remove(&q.task_id)
        .ok_or_else(|| Error::Invalid(format!("{} has no branch", q.reference)))?;
    let (check, passed) = svc.check_for_merge(&q.reference)?;
    let (project, reference, order) = (q.project.clone(), q.reference.clone(), q.order.clone());
    Ok(Job { of: JobOf::Card { queue: q.id, task: q.task_id }, project, reference, order, card, check, passed })
}

fn plan_job(svc: &Service, q: &PlanMerge) -> Result<Job, Error> {
    let card = svc.can_merge_plan(q.plan_id)?;
    let (check, passed) = svc.check_for_plan_merge(q.plan_id)?;
    let (project, reference, order) = (q.project.clone(), q.name(), q.order.clone());
    Ok(Job { of: JobOf::Plan(q.clone()), project, reference, order, card, check, passed })
}

fn merge_one(svc: &mut Service, home: &Path, job: &Job) -> End {
    let mut checks = Vec::new();
    let (result, stopped) = {
        let gone = || job.gone(svc);
        let result = try_merge(svc, home, job, &gone, &mut checks);
        let stopped = gone() && !matches!(result, Ok(End::Merged(_)));
        (result, stopped)
    };
    let of = job.of.request_of();
    for outcome in &checks {
        if let Err(e) = svc.record_merge_check(of, outcome) {
            return End::Error(e.to_string());
        }
    }
    if stopped {
        return End::Stopped;
    }
    result.unwrap_or_else(|e| End::Error(e.to_string()))
}

fn try_merge(
    svc: &Service,
    home: &Path,
    job: &Job,
    gone: &dyn Fn() -> bool,
    checks: &mut Vec<CheckOutcome>,
) -> Result<End, Error> {
    let repo =
        svc.repo_path(&job.project)?.ok_or_else(|| Error::Invalid("the repository folder does not exist".into()))?;
    let (branch, target) = (&job.card.branch, &job.order.target);
    let again = match job.of {
        JobOf::Card { .. } => "approve the card again",
        JobOf::Plan(_) => "merge the plan again",
    };
    // A new commit during the check is not approved too.
    let approved = || match merge::branch_commit(&repo, branch) {
        Some(commit) if commit == job.order.branch_commit => Ok(()),
        _ => Err(Error::Invalid(format!("{branch} changed after the approval; {again}"))),
    };
    approved()?;
    let preview = merge::preview_card(&repo, &job.card, target)?;
    if !preview.conflicts.is_empty() {
        return Ok(End::Conflict(preview));
    }
    let project = svc.project(&job.project)?;
    let request = Request {
        home: home.into(),
        repo: repo.clone(),
        reference: job.reference.clone(),
        card: job.card.clone(),
        target: target.clone(),
        kind: job.order.kind,
        message: job.order.message.clone(),
        check: job.check.clone(),
        check_mode: project.check_mode,
        check_on_failure: project.check_on_failure,
        setup: svc.setup_for(&job.project)?,
        sandbox: svc.project_sandbox(&job.project)?,
        passed: job.passed.clone(),
        force: false,
        again: true,
    };
    let allowed = || {
        if gone() {
            return Err(Error::Invalid(format!("{} left the merge queue", job.reference)));
        }
        job.can_merge(svc)?;
        approved()
    };
    let result = merge_check::run_with_checks(&request, gone, allowed, &mut |o| checks.push(o.clone()));
    match result {
        Ok(Outcome::Merged(merged)) => Ok(End::Merged(merged)),
        Ok(Outcome::Failed(outcome)) => Ok(End::Failed(outcome)),
        Ok(Outcome::Stopped) => Ok(End::Stopped),
        // The target can move during the check, and then the merge has a conflict.
        Err(e) => match merge::preview(&repo, branch, target) {
            Ok(p) if !p.conflicts.is_empty() => Ok(End::Conflict(p)),
            _ => Err(e),
        },
    }
}
