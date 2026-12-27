//! The reviewers of one card (P-142): the checks of the choice, its text and the read for the GUI.

use super::service_team::active_team;
use super::service_workflow::load_workflow;
use super::*;
use crate::workflow::{CardReviewers, MAX_REVIEWERS, Reviewer, RuleKind, Workflow};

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

fn reviewer_name(reviewer: &Reviewer) -> &str {
    if reviewer.name.is_empty() { "Reviewer" } else { &reviewer.name }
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
    let names = list.iter().filter(|r| !all || r.id < 0).map(reviewer_name);
    let parts: Vec<&str> = all.then_some("all of the project").into_iter().chain(names).collect();
    Ok(if parts.is_empty() { by_project() } else { parts.join(", ") })
}

fn warnings(wf: &Workflow, task: &Task, reviewers: &[Reviewer]) -> Vec<ReviewerWarning> {
    let mut found = Vec::new();
    if reviewers.is_empty() {
        return found;
    }
    let author = wf.agent_for(task, RuleKind::Work).member;
    if let Some(own) = reviewers.iter().find(|r| author.is_some() && r.choice.member == author) {
        found.push(ReviewerWarning::AuthorReviews(reviewer_name(own).into()));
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

impl Service {
    /// The reviewers of the card `reference` with its choice and the present workflow, and the warnings.
    pub fn card_reviewers(&self, reference: &str) -> Result<EffectiveReviewers, Error> {
        let task = find_task(&self.conn, reference)?;
        let wf = load_workflow(&self.conn, task.project_id)?;
        let reviewers = wf.card_reviewers(task.reviewers.as_ref(), &active_team(&self.conn, task.project_id)?);
        let warnings = warnings(&wf, &task, &reviewers);
        Ok(EffectiveReviewers { reviewers, warnings })
    }
}
