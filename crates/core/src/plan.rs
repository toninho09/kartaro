//! The plan of an agent: a list of draft cards that the human approves.
//! Doc: docs/business-rules.md

use serde::{Deserialize, Serialize};

use crate::workflow::{AgentChoice, CardReviewers};
use crate::{Error, MAX_TEXT_BYTES};

/// The maximum number of cards in a plan.
pub const MAX_PLAN_ITEMS: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanState {
    /// The agent works on the plan.
    Planning,
    /// The draft waits for the human.
    Ready,
    Approved,
    Discarded,
    /// The agent stopped before it sent a plan.
    Failed,
}

impl PlanState {
    pub fn as_str(self) -> &'static str {
        match self {
            PlanState::Planning => "planning",
            PlanState::Ready => "ready",
            PlanState::Approved => "approved",
            PlanState::Discarded => "discarded",
            PlanState::Failed => "failed",
        }
    }

    /// The agent makes the draft, or the human reads it.
    pub fn open(self) -> bool {
        matches!(self, PlanState::Planning | PlanState::Ready)
    }

    pub(crate) fn parse(text: &str) -> Self {
        [PlanState::Planning, PlanState::Ready, PlanState::Approved, PlanState::Discarded]
            .into_iter()
            .find(|s| s.as_str() == text)
            .unwrap_or(PlanState::Failed)
    }
}

/// One draft card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanItem {
    /// The stable number of the card in the plan, from `Service`. A new draft keeps it. 0: not set.
    #[serde(skip_serializing_if = "is_zero")]
    pub id: i64,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub priority: Option<u8>,
    pub steps: Vec<String>,
    /// The positions in the plan of the cards that this card waits for. The first card is 1.
    pub waits_on: Vec<usize>,
    /// The position of this card in the draft before (`Plan::base`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub was: Option<usize>,
    /// The member of the team that does the card: a suggestion of the agent, or the choice of the human.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<i64>,
    /// The reviewers of the card: a suggestion of the agent, or the choice of the human. `None`:
    /// the card follows the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewers: Option<CardReviewers>,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// Gives a number to each card with no number. A card of `old` with the same place in `matched` keeps its number.
/// `last` is the highest number that the plan used (`Plan::last_card`). Returns the new highest number.
/// A removed number is never used again: an agent with an old number could change the wrong card.
pub(crate) fn assign_ids(items: &mut [PlanItem], old: &[PlanItem], matched: &[Option<usize>], last: i64) -> i64 {
    let mut next = items.iter().map(|i| i.id).fold(last, i64::max);
    let mut used = std::collections::HashSet::new();
    for (i, item) in items.iter_mut().enumerate() {
        let kept = matched.get(i).copied().flatten().map_or(item.id, |n| old[n].id);
        item.id = if kept > 0 && used.insert(kept) {
            kept
        } else {
            next += 1;
            used.insert(next);
            next
        };
    }
    next
}

/// A card of the draft that the human changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftItem {
    #[serde(flatten)]
    pub item: PlanItem,
    /// The position in the draft of the agent. `None`: the human added the card.
    pub origin: Option<usize>,
    /// The approval does not create this card.
    pub skip: bool,
    /// The text of the human for the agent.
    pub comment: String,
}

/// The draft with the changes of the human.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    /// The revision of the plan that the human changed.
    pub revision: i64,
    pub items: Vec<DraftItem>,
    /// The text of the human for the agent, about the whole plan.
    pub notes: String,
    /// The decisions that apply to all the cards.
    pub summary: String,
}

impl Draft {
    /// The cards that the approval creates. A card does not wait for a card that is left out.
    pub fn selected(&self) -> Vec<PlanItem> {
        let mut items = self.items.clone();
        for i in (0..items.len()).rev().filter(|i| self.items[*i].skip) {
            remove_item(&mut items, i);
        }
        items.into_iter().map(|d| d.item).collect()
    }

    /// `true` when the card `i` of the agent has a change of the human. Compares with the draft of
    /// the same revision only.
    pub fn edited(&self, plan: &Plan, i: usize) -> bool {
        let Some(d) = self.items.get(i).filter(|_| self.revision == plan.revision) else { return false };
        let Some(old) = d.origin.and_then(|n| plan.items.get(n - 1)) else { return false };
        // The human can move the cards, so the dependencies compare by origin.
        let origins: Vec<Option<usize>> = self.items.iter().map(|d| d.origin.map(|n| n - 1)).collect();
        !same_card(old, &d.item, &origins)
    }

