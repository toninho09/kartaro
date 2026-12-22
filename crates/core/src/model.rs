//! Domain types. These types do not know about SQL, MCP or GPUI.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::Error;
use crate::workflow::AgentChoice;

/// The fixed columns of a board, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
    /// The command that an agent move to review must pass (P-29). Empty = no check.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub check_command: String,
    /// The time limit of the check, in seconds (P-29).
    pub check_timeout_s: i64,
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
    /// The checklist steps of the task.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The parent task of a subtask, for example `api#3` (P-30). `None` for a task with no parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The subtasks: the finished count and the total (P-30). (0, 0) for a task with no subtasks.
    #[serde(skip)]
    pub children: (i64, i64),
    /// `true` when a task in `waits_on` or a subtask is not finished.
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
    /// The start of the last work log line. Only for a task in `doing` (G-109).
    #[serde(skip)]
    pub last_log: Option<String>,
    /// The agent that the human selected for the card (P-41). `None`: the workflow decides.
    #[serde(skip)]
    pub agent: Option<AgentChoice>,
}

/// `true` when the lease that started at `lease_at` is expired at `now` (rule 12).
pub fn lease_expired(lease_at: i64, now: i64) -> bool {
    now - lease_at > crate::LEASE_SECS
}

impl Task {
    pub fn effective_priority(&self) -> u8 {
        self.priority.unwrap_or(DEFAULT_PRIORITY)
    }
}

/// One step of the checklist of a task.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
}

impl Comment {
    /// `true` for a line note that nobody resolved (P-58).
    pub fn open_note(&self) -> bool {
        self.note.is_some() && self.resolved.is_none()
    }
}

/// The answer of the question comment `question_id`: the first `answer` comment after it
/// and before the next question comment.
pub fn answer_of(comments: &[Comment], question_id: i64) -> Option<&Comment> {
    let index = comments.iter().position(|c| c.id == question_id)?;
    let rest = &comments[index + 1..];
    let end = rest.iter().position(|c| c.kind == CommentKind::Question).unwrap_or(rest.len());
    rest[..end].iter().find(|c| c.kind == CommentKind::Answer)
}

/// The question comment that the answer comment `answer_id` answers.
/// It is the nearest question comment before it whose answer is this comment.
pub fn question_of(comments: &[Comment], answer_id: i64) -> Option<&Comment> {
    let index = comments.iter().position(|c| c.id == answer_id)?;
    comments[..index]
        .iter()
        .rev()
        .find(|q| q.kind == CommentKind::Question && answer_of(comments, q.id).map(|a| a.id) == Some(answer_id))
}

/// The question of `comments` that waits for an answer, when the task has the status `status`.
/// It is the last `question` comment, with no `answer` comment after it, and with at least one question.
pub fn open_question(status: Status, comments: &[Comment]) -> Option<&Comment> {
    if status != Status::AwaitingHuman {
        return None;
    }
    let last = comments.iter().rposition(|c| c.kind == CommentKind::Question)?;
    if answer_of(comments, comments[last].id).is_some() {
        return None;
    }
    let c = &comments[last];
    (!c.questions.is_empty()).then_some(c)
}

/// Maximum questions in one `ask_human` call.
pub const MAX_QUESTIONS: usize = 4;
/// Maximum options in one question.
pub const MAX_OPTIONS: usize = 4;
/// Maximum characters in a question header.
pub const MAX_HEADER_CHARS: usize = 12;

/// A question of an agent to the human, like the question tool of agent harnesses.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// A short label, for example "Auth". Can be empty.
    #[serde(default)]
    pub header: String,
    pub question: String,
    /// The choices. The human can always type another answer.
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    /// The human can select more than one option.
    #[serde(default)]
    pub multi_select: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// The human answer to one question.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    /// The labels of the selected options.
    #[serde(default)]
    pub selected: Vec<String>,
    /// Free text: the "Other" answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

