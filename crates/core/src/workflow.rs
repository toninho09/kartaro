//! The types of the workflow of a project (P-32): the rules that start agents when a card moves,
//! and the runs that they start. The business rules are in `Service`.
//! Doc: docs/business-rules/workflow/rules.md

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::Member;
use crate::Task;
use crate::config::RunMode;
use crate::merge::MergeKind;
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
    /// A member of the team of the project, in place of an agent (P-132). A saved choice of a member has the
    /// other fields empty. A run has the preset of the member and this ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<i64>,
}

impl AgentChoice {
    /// The CLI `agent` with no other choice.
    pub fn of(agent: impl Into<String>) -> Self {
        Self { agent: agent.into(), ..Default::default() }
    }

    /// The choice with clean texts. The agent can be empty.
    pub(crate) fn cleaned(self) -> Result<Self, Error> {
        if self.member.is_some() {
            return Ok(Self { member: self.member, ..Default::default() });
        }
        Ok(Self {
            agent: self.agent.trim().into(),
            model: check_word(&self.model, "a model name")?,
            effort: check_word(&self.effort, "an effort")?,
            profile: check_word(&self.profile, "an agent profile")?,
            member: None,
        })
    }

    /// The choice with clean texts, or an error.
    pub fn checked(self) -> Result<Self, Error> {
        let choice = self.cleaned()?;
        if choice.agent.is_empty() && choice.member.is_none() {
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
        self.matches_card(&task.tags, task.effective_priority())
    }

    /// The same for a card that does not exist yet.
    pub(crate) fn matches_card(&self, tags: &[String], priority: u8) -> bool {
        (self.tag.is_empty() || tags.contains(&self.tag)) && self.priority.is_none_or(|p| p == priority)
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

/// The state of one reviewer in the present review round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewerState {
    /// No work yet: no run, or a run in the queue.
    ToDo,
    Working,
    Approved,
    Changes,
    Failed,
}

impl ReviewerState {
    pub fn text(self) -> &'static str {
        match self {
            Self::ToDo => "to do",
            Self::Working => "working",
            Self::Approved => "approved",
            Self::Changes => "asked for changes",
            Self::Failed => "failed",
        }
    }
}

/// One required reviewer of a card in `review` (`Service::review_progress`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewerProgress {
    pub name: String,
    pub agent: String,
    /// The member of the team that reviews, when the reviewer is a member.
    pub member: Option<i64>,
    pub state: ReviewerState,
}

/// A reviewer of the step `review` (P-122).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reviewer {
    /// Stable. The first reviewer is 0. In `Workflow::extra_reviewers`, 0 = a new reviewer.
    pub id: i64,
    pub name: String,
    pub choice: AgentChoice,
    /// `None`: the default of the agent, as in `Rule`.
    pub mode: Option<RunMode>,
    /// Empty = the default prompt of `Config::prompt`.
    pub prompt: String,
    /// The time the reviewer was added. It does not review cards that were in review before.
    pub since: i64,
}

impl Reviewer {
    /// The name that the human and the agents see. The first reviewer can have no name.
    pub fn label(&self) -> &str {
        if self.name.is_empty() { "Reviewer" } else { &self.name }
    }
}

/// The order of the reviewers (P-122).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOrder {
    /// One after the other.
    #[default]
    Sequence,
    /// At the same time.
    Parallel,
}

/// The limit of the reviewers of a project, with the first one.
pub const MAX_REVIEWERS: usize = 8;

/// The reviewers that the human chose for one card (P-142). A card with no choice follows the project. A
/// choice with two empty lists has no reviewer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
// decisions (G-184)
pub struct CardReviewers {
    /// The `Reviewer::id` of the reviewers of the project. `None`: all of them, also the new ones.
    pub project: Option<Vec<i64>>,
    /// The IDs of the members of the team, in the order of the selection.
    pub members: Vec<i64>,
}

impl CardReviewers {
    /// `true` when the human chose that the card has no reviewer.
    pub fn is_nobody(&self) -> bool {
        self.members.is_empty() && self.project.as_ref().is_some_and(Vec::is_empty)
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

/// How much the agents do without the human (P-84). It is a preset of the workflow and is not saved:
/// `Workflow::autonomy` finds it from the values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Autonomy {
    /// No agent starts by itself.
    #[default]
    Off,
    /// The agents write and review. The human approves.
    Assisted,
    /// The approval of the reviewer merges the card and moves it to `done`.
    Automatic,
}

impl Autonomy {
    pub const ALL: [Autonomy; 3] = [Autonomy::Off, Autonomy::Assisted, Autonomy::Automatic];

