//! Domain types. These types do not know about SQL, MCP or GPUI.
//! Doc: docs/data-model/general.md

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

use crate::Error;
use crate::schedule::Date;
use crate::usage::Spent;
use crate::workflow::{AgentChoice, CardReviewers};

mod activity;
mod code;
mod question;
mod time;

pub use activity::{ActivityItem, Event, TaskChange, WorkLogEntry};
pub use code::{
    ChangesSince, CodeChange, CodeCommit, CodeFile, CodeImage, CodePatches, CodeRound, CodeSnapshot, CodeSpec,
    LineNote, LineRef, MAX_CHANGES_BYTES, MAX_CODE_IMAGE_BYTES, MAX_CODE_ROUND_IMAGE_BYTES, MAX_NOTE_LINES, MAX_NOTES,
    ReviewPoint, RoundCheck, Severity, Side,
};
pub use question::{
    Answer, MAX_HEADER_CHARS, MAX_OPTIONS, MAX_QUESTIONS, Question, QuestionOption, answer_of, answer_text,
    check_answers, check_questions, open_question, question_of,
};
pub use time::{age, civil_time, now, parse_date};

/// The fixed columns of a board, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// decisions (P-03)
pub enum Status {
    Backlog,
    Todo,
    Doing,
    AwaitingHuman,
    Review,
    Done,
    /// `closed` is the old name (P-31). The alias lets an old `config.toml` load.
    #[serde(alias = "closed")]
    Archived,
}

impl Status {
    /// `true` for `done` and `archived`: the card waits for no work.
    pub fn finished(self) -> bool {
        matches!(self, Status::Done | Status::Archived)
    }

    pub const ALL: [Status; 7] = [
        Status::Backlog,
        Status::Todo,
        Status::Doing,
        Status::AwaitingHuman,
        Status::Review,
        Status::Done,
        Status::Archived,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Backlog => "backlog",
            Status::Todo => "todo",
            Status::Doing => "doing",
            Status::AwaitingHuman => "awaiting_human",
            Status::Review => "review",
            Status::Done => "done",
            Status::Archived => "archived",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Backlog => "Backlog",
            Status::Todo => "Todo",
            Status::Doing => "Doing",
            Status::AwaitingHuman => "Awaiting human",
            Status::Review => "Review",
            Status::Done => "Done",
            Status::Archived => "Archived",
        }
    }

    pub fn parse(s: &str) -> Result<Status, Error> {
        Status::ALL.into_iter().find(|st| st.as_str() == s).ok_or_else(|| {
            Error::Invalid(format!(
                "unknown status '{s}'; use one of: backlog, todo, doing, awaiting_human, review, done, archived"
            ))
        })
    }

    /// `true` for the statuses that count as finished.
    pub fn is_finished(self) -> bool {
        matches!(self, Status::Done | Status::Archived)
    }

    pub fn index(self) -> usize {
        Status::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A task without a priority counts as P2.
pub const DEFAULT_PRIORITY: u8 = 2;

pub fn parse_priority(s: &str) -> Result<u8, Error> {
    let digits = s.strip_prefix(['P', 'p']).unwrap_or(s);
    match digits.parse::<u8>() {
        Ok(p) if p <= 3 => Ok(p),
        _ => Err(Error::Invalid(format!("unknown priority '{s}'; use P0, P1, P2 or P3"))),
    }
}

/// The name of the human in the owner, author and actor columns.
pub const HUMAN: &str = "human";

/// The maximum size of an agent name, in bytes.
pub const MAX_AGENT_NAME_BYTES: usize = 64;

/// Who does an action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    Human,
    Agent(String),
}

impl Actor {
    pub fn name(&self) -> &str {
        match self {
            Actor::Human => HUMAN,
            Actor::Agent(name) => name,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Actor::Human => HUMAN,
            Actor::Agent(_) => "agent",
        }
    }