/// Checks the questions of an `ask_human` call.
pub fn check_questions(questions: &[Question]) -> Result<(), Error> {
    if questions.is_empty() || questions.len() > MAX_QUESTIONS {
        return Err(Error::Invalid(format!("ask 1 to {MAX_QUESTIONS} questions")));
    }
    for (i, q) in questions.iter().enumerate() {
        let n = i + 1;
        if q.question.trim().is_empty() {
            return Err(Error::Invalid(format!("question {n} is empty")));
        }
        if q.header.trim().chars().count() > MAX_HEADER_CHARS {
            return Err(Error::Invalid(format!("header of question {n} is longer than {MAX_HEADER_CHARS} characters")));
        }
        if q.options.len() > MAX_OPTIONS {
            return Err(Error::Invalid(format!("question {n} has more than {MAX_OPTIONS} options")));
        }
        for (j, o) in q.options.iter().enumerate() {
            if o.label.trim().is_empty() {
                return Err(Error::Invalid(format!("question {n} has an empty option label")));
            }
            if q.options[..j].iter().any(|p| p.label.trim() == o.label.trim()) {
                return Err(Error::Invalid(format!("question {n} has the option '{}' two times", o.label.trim())));
            }
        }
        if q.multi_select && q.options.len() < 2 {
            return Err(Error::Invalid(format!("question {n} is multi_select and needs 2 or more options")));
        }
    }
    Ok(())
}

/// Checks the answers against the questions. Returns the answers with trimmed text.
pub fn check_answers(questions: &[Question], answers: &[Answer]) -> Result<Vec<Answer>, Error> {
    if answers.len() != questions.len() {
        return Err(Error::Invalid(format!("give {} answers, one for each question", questions.len())));
    }
    let mut out = Vec::with_capacity(answers.len());
    for (i, (q, a)) in questions.iter().zip(answers).enumerate() {
        let n = i + 1;
        for label in &a.selected {
            if !q.options.iter().any(|o| o.label == *label) {
                return Err(Error::Invalid(format!("question {n} has no option '{label}'")));
            }
        }
        if !q.multi_select && a.selected.len() > 1 {
            return Err(Error::Invalid(format!("question {n} accepts only one option")));
        }
        let other = a.other.as_deref().map(str::trim).filter(|o| !o.is_empty()).map(str::to_string);
        if a.selected.is_empty() && other.is_none() {
            return Err(Error::Invalid(format!("answer question {n}: select an option or type an answer")));
        }
        out.push(Answer { selected: a.selected.clone(), other });
    }
    Ok(out)
}

/// The readable text of the answers, one line for each question: `Header: label1, label2; other text`.
pub fn answer_text(questions: &[Question], answers: &[Answer]) -> String {
    let mut lines = Vec::with_capacity(answers.len());
    for (q, a) in questions.iter().zip(answers) {
        let mut value = a.selected.join(", ");
        if let Some(other) = &a.other {
            if !value.is_empty() {
                value.push_str("; ");
            }
            value.push_str(other);
        }
        let label = if q.header.trim().is_empty() { q.question.trim() } else { q.header.trim() };
        lines.push(if questions.len() == 1 { value } else { format!("{label}: {value}") });
    }
    lines.join("\n")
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

/// What an agent gives for the code of a task (M-21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeSpec {
    /// Only these commits, also on a branch with other work.
    Commits(Vec<String>),
    /// The commits of `branch` after `base`.
    Branch { branch: String, base: String },
}

/// One changed file of a code round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeFile {
    pub path: String,
    /// The old path of a renamed file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// `false` when the patch does not hold the file: a binary file, a large file, a lock file,
    /// or a file after the size limit of the round.
    pub shown: bool,
    /// The file name of the copy of an image in the `files/` directory (M-22). `None` for a file
    /// that is not an image, and for an image past a limit of the round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// The bytes of an image file of a code round. The service writes the copy to `files/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeImage {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// One commit of a code round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeCommit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub committed_at: i64,
}