    /// The draft with no comments: what stays with the human after the request.
    pub fn without_comments(&self) -> Draft {
        let mut draft = self.clone();
        draft.notes.clear();
        draft.items.iter_mut().for_each(|d| d.comment.clear());
        draft
    }

    /// The comment of this request on the card `d` of a later draft. Empty when there is none.
    pub fn comment_on(&self, d: &DraftItem) -> &str {
        let same = |s: &&DraftItem| s.origin == d.origin && (d.origin.is_some() || s.item.title == d.item.title);
        self.items.iter().find(same).map_or("", |s| s.comment.trim())
    }

    /// Adds the comments of `sent`, a request that the agent did not answer.
    pub(crate) fn add_comments(&mut self, sent: &Draft) {
        let add = |text: &mut String, old: &str| {
            if !text.contains(old) {
                *text = format!("{old}\n{text}").trim().to_string();
            }
        };
        add(&mut self.notes, sent.notes.trim());
        for d in &mut self.items {
            let old = sent.comment_on(d).to_string();
            add(&mut d.comment, &old);
        }
    }

    /// The number of comments for the agent.
    pub fn comments(&self) -> usize {
        let notes = usize::from(!self.notes.trim().is_empty());
        notes + self.items.iter().filter(|d| !d.comment.trim().is_empty()).count()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub id: i64,
    /// The project key.
    pub project: String,
    pub goal: String,
    /// The agent with the defaults of the start.
    pub choice: AgentChoice,
    pub state: PlanState,
    pub items: Vec<PlanItem>,
    /// The highest card number that the plan used. A new card never gets the number of a removed card.
    pub last_card: i64,
    /// The number of drafts that the agent sent.
    pub revision: i64,
    /// Why the plan failed.
    pub reason: String,
    pub created_at: i64,
    /// The process ended and the agent can continue its conversation.
    pub can_continue: bool,
    /// The changes of the human, when there are some.
    pub edits: Option<Draft>,
    /// The draft that the human sent to the agent with a request for changes. The agent did not answer yet.
    pub asked: Option<Draft>,
    /// The cards before the last draft of the agent. Empty for the first draft.
    pub previous: Vec<PlanItem>,
    /// The decisions that apply to all the cards.
    pub summary: String,
    /// The authors of the cards work in one conversation.
    pub same_agent: bool,
    /// The cards of the plan share one branch, the branch of the plan.
    pub shared_branch: bool,
    /// The reviewers of the final review of the plan. `None`: follow the project.
    pub reviewers: Option<CardReviewers>,
    /// The human archived the plan. Its state stays `approved`.
    pub archived: bool,
    /// The plans that must finish before a card of this plan starts.
    pub waits_on: Vec<PlanWait>,
    /// The conversation of the project whose agent makes the plan. `None` after its delete.
    pub chat: Option<i64>,
    /// The cost limit in cents. `None`: no limit.
    pub cost_limit_cents: Option<i64>,
    /// The token limit. `None`: no limit.
    pub token_limit: Option<i64>,
    /// The branch where the plan starts and merges. Empty: the base branch of the project.
    pub target_branch: String,
    /// The merge into the base branch waits for the human, also when an agent approved the cards (M-43).
    pub hold_merge: bool,
}

impl Plan {
    /// The branch where the plan starts and merges. Empty: the `HEAD` of the repository.
    pub(crate) fn base_branch<'a>(&'a self, wf: &'a crate::Workflow) -> &'a str {
        if self.target_branch.is_empty() { &wf.base_branch } else { &self.target_branch }
    }
}

/// A plan with no more work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedPlan {
    pub id: i64,
    /// The project key.
    pub project: String,
    pub goal: String,
    pub cards: i64,
    /// The plan or its project is archived.
    pub archived: bool,
}

/// A plan that another plan waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanWait {
    pub id: i64,
    /// The plan is not finished, so it holds the cards of the other plan.
    pub open: bool,
}