    /// Returns the agent with `name`, without the spaces at the ends. The name has 1 to
    /// `MAX_AGENT_NAME_BYTES` bytes of letters, digits, `.`, `_` or `-`. The case stays.
    /// `human` is not a valid name: it is the name of the human.
    // decisions (M-15)
    pub fn agent(name: &str) -> Result<Actor, Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("agent name cannot be empty".into()));
        }
        if name.len() > MAX_AGENT_NAME_BYTES {
            return Err(Error::Invalid(format!("agent name is too long (max {MAX_AGENT_NAME_BYTES} bytes)")));
        }
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-') {
            return Err(Error::Invalid(format!(
                "agent name '{name}' has invalid characters; use letters, digits, '.', '_' and '-'"
            )));
        }
        if name.eq_ignore_ascii_case(HUMAN) {
            return Err(Error::Invalid(format!("agent name '{name}' is reserved")));
        }
        Ok(Actor::Agent(name.to_string()))
    }

    /// Returns an error when the name of this agent is not valid (`Actor::agent`).
    pub fn check(&self) -> Result<(), Error> {
        match self {
            Actor::Human => Ok(()),
            Actor::Agent(name) => Actor::agent(name).map(|_| ()),
        }
    }
}

/// One check command of a project and its time limit (P-c160).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckItem {
    pub command: String,
    /// The time limit, in seconds.
    pub timeout_s: i64,
}

/// The ordered check commands of a project.
pub type CheckList = Vec<CheckItem>;

/// The order of the check commands of a project (P-c165).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckMode {
    /// One command at a time, in the order of the list.
    #[default]
    Sequential,
    /// All commands start together.
    Parallel,
}

impl CheckMode {
    pub const ALL: [CheckMode; 2] = [CheckMode::Sequential, CheckMode::Parallel];

    /// The value in the CLI and the database.
    pub fn as_str(self) -> &'static str {
        match self {
            CheckMode::Sequential => "sequential",
            CheckMode::Parallel => "parallel",
        }
    }

    pub fn parse(s: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|m| m.as_str() == s)
            .ok_or_else(|| Error::Invalid(format!("unknown check mode '{s}'; use sequential or parallel")))
    }
}

/// The option of a project for a failed check command (P-c166).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CheckOnFailure {
    /// The run stops at the first command that does not pass.
    #[default]
    Stop,
    /// Each command runs to its end.
    RunAll,
}

impl CheckOnFailure {
    pub const ALL: [CheckOnFailure; 2] = [CheckOnFailure::Stop, CheckOnFailure::RunAll];

    /// The value in the CLI and the database.
    pub fn as_str(self) -> &'static str {
        match self {
            CheckOnFailure::Stop => "stop",
            CheckOnFailure::RunAll => "run-all",
        }
    }

    pub fn parse(s: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|o| o.as_str() == s)
            .ok_or_else(|| Error::Invalid(format!("unknown check on-failure option '{s}'; use stop or run-all")))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Project {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub agents_can_finish: bool,
    pub repos: Vec<String>,
    /// Number of tasks that are not finished.
    pub open_tasks: i64,
    /// `true` when the project is archived: hidden from the sidebar and the lists.
    pub archived: bool,
    /// `true` when the agents cannot claim new tasks of the project.
    pub paused: bool,
    /// Maximum cards in `doing` of the project. 0 = no limit.
    pub wip_limit: i64,
    /// The icon of the project from `PROJECT_ICONS`. Empty = the first letter (G-59).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// The color of the project from `PROJECT_COLORS`. Empty = the color from the key (G-62).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// The ordered check commands that an agent move to review must pass (P-c160).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: CheckList,
    /// The mode of the check list (P-c165).
    pub check_mode: CheckMode,
    /// The option for a failed check command (P-c166).
    pub check_on_failure: CheckOnFailure,
    /// The command that prepares each new worktree (P-64). Empty = no setup.
    pub setup_command: String,
    /// The time limit of the setup command, in seconds.
    pub setup_timeout_s: i64,
    /// The instructions of the project that the prompts of the agents get (P-69). Empty = none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    /// The sandbox of the agents of the project (A-38).
    #[serde(skip_serializing_if = "SandboxSettings::is_default")]
    pub sandbox: SandboxSettings,
}