    /// The value in the CLI.
    pub fn as_str(self) -> &'static str {
        match self {
            Autonomy::Off => "off",
            Autonomy::Assisted => "assisted",
            Autonomy::Automatic => "auto",
        }
    }

    pub fn parse(s: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|a| a.as_str() == s)
            .ok_or_else(|| Error::Invalid(format!("unknown autonomy '{s}'; use off, assisted or auto")))
    }
}

/// A preset and the installed CLIs, which give the reviewer.
#[derive(Clone, Debug, Default)]
pub struct AutonomySetup {
    pub mode: Autonomy,
    /// The CLI of the author.
    pub author: String,
    pub installed: Vec<String>,
}

/// The review rounds of a preset, when the project has none.
const PRESET_ROUNDS: i64 = 3;
/// 3 rounds use 4 runs of the author and 4 of each reviewer. These others are for the merges that
/// come back.
const PRESET_SPARE_RUNS: i64 = 4;

/// The values that `Workflow::max_parallel`, `max_runs` and `review_rounds` can have.
pub const PARALLEL_RANGE: RangeInclusive<i64> = 1..=16;
pub const RUNS_RANGE: RangeInclusive<i64> = 1..=100;
pub const ROUNDS_RANGE: RangeInclusive<i64> = 0..=20;
/// The values that `Workflow::escalation_rounds` can have (P-c142). The same maximum as `review_rounds`.
pub const ESCALATION_ROUNDS_RANGE: RangeInclusive<i64> = 1..=20;
/// The values that `Workflow::draft_review_rounds` can have, and its first value.
pub const DRAFT_ROUNDS_RANGE: RangeInclusive<i64> = 1..=20;
pub const DRAFT_ROUNDS: i64 = 2;
/// The values of the budgets (P-55) and of `Workflow::max_minutes` (P-57). 0 = no limit.
pub const COST_RANGE: RangeInclusive<i64> = 0..=1_000_000;
pub const TOKENS_RANGE: RangeInclusive<i64> = 0..=1_000_000_000;
pub const MINUTES_RANGE: RangeInclusive<i64> = 0..=1440;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workflow {
    pub work: Rule,
    pub changes: Rule,
    /// The first reviewer. `enabled` turns the full step on or off.
    pub review: Rule,
    /// The name of the first reviewer. It can be empty.
    pub review_name: String,
    /// The reviewers after the first one. Read all of them with `Workflow::reviewers`.
    pub extra_reviewers: Vec<Reviewer>,
    pub review_order: ReviewOrder,
    /// The largest reviewer ID that the project used: an ID does not come back.
    pub last_reviewer_id: i64,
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
    /// The first value of the merge dialogs and the method of an automatic merge (P-d20261231-2).
    pub merge_kind: MergeKind,
    /// Deletes the branch of a card or a plan after its merge. The merge dialogs can change it for one merge.
    pub delete_branch: bool,
    /// The agents for some cards. The first one that matches wins (P-41).
    pub routes: Vec<Route>,
    /// Does the work of an agent that is at its usage limit (P-95). An empty agent = wait for the reset.
    pub reserve: AgentChoice,
    /// The agent that does the `changes` of a card after `escalation_rounds` rounds with `changes` (P-c142).
    /// An empty agent = off.
    pub escalation: AgentChoice,
    pub escalation_rounds: i64,
    /// The `changes` rule continues the conversation of the agent that did the work (P-61).
    pub keep_conversation: bool,
    /// The first value of the option "same agent" of a new plan (P-72).
    pub plan_same_agent: bool,
    /// The approval of the reviewer agent merges the card and moves it to `done` (P-84).
    pub auto_approve: bool,
    /// An agent reviews the first draft of a new plan (P-d20261230-11).
    pub draft_review: bool,
    /// The one reviewer of the drafts: a reviewer of the project or a member.
    pub draft_reviewer: CardReviewers,
    pub draft_review_rounds: i64,
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            work: Rule::default(),
            changes: Rule::default(),
            review: Rule::default(),
            review_name: String::new(),
            extra_reviewers: Vec::new(),
            review_order: ReviewOrder::Sequence,
            last_reviewer_id: 0,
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
            draft_review: false,
            draft_reviewer: CardReviewers { project: Some(vec![0]), members: Vec::new() },
            draft_review_rounds: DRAFT_ROUNDS,
            base_branch: String::new(),
            merge_kind: MergeKind::Merge,
            delete_branch: true,
            routes: Vec::new(),
            reserve: AgentChoice::default(),
            escalation: AgentChoice::default(),
            escalation_rounds: 2,
            keep_conversation: true,
            plan_same_agent: false,
            auto_approve: false,
        }
    }
}

