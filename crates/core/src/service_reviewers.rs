//! The reviewers of one card (P-142): the checks of the choice, its text and the read for the GUI.
//! Doc: docs/business-rules/workflow/rules.md
//! Doc: docs/business-rules/workflow/review.md

use super::service_team::{Member, active_team};
use super::service_workflow::load_workflow;
use super::*;
use crate::plan::PlanItem;
use crate::plan::{Plan, PlanReviewState};
use crate::workflow::{CardReviewers, MAX_REVIEWERS, ReviewOrder, Reviewer, RuleKind, Workflow};

/// Something that the human must know about the reviewers of a card. It does not stop a write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewerWarning {
    /// The member does the card and also reviews it.
    AuthorReviews(String),
    /// `max_runs` is less than one run of the author and one run of each reviewer.
    FewRuns { max_runs: i64, needed: i64 },
    /// A `changes` does not send the card to an agent: the step "Changes" is off, or there is no review
    /// round.
    NoReturn,
}

/// The reviewers that a card has now, and the warnings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveReviewers {
    pub reviewers: Vec<Reviewer>,
    pub warnings: Vec<ReviewerWarning>,
}

/// Refuses a choice with a reviewer that is not in the project, that shows two times, or with too many.
pub(super) fn check_card_reviewers(conn: &Connection, project: i64, choice: &CardReviewers) -> Result<(), Error> {
    let wf = load_workflow(conn, project)?;
    let ids = choice.project.as_deref().unwrap_or_default();
    if has_repeat(ids) || has_repeat(&choice.members) {
        return Err(Error::Invalid("a reviewer is in the list two times".into()));
    }
    let known = wf.reviewers();
    if let Some(id) = ids.iter().find(|id| known.iter().all(|r| r.id != **id)) {
        return Err(Error::Invalid(format!("the project has no reviewer {id}")));
    }
    for member in &choice.members {
        check_member(conn, project, &AgentChoice { member: Some(*member), ..Default::default() })?;
    }
    check_reviewer_count(conn, project, choice)
}

/// Refuses a choice with too many reviewers. An archived member and a removed reviewer do not count, so
/// they never stop a write.
pub(super) fn check_reviewer_count(conn: &Connection, project: i64, choice: &CardReviewers) -> Result<(), Error> {
    let wf = load_workflow(conn, project)?;
    if wf.chosen_reviewers(choice, &active_team(conn, project)?).len() > MAX_REVIEWERS {
        return Err(Error::Invalid(format!("a card has at most {MAX_REVIEWERS} reviewers")));
    }
    Ok(())
}

fn has_repeat(ids: &[i64]) -> bool {
    ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id))
}

/// Saves the reviewers of a card. `None`: the card follows the project.
pub(super) fn set_task_reviewers(tx: &Transaction, id: i64, choice: Option<&CardReviewers>) -> Result<(), Error> {
    let text = choice.map(serde_json::to_string).transpose().map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute("UPDATE tasks SET reviewers = ?1 WHERE id = ?2", params![text, id])?;
    Ok(())
}

/// The reviewers of one review round of a card (P-143).
pub(super) struct Round {
    /// A card that follows the project also has them when the step "Reviewer" is off: a round that
    /// started before keeps them.
    pub reviewers: Vec<Reviewer>,
    /// The card has reviewers of its own choice.
    pub own: bool,
    /// A review can start.
    pub on: bool,
    wf: Workflow,
    choice: Option<CardReviewers>,
    team: Vec<Member>,
}

impl Round {
    /// The reviewers of the card when the project has only the reviewers that `in_round` accepts. A later
    /// reviewer must not take the place of a member: not as the same member, and not at the limit.
    pub fn reviewers_in(&self, in_round: impl Fn(&Reviewer) -> bool) -> Vec<Reviewer> {
        let mut wf = self.wf.clone();
        wf.extra_reviewers.retain(&in_round);
        let list = match &self.choice {
            Some(choice) => wf.card_reviewers(Some(choice), &self.team),
            None => wf.reviewers(),
        };
        list.into_iter().filter(in_round).collect()
    }
}

/// The round of a card with the choice `choice`.
pub(super) fn round_of(
    conn: &Connection,
    wf: &Workflow,
    project: i64,
    choice: Option<&CardReviewers>,
) -> Result<Round, Error> {
    let Some(choice) = choice else {
        let (reviewers, on) = (wf.reviewers(), wf.review.enabled);
        return Ok(Round { reviewers, own: false, on, wf: wf.clone(), choice: None, team: Vec::new() });
    };
    let team = active_team(conn, project)?;
    let reviewers = wf.card_reviewers(Some(choice), &team);
    let own = !wf.chosen_reviewers(choice, &team).is_empty();
    Ok(Round { own, on: !reviewers.is_empty(), reviewers, wf: wf.clone(), choice: Some(choice.clone()), team })
}