/// What a card shows of its plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlanContext {
    pub id: i64,
    pub goal: String,
    pub summary: String,
    /// The position of the card, from 1.
    pub position: usize,
    pub total: usize,
    /// The branch of the plan. With one agent, it has the code of all the cards.
    /// With a shared branch, it is the destination of the cards after approval.
    pub branch: Option<String>,
    /// `true` when `branch` is the destination branch of a plan with many agents.
    pub shared_branch: bool,
    /// `true` when the card is the final review card of its plan.
    pub plan_review: bool,
}

/// The state of the final review of a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanReviewState {
    NoReview,
    InProgress,
    Approved,
    ChangesRequested,
    Failed,
}

impl PlanReviewState {
    pub const NONE: Self = Self::NoReview;
    pub const RUNNING: Self = Self::InProgress;
    pub const CHANGES: Self = Self::ChangesRequested;

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoReview => "none",
            Self::InProgress => "in_progress",
            Self::Approved => "approved",
            Self::ChangesRequested => "changes_requested",
            Self::Failed => "failed",
        }
    }
}

/// A plan with the cards that it created.
#[derive(Clone, Debug)]
pub struct PlanProgress {
    pub plan: Plan,
    /// The card of each item of the plan. `None`: the card is deleted, or the plan has no cards yet.
    pub cards: Vec<Option<crate::Task>>,
    /// The use of the planner and of the runs of the cards.
    pub spent: crate::Spent,
    /// The branch of the plan when it has one.
    pub branch: Option<String>,
    /// The branch of the plan, when the human can merge it and did not do it yet.
    pub merge: Option<crate::CardBranch>,
    /// Why the plan cannot merge now. Empty = no block.
    pub merge_blocked: String,
    /// Why the automatic merge of the plan stopped. Empty = it did not stop.
    pub merge_stopped: String,
    /// The human can revert the merges of the plan.
    pub revertable: bool,
    /// The state of the final review of the plan.
    pub review: PlanReviewState,
    /// The card of the final review.
    pub review_card: Option<crate::Task>,
}

impl PlanProgress {
    /// The budget reason when the plan is at a limit and is not archived.
    pub fn budget_hold(&self) -> Option<String> {
        if self.plan.archived {
            return None;
        }
        self.spent.over(self.plan.cost_limit_cents.unwrap_or_default(), self.plan.token_limit.unwrap_or_default())
    }

    /// The finished cards and all the cards. A deleted card does not count.
    pub fn done(&self) -> (usize, usize) {
        let cards = self.cards.iter().flatten();
        (cards.clone().filter(|t| t.status.finished()).count(), cards.count())
    }

    /// `true` when the plan has cards and all of them are finished.
    pub fn finished(&self) -> bool {
        let (done, all) = self.done();
        self.plan.state == PlanState::Approved && done == all
    }

    /// The search of the tab "Plans". `#14` is the plan 14. Else each word of `query` is in
    /// the number, the goal, the decisions or a card title. An empty query matches all.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if let Some(number) = query.strip_prefix('#').and_then(|n| n.parse::<i64>().ok()) {
            return self.plan.id == number;
        }
        // An item with no card has only the title of the draft.
        let titles = self.plan.items.iter().enumerate().map(|(i, item)| match self.cards.get(i) {
            Some(Some(card)) => &card.title,
            _ => &item.title,
        });
        let number = self.plan.id.to_string();
        let texts: Vec<String> = [&number, &self.plan.goal, &self.plan.summary]
            .into_iter()
            .chain(titles)
            .map(|t| t.to_lowercase())
            .collect();
        query.split_whitespace().all(|word| texts.iter().any(|t| t.contains(word)))
    }
}

/// How a card compares with the draft before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    New,
    Same,
    /// The index of the old card in `Plan::previous`.
    Changed(usize),
}

impl Plan {
    /// The plans that hold this plan now: `#14, #15`. `None`: no plan holds it.
    pub fn held_by(&self) -> Option<String> {
        let open: Vec<_> = self.waits_on.iter().filter(|w| w.open).map(|w| format!("#{}", w.id)).collect();
        (!open.is_empty()).then(|| open.join(", "))
    }

    /// The draft of the agent with no change of the human.
    pub fn agent_draft(&self) -> Draft {
        let items = self.items.iter().enumerate();
        let items = items.map(|(i, item)| DraftItem { item: item.clone(), origin: Some(i + 1), ..Default::default() });
        Draft { revision: self.revision, items: items.collect(), notes: String::new(), summary: self.summary.clone() }
    }

