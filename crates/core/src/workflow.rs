//! The types of the workflow of a project (P-32): the rules that start agents when a card moves,
//! and the runs that they start. The business rules are in `Service`.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::Task;
use crate::config::RunMode;
use crate::prompts::PromptKind;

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

    /// The default prompt of the rule.
    pub fn prompt_kind(self) -> PromptKind {
        match self {
            RuleKind::Work => PromptKind::Work,
            RuleKind::Changes => PromptKind::Changes,
            RuleKind::Review => PromptKind::Review,
        }
    }
}

/// An agent CLI and its model (P-41).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentChoice {
    /// The CLI, for example `claude`.
    pub agent: String,
    /// The value for `--model`. Empty = the CLI decides.
    pub model: String,
}

impl AgentChoice {
    /// The choice with clean texts, or an error.
    pub fn checked(self) -> Result<Self, Error> {
        let choice = Self { agent: self.agent.trim().into(), model: check_model(&self.model)? };
        if choice.agent.is_empty() {
            return Err(Error::Invalid("select an agent".into()));
        }
        Ok(choice)
    }

    /// For example `claude (haiku)`.
    pub fn text(&self) -> String {
        if self.model.is_empty() { self.agent.clone() } else { format!("{} ({})", self.agent, self.model) }
    }
}

/// The model goes into a shell command, so it is one plain word.
pub(crate) fn check_model(model: &str) -> Result<String, Error> {
    let model = model.trim();
    let plain = model.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@+[]".contains(c));
    if !plain || model.starts_with('-') || model.len() > 100 {
        return Err(Error::Invalid(format!("'{model}' is not a model name")));
    }
    Ok(model.to_string())
}

/// Selects the agent of the cards with a tag, a priority, or both (P-41).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Route {
    /// Empty = all the tags.
    pub tag: String,
    /// `None` = all the priorities.
    pub priority: Option<u8>,
    pub choice: AgentChoice,
}

impl Route {
    pub fn matches(&self, task: &Task) -> bool {
        (self.tag.is_empty() || task.tags.contains(&self.tag))
            && self.priority.is_none_or(|p| p == task.effective_priority())
    }
}

/// The limit of `Workflow::routes`.
pub const MAX_ROUTES: usize = 20;

/// One rule. A missing field of the saved text has its default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub enabled: bool,
    /// The CLI, for example `claude`.
    pub agent: String,
    /// The value for `--model`. Empty = the CLI decides.
    pub model: String,
    /// `true`: no window, with a log file. `false`: a terminal in Kartaro.
    pub headless: bool,
    /// Empty = the default prompt of `Config::prompt`.
    pub prompt: String,
}

impl Default for Rule {
    fn default() -> Self {
        Self { enabled: false, agent: "claude".into(), model: String::new(), headless: false, prompt: String::new() }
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
    /// The agents for some cards. The first one that matches wins (P-41).
    pub routes: Vec<Route>,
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
            routes: Vec::new(),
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

    /// The agent for a card: its own agent, then the first route, then the agent of the rule. The
    /// reviewer is always the agent of the rule (P-41).
    pub fn agent_for(&self, task: &Task, kind: RuleKind) -> AgentChoice {
        let rule = self.rule(kind);
        let own = AgentChoice { agent: rule.agent.clone(), model: rule.model.clone() };
        if kind == RuleKind::Review {
            return own;
        }
        let route = || self.routes.iter().find(|r| r.matches(task)).map(|r| r.choice.clone());
        task.agent.clone().or_else(route).unwrap_or(own)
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
    /// The value for `--model`. Empty = the CLI decides.
    pub model: String,
    pub headless: bool,
    /// Empty = the default prompt when the agent starts.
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
    /// The process ended and the agent can continue its conversation (P-39).
    pub can_continue: bool,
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