/// The saved choice of the column `reviewers` or `round_reviewers`.
pub(super) fn parse_choice(text: Option<String>) -> Result<Option<CardReviewers>, Error> {
    let parse = |text: String| serde_json::from_str(&text);
    text.map(parse).transpose().map_err(|e| Error::Invalid(format!("the saved reviewers are not valid: {e}")))
}

/// The choice of the present review round of a card.
pub(super) fn round_choice(conn: &Connection, task_id: i64) -> Result<Option<CardReviewers>, Error> {
    parse_choice(conn.query_row("SELECT round_reviewers FROM tasks WHERE id = ?1", [task_id], |r| r.get(0))?)
}

/// The round of the present review round of a card.
pub(super) fn present_reviewers(conn: &Connection, wf: &Workflow, task: &Task) -> Result<Round, Error> {
    round_of(conn, wf, task.project_id, round_choice(conn, task.id)?.as_ref())
}

/// A new review round starts: it uses the present choice of the card. The trigger of the database does the
/// same when a card goes to `review`.
pub(super) fn pin_reviewers(tx: &Transaction, task_id: i64) -> Result<(), Error> {
    tx.execute("UPDATE tasks SET round_reviewers = reviewers WHERE id = ?1", [task_id])?;
    Ok(())
}

/// The text of the reviewers of a card for its history.
pub(super) fn reviewers_text(conn: &Connection, project: i64, choice: Option<&CardReviewers>) -> Result<String, Error> {
    let by_project = || "by the project".to_string();
    let Some(choice) = choice else { return Ok(by_project()) };
    if choice.is_nobody() {
        return Ok("none".into());
    }
    let list = load_workflow(conn, project)?.chosen_reviewers(choice, &active_team(conn, project)?);
    // "All" also has the reviewers that the project gets later, so the text does not list them.
    let all = choice.project.is_none();
    let names = list.iter().filter(|r| !all || r.id < 0).map(Reviewer::label);
    let parts: Vec<&str> = all.then_some("all of the project").into_iter().chain(names).collect();
    Ok(if parts.is_empty() { by_project() } else { parts.join(", ") })
}

fn warnings(wf: &Workflow, author: Option<i64>, reviewers: &[Reviewer], team: &[Member]) -> Vec<ReviewerWarning> {
    let mut found = Vec::new();
    if reviewers.is_empty() {
        return found;
    }
    if let Some(own) = reviewers.iter().find(|r| author.is_some() && r.choice.member == author) {
        // The human knows the member by its name, not by the name of the reviewer of the project.
        let name = team.iter().find(|m| Some(m.id) == author).map_or(own.label(), |m| m.name.as_str());
        found.push(ReviewerWarning::AuthorReviews(name.into()));
    }
    let needed = 1 + reviewers.len() as i64;
    if wf.max_runs < needed {
        found.push(ReviewerWarning::FewRuns { max_runs: wf.max_runs, needed });
    }
    if !wf.changes.enabled || wf.review_rounds == 0 {
        found.push(ReviewerWarning::NoReturn);
    }
    found
}

impl Workflow {
    /// The reviewers and the warnings of a draft card of a plan. `team` has the active members. The author
    /// is the member of the draft; without one, the workflow gives it, as for the card that the approval
    /// creates.
    pub fn draft_reviewers(&self, item: &PlanItem, team: &[Member]) -> EffectiveReviewers {
        let own = item.member.filter(|id| team.iter().any(|m| m.id == *id));
        let by_workflow = || {
            let priority = item.priority.unwrap_or(crate::model::DEFAULT_PRIORITY);
            // The card that the approval or the dialog creates has clean tags.
            let tags = clean_tags(&item.tags);
            let route = self.routes.iter().find(|r| r.matches_card(&tags, priority));
            route.map_or(&self.rule(self.agent_rule(RuleKind::Work)).choice, |r| &r.choice).member
        };
        let reviewers = self.card_reviewers(item.reviewers.as_ref(), team);
        let warnings = warnings(self, own.or_else(by_workflow), &reviewers, team);
        EffectiveReviewers { reviewers, warnings }
    }