    /// The draft that the human sees.
    pub fn draft(&self) -> Draft {
        self.edits.clone().unwrap_or_else(|| self.agent_draft())
    }

    /// `true` when `draft` has something that the agent did not get yet.
    pub fn has_news(&self, draft: &Draft) -> bool {
        match &self.asked {
            Some(asked) => draft != asked && *draft != asked.without_comments(),
            None => *draft != self.agent_draft(),
        }
    }

    /// This plan after the human sends the changes that the agent does not have. A review reads this draft.
    pub fn with_news_sent(&self) -> Plan {
        let mut plan = self.clone();
        if let Some(mut request) = self.edits.clone().filter(|d| self.has_news(d)) {
            plan.edits = Some(request.without_comments());
            if let Some(sent) = &self.asked {
                request.add_comments(sent);
            }
            plan.asked = Some(request);
        }
        plan
    }

    /// The cards that `was` of the next draft counts: the request of the human, else the last draft.
    pub fn base(&self) -> Vec<PlanItem> {
        match &self.asked {
            Some(asked) => asked.items.iter().map(|d| d.item.clone()).collect(),
            None => self.items.clone(),
        }
    }

    /// Gives a number to each card with no number: an old plan, or a card that came after the approval.
    /// The order of the plan gives the numbers, so each read gives the same ones.
    pub(crate) fn number_cards(&mut self) {
        // A plan that is older than `last_card` has the numbers only in its cards.
        let drafts = self.edits.iter().chain(&self.asked).flat_map(|d| &d.items).map(|d| &d.item);
        let cards = self.items.iter().chain(&self.previous).chain(drafts);
        let last = cards.map(|i| i.id).fold(self.last_card, i64::max);
        self.last_card = assign_ids(&mut self.items, &[], &[], last);
        for draft in [&mut self.edits, &mut self.asked].into_iter().flatten() {
            let mut cards: Vec<PlanItem> = draft.items.iter().map(|d| d.item.clone()).collect();
            for (card, d) in cards.iter_mut().zip(&draft.items).filter(|(card, _)| card.id == 0) {
                card.id = d.origin.and_then(|n| self.items.get(n.wrapping_sub(1))).map_or(0, |i| i.id);
            }
            self.last_card = assign_ids(&mut cards, &[], &[], self.last_card);
            draft.items.iter_mut().zip(cards).for_each(|(d, card)| d.item.id = card.id);
        }
    }

    /// The change of each card of the agent, and the indexes of the old cards that are gone.
    /// The first draft has no changes.
    pub fn changes(&self) -> (Vec<Change>, Vec<usize>) {
        if self.previous.is_empty() {
            return (vec![Change::Same; self.items.len()], Vec::new());
        }
        let old = match_items(&self.previous, &self.items);
        let list = self.items.iter().zip(&old).map(|(item, was)| match was {
            None => Change::New,
            Some(n) if same_card(&self.previous[*n], item, &old) => Change::Same,
            Some(n) => Change::Changed(*n),
        });
        (list.collect(), (0..self.previous.len()).filter(|n| !old.contains(&Some(*n))).collect())
    }
}

/// The index in `previous` of each card: from `was`, else from the same title.
pub(crate) fn match_items(previous: &[PlanItem], items: &[PlanItem]) -> Vec<Option<usize>> {
    let mut old: Vec<Option<usize>> =
        items.iter().map(|i| i.was.and_then(|n| n.checked_sub(1)).filter(|n| *n < previous.len())).collect();
    for (i, item) in items.iter().enumerate() {
        if old[i].is_none() {
            old[i] = (0..previous.len()).find(|n| previous[*n].title == item.title && !old.contains(&Some(*n)));
        }
    }
    old
}

/// `old` gives the old index of each new card, because the positions of the dependencies can move.
fn same_card(before: &PlanItem, after: &PlanItem, old: &[Option<usize>]) -> bool {
    let mut waits: Vec<Option<usize>> = after.waits_on.iter().map(|n| old.get(n - 1).copied().flatten()).collect();
    let mut waited: Vec<Option<usize>> = before.waits_on.iter().map(|n| Some(n - 1)).collect();
    waits.sort_unstable();
    waited.sort_unstable();
    waits == waited
        && before.title == after.title
        && before.description == after.description
        && before.tags == after.tags
        && before.priority == after.priority
        && before.steps == after.steps
        && before.member == after.member
        && before.reviewers == after.reviewers
}