/// The sandbox choice of a project. A path is absolute or starts with `~`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxSettings {
    pub on: bool,
    /// Extra folders that the agents can write.
    pub writable: Vec<String>,
    /// Extra paths that the agents cannot read.
    pub hidden: Vec<String>,
    /// The default secrets that the agents can read, as `~/` and an entry of `sandbox::SECRETS`.
    pub allowed: Vec<String>,
    /// The programs that the agents cannot run: a path, or a name that is searched in `PATH`.
    pub blocked: Vec<String>,
}

impl SandboxSettings {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What a human changes in `SandboxSettings`.
#[derive(Clone, Debug, Default)]
pub struct SandboxChange {
    pub on: Option<bool>,
    /// Folders to add to the writable list, and to remove from it.
    pub write: Vec<String>,
    pub no_write: Vec<String>,
    /// Paths to hide, and to show. To show a default secret makes an exception for it.
    pub hide: Vec<String>,
    pub unhide: Vec<String>,
    /// Programs to block, and to permit again.
    pub block: Vec<String>,
    pub unblock: Vec<String>,
}

/// The icons that a project can use (G-59). The names match the icon assets of the GUI.
pub const PROJECT_ICONS: [&str; 12] = [
    "folder",
    "kanban",
    "rocket",
    "bug",
    "globe",
    "star",
    "book-open",
    "bot",
    "building-2",
    "palette",
    "database",
    "shield",
];

/// The colors that a project can use (G-62), as `#rrggbb`.
pub const PROJECT_COLORS: [&str; 8] =
    ["#5e6ad2", "#4cb782", "#f2994a", "#eb5757", "#26b5ce", "#bb87fc", "#f2c94c", "#95a2b3"];

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    #[serde(skip)]
    pub id: i64,
    /// Visible ID, for example `api#12`.
    #[serde(rename = "id")]
    pub reference: String,
    pub project: String,
    #[serde(skip)]
    pub project_id: i64,
    #[serde(skip)]
    pub number: i64,
    pub title: String,
    pub description: String,
    pub status: Status,
    #[serde(skip)]
    pub position: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    pub human: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    pub created_by: String,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_on: Vec<String>,
    /// The plan that made the card. Only the GUI shows it (G-179).
    #[serde(skip)]
    pub plan: Option<i64>,
    /// The plans that hold the plan of the task: they are not finished (P-85).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_on_plans: Vec<i64>,
    /// The checklist steps of the task.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The parent task of a subtask, for example `api#3` (P-30). `None` for a task with no parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The subtasks: the finished count and the total (P-30). (0, 0) for a task with no subtasks.
    #[serde(skip)]
    pub children: (i64, i64),
    /// Why a pending change to the plan holds the card.
    #[serde(skip)]
    pub plan_change_hold: Option<String>,
    /// `true` when a dependency, subtask or pending plan change holds the card.
    pub waiting: bool,
    pub comments: i64,
    pub created_at: i64,
    pub updated_at: i64,
    /// The time the task entered its current status.
    pub status_at: i64,
    /// The time of the last signal from the owner agent. NULL when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease_at: Option<i64>,
    /// The added and removed lines of the latest code round (M-21). `None` without a round.
    #[serde(skip)]
    pub code_stat: Option<(u32, u32)>,
    /// `true` when the latest code round has a passed check (P-29).
    #[serde(skip)]
    pub checked: bool,
    /// The check of the latest code round, when it did not pass (P-d20261229-2).
    #[serde(skip)]
    pub check: Option<RoundCheck>,
    /// The start of the last work log line. Only for a task in `doing` (G-109).
    #[serde(skip)]
    pub last_log: Option<String>,
    /// The agent that the human selected for the card (P-41). `None`: the workflow decides.
    #[serde(skip)]
    pub agent: Option<AgentChoice>,
    /// The reviewers that the human chose for the card (P-142). `None`: the card follows the project.
    #[serde(skip)]
    pub reviewers: Option<CardReviewers>,
    /// The card is the final review card of its plan (P-154).
    #[serde(skip)]
    pub plan_review: bool,
}

/// `true` when the lease that started at `lease_at` is expired at `now` (rule 12).
pub fn lease_expired(lease_at: i64, now: i64) -> bool {
    now - lease_at > crate::LEASE_SECS
}

impl Task {
    /// The open plans that the plan of the task waits for: `plan #14, plan #15`. Empty: none.
    pub fn plans_text(&self) -> String {
        self.waits_on_plans.iter().map(|id| format!("plan #{id}")).collect::<Vec<_>>().join(", ")
    }

