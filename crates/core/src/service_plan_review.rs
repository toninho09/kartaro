//! The final review of a shared-branch plan by agents (P-154).
//! Doc: docs/business-rules/code/final-review.md

use super::service_reviewers::{pin_reviewers, present_reviewers, set_task_reviewers};
use super::service_team::active_team;
use super::service_workflow::{
    approved, changes_return, keep_slot, load_runs, load_workflow, move_by_workflow, present_round, required_reviewers,
    set_state,
};
use super::*;
use crate::plan::{Plan, PlanReviewState};
use crate::workflow::{RuleKind, Run, RunState, Verdict, Workflow};

const REVIEW_ACTOR: &str = "kartaro";
const REVIEW_TITLE: &str = "Review the plan";
const CORRECTION_TITLE: &str = "Fix the plan review";

fn bot() -> Actor {
    Actor::Agent(REVIEW_ACTOR.into())
}

/// The review card of the plan. `None`: the plan has no review card.
pub(super) fn review_card(conn: &Connection, plan_id: i64) -> Result<Option<Task>, Error> {
    let id: Option<i64> = conn
        .query_row(
            "SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 1 ORDER BY id DESC LIMIT 1",
            [plan_id],
            |r| r.get(0),
        )
        .optional()?;
    match id {
        Some(id) => Ok(Some(load_task(conn, id)?)),
        None => Ok(None),
    }
}

/// Stops the active review runs of the plan with `reason`.
pub(super) fn cancel_review_runs(tx: &Transaction, plan: &Plan, reason: &str) -> Result<(), Error> {
    cancel_review_runs_except(tx, plan, reason, None)
}

/// Stops the active review runs of the plan except the run `except`.
fn cancel_review_runs_except(tx: &Transaction, plan: &Plan, reason: &str, except: Option<i64>) -> Result<(), Error> {
    let Some(card) = review_card(tx, plan.id)? else { return Ok(()) };
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", card.id)?;
    for run in runs.iter().filter(|r| r.rule == RuleKind::Review && r.state.active() && Some(r.id) != except) {
        set_state(tx, run, RunState::Cancelled, reason)?;
        keep_slot(tx, run)?;
    }
    Ok(())
}

/// Moves the review card back to `todo`, without its old waits.
fn reset_review(tx: &Transaction, card: &Task) -> Result<(), Error> {
    tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [card.id])?;
    if card.status != Status::Todo {
        move_by_workflow(tx, card, Status::Todo, &bot())?;
    }
    Ok(())
}

/// A card of the plan changed: stop the active review and invalidate its approval.
pub(super) fn plan_changed(tx: &Transaction, plan_id: i64) -> Result<(), Error> {
    let plan = service_plan::load_plan(tx, plan_id)?;
    if !plan.shared_branch || plan.same_agent {
        return Ok(());
    }
    if let Some(card) = review_card(tx, plan_id)?
        && matches!(card.status, Status::Review | Status::Done | Status::Archived)
    {
        cancel_review_runs(tx, &plan, "the plan changed")?;
        reset_review(tx, &card)?;
    }
    maybe_start_review(tx, &plan)
}

/// A card of the plan entered the plan branch. The old approval is not valid now.
pub(super) fn card_merged(tx: &Transaction, task: &Task) -> Result<(), Error> {
    let Some(plan_id) = task.plan else { return Ok(()) };
    let plan = service_plan::load_plan(tx, plan_id)?;
    if !plan.shared_branch || plan.same_agent {
        return Ok(());
    }
    if let Some(card) = review_card(tx, plan_id)?
        && matches!(card.status, Status::Review | Status::Done | Status::Archived)
    {
        cancel_review_runs(tx, &plan, "the plan changed")?;
        reset_review(tx, &card)?;
    }
    maybe_start_review(tx, &plan)
}