impl Workflow {
    /// The preset of `setup` (P-84). It changes only the autonomy: the agents, the prompts, the budgets
    /// and the base branch stay. `git` = the project can have worktrees.
    #[must_use]
    pub fn with_autonomy(mut self, setup: &AutonomySetup, git: bool) -> Self {
        let on = setup.mode != Autonomy::Off;
        for kind in RuleKind::ALL {
            self.rule_mut(kind).enabled = on;
        }
        self.auto_approve = setup.mode == Autonomy::Automatic;
        if !on {
            return self;
        }
        self.concurrency = if git { Concurrency::Worktree } else { Concurrency::Sequential };
        if self.review_rounds == 0 {
            self.review_rounds = PRESET_ROUNDS;
        }
        let runs_of_a_round = 1 + self.reviewers().len() as i64;
        self.max_runs = self.max_runs.max(4 * runs_of_a_round + PRESET_SPARE_RUNS);
        // A second CLI gives a second opinion. With one CLI, the default agent does the two stages.
        if self.review.choice.agent.is_empty()
            && self.review.choice.member.is_none()
            && let Some(other) = setup.installed.iter().find(|bin| **bin != setup.author)
        {
            self.review.choice = AgentChoice::of(other.clone());
        }
        self
    }

    /// All the reviewers in order. The first one comes from the rule `review`.
    pub fn reviewers(&self) -> Vec<Reviewer> {
        let first = Reviewer {
            id: 0,
            name: self.review_name.clone(),
            choice: self.review.choice.clone(),
            mode: self.review.mode,
            prompt: self.review.prompt.clone(),
            since: self.review_since,
        };
        std::iter::once(first).chain(self.extra_reviewers.iter().cloned()).collect()
    }

    /// The reviewers of a card with the choice `choice`, in order: the reviewers of the project, then the
    /// members (P-142). `team` has the active members of the project. A member of the card has the negative
    /// ID of the member, so it is not equal to the ID of a reviewer of the project.
    pub fn card_reviewers(&self, choice: Option<&CardReviewers>, team: &[Member]) -> Vec<Reviewer> {
        if let Some(choice) = choice {
            let mut list = self.chosen_reviewers(choice, team);
            if !list.is_empty() || choice.is_nobody() {
                list.truncate(MAX_REVIEWERS);
                return list;
            }
        }
        if self.review.enabled { self.reviewers() } else { Vec::new() }
    }

    /// The reviewers of `choice` that exist. A member does not review two times.
    pub(crate) fn chosen_reviewers(&self, choice: &CardReviewers, team: &[Member]) -> Vec<Reviewer> {
        let mut list = self.reviewers();
        if let Some(ids) = &choice.project {
            list.retain(|r| ids.contains(&r.id));
        }
        // The human chose the first reviewer, so the time when the step was turned on does not count.
        if let Some(first) = list.iter_mut().find(|r| r.id == 0) {
            first.since = 0;
        }
        for member in choice.members.iter().filter_map(|id| team.iter().find(|m| m.id == *id)) {
            if list.iter().all(|r| r.choice.member != Some(member.id)) {
                list.push(Reviewer {
                    id: -member.id,
                    name: member.name.clone(),
                    choice: AgentChoice { member: Some(member.id), ..Default::default() },
                    ..Default::default()
                });
            }
        }
        list
    }

    /// The names of the reviewers of `choice` that exist, in order. `None`: the card follows the project,
    /// also when no reviewer of the choice exists.
    pub fn choice_names(&self, choice: Option<&CardReviewers>, team: &[Member]) -> Option<Vec<String>> {
        let choice = choice?;
        let list = self.chosen_reviewers(choice, team);
        (!list.is_empty() || choice.is_nobody()).then(|| list.iter().map(|r| r.label().to_string()).collect())
    }

