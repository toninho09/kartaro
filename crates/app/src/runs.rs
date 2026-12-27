//! The work of the agents on the cards of the board.

use std::collections::HashMap;

use kartaro_core::journal::OrLog;
use kartaro_core::{CardBranch, QueuedMerge, ReviewerProgress, Run, Service};

#[derive(Default)]
pub struct Runs {
    /// The run that each card shows, by task ID (P-32).
    pub cards: HashMap<i64, Run>,
    /// The active runs that `cards` does not have: the other reviewers that work on a card.
    pub others: Vec<Run>,
    /// The cards in review that have a branch to merge (P-34).
    pub branches: HashMap<i64, CardBranch>,
    /// The cards in review that the reviewer agent approved, with the agent name (G-138).
    pub approvals: HashMap<i64, Vec<String>>,
    /// The reviewers of the cards in `review` with 2 or more of them (P-124).
    pub progress: HashMap<i64, Vec<ReviewerProgress>>,
    /// The cards in the merge queues (P-67).
    pub merge_queue: Vec<QueuedMerge>,
}

impl Runs {
    /// Reads all the fields. `false`: the read of the runs failed, and they stay as they are.
    pub fn read(&mut self, svc: &Service) -> bool {
        self.branches = svc.review_branches().or_log("read.review_branches").unwrap_or_default();
        self.approvals = svc.agent_approvals().or_log("read.agent_approvals").unwrap_or_default();
        self.progress = svc.review_progress().or_log("read.review_progress").unwrap_or_default();
        self.merge_queue = svc.merge_queue().or_log("read.merge_queue").unwrap_or_default();
        let Some(runs) = svc.board_runs().or_log("read.board_runs") else { return false };
        self.cards = runs.into_iter().map(|r| (r.task_id, r)).collect();
        self.others = svc.active_runs().or_log("read.active_runs").unwrap_or_default();
        self.others.retain(|r| self.cards.get(&r.task_id).is_some_and(|shown| shown.id != r.id));
        true
    }

    /// The run that each card shows, and the other active runs.
    pub fn all(&self) -> impl Iterator<Item = &Run> {
        self.cards.values().chain(&self.others)
    }
}