/// Starts the final review when all cards are finished and the plan branch can merge.
pub(super) fn maybe_start_review(tx: &Transaction, plan: &Plan) -> Result<(), Error> {
    if plan.state != crate::plan::PlanState::Approved || plan.archived || !plan.shared_branch || plan.same_agent {
        return Ok(());
    }
    let project = find_project(tx, &plan.project)?;
    let wf = load_workflow(tx, project.id)?;
    let team = active_team(tx, project.id)?;
    let reviewers = wf.card_reviewers(plan.reviewers.as_ref(), &team);
    if reviewers.is_empty() {
        return Ok(());
    }
    let existing = review_card(tx, plan.id)?;
    if let Some(card) = &existing
        && matches!(card.status, Status::Review | Status::Done | Status::Archived)
    {
        return Ok(());
    }
    let has_code: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks t WHERE t.plan_id = ?1 AND t.plan_review = 0 \
         AND EXISTS (SELECT 1 FROM code_rounds r WHERE r.id = (SELECT MAX(x.id) FROM code_rounds x WHERE x.task_id = t.id) \
         AND (r.branch IS NOT NULL OR EXISTS (SELECT 1 FROM card_worktrees w WHERE w.task_id = t.id)) \
         AND EXISTS (SELECT 1 FROM code_commits c WHERE c.round_id = r.id)))",
        [plan.id],
        |r| r.get(0),
    )?;
    if !has_code {
        return Ok(());
    }
    let branch = match service_merge::check_plan_merge(tx, plan.id) {
        Ok(branch) => branch,
        Err(_) => return Ok(()),
    };
    let snapshot = crate::model::CodeSnapshot {
        branch: Some(branch.branch),
        base: Some(plan.base_branch(&wf).to_string()).filter(|base| !base.is_empty()),
        commits: Vec::new(),
        files: Vec::new(),
        patch: None,
        images: Vec::new(),
        range: None,
        since: None,
    };
    let ts = now();
    let card = match existing {
        Some(card) => {
            tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [card.id])?;
            set_task_reviewers(tx, card.id, plan.reviewers.as_ref())?;
            pin_reviewers(tx, card.id)?;
            service_code::insert_round(tx, card.id, &bot(), &snapshot, ts)?;
            card
        }
        None => {
            let new = NewTask {
                title: REVIEW_TITLE.into(),
                description: "Review the whole plan branch against its base.".into(),
                ..Default::default()
            };
            let card = create_task_tx(tx, &bot(), &plan.project, new)?;
            tx.execute(
                "UPDATE tasks SET plan_id = ?1, plan_item = NULL, plan_review = 1 WHERE id = ?2",
                params![plan.id, card.id],
            )?;
            let card = load_task(tx, card.id)?;
            set_task_reviewers(tx, card.id, plan.reviewers.as_ref())?;
            pin_reviewers(tx, card.id)?;
            service_code::insert_round(tx, card.id, &bot(), &snapshot, ts)?;
            card
        }
    };
    move_by_workflow(tx, &card, Status::Review, &bot())?;
    Ok(())
}

/// After `review_task`: a changes verdict opens a correction card; all approvals finish the review.
pub(super) fn review_verdict(
    tx: &Transaction,
    task: &Task,
    run: &Run,
    verdict: Verdict,
    comment: &str,
    wf: &Workflow,
) -> Result<(), Error> {
    let runs = load_runs(tx, "WHERE r.task_id = ?1 ORDER BY r.id DESC", task.id)?;
    if verdict == Verdict::Changes {
        let plan = service_plan::load_plan(tx, task.plan.unwrap_or(0))?;
        cancel_review_runs_except(tx, &plan, "a reviewer requested changes", Some(run.id))?;
        let can_return = changes_return(tx, wf, &runs, task.id, (run.entry, run.round))?;
        if can_return {
            let plan_id = task.plan.ok_or_else(|| Error::Invalid("the review card has no plan".into()))?;
            let correction = service_plan::add_card_without_change(tx, &bot(), plan_id, CORRECTION_TITLE, comment)?;
            let card = review_card(tx, plan_id)?.ok_or_else(|| Error::NotFound("no review card".into()))?;
            reset_review(tx, &card)?;
            tx.execute(
                "INSERT OR IGNORE INTO task_deps (task_id, waits_on_id) VALUES (?1, ?2)",
                params![card.id, correction.id],
            )?;
        }
        return Ok(());
    }
    let done = present_round(&runs, run.entry).1;
    let round = present_reviewers(tx, wf, task)?;
    let required = required_reviewers(&round, &done, task.status_at);
    let changed = done.iter().any(|r| r.verdict == Some(Verdict::Changes));
    let completes =
        !changed && !required.is_empty() && required.iter().all(|r| r.id == run.reviewer || approved(&done, r.id));
    if completes {
        if let Some(plan) = task.plan.map(|id| service_plan::load_plan(tx, id)).transpose()? {
            cancel_review_runs_except(tx, &plan, "all reviewers approved", Some(run.id))?;
        }
        tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [task.id])?;
        move_by_workflow(tx, task, Status::Done, &bot())?;
    }
    Ok(())
}