/// The stage of each card, from 1. A card of stage 1 waits for no card. Another card is one stage
/// after the last card that it waits for. A card that is left out holds no card. 0: a cycle.
pub fn stages(items: &[DraftItem]) -> Vec<usize> {
    crate::plan_graph::columns(&crate::plan_graph::draft_deps(items))
}

/// `true` when the card `i` can wait for the card `on` (indexes) with no cycle.
pub fn can_wait(items: &[DraftItem], i: usize, on: usize) -> bool {
    let (mut seen, mut next) = (Vec::new(), vec![on]);
    while let Some(n) = next.pop() {
        if n == i {
            return false;
        }
        if !seen.contains(&n) {
            seen.push(n);
            next.extend(items.get(n).into_iter().flat_map(|d| d.item.waits_on.iter().map(|n| n - 1)));
        }
    }
    true
}

/// The prompt for the agent of the plan, from the text of `PromptKind::Plan` or `PlanChanges`.
pub fn prompt(template: &str, plan: &Plan, instructions: &str) -> String {
    crate::config::fill_project_instructions(template, instructions, |part| {
        // The goal is the last one: its text can have the other fields.
        part.replace("{project}", &plan.project).replace("{plan}", &plan.id.to_string()).replace("{goal}", &plan.goal)
    })
}

/// Removes the card at `index`. The other cards keep their dependencies with the new positions.
pub fn remove_item(items: &mut Vec<DraftItem>, index: usize) {
    if index >= items.len() {
        return;
    }
    items.remove(index);
    let gone = index + 1;
    for DraftItem { item, .. } in items {
        item.waits_on.retain(|n| *n != gone);
        for n in item.waits_on.iter_mut().filter(|n| **n > gone) {
            *n -= 1;
        }
    }
}

/// Exchanges two cards. The dependencies follow the cards.
pub fn swap_items(items: &mut [DraftItem], a: usize, b: usize) {
    if a >= items.len() || b >= items.len() {
        return;
    }
    items.swap(a, b);
    for n in items.iter_mut().flat_map(|d| d.item.waits_on.iter_mut()) {
        if *n == a + 1 {
            *n = b + 1;
        } else if *n == b + 1 {
            *n = a + 1;
        }
    }
}

fn check_positions(items: &[PlanItem]) -> Result<(), Error> {
    for (i, item) in items.iter().enumerate() {
        if let Some(n) = item.waits_on.iter().find(|n| **n == 0 || **n > items.len()) {
            return Err(Error::Invalid(format!("task {}: waits_on {n} is not a position in the plan", i + 1)));
        }
    }
    Ok(())
}

/// The summary has the limit of the other long texts: 4 KiB was too small for the agent.
pub(crate) fn check_summary(summary: &str) -> Result<(), Error> {
    if summary.len() > MAX_TEXT_BYTES {
        return Err(Error::Invalid("summary is larger than 16 KiB".into()));
    }
    Ok(())
}

/// Checks a draft that the human still writes: a card can have no title.
pub(crate) fn check_draft(draft: &Draft) -> Result<(), Error> {
    if draft.items.len() > MAX_PLAN_ITEMS {
        return Err(Error::Invalid(format!("a plan has 1 to {MAX_PLAN_ITEMS} tasks")));
    }
    check_summary(&draft.summary)?;
    let items: Vec<PlanItem> = draft.items.iter().map(|d| d.item.clone()).collect();
    check_positions(&items)
}

/// Checks the number of cards and the dependencies.
pub(crate) fn check_items(items: &[PlanItem]) -> Result<(), Error> {
    if items.is_empty() || items.len() > MAX_PLAN_ITEMS {
        return Err(Error::Invalid(format!("a plan has 1 to {MAX_PLAN_ITEMS} tasks")));
    }
    check_positions(items)?;
    // Take away the cards that wait for nothing until no card is left. The rest is a cycle.
    let mut left: Vec<usize> = (1..=items.len()).collect();
    loop {
        let before = left.len();
        let now = left.clone();
        left.retain(|n| items[n - 1].waits_on.iter().any(|dep| now.contains(dep)));
        if left.is_empty() {
            return Ok(());
        }
        if left.len() == before {
            let list = left.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
            return Err(Error::Invalid(format!("these tasks wait in a cycle: {list}")));
        }
    }
}