    /// `true` when the member is a reviewer of a review that is on.
    pub fn reviews(&self, member: i64) -> bool {
        self.review.enabled && self.reviewers().iter().any(|r| r.choice.member == Some(member))
    }

    /// The members that can review their own work: they review, and the rule `work` or a route gives them
    /// cards. Each member shows one time.
    pub fn self_reviewers(&self) -> Vec<i64> {
        let authors = std::iter::once(&self.work.choice).chain(self.routes.iter().map(|r| &r.choice));
        let mut found: Vec<i64> = authors.filter_map(|c| c.member).filter(|m| self.reviews(*m)).collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The preset that the values match. `None`: the human changed them ("Custom").
    pub fn autonomy(&self, agents_can_finish: bool) -> Option<Autonomy> {
        if !self.enabled() {
            return Some(Autonomy::Off);
        }
        let all = RuleKind::ALL.into_iter().all(|k| self.rule(k).enabled);
        if !all || self.review_rounds == 0 || agents_can_finish {
            return None;
        }
        Some(if self.auto_approve { Autonomy::Automatic } else { Autonomy::Assisted })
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

    /// `true` when the escalation agent is on and `changes` (the rounds with `changes` after the last move
    /// by the human) reached `escalation_rounds` (P-c142).
    pub fn escalates(&self, changes: i64) -> bool {
        !self.escalation.agent.is_empty() && changes >= self.escalation_rounds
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
    /// The `Reviewer::id` of a review run. 0 for the other rules.
    pub reviewer: i64,
    /// The review round of the stay `entry` (P-123). More than 0: the human sent the card to the reviewers.
    pub round: i64,
    /// The ID of the code round that the reviewer read last, 0 = none. A review run gets it with its
    /// verdict (P-c141).
    pub code_round: i64,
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
    /// The last start of the agent was in the sandbox. A later change of the option does not change it.
    pub sandbox: bool,
    /// The escalation agent did the run (P-c142).
    pub escalation: bool,
    /// The run used its one automatic retry (P-c158).
    #[serde(skip)]
    pub retried: bool,
}

/// The seconds from the end of a run to the close of its terminal (G-140). The agent can still
/// write its last message after it moves the card.
const TERMINAL_GRACE_S: i64 = 30;

impl Run {
    /// `true` when the board can close the terminal of the run (G-140): its work is done.
    pub fn terminal_finished(&self, now: i64) -> bool {
        self.state == RunState::Done && self.ended_at.is_some_and(|at| now - at >= TERMINAL_GRACE_S)
    }

    /// `true` when a queued run keeps its slot: the shared folder can have its unfinished changes (P-99).
    /// `status` is the status of its card. `used_slots` has the same rule in SQL.
    pub(crate) fn holds_folder(&self, status: crate::Status) -> bool {
        self.branch.is_none() && (self.resume_at.is_some() || (self.folder.is_some() && status == crate::Status::Doing))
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
    /// The `Reviewer::id` of a review. 0 for the other rules.
    pub reviewer: i64,
    /// The agent, without the defaults of `Config` for a new run.
    pub choice: AgentChoice,
    /// The mode of the rule, or of the run to start again. `None`: the default of the agent.
    pub mode: Option<RunMode>,
    pub concurrency: Concurrency,
    /// The run to start again. `None` = a new run.
    pub resume: Option<i64>,
    /// The conversation that a new run continues: of the author (P-61) or of the plan (P-72).
    pub from: Option<AgentSession>,
    /// `choice` is the reserve agent (P-95): the usage limit of the agent that it replaces.
    pub replaces: Option<String>,
    /// The run is of the escalation agent (P-c142).
    pub escalation: bool,
    /// Why the card does not start now.
    pub blocked: Option<String>,
    /// The card has an obstacle of its own (P-70): it keeps its place in the start order. A limit
    /// that the project shares, as a full slot, does not set it. Only `candidates` sets this field.
    pub held: bool,
    /// The card is at its own limit of runs or budget, so only a move by the human starts it again.
    pub at_limit: bool,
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
    fn a_preset_keeps_the_choices_of_the_user() {
        let setup = |mode, bins: &[&str]| AutonomySetup {
            mode,
            author: "claude".into(),
            installed: bins.iter().map(ToString::to_string).collect(),
        };
        let bins = ["claude", "codex"];
        let wf = Workflow::default().with_autonomy(&setup(Autonomy::Automatic, &bins), true);
        assert!(wf.work.enabled && wf.review.enabled && wf.changes.enabled && wf.auto_approve);
        assert_eq!((wf.concurrency, wf.review_rounds, wf.max_runs), (Concurrency::Worktree, 3, 12));
        assert_eq!((wf.work.choice.agent.as_str(), wf.review.choice.agent.as_str()), ("", "codex"));
        // One CLI does the two stages.
        let one = Workflow::default().with_autonomy(&setup(Autonomy::Assisted, &bins[..1]), false);
        assert_eq!((one.review.choice.agent.as_str(), one.concurrency), ("", Concurrency::Sequential));
        let mut own = Workflow { max_parallel: 4, max_runs: 30, review_rounds: 1, day_tokens: 9, ..Default::default() };
        own.review.choice = AgentChoice::of("claude");
        own.work.prompt = "Mine".into();
        let own = own.with_autonomy(&setup(Autonomy::Assisted, &bins), true);
        assert_eq!((own.review.choice.agent.as_str(), own.max_parallel, own.day_tokens), ("claude", 4, 9));
        assert_eq!((own.work.prompt.as_str(), own.max_runs, own.review_rounds), ("Mine", 30, 1));
        let off = own.with_autonomy(&setup(Autonomy::Off, &bins), true);
        assert_eq!((off.enabled(), off.max_runs, off.concurrency), (false, 30, Concurrency::Worktree));
    }

    #[test]
    fn an_old_json_has_one_reviewer() {
        let wf: Workflow =
            serde_json::from_str(r#"{"review":{"enabled":true,"agent":"codex","prompt":"Read"},"review_since":7}"#)
                .unwrap();
        assert_eq!((wf.review_order, wf.last_reviewer_id, wf.review_name.as_str()), (ReviewOrder::Sequence, 0, ""));
        let first =
            Reviewer { choice: AgentChoice::of("codex"), prompt: "Read".into(), since: 7, ..Default::default() };
        assert_eq!(wf.reviewers(), [first]);
    }

    #[test]
    fn the_reviewers_stay_in_the_json() {
        let extra = Reviewer {
            id: 2,
            name: "Security".into(),
            choice: AgentChoice::of("claude"),
            mode: Some(RunMode::Headless),
            prompt: "Check".into(),
            since: 9,
        };
        let wf = Workflow {
            review_name: "Code".into(),
            extra_reviewers: vec![extra.clone()],
            review_order: ReviewOrder::Parallel,
            last_reviewer_id: 2,
            ..Default::default()
        };
        let back: Workflow = serde_json::from_str(&serde_json::to_string(&wf).unwrap()).unwrap();
        assert_eq!(back, wf);
        assert_eq!(back.reviewers()[0].name, "Code");
        assert_eq!(back.reviewers()[1], extra);
    }

    #[test]
    fn a_preset_gives_runs_to_each_reviewer() {
        let setup = AutonomySetup { mode: Autonomy::Assisted, ..Default::default() };
        for (extra, runs) in [(0, 12), (2, 20)] {
            let wf = Workflow { extra_reviewers: vec![Reviewer::default(); extra], ..Default::default() };
            assert_eq!(wf.with_autonomy(&setup, true).max_runs, runs);
        }
    }

    #[test]
    fn the_values_give_the_preset() {
        for mode in Autonomy::ALL {
            let setup = AutonomySetup { mode, ..Default::default() };
            let mut wf = Workflow::default().with_autonomy(&setup, true);
            assert_eq!(wf.autonomy(false), Some(mode));
            assert_eq!(Autonomy::parse(mode.as_str()).unwrap(), mode);
            if mode != Autonomy::Off {
                assert_eq!(wf.autonomy(true), None);
                wf.changes.enabled = false;
                assert_eq!(wf.autonomy(false), None);
            }
        }
        assert!(Autonomy::parse("x").is_err());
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
            reviewer: 0,
            round: 0,
            code_round: 0,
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
            escalation: false,
            sandbox: false,
            retried: false,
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