/// The human merged the plan: finish its review card and stop its run.
pub(super) fn finish_plan_merge(tx: &Transaction, plan_id: i64) -> Result<(), Error> {
    let plan = service_plan::load_plan(tx, plan_id)?;
    let Some(card) = review_card(tx, plan_id)? else { return Ok(()) };
    cancel_review_runs(tx, &plan, "the plan merged")?;
    tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [card.id])?;
    if card.status != Status::Done && card.status != Status::Archived {
        move_by_workflow(tx, &card, Status::Done, &bot())?;
    }
    Ok(())
}

/// The human reverted the plan: return its review card to `todo`.
pub(super) fn finish_plan_revert(tx: &Transaction, plan: &Plan) -> Result<(), Error> {
    cancel_review_runs(tx, plan, "the plan reverted")?;
    if let Some(card) = review_card(tx, plan.id)? {
        reset_review(tx, &card)?;
    }
    Ok(())
}

/// The state of the final review of the plan (P-154).
pub(super) fn review_state(conn: &Connection, plan: &Plan) -> Result<PlanReviewState, Error> {
    if plan.same_agent || !plan.shared_branch {
        return Ok(PlanReviewState::NoReview);
    }
    let Some(card) = review_card(conn, plan.id)? else { return Ok(PlanReviewState::NoReview) };
    match card.status {
        Status::Done => return Ok(PlanReviewState::Approved),
        Status::Archived => return Ok(PlanReviewState::NoReview),
        Status::Review => {}
        Status::Todo => {
            let waiting: bool = conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM task_deps d JOIN tasks w ON w.id = d.waits_on_id \
                 WHERE d.task_id = ?1 AND w.status NOT IN ('done', 'archived'))",
                [card.id],
                |r| r.get(0),
            )?;
            if !waiting {
                return Ok(PlanReviewState::NoReview);
            }
            let failed: bool = conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM runs r JOIN task_deps d ON d.waits_on_id = r.task_id \
                 WHERE d.task_id = ?1 AND r.id = (SELECT MAX(x.id) FROM runs x WHERE x.task_id = r.task_id \
                 AND x.rule <> 'review') AND r.state = 'failed')",
                [card.id],
                |r| r.get(0),
            )?;
            return Ok(if failed { PlanReviewState::Failed } else { PlanReviewState::ChangesRequested });
        }
        _ => return Ok(PlanReviewState::NoReview),
    }
    let (entry, _) = service_workflow::last_entry(conn, card.id)?;
    let runs = load_runs(conn, "WHERE r.task_id = ?1 ORDER BY r.id DESC", card.id)?;
    let runs: Vec<_> = runs.into_iter().filter(|r| r.entry == entry && r.rule == RuleKind::Review).collect();
    if runs.iter().any(|r| r.state.active() && r.verdict.is_none()) {
        return Ok(PlanReviewState::InProgress);
    }
    if let Some(run) = runs.first() {
        if run.verdict == Some(Verdict::Changes) {
            return Ok(PlanReviewState::ChangesRequested);
        }
        if run.state == RunState::Failed {
            return Ok(PlanReviewState::Failed);
        }
    }
    Ok(PlanReviewState::InProgress)
}