/// The code that `repo::snapshot` reads from a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeSnapshot {
    pub branch: Option<String>,
    pub base: Option<String>,
    /// The commits, oldest first, each with its patch.
    pub commits: Vec<(CodeCommit, String)>,
    pub files: Vec<CodeFile>,
    /// The patch of all the commits together. `None` when the commits are not one chain.
    pub patch: Option<String>,
    /// The images of the round, in the order of `files`.
    pub images: Vec<CodeImage>,
    /// The commits before and at the end of the code. `None` when the commits are not one chain.
    pub range: Option<(String, String)>,
    /// The changes since the last round (`repo::since`). `None`: not known.
    pub since: Option<String>,
}

impl CodeSnapshot {
    /// The added and removed lines of all the files.
    pub fn stat(&self) -> (u32, u32) {
        self.files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed))
    }
}

/// The code change of an update.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant, reason = "an update has one value and does not live long")]
pub enum CodeChange {
    /// Add this snapshot as the next round.
    Round(CodeSnapshot),
    /// No code: the move to `review` skips the code rule.
    None,
}

/// One code round of a task: the code that one send gave (M-21).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CodeRound {
    #[serde(skip)]
    pub id: i64,
    /// 1 for the first round of the task.
    pub round: i64,
    pub author: String,
    pub author_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub commits: Vec<CodeCommit>,
    pub files: Vec<CodeFile>,
    pub added: u32,
    pub removed: u32,
    /// `true` when the round has one patch of all the commits together.
    #[serde(skip)]
    pub combined: bool,
    /// `true` when Kartaro knows the changes since the last round (P-58).
    #[serde(skip)]
    pub since: bool,
    pub created_at: i64,
    /// The seconds of the check that passed before the move to review (P-29). `None` = no check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_secs: Option<u32>,
}

/// The patches of one code round, for the diff view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodePatches {
    /// The patch of all the commits together. `None` when the commits are not one chain.
    pub combined: Option<String>,
    /// The patch of each commit, in the order of `CodeRound::commits`.
    pub commits: Vec<String>,
    /// The changes since the last round, without the changes that a rebase brought (P-58).
    pub since: Option<String>,
}

/// The side of a diff line: the old file or the new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Old,
    New,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Old => "old",
            Side::New => "new",
        }
    }

    pub fn parse(s: &str) -> Side {
        if s == "old" { Side::Old } else { Side::New }
    }
}

/// The code lines of a line note: one line, or a range from `start` to `line`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct LineRef {
    #[serde(skip)]
    pub round_id: i64,
    /// The number of the round. A write ignores it and reads it from `round_id`.
    pub round: i64,
    pub path: String,
    /// The first line of the range. It is `line` for a note on one line.
    pub start: u32,
    pub start_side: Side,
    /// The last line. The note shows under it.
    pub line: u32,
    pub side: Side,
    /// The text of the code lines, one line for each code line.
    pub code: String,
}

impl LineRef {
    /// `true` when the note is on more than one code line.
    pub fn is_range(&self) -> bool {
        self.start != self.line || self.start_side != self.side
    }

    /// The lines of the note: `42` for one line, `10-14` for a range.
    pub fn lines(&self) -> String {
        if self.is_range() { format!("{}-{}", self.start, self.line) } else { self.line.to_string() }
    }
}

/// A note on one code line, before it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineNote {
    pub at: LineRef,
    pub body: String,
}

/// The limit of the line notes in one update.
pub const MAX_NOTES: usize = 200;

/// The limit of the code lines that one line note quotes.
pub const MAX_NOTE_LINES: usize = 50;

/// The maximum size of one attachment: 10 MB.
pub const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;

/// The maximum size of one image of a code round: 5 MB (M-22).
pub const MAX_CODE_IMAGE_BYTES: usize = 5 * 1024 * 1024;

