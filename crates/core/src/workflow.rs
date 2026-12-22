//! The types of the workflow of a project (P-32): the rules that start agents when a card moves,
//! and the runs that they start. The business rules are in `Service`.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::config::RunMode;

/// The event that starts an agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    /// The card is in `todo`.
    Work,
    /// The card is in `todo` and came from `review`.
    Changes,
    /// The card is in `review`.
    Review,
}

impl RuleKind {
    pub const ALL: [RuleKind; 3] = [RuleKind::Work, RuleKind::Changes, RuleKind::Review];

    pub fn as_str(self) -> &'static str {
        match self {
            RuleKind::Work => "work",
            RuleKind::Changes => "changes",
            RuleKind::Review => "review",
        }
    }

    pub fn parse(s: &str) -> Result<Self, Error> {
        Self::ALL.into_iter().find(|k| k.as_str() == s).ok_or_else(|| Error::Invalid(format!("unknown rule '{s}'")))
    }

    /// The prompt of a rule with no text.
    pub fn default_prompt(self) -> &'static str {
        match self {
            RuleKind::Work => {
                "Work on {ref} in Kartaro. Read the task with get_task, then move it to doing. When the work is done, \
                 commit it and move the task to review with update_task and the code."
            }
            RuleKind::Changes => {
                "The review of {ref} in Kartaro asks for changes. Read the task and its latest comments with get_task, \
                 move it to doing and make the changes. Then commit and move the task to review with the code."
            }
            RuleKind::Review => {
                "Review the code of {ref} in Kartaro. Read the task with get_task and look at the commits of its latest \
                 code round. Do not change files. Then call review_task with the verdict approve or changes, and a \
                 comment that gives the file and the line of each problem."
            }
        }
    }
}

/// One rule. A missing field of the saved text has its default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub enabled: bool,
    /// The CLI, for example `claude`.
    pub agent: String,
    /// `true`: no window, with a log file. `false`: a terminal in Kartaro.
    pub headless: bool,
    /// Empty = `RuleKind::default_prompt`.
    pub prompt: String,
}

impl Default for Rule {
    fn default() -> Self {
        Self { enabled: false, agent: "claude".into(), headless: false, prompt: String::new() }
    }
}

/// How many runs a project has at the same time, and in which folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Concurrency {
    /// One run at a time in the repo folder.
    #[default]
    Sequential,
    /// At most `max_parallel` runs in the same repo folder.
    Parallel,
    /// At most `max_parallel` runs. Each card has its own git worktree and branch.
    Worktree,
}

/// The values that `Workflow::max_parallel`, `max_runs` and `review_rounds` can have.
pub const PARALLEL_RANGE: RangeInclusive<i64> = 1..=16;
pub const RUNS_RANGE: RangeInclusive<i64> = 1..=100;
pub const ROUNDS_RANGE: RangeInclusive<i64> = 0..=20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workflow {
    pub work: Rule,
    pub changes: Rule,
    pub review: Rule,
    pub concurrency: Concurrency,
    pub max_parallel: i64,
    /// The maximum runs of a card after the last move by the human.
    pub max_runs: i64,
    /// How many times the reviewer sends a card back by itself. 0 = it only comments.
    pub review_rounds: i64,
    /// The time the review rule was turned on. Cards that were in review before do not start.
    pub review_since: i64,
    /// The branch that a new worktree starts at. Empty = the current branch of the repository.
    pub base_branch: String,
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            work: Rule::default(),
            changes: Rule::default(),
            review: Rule::default(),
            concurrency: Concurrency::Sequential,
            max_parallel: 2,
            max_runs: 5,
            review_rounds: 0,
            review_since: 0,
            base_branch: String::new(),
        }
    }
}

impl Workflow {
    pub fn rule(&self, kind: RuleKind) -> &Rule {
        match kind {
            RuleKind::Work => &self.work,
            RuleKind::Changes => &self.changes,
            RuleKind::Review => &self.review,
        }
    }

    pub fn rule_mut(&mut self, kind: RuleKind) -> &mut Rule {
        match kind {
            RuleKind::Work => &mut self.work,
            RuleKind::Changes => &mut self.changes,
            RuleKind::Review => &mut self.review,
        }
    }

    /// `true` when a rule is on.
    pub fn enabled(&self) -> bool {
        RuleKind::ALL.into_iter().any(|k| self.rule(k).enabled)
    }

    /// The maximum runs at the same time.
    pub fn slots(&self) -> i64 {
        if self.concurrency == Concurrency::Sequential { 1 } else { self.max_parallel }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// The dispatcher starts it again: the human answered a question or selected "Try again".
    Queued,
    Starting,
    Running,
    /// The process ended and the card waits for the human. The run keeps its slot.
    Waiting,
    Done,
    Failed,
    Cancelled,
}

impl RunState {
    pub const ALL: [RunState; 7] = [
        RunState::Queued,
        RunState::Starting,
        RunState::Running,
        RunState::Waiting,
        RunState::Done,
        RunState::Failed,
        RunState::Cancelled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Queued => "queued",
            RunState::Starting => "starting",
            RunState::Running => "running",
            RunState::Waiting => "waiting",
            RunState::Done => "done",
            RunState::Failed => "failed",
            RunState::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| Error::Invalid(format!("unknown run state '{s}'")))
    }

    /// `true` while the run has work.
    pub fn active(self) -> bool {
        matches!(self, RunState::Queued | RunState::Starting | RunState::Running | RunState::Waiting)
    }
}

/// The result of an agent review.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approve,
    Changes,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Approve => "approve",
            Verdict::Changes => "changes",
        }
    }

    pub fn parse(s: &str) -> Result<Self, Error> {
        match s.trim() {
            "approve" => Ok(Verdict::Approve),
            "changes" => Ok(Verdict::Changes),
            _ => Err(Error::Invalid(format!("unknown verdict '{s}'; use approve or changes"))),
        }
    }
}

/// One start of an agent by the workflow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Run {
    pub id: i64,
    pub task_id: i64,
    /// The task reference, for example `api#3`.
    pub reference: String,
    pub project: String,
    pub rule: RuleKind,
    /// The ID of the status change that started the run. 0 = the card is new.
    pub entry: i64,
    pub agent: String,
    pub headless: bool,
    pub prompt: String,
    pub state: RunState,
    /// Why the run failed or was cancelled.
    pub reason: String,
    /// The folder of the agent, after the start.
    pub folder: Option<String>,
    /// The branch of the worktree.
    pub branch: Option<String>,
    pub verdict: Option<Verdict>,
    pub created_at: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

impl Run {
    pub fn mode(&self) -> RunMode {
        if self.headless { RunMode::Headless } else { RunMode::Kartaro }
    }
}

/// A card that a rule can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub task_id: i64,
    pub reference: String,
    pub project: String,
    pub rule: RuleKind,
    pub entry: i64,
    pub headless: bool,
    pub concurrency: Concurrency,
    /// The run to start again. `None` = a new run.
    pub resume: Option<i64>,
    /// Why the card does not start now.
    pub blocked: Option<String>,
}