    pub fn effective_priority(&self) -> u8 {
        self.priority.unwrap_or(DEFAULT_PRIORITY)
    }
}

/// One step of the checklist of a task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
// decisions (A-15)
pub struct Step {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentKind {
    Note,
    Question,
    Answer,
}

impl CommentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CommentKind::Note => "note",
            CommentKind::Question => "question",
            CommentKind::Answer => "answer",
        }
    }

    pub fn parse(s: &str) -> CommentKind {
        match s {
            "question" => CommentKind::Question,
            "answer" => CommentKind::Answer,
            _ => CommentKind::Note,
        }
    }
}

/// How `Service::wait_for_decision` ends.
#[derive(Debug, Clone, PartialEq)]
pub enum WaitEnd {
    /// The question and its answer.
    Answer(Box<Comment>, Box<Comment>),
    /// The task has no question comment (M-19).
    NoQuestion,
    /// The task left `awaiting_human` without an answer.
    Left,
    /// The time limit came first. The task still waits.
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Comment {
    #[serde(skip)]
    pub id: i64,
    pub author: String,
    pub author_kind: String,
    pub kind: CommentKind,
    pub body: String,
    /// The questions of a `question` comment.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    /// The answers of an `answer` comment, one for each question, in the same order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answer>,
    pub created_at: i64,
    /// The time the comment was edited. `None` when the comment is not edited.
    pub edited_at: Option<i64>,
    /// The code line of a line note (M-21). `None` for a comment on the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<LineRef>,
    /// Who marked the line note as resolved, and when (P-58). `None`: the note is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<(String, i64)>,
    /// The severity of a point of a review (P-c139). `None` for older and human notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

impl Comment {
    /// `true` for a line note that nobody resolved (P-58).
    pub fn open_note(&self) -> bool {
        self.note.is_some() && self.resolved.is_none()
    }
}

/// A comment of the author of a finished dependency, cut at 1 KiB (P-c144).
pub struct DependencyComment {
    pub body: String,
    /// `true` when Kartaro cut `body`.
    pub cut: bool,
}

/// The result of a finished direct dependency (P-c144, P-c155).
pub struct DependencyResult {
    pub reference: String,
    pub title: String,
    /// The summary of the work: the last comment of the author at or before its first code round.
    /// A card without code gives its last comment.
    pub work_summary: Option<DependencyComment>,
    /// The last comment of the author, when it is not the work summary.
    pub last_comment: Option<DependencyComment>,
    pub commits: Vec<(String, String)>,
    pub commits_more: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct TaskDetail {
    #[serde(flatten)]
    pub task: Task,
    #[serde(rename = "comment_list")]
    pub comment_list: Vec<Comment>,
    /// The tasks that wait on this task, in board order.
    pub blocks: Vec<Blocked>,
    /// The changes from `update_task`, newest first.
    pub changes: Vec<TaskChange>,
    /// The lines of the work log, oldest first.
    pub logs: Vec<WorkLogEntry>,
    /// The files attached to the task, oldest first.
    pub attachments: Vec<Attachment>,
    /// The code rounds of the task, oldest first (M-21).
    pub rounds: Vec<CodeRound>,
    /// The subtasks, in board order (P-30).
    pub subtasks: Vec<Task>,
    /// The runs of the workflow, newest first (P-32).
    pub runs: Vec<crate::Run>,
    /// The issue that made the task (P-91).
    #[serde(skip)]
    pub issue: Option<crate::IssueLink>,
    /// The last pull request of the task, or of its plan (P-92).
    #[serde(skip)]
    pub request: Option<crate::CardRequest>,
    /// The plan that made the task (P-37).
    pub plan: Option<crate::plan::PlanContext>,
    /// The time and the tokens of each run, by the ID of the run (P-40).
    pub spent: std::collections::HashMap<i64, crate::Spent>,
    /// The use of all the agents of the card: the runs and "Run agent" (P-52).
    pub total_spent: crate::Spent,
    /// The last conversation of "Run agent" (P-45).
    #[serde(skip)]
    pub conversation: Option<crate::AgentSession>,
}

/// One item of the inbox (the "Waiting for me" feed, G-64): a task that waits for a human
/// decision, with its open question.
#[derive(Clone, Debug, Serialize)]
pub struct InboxItem {
    pub task: Task,
    pub question: Comment,
}

/// What waits for the human in one project (G-159).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attention {
    /// The open questions of the agents.
    pub questions: usize,
    /// The cards in Review.
    pub reviews: usize,
}

/// The state of one project in the page "Overview".
// decisions (G-d20261229-3)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectOverview {
    pub todo: usize,
    pub doing: usize,
    /// The approved plans with open cards, newest first.
    pub plans: Vec<PlanCount>,
    /// The work of each day of the period. A day with no work is not here.
    pub days: BTreeMap<Date, DayWork>,
    /// The newest card, change, comment or work log line.
    pub last_activity: Option<i64>,
}

/// The work of one day.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DayWork {
    /// The cards that moved to done on this day, the last time, and are still finished.
    pub done: usize,
    /// The conversations that started on this day.
    pub spent: Spent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverviewEventKind {
    Finished,
    PlanApproved,
    Failed,
}

/// One line of the activity of all the projects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverviewEvent {
    pub at: i64,
    pub kind: OverviewEventKind,
    /// The project key.
    pub project: String,
    /// The card. `None` for a plan, and for a failed schedule with no card.
    pub reference: Option<String>,
    pub plan: Option<i64>,
    /// The title of the card, the goal of the plan or the name of the schedule.
    pub title: String,
    /// Why it failed.
    pub detail: String,
}

