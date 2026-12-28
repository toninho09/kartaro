//! The revert of a card in done (P-77) and of a merged plan (P-94), step by step: `RevertStart` →
//! `preview` → `read_again` → `run` → `finish`. `preview` and `run` are slow and need no `Service`.

use std::path::PathBuf;

use kartaro_core::journal::OrLog;
use kartaro_core::revert::{self, Preview, Reverted};
use kartaro_core::{Actor, CardRevert, Error, PlanRevert, Service};

use crate::merge::{plan_title, repo_of};
use crate::summary::{Line, Mark, Summary};
use crate::text::count;

/// What a revert undoes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevertOf {
    /// The last merge of a card.
    Card(CardRevert),
    /// All the merges of the plan of the ID.
    Plan(i64, PlanRevert),
}

impl RevertOf {
    fn branch(&self) -> &str {
        match self {
            Self::Card(c) => &c.branch,
            Self::Plan(_, p) => &p.branch,
        }
    }

    pub fn target(&self) -> &str {
        match self {
            Self::Card(c) => &c.target,
            Self::Plan(_, p) => &p.target,
        }
    }

    /// The commits to revert, newest first.
    pub fn commits(&self) -> &[String] {
        match self {
            Self::Card(c) => std::slice::from_ref(&c.commit),
            Self::Plan(_, p) => &p.commits,
        }
    }

    /// The merges that go away.
    pub fn merge_ids(&self) -> &[i64] {
        match self {
            Self::Card(c) => std::slice::from_ref(&c.merge_id),
            Self::Plan(_, p) => &p.merge_ids,
        }
    }

    pub fn dependents(&self) -> &[String] {
        match self {
            Self::Card(c) => &c.dependents,
            Self::Plan(_, p) => &p.dependents,
        }
    }
}

/// The merges that go away, with the start values of the form.
#[derive(Clone, Debug)]
pub struct RevertStart {
    pub of: RevertOf,
    /// `api#12` or `plan #14`.
    pub name: String,
    pub title: String,
    pub repo: PathBuf,
    /// The project has a check command. A revert does not run it.
    pub checks: bool,
    pub message: String,
}

impl RevertStart {
    pub fn card(svc: &Service, reference: &str) -> Result<Self, Error> {
        let (task, card) = (svc.task(reference)?, svc.can_revert(reference)?);
        Ok(Self {
            repo: repo_of(svc, &task.project)?,
            checks: svc.check_for_merge(reference).or_log("read.check_for_merge").is_some_and(|(c, _)| c.is_some()),
            message: revert::message(&task.title, reference, std::slice::from_ref(&card.commit)),
            of: RevertOf::Card(card),
            name: reference.to_string(),
            title: task.title,
        })
    }

    pub fn plan(svc: &Service, id: i64) -> Result<Self, Error> {
        let (plan, found) = (svc.plan(id)?, svc.can_revert_plan(id)?);
        let title = plan_title(&plan.goal);
        Ok(Self {
            repo: repo_of(svc, &plan.project)?,
            checks: svc.check_for_plan_merge(id).or_log("read.check_for_merge").is_some_and(|(c, _)| c.is_some()),
            message: revert::message(&title, found.branch.trim_start_matches("kartaro/"), &found.commits),
            of: RevertOf::Plan(id, found),
            name: format!("plan #{id}"),
            title,
        })
    }

    /// What the revert changes. It runs git.
    pub fn preview(&self) -> Result<Preview, Error> {
        revert::preview(&self.repo, self.of.commits(), self.of.target())
    }