    /// The choice for a new card, without the reviewers that do not exist anymore. `team` has the active
    /// members. `None`: none of them is left, so the card follows the project.
    pub fn existing_reviewers(&self, choice: &CardReviewers, team: &[Member]) -> Option<CardReviewers> {
        let known = self.reviewers();
        let mut kept = choice.clone();
        if let Some(ids) = &mut kept.project {
            ids.retain(|id| known.iter().any(|r| r.id == *id));
        }
        kept.members.retain(|id| team.iter().any(|m| m.id == *id));
        (kept == *choice || !self.chosen_reviewers(&kept, team).is_empty()).then_some(kept)
    }
}

impl Service {
    /// The choice of a card of the plan `plan` from a list of names: reviewers of the project and members.
    /// The case does not count, and a reviewer of the project wins over a member. The list is exact: with
    /// all the reviewers of the project, it is "all of the project" and the members (P-144).
    pub fn plan_reviewers(&self, plan: i64, names: &[String]) -> Result<CardReviewers, Error> {
        let project = find_project(&self.conn, &self.plan(plan)?.project)?.id;
        let reviewers = load_workflow(&self.conn, project)?.reviewers();
        let team = active_team(&self.conn, project)?;
        let (mut ids, mut members) = (Vec::new(), Vec::new());
        for name in names {
            let wanted = name.trim().to_lowercase();
            if let Some(found) = reviewers.iter().find(|r| r.label().to_lowercase() == wanted) {
                ids.push(found.id);
            } else if let Some(found) = team.iter().find(|m| m.name.to_lowercase() == wanted) {
                members.push(found.id);
            } else {
                let valid = reviewers.iter().map(Reviewer::label).chain(team.iter().map(|m| m.name.as_str()));
                let valid = valid.collect::<Vec<_>>().join(", ");
                return Err(Error::Invalid(format!("no reviewer '{name}'. The reviewers are: {valid}")));
            }
        }
        let all = reviewers.iter().all(|r| ids.contains(&r.id)) && !has_repeat(&ids);
        Ok(CardReviewers { project: (!all).then_some(ids), members })
    }

    /// Sets the reviewers of the final review of the plan. `None`: follow the project (P-154).
    pub fn set_plan_reviewers(
        &mut self,
        actor: &Actor,
        plan_id: i64,
        choice: Option<&CardReviewers>,
    ) -> Result<Plan, Error> {
        service_plan::need_human(actor)?;
        let tx = self.write()?;
        let plan = service_plan::load_plan(&tx, plan_id)?;
        let project = find_project(&tx, &plan.project)?.id;
        if let Some(choice) = choice {
            check_card_reviewers(&tx, project, choice)?;
        }
        let text = match choice {
            Some(choice) => Some(service_plan::json(choice)?),
            None => None,
        };
        tx.execute("UPDATE plans SET reviewers = ?1, updated_at = ?2 WHERE id = ?3", params![text, now(), plan_id])?;
        record(&tx, "plan.changed", project, Some(plan_id))?;
        let plan = service_plan::load_plan(&tx, plan_id)?;
        tx.commit()?;
        Ok(plan)
    }

    /// The state of the final review of the plan (P-154).
    pub fn plan_review_state(&self, plan_id: i64) -> Result<PlanReviewState, Error> {
        let plan = self.plan(plan_id)?;
        service_plan_review::review_state(&self.conn, &plan)
    }

    /// `true` when an agent can review the card in its present round, or a run of it is active.
    pub(crate) fn card_reviews(&self, task: &Task) -> Result<bool, Error> {
        let wf = load_workflow(&self.conn, task.project_id)?;
        let active: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND state IN ('queued', 'starting', 'running', 'waiting'))",
            [task.id],
            |r| r.get(0),
        )?;
        Ok(active || present_reviewers(&self.conn, &wf, task)?.on)
    }

    /// `true` when two or more reviewers of the card work at the same time (P-124).
    pub(crate) fn parallel_review(&self, task_id: i64) -> Result<bool, Error> {
        let task = load_task(&self.conn, task_id)?;
        let wf = load_workflow(&self.conn, task.project_id)?;
        Ok(wf.review_order == ReviewOrder::Parallel && present_reviewers(&self.conn, &wf, &task)?.reviewers.len() > 1)
    }

    /// The reviewers of the card `reference` with its choice and the present workflow, and the warnings.
    pub fn card_reviewers(&self, reference: &str) -> Result<EffectiveReviewers, Error> {
        let task = find_task(&self.conn, reference)?;
        let wf = load_workflow(&self.conn, task.project_id)?;
        let team = active_team(&self.conn, task.project_id)?;
        let reviewers = wf.card_reviewers(task.reviewers.as_ref(), &team);
        let warnings = warnings(&wf, wf.agent_for(&task, RuleKind::Work).member, &reviewers, &team);
        Ok(EffectiveReviewers { reviewers, warnings })
    }
}