/// The finished cards and all the cards of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanCount {
    pub id: i64,
    pub goal: String,
    pub done: usize,
    pub total: usize,
}

/// A file attached to a task (P-19).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Attachment {
    #[serde(skip)]
    pub id: i64,
    /// The local path of the file, for example `~/.kartaro/files/1700000000-0.png`.
    pub file: String,
    /// The display name, for example `image.png`.
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub created_at: i64,
}

/// The maximum size of one attachment: 10 MB.
pub const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;

/// A short text for a file size, for example `120 KB` or `2.5 MB`.
pub fn size_text(size: i64) -> String {
    if size < 1024 {
        format!("{size} B")
    } else if size <= 1023 * 1024 {
        format!("{} KB", (size + 1023) / 1024)
    } else {
        format!("{:.1} MB", size as f64 / (1024.0 * 1024.0))
    }
}

/// A task that waits on another task: its visible ID and its status.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Blocked {
    pub reference: String,
    pub status: Status,
}

/// The part of a task that the comparison of two board states uses (`Service::open_task_states`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskState {
    pub reference: String,
    pub status: Status,
    pub owner: Option<String>,
    pub lease_at: Option<i64>,
    /// `true` while the check of a card in `review` is pending.
    pub checking: bool,
}

/// Fields for a new task.
#[derive(Clone, Debug, Default)]
pub struct NewTask {
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub priority: Option<u8>,
    /// `None` means `todo`.
    pub status: Option<Status>,
    /// Visible IDs, for example `api#3`.
    pub waits_on: Vec<String>,
    pub human: bool,
    pub steps: Vec<Step>,
    /// The parent task, for example `api#3` (P-30).
    pub parent: Option<String>,
    /// The reviewers of the card (P-142). Only a human can set it.
    pub reviewers: Option<CardReviewers>,
}

/// Changes for one task. `None` means "do not change".
#[derive(Clone, Debug, Default)]
pub struct TaskUpdate {
    pub status: Option<Status>,
    pub comment: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// `Some(None)` removes the priority.
    pub priority: Option<Option<u8>>,
    pub waits_on: Option<Vec<String>>,
    pub human: Option<bool>,
    /// Replaces the whole checklist.
    pub steps: Option<Vec<Step>>,
    /// Only the GUI sets this (drag and drop).
    pub position: Option<f64>,
    /// A new code round, or `CodeChange::None` to move to `review` without code (M-21).
    pub code: Option<CodeChange>,
    /// The line notes of a review (M-21). Each note becomes one comment.
    pub notes: Vec<LineNote>,
    /// The comment IDs of the line notes that are resolved now (P-58).
    pub resolve_notes: Vec<i64>,
    /// The parent task (P-30). `Some(None)` removes the parent.
    pub parent: Option<Option<String>>,
    /// The agent of the card (P-41). Only a human can set it. `Some(None)`: the workflow decides.
    pub agent: Option<Option<AgentChoice>>,
    /// The reviewers of the card (P-142). Only a human can set it. `Some(None)`: the card follows the
    /// project.
    pub reviewers: Option<Option<CardReviewers>>,
    /// The seconds of a passed check (P-29). Only the MCP server sets this, after it runs the check.
    pub check: Option<u32>,
    /// The check commands that produced `check` (P-c164). The service saves the pass only while the
    /// project has the same commands.
    pub check_commands: Option<CheckList>,
}