    /// The state of the revert, for the human. `preview` is `None` while git calculates.
    pub fn summary(&self, preview: Option<&Result<Preview, String>>) -> Summary {
        let mut s = Summary::default();
        let (target, is_card) = (self.of.target(), matches!(self.of, RevertOf::Card(_)));
        match preview {
            None => s.state(Mark::Wait, "Calculating the revert…"),
            Some(Err(e)) => s.state(Mark::Bad, e),
            Some(Ok(p)) if !p.conflicts.is_empty() => {
                s.conflict(format!("Conflict with {target} in {}", count(p.conflicts.len(), "file")), &p.conflicts);
                s.lines.push(Line::Next("Nothing changed.".into()));
            }
            Some(Ok(p)) => {
                s.ready = true;
                let what = if is_card { "card moves" } else { "cards move" };
                let text = if p.reverted {
                    format!("The code is already gone from {target}. No new commit: only the {what}.")
                } else {
                    format!("No conflict. {}, +{} −{}", count(p.files, "file"), p.added, p.removed)
                };
                s.state(Mark::Good, text);
            }
        }
        let others = self.of.dependents();
        if !others.is_empty() {
            let what = if is_card { "These cards" } else { "These cards and plans" };
            s.state(Mark::Warning, format!("{what} can need the code, and they do not change: {}.", others.join(", ")));
        }
        match &self.of {
            RevertOf::Card(card) if card.older > 0 => {
                s.state(Mark::Warning, "Only the last merge is reverted. The code of the older merges stays.");
            }
            RevertOf::Card(_) => {}
            RevertOf::Plan(_, plan) => {
                if let Some(text) = archived_text(plan) {
                    s.state(Mark::Warning, text);
                }
            }
        }
        s
    }

    /// What occurs after the revert.
    pub fn note(&self) -> String {
        let cards = match &self.of {
            RevertOf::Card(_) => "The card goes to Backlog.".to_string(),
            RevertOf::Plan(_, plan) => format!("All the cards of the plan ({}) go to Backlog.", plan.cards),
        };
        let check = if self.checks { ", and the check command does not run" } else { "" };
        format!("{cards} Kartaro does not push{check}.")
    }

    /// The same revert with the data of now. An error when its merges changed: the cards can change
    /// while the form is open.
    pub fn read_again(&self, svc: &Service) -> Result<Self, Error> {
        let (of, same) = match &self.of {
            RevertOf::Card(old) => {
                let new = svc.can_revert(&self.name)?;
                let same = new.merge_id == old.merge_id;
                (RevertOf::Card(new), same)
            }
            RevertOf::Plan(id, old) => {
                let new = svc.can_revert_plan(*id)?;
                let same = new.merge_ids == old.merge_ids;
                (RevertOf::Plan(*id, new), same)
            }
        };
        if !same {
            return Err(Error::Invalid(format!("the merges of {} changed; try again", self.name)));
        }
        Ok(Self { of, ..self.clone() })
    }

    /// The git part. The rename of the branch is after the commit, so both can run again after a crash.
    pub fn run(&self, message: &str) -> Result<Reverted, Error> {
        revert::check_closed(&self.repo, self.of.branch(), &self.name)?;
        let done = revert::revert(&self.repo, self.of.commits(), self.of.target(), message)?;
        if let Some(newest) = self.of.commits().first() {
            revert::set_aside(&self.repo, self.of.branch(), newest)?;
        }
        Ok(done)
    }

    /// Saves the revert: the cards go to Backlog with the reason.
    pub fn finish(&self, svc: &mut Service, done: &Reverted, reason: String) -> Result<(), Error> {
        match &self.of {
            RevertOf::Card(card) => {
                svc.finish_revert(&Actor::Human, &self.name, card.merge_id, done, Some(reason)).map(|_| ())
            }
            RevertOf::Plan(id, plan) => svc.finish_plan_revert(&Actor::Human, *id, &plan.merge_ids, done, Some(reason)),
        }
    }
}

/// What the revert of a plan does with its archived parts. `None`: the plan has none.
pub fn archived_text(plan: &PlanRevert) -> Option<String> {
    let cards =
        (plan.archived_cards > 0).then(|| format!("Archived cards that also go to Backlog: {}.", plan.archived_cards));
    let back = plan.archived.then(|| "The plan is archived, and it comes back.".to_string());
    let parts: Vec<String> = cards.into_iter().chain(back).collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}
