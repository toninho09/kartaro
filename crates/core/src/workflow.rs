//! The types of the workflow of a project (P-32): the rules that start agents when a card moves,
//! and the runs that they start. The business rules are in `Service`.

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::Task;
use crate::config::RunMode;
use crate::prompts::PromptKind;
use crate::session::AgentSession;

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

/// An agent CLI, and how it works (P-41, P-44).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentChoice {
    /// The CLI, for example `claude`.
    pub agent: String,
    /// The value for `--model`. Empty = the default of `Config`, then the CLI decides.
    pub model: String,
    /// The reasoning effort, for example `high`. Empty = the same as for the model.
    pub effort: String,
    /// An agent that the user made in the CLI, for example the agent `review` of OpenCode.
    pub profile: String,
}

impl AgentChoice {
    /// The CLI `agent` with no other choice.
    pub fn of(agent: impl Into<String>) -> Self {
        Self { agent: agent.into(), ..Default::default() }
    }

    /// The choice with clean texts. The agent can be empty.
    pub(crate) fn cleaned(self) -> Result<Self, Error> {
        Ok(Self {
            agent: self.agent.trim().into(),
            model: check_word(&self.model, "a model name")?,
            effort: check_word(&self.effort, "an effort")?,
            profile: check_word(&self.profile, "an agent profile")?,
        })
    }

    /// The choice with clean texts, or an error.
    pub fn checked(self) -> Result<Self, Error> {
        let choice = self.cleaned()?;
        if choice.agent.is_empty() {
            return Err(Error::Invalid("select an agent".into()));
        }
        Ok(choice)
    }

    /// The name of the usage limit of this choice (P-60). Claude Code and Codex have one limit for the
    /// account. The other CLIs can have a limit for each model or provider.
    pub(crate) fn limit_key(&self) -> String {
        match self.agent.as_str() {
            "claude" | "codex" => self.agent.clone(),
            _ => format!("{} {}", self.agent, self.model).trim_end().into(),
        }
    }

    /// The profile, the model and the effort, without the empty ones. For example `review, haiku, high`.
    pub fn options(&self) -> String {
        let parts = [&self.profile, &self.model, &self.effort];
        parts.into_iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(", ")
    }

    /// For example `claude (haiku, high)`.
    pub fn text(&self) -> String {
        let options = self.options();
        if options.is_empty() { self.agent.clone() } else { format!("{} ({options})", self.agent) }
    }
}

/// The value goes into a shell command, so it is one plain word.
fn check_word(value: &str, what: &str) -> Result<String, Error> {
    let value = value.trim();
    let plain = value.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@+[]".contains(c));
    if !plain || value.starts_with('-') || value.len() > 100 {
        return Err(Error::Invalid(format!("'{value}' is not {what}")));
    }
    Ok(value.to_string())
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, from = "RuleText")]
pub struct Rule {
    pub enabled: bool,
    /// An empty agent is the default agent of `Config` (P-44).
    #[serde(flatten)]
    pub choice: AgentChoice,
    /// `None`: the default of the agent, a terminal or a conversation (P-80).
    pub mode: Option<RunMode>,
    /// Empty = the default prompt of `Config::prompt`.
    pub prompt: String,
}

/// The saved text of a `Rule`. An old rule has `headless` and no `mode`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct RuleText {
    enabled: bool,
    #[serde(flatten)]
    choice: AgentChoice,
    headless: bool,
    mode: Option<RunMode>,
    prompt: String,
}

impl From<RuleText> for Rule {
    fn from(r: RuleText) -> Self {
        let mode = r.mode.or(r.headless.then_some(RunMode::Headless));
        Self { enabled: r.enabled, choice: r.choice, mode, prompt: r.prompt }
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
/// The values of the budgets (P-55) and of `Workflow::max_minutes` (P-57). 0 = no limit.
pub const COST_RANGE: RangeInclusive<i64> = 0..=1_000_000;
pub const TOKENS_RANGE: RangeInclusive<i64> = 0..=1_000_000_000;
pub const MINUTES_RANGE: RangeInclusive<i64> = 0..=1440;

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
    /// The budget of a card after the last move by the human, in cents and in tokens without the
    /// cache (P-55). 0 = no limit.
    pub card_cost_cents: i64,
    pub card_tokens: i64,
    /// The budget of the project for one day.
    pub day_cost_cents: i64,
    pub day_tokens: i64,
    /// The time that a headless agent can work (P-57, P-62). 0 = no limit.
    pub max_minutes: i64,
    /// The time the review rule was turned on. Cards that were in review before do not start.
    pub review_since: i64,
    /// The branch that a new worktree starts at. Empty = the current branch of the repository.
    pub base_branch: String,
    /// The agents for some cards. The first one that matches wins (P-41).
    pub routes: Vec<Route>,
    /// The `changes` rule continues the conversation of the agent that did the work (P-61).
    pub keep_conversation: bool,
    /// The first value of the option "same agent" of a new plan (P-72).
    pub plan_same_agent: bool,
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
            card_cost_cents: 0,
            card_tokens: 0,
            day_cost_cents: 0,
            day_tokens: 0,
            max_minutes: 120,
            review_since: 0,
            base_branch: String::new(),
            routes: Vec::new(),
            keep_conversation: true,
            plan_same_agent: false,
        }
    }
}