impl TaskUpdate {
    pub fn is_empty(&self) -> bool {
        self.status.is_none()
            && self.comment.is_none()
            && self.title.is_none()
            && self.description.is_none()
            && self.tags.is_none()
            && self.priority.is_none()
            && self.waits_on.is_none()
            && self.human.is_none()
            && self.steps.is_none()
            && self.position.is_none()
            && self.code.is_none()
            && self.notes.is_empty()
            && self.resolve_notes.is_empty()
            && self.parent.is_none()
            && self.agent.is_none()
            && self.reviewers.is_none()
    }

    /// `true` when the update has a comment and no other change.
    pub fn only_comment(&self) -> bool {
        self.comment.is_some() && TaskUpdate { comment: None, ..self.clone() }.is_empty()
    }
}

/// The limit of a title, a description and a comment body.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// The limit of one tag.
pub const MAX_TAG_BYTES: usize = 64;
/// The limit of the project instructions, in bytes (P-69).
pub const MAX_PROJECT_INSTRUCTIONS_BYTES: usize = 8 * 1024;
/// The limit of the steps of one task.
pub const MAX_STEPS: usize = 500;

/// Splits `api#12` into (`api`, 12).
pub fn parse_reference(s: &str) -> Result<(&str, i64), Error> {
    let bad = || Error::Invalid(format!("bad task id '{s}'; use the form project#number, for example api#12"));
    let (key, num) = s.trim().split_once('#').ok_or_else(bad)?;
    let num = num.parse::<i64>().map_err(|_| bad())?;
    if key.is_empty() {
        return Err(bad());
    }
    Ok((key, num))
}