/// The maximum size of all the images of one code round: 20 MB (M-22).
pub const MAX_CODE_ROUND_IMAGE_BYTES: usize = 20 * 1024 * 1024;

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

/// One line of the work log of a task. The lines are append-only.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorkLogEntry {
    pub id: i64,
    pub author_kind: String,
    pub author: String,
    pub body: String,
    pub created_at: i64,
}

/// One change of a task from `update_task`: status, priority, tags, owner or title.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TaskChange {
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    pub actor_kind: String,
    pub actor_name: String,
    pub created_at: i64,
}

/// One item of the activity of the agents (G-44).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ActivityItem {
    /// `moved`, `changed`, `comment`, `question` or `answer`.
    pub kind: String,
    pub reference: String,
    pub project: String,
    pub title: String,
    pub author: String,
    /// The field for `moved` and `changed`.
    pub field: String,
    pub old_value: String,
    pub new_value: String,
    /// The current status of the task.
    pub status: Status,
    pub created_at: i64,
}

impl ActivityItem {
    /// One line without the age, for example `pi moved api#12 Todo→Doing` (G-44).
    pub fn text(&self) -> String {
        let status = |s: &str| Status::parse(s).map_or_else(|_| s.to_string(), |s| s.label().to_string());
        match self.kind.as_str() {
            "moved" => format!(
                "{} moved {} {}→{}",
                self.author,
                self.reference,
                status(&self.old_value),
                status(&self.new_value)
            ),
            "changed" => format!("{} changed {} on {}", self.author, self.field, self.reference),
            "question" => format!("{} asks you on {}", self.author, self.reference),
            "answer" => format!("{} answered on {}", self.author, self.reference),
            _ => format!("{} commented on {}", self.author, self.reference),
        }
    }
}

impl TaskChange {
    /// One line, for example `status todo→doing by claude · 2h ago`. A change with no old value
    /// shows only the new value, for example `code round 2 by claude · 1m ago`.
    pub fn line(&self, now: i64) -> String {
        let value = if self.old_value.is_empty() {
            self.new_value.clone()
        } else {
            format!("{}→{}", self.old_value, self.new_value)
        };
        format!("{} {value} by {} · {} ago", self.field, self.actor_name, age(self.created_at, now))
    }
}

/// A task that waits on another task: its visible ID and its status.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Blocked {
    pub reference: String,
    pub status: Status,
}

/// A change record. The GUI and `wait_for_decision` follow this feed.
#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub seq: i64,
    pub kind: String,
    pub project_id: Option<i64>,
    pub task_id: Option<i64>,
    pub created_at: i64,
    #[serde(skip)]
    pub human_move: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_key: Option<String>,
}

/// The part of a task that the comparison of two board states uses (`Service::open_task_states`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskState {
    pub reference: String,
    pub status: Status,
    pub owner: Option<String>,
    pub lease_at: Option<i64>,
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
    /// The seconds of a passed check (P-29). Only the MCP server sets this, after it runs the check.
    pub check: Option<u32>,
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

/// Returns the unix time in seconds.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Converts `YYYY-MM-DD` to unix seconds at 00:00 UTC.
pub fn parse_date(s: &str) -> Option<i64> {
    let mut parts = s.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=9999).contains(&y) {
        return None;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let max_day = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=max_day).contains(&d) {
        return None;
    }
    // Days from civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400)
}

/// Converts unix seconds to the UTC civil date and time: `(year, month, day, hour, minute, second)`.
pub fn civil_time(ts: i64) -> (i64, i64, i64, i64, i64, i64) {
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, secs / 3_600, (secs % 3_600) / 60, secs % 60)
}

/// Short relative age, for example `5m`, `3h`, `2d`.
pub fn age(ts: i64, now: i64) -> String {
    let s = (now - ts).max(0);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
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