impl Workflow {
    /// The recommended setup (P-75): worktrees, an author and a reviewer. `author` is the CLI of the
    /// author. A reviewer with no agent gets another CLI of `installed`, when there is one. The other
    /// values stay.
    #[must_use]
    pub fn recommended(mut self, author: &str, installed: &[String]) -> Self {
        self.concurrency = Concurrency::Worktree;
        self.work.enabled = true;
        self.review.enabled = true;
        if self.review.choice.agent.is_empty()
            && let Some(other) = installed.iter().find(|bin| *bin != author)
        {
            self.review.choice = AgentChoice::of(other.clone());
        }
        self
    }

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

    /// The rule that gives the agent of `kind`. With `keep_conversation`, the agent of `work` also
    /// does the changes (P-63).
    pub fn agent_rule(&self, kind: RuleKind) -> RuleKind {
        if kind == RuleKind::Changes && self.keep_conversation { RuleKind::Work } else { kind }
    }

    /// The agent for a card: its own agent, then the first route, then the agent of `agent_rule`. The
    /// reviewer is always the agent of the rule (P-41).
    pub fn agent_for(&self, task: &Task, kind: RuleKind) -> AgentChoice {
        let own = self.rule(self.agent_rule(kind)).choice.clone();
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
    /// The dispatcher starts it again: the human answered a question, selected "Try again", or sent
    /// the card to an agent again (P-71).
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
    /// The agent with the defaults of the start. A later change of the defaults does not change it.
    #[serde(flatten)]
    pub choice: AgentChoice,
    pub mode: RunMode,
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
    /// When a queued run starts again after the usage limit of its CLI (P-56).
    pub resume_at: Option<i64>,
    /// The process ended and the agent can continue its conversation (P-39).
    pub can_continue: bool,
}

/// The seconds from the end of a run to the close of its terminal (G-140). The agent can still
/// write its last message after it moves the card.
const TERMINAL_GRACE_S: i64 = 30;

impl Run {
    /// `true` when the board can close the terminal of the run (G-140): its work is done.
    pub fn terminal_finished(&self, now: i64) -> bool {
        self.state == RunState::Done && self.ended_at.is_some_and(|at| now - at >= TERMINAL_GRACE_S)
    }

    /// `true` when a waiting run keeps its slot: the shared folder can have unfinished changes.
    pub(crate) fn holds_folder(&self) -> bool {
        self.resume_at.is_some() && self.branch.is_none()
    }

    /// `true` when the process of the run has no terminal: Kartaro starts it itself.
    pub fn in_background(&self) -> bool {
        matches!(self.mode, RunMode::Headless | RunMode::Acp)
    }

    pub fn headless(&self) -> bool {
        self.mode == RunMode::Headless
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
    /// The agent, without the defaults of `Config` for a new run.
    pub choice: AgentChoice,
    /// The mode of the rule, or of the run to start again. `None`: the default of the agent.
    pub mode: Option<RunMode>,
    pub concurrency: Concurrency,
    /// The run to start again. `None` = a new run.
    pub resume: Option<i64>,
    /// The conversation that a new run continues: of the author (P-61) or of the plan (P-72).
    pub from: Option<AgentSession>,
    /// Why the card does not start now.
    pub blocked: Option<String>,
    /// The card has an obstacle of its own (P-70): it keeps its place in the start order. A limit
    /// that the project shares, as a full slot, does not set it. Only `candidates` sets this field.
    pub held: bool,
}

impl Candidate {
    /// The conversation whose process must end before the card starts. Nothing else blocks the card.
    pub fn open_conversation(&self) -> Option<&AgentSession> {
        self.from.as_ref().filter(|s| s.running && self.blocked.as_deref() == Some(&open_text(&s.agent)))
    }
}

pub(crate) fn open_text(agent: &str) -> String {
    format!("waits for the terminal of {agent} to close")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recommended_setup_keeps_the_choices_of_the_user() {
        let bins = ["claude".to_string(), "codex".to_string()];
        let wf = Workflow::default().recommended("claude", &bins);
        assert!(wf.work.enabled && wf.review.enabled && !wf.changes.enabled);
        assert_eq!((wf.concurrency, wf.work.choice.agent.as_str()), (Concurrency::Worktree, ""));
        assert_eq!(wf.review.choice.agent, "codex");
        // One CLI does the two stages.
        assert_eq!(Workflow::default().recommended("claude", &bins[..1]).review.choice.agent, "");
        let mut own = Workflow { max_parallel: 4, ..Default::default() };
        own.review.choice = AgentChoice::of("claude");
        let own = own.recommended("claude", &bins);
        assert_eq!((own.review.choice.agent.as_str(), own.max_parallel), ("claude", 4));
    }

    #[test]
    fn only_the_terminal_of_a_done_run_closes() {
        let run = |state, ended_at| Run {
            id: 1,
            task_id: 1,
            reference: "api#1".into(),
            project: "api".into(),
            rule: RuleKind::Work,
            entry: 0,
            choice: AgentChoice::default(),
            mode: RunMode::Kartaro,
            prompt: String::new(),
            state,
            reason: String::new(),
            folder: None,
            branch: None,
            verdict: None,
            created_at: 0,
            started_at: 0,
            ended_at,
            resume_at: None,
            can_continue: false,
        };
        let done = run(RunState::Done, Some(100));
        assert!(!done.terminal_finished(100 + TERMINAL_GRACE_S - 1));
        assert!(done.terminal_finished(100 + TERMINAL_GRACE_S));
        for state in [RunState::Failed, RunState::Cancelled] {
            assert!(!run(state, Some(100)).terminal_finished(1000));
        }
        assert!(!run(RunState::Running, None).terminal_finished(1000));
    }
}