/// A project key made from a project name: lowercase ASCII words joined with `-`.
/// For example "Public API Gateway" gives `public-api-gateway` and "Ação Rápida" gives `acao-rapida`.
/// The GUI shows it as a suggestion. The result can be empty (for example for "日本").
pub fn key_from_name(name: &str) -> String {
    let mut key = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            key.push(c);
        } else if !key.is_empty() && !key.ends_with('-') {
            key.push('-');
        }
    }
    key.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(parse_date("2026-01-01"), Some(1_767_225_600));
        assert_eq!(parse_date("2026-13-01"), None);
        assert_eq!(parse_date("2026-02-31"), None);
        assert_eq!(parse_date("2026-02-29"), None);
        assert_eq!(parse_date("2026-04-31"), None);
        assert!(parse_date("2024-02-29").is_some());
        assert_eq!(civil_time(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(
            civil_time(parse_date("2026-12-19").unwrap() + 12 * 3_600 + 34 * 60 + 56),
            (2026, 12, 19, 12, 34, 56)
        );
    }

    #[test]
    fn references() {
        assert_eq!(parse_reference("api#12").unwrap(), ("api", 12));
        assert!(parse_reference("api12").is_err());
        assert!(parse_reference("#3").is_err());
    }

    #[test]
    fn priorities() {
        assert_eq!(parse_priority("P1").unwrap(), 1);
        assert_eq!(parse_priority("3").unwrap(), 3);
        assert!(parse_priority("P4").is_err());
    }

    #[test]
    fn keys_from_names() {
        assert_eq!(key_from_name("Public API Gateway"), "public-api-gateway");
        assert_eq!(key_from_name("  Ação Rápida! v2 "), "acao-rapida-v2");
        assert_eq!(key_from_name("web_app"), "web-app");
        assert_eq!(key_from_name("日本"), "");
    }

    fn q(options: &[&str], multi: bool) -> Question {
        Question {
            header: "Auth".into(),
            question: "Which?".into(),
            options: options
                .iter()
                .map(|l| QuestionOption { label: l.to_string(), description: String::new() })
                .collect(),
            multi_select: multi,
        }
    }

    #[test]
    fn question_checks() {
        assert!(check_questions(&[]).is_err());
        assert!(check_questions(&[q(&["a", "b"], false)]).is_ok());
        assert!(check_questions(&[q(&[], false)]).is_ok());
        assert!(check_questions(&[q(&["a"], true)]).is_err());
        assert!(check_questions(&[q(&["a", "a"], false)]).is_err());
        assert!(check_questions(&[q(&["a", "b", "c", "d", "e"], false)]).is_err());
        assert!(check_questions(&vec![q(&[], false); 5]).is_err());
        let long = Question { header: "A very long header".into(), ..q(&[], false) };
        assert!(check_questions(&[long]).is_err());
    }

    #[test]
    fn answer_checks() {
        let qs = [q(&["a", "b"], false), q(&["x", "y"], true)];
        let ok = |sel: &[&str], other: Option<&str>| Answer {
            selected: sel.iter().map(|s| s.to_string()).collect(),
            other: other.map(str::to_string),
        };
        assert!(check_answers(&qs, &[ok(&["a"], None)]).is_err());
        assert!(check_answers(&qs, &[ok(&["a", "b"], None), ok(&["x"], None)]).is_err());
        assert!(check_answers(&qs, &[ok(&["z"], None), ok(&["x"], None)]).is_err());
        assert!(check_answers(&qs, &[ok(&[], Some("  ")), ok(&["x"], None)]).is_err());
        let a = check_answers(&qs, &[ok(&[], Some(" mine ")), ok(&["x", "y"], Some("z"))]).unwrap();
        assert_eq!(a[0].other.as_deref(), Some("mine"));
        assert_eq!(answer_text(&qs, &a), "Auth: mine\nAuth: x, y; z");
        assert_eq!(answer_text(&qs[..1], &[ok(&["a"], None)]), "a");
    }

    fn comment(id: i64, kind: CommentKind) -> Comment {
        Comment {
            id,
            author: "pi".into(),
            author_kind: "agent".into(),
            kind,
            body: String::new(),
            questions: Vec::new(),
            answers: Vec::new(),
            created_at: id,
            edited_at: None,
            note: None,
            resolved: None,
            severity: None,
        }
    }

    #[test]
    fn answer_of_a_question() {
        let comments = [
            comment(1, CommentKind::Note),
            comment(2, CommentKind::Question),
            comment(3, CommentKind::Note),
            comment(4, CommentKind::Answer),
            comment(5, CommentKind::Question),
        ];
        // A note between a question and its answer is not a problem.
        assert_eq!(answer_of(&comments, 2).map(|c| c.id), Some(4));
        // The answer before the second question is the answer of the first question.
        assert_eq!(answer_of(&comments, 5).map(|c| c.id), None);
        // A note and a question that is not in the list have no answer.
        assert!(answer_of(&comments, 1).is_none());
        assert!(answer_of(&comments, 9).is_none());
    }

    #[test]
    fn question_of_an_answer() {
        let comments = [
            comment(1, CommentKind::Question),
            comment(2, CommentKind::Answer),
            comment(3, CommentKind::Question),
            comment(4, CommentKind::Answer),
            comment(5, CommentKind::Question),
        ];
        assert_eq!(question_of(&comments, 2).map(|c| c.id), Some(1));
        assert_eq!(question_of(&comments, 4).map(|c| c.id), Some(3));
        // A question and an id that is not in the list have no question.
        assert!(question_of(&comments, 1).is_none());
        assert!(question_of(&comments, 9).is_none());
        // A second answer before the next question is not the answer of the question.
        let two = [comment(1, CommentKind::Question), comment(2, CommentKind::Answer), comment(3, CommentKind::Answer)];
        assert_eq!(question_of(&two, 2).map(|c| c.id), Some(1));
        assert!(question_of(&two, 3).is_none());
    }
}
