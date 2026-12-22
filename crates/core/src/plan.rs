//! The plan of an agent: a list of draft cards that the human approves (P-35).

use serde::{Deserialize, Serialize};

use crate::Error;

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
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub priority: Option<u8>,
    pub steps: Vec<String>,
    /// The positions in the plan of the cards that this card waits for. The first card is 1.
    pub waits_on: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub id: i64,
    /// The project key.
    pub project: String,
    pub goal: String,
    /// The CLI, for example `claude`.
    pub agent: String,
    pub state: PlanState,
    pub items: Vec<PlanItem>,
    /// The number of drafts that the agent sent.
    pub revision: i64,
    /// Why the plan failed.
    pub reason: String,
    pub created_at: i64,
}

/// The prompt of the agent that makes the plan.
pub fn prompt(plan: &Plan) -> String {
    format!(
        "Make a plan for the project {} in Kartaro. The goal:\n\n{}\n\n\
         Read the repository first. If something important is not clear, ask me here. \
         Do not change files and do not create tasks. \
         Then call the Kartaro tool propose_plan with plan {} and the list of tasks. \
         Make each task small: one agent can finish it and one person can review it. \
         In the description, write what to do and how to check it. \
         Use waits_on for a task that needs the code of an earlier task. \
         I review the draft in Kartaro. If I ask for a change here, call propose_plan again with the whole list.",
        plan.project, plan.goal, plan.id
    )
}

/// Removes the card at `index`. The other cards keep their dependencies with the new positions.
pub fn remove_item(items: &mut Vec<PlanItem>, index: usize) {
    if index >= items.len() {
        return;
    }
    items.remove(index);
    let gone = index + 1;
    for item in items {
        item.waits_on.retain(|n| *n != gone);
        for n in item.waits_on.iter_mut().filter(|n| **n > gone) {
            *n -= 1;
        }
    }
}

/// Exchanges two cards. The dependencies follow the cards.
pub fn swap_items(items: &mut [PlanItem], a: usize, b: usize) {
    if a >= items.len() || b >= items.len() {
        return;
    }
    items.swap(a, b);
    for n in items.iter_mut().flat_map(|i| i.waits_on.iter_mut()) {
        if *n == a + 1 {
            *n = b + 1;
        } else if *n == b + 1 {
            *n = a + 1;
        }
    }
}

/// Checks the number of cards and the dependencies.
pub(crate) fn check_items(items: &[PlanItem]) -> Result<(), Error> {
    if items.is_empty() || items.len() > MAX_PLAN_ITEMS {
        return Err(Error::Invalid(format!("a plan has 1 to {MAX_PLAN_ITEMS} tasks")));
    }
    for (i, item) in items.iter().enumerate() {
        if let Some(n) = item.waits_on.iter().find(|n| **n == 0 || **n > items.len()) {
            return Err(Error::Invalid(format!("task {}: waits_on {n} is not a position in the plan", i + 1)));
        }
    }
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
