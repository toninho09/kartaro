//! Structured replies for agents.
//!
//! Each reply has the compact text and the same data as JSON. Some clients show only one of them
//! to the model, so the two must be complete. Empty fields are left out, as in the text.
//! The schemas use `i64` for each number: Claude Code warns about the formats `uint` and `uint32`.
//! Doc: docs/mcp/replies.md

use kartaro_core::{
    AllowedModel, Answer, CardView, ChangesSince, Comment, CommentKind, DependencyComment, DependencyResult,
    MAX_CHANGES_BYTES, Member, MemberOutcome, Note, Plan, Project, Question, ReviewHistory, RoundCheck, Status, Step,
    TalkAnswer, Task, TaskChange, WaitEnd, WorkLogEntry, Workflow, now,
};
use rmcp::ErrorData;
use rmcp::handler::server::tool::IntoCallToolResult;
use rmcp::model::{CallToolResponse, CallToolResult, ContentBlock};
use schemars::JsonSchema;
use serde::Serialize;

use crate::format;

/// The reply of a tool: `text` goes in `content`, `data` in `structuredContent`.
pub struct Reply<T> {
    pub text: String,
    pub data: T,
}

impl<T> Reply<T> {
    pub fn new(text: impl Into<String>, data: T) -> Self {
        Reply { text: text.into(), data }
    }
}

impl<T: Serialize> IntoCallToolResult for Reply<T> {
    fn into_call_tool_result(self) -> Result<CallToolResponse, ErrorData> {
        let data = serde_json::to_value(self.data).map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
        let mut result = CallToolResult::success(vec![ContentBlock::text(self.text)]);
        result.structured_content = Some(data);
        Ok(result.into())
    }
}

/// A Unix time as ISO 8601 in UTC, for example `2026-12-22T17:24:00Z`.
fn iso(ts: i64) -> String {
    jiff::Timestamp::from_second(ts).map(|t| t.to_string()).unwrap_or_default()
}

fn priority(p: Option<u8>) -> Option<String> {
    p.map(|p| format!("P{p}"))
}

fn filled(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_false(value: &bool) -> bool {
    !*value
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_zero(value: &i64) -> bool {
    *value == 0
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusOut {
    Backlog,
    Todo,
    Doing,
    AwaitingHuman,
    Review,
    Done,
    Archived,
}

impl From<Status> for StatusOut {
    fn from(s: Status) -> Self {
        match s {
            Status::Backlog => StatusOut::Backlog,
            Status::Todo => StatusOut::Todo,
            Status::Doing => StatusOut::Doing,
            Status::AwaitingHuman => StatusOut::AwaitingHuman,
            Status::Review => StatusOut::Review,
            Status::Done => StatusOut::Done,
            Status::Archived => StatusOut::Archived,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct ProjectsOut {
    pub projects: Vec<ProjectOut>,
}

#[derive(Serialize, JsonSchema)]
pub struct ProjectOut {
    pub key: String,
    pub name: String,
    /// The number of open tasks.
    pub open: i64,
    pub repos: Vec<String>,
    /// `true` for the project of the current repo.
    #[serde(skip_serializing_if = "is_false")]
    pub current: bool,
}

impl ProjectOut {
    pub fn new(p: &Project, current: bool) -> Self {
        ProjectOut { key: p.key.clone(), name: p.name.clone(), open: p.open_tasks, repos: p.repos.clone(), current }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct FocusOut {
    /// The task that the human has open. Absent: no card is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct Progress {
    pub done: i64,
    pub total: i64,
}

/// The fields of a task line. An absent field is empty, false or 0.
#[derive(Serialize, JsonSchema)]
pub struct TaskOut {
    /// For example `api#12`.
    pub id: String,
    pub status: StatusOut,
    pub title: String,
    /// P0 (highest) to P3. Absent counts as P2.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub priority: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub owner: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub human_only: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_on: Vec<String>,
    /// The open plans that the plan of the task waits for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_on_plans: Vec<i64>,
    /// `true` when a task in `waits_on`, a subtask or a plan is not finished.
    #[serde(skip_serializing_if = "is_false")]
    pub waiting: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Progress")]
    pub subtask_count: Option<Progress>,
    #[serde(skip_serializing_if = "is_zero")]
    pub comment_count: i64,
}

impl From<&Task> for TaskOut {
    fn from(t: &Task) -> Self {
        let (done, total) = t.children;
        TaskOut {
            id: t.reference.clone(),
            status: t.status.into(),
            title: t.title.clone(),
            priority: priority(t.priority),
            tags: t.tags.clone(),
            owner: t.owner.clone(),
            human_only: t.human,
            waits_on: t.waits_on.clone(),
            waits_on_plans: t.waits_on_plans.clone(),
            waiting: t.waiting,
            parent: t.parent.clone(),
            subtask_count: (total > 0).then_some(Progress { done, total }),
            comment_count: t.comments,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct TasksOut {
    pub tasks: Vec<TaskOut>,
    /// The number of tasks after the limit. Add a query to see them.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: i64,
}

#[derive(Serialize, JsonSchema)]
pub struct TaskReply {
    pub task: TaskOut,
    /// What Kartaro changed in the call.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub message: Option<String>,
}

impl TaskReply {
    pub fn reply(text: String, t: &Task) -> Reply<Self> {
        Self::with_message(text, t, None)
    }

    /// The reply with one more line: what Kartaro changed in the call.
    pub fn with_message(mut text: String, t: &Task, message: Option<String>) -> Reply<Self> {
        if let Some(message) = &message {
            text += &format!("\n{message}");
        }
        Reply::new(text, TaskReply { task: t.into(), message })
    }
}

#[derive(Serialize, JsonSchema)]
pub struct WorkflowOut {
    pub rule: String,
    pub agent: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub reason: Option<String>,
}

/// The plan of a task.
#[derive(Serialize, JsonSchema)]
pub struct PlanContextOut {
    pub id: i64,
    #[schemars(with = "i64")]
    pub position: usize,
    #[schemars(with = "i64")]
    pub total: usize,
    pub goal: String,
    /// `true` when `goal` is cut. Then `message` says how to read the full goal.
    #[serde(skip_serializing_if = "is_false")]
    pub goal_cut: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub decisions: Option<String>,
    /// The branch of the plan. With one agent, it has the code of all the tasks.
    /// With a shared branch, it is the destination of the cards after approval.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub branch: Option<String>,
    /// `true` when `branch` is the destination branch of a plan with many agents.
    #[serde(skip_serializing_if = "is_false")]
    pub shared_branch: bool,
    /// `true` when the card is the final review card of its plan.
    #[serde(skip_serializing_if = "is_false")]
    pub plan_review: bool,
    pub message: String,
}

#[derive(Serialize, JsonSchema)]
pub struct LinkedTask {
    pub id: String,
    pub status: StatusOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub title: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct ChangeOut {
    pub field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub from: Option<String>,
    pub to: String,
    pub by: String,
    pub at: String,
}

impl From<&TaskChange> for ChangeOut {
    fn from(c: &TaskChange) -> Self {
        ChangeOut {
            field: c.field.clone(),
            from: filled(&c.old_value),
            to: c.new_value.clone(),
            by: c.actor_name.clone(),
            at: iso(c.created_at),
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct FileOut {
    pub id: i64,
    /// The local path.
    pub path: String,
    pub name: String,
    /// The size in bytes.
    pub size: i64,
}

/// One code round.
#[derive(Serialize, JsonSchema)]
pub struct RoundOut {
    pub round: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub base: Option<String>,
    /// The SHAs of a round without a branch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<String>,
    #[schemars(with = "i64")]
    pub commit_count: usize,
    #[schemars(with = "i64")]
    pub file_count: usize,
    #[schemars(with = "i64")]
    pub added: u32,
    #[schemars(with = "i64")]
    pub removed: u32,
    /// The seconds of the check that passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "i64")]
    pub check_secs: Option<u32>,
    /// The check that did not pass, for example `check pending`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub check: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct StepOut {
    pub text: String,
    pub done: bool,
}

impl From<&Step> for StepOut {
    fn from(s: &Step) -> Self {
        StepOut { text: s.text.clone(), done: s.done }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct QuestionOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub header: Option<String>,
    pub question: String,
    /// The labels of the options.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub multi_select: bool,
}

impl From<&Question> for QuestionOut {
    fn from(q: &Question) -> Self {
        QuestionOut {
            header: filled(&q.header),
            question: q.question.trim().to_string(),
            options: q.options.iter().map(|o| o.label.clone()).collect(),
            multi_select: q.multi_select,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct AnswerOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub header: Option<String>,
    pub question: String,
    /// The labels of the selected options.
    pub selected: Vec<String>,
    /// The free text of the human.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub other: Option<String>,
}

fn answers(questions: &[Question], answers: &[Answer]) -> Vec<AnswerOut> {
    let pairs = questions.iter().zip(answers);
    pairs
        .map(|(q, a)| AnswerOut {
            header: filled(&q.header),
            question: q.question.trim().to_string(),
            selected: a.selected.clone(),
            other: a.other.clone(),
        })
        .collect()
}

/// The code lines of a line note.
#[derive(Serialize, JsonSchema)]
pub struct LineOut {
    pub path: String,
    /// `42`, or `50-52` for a range.
    pub lines: String,
    pub round: i64,
    /// `blocker`, `major` or `minor`. Absent for a human note or an old note.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub severity: Option<String>,
    /// `open` or `resolved`.
    pub state: String,
    /// Absent when the comment is cut.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// Who solved the note. Absent: the note is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub resolved_by: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct CommentOut {
    pub id: i64,
    pub author: String,
    /// `note`, `question` or `answer`.
    pub kind: String,
    pub at: String,
    #[serde(skip_serializing_if = "is_false")]
    pub edited: bool,
    /// `true` when `body` has only the start of the comment.
    #[serde(skip_serializing_if = "is_false")]
    pub cut: bool,
    /// The place of a line note.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "LineOut")]
    pub on: Option<LineOut>,
    /// Absent when `questions` or `answers` has the content.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<AnswerOut>,
}

impl CommentOut {
    fn new(c: &Comment, cut: bool, all: &[Comment]) -> Self {
        let question = (c.kind == CommentKind::Answer).then(|| kartaro_core::question_of(all, c.id)).flatten();
        let answers = question.map(|q| answers(&q.questions, &c.answers)).unwrap_or_default();
        let questions: Vec<QuestionOut> = c.questions.iter().map(QuestionOut::from).collect();
        let body = (answers.is_empty() && questions.is_empty())
            .then(|| if cut { kartaro_core::preview(&c.body) } else { c.body.trim().to_string() });
        CommentOut {
            id: c.id,
            author: c.author.clone(),
            kind: c.kind.as_str().into(),
            at: iso(c.created_at),
            edited: c.edited_at.is_some(),
            cut,
            on: c.note.as_ref().map(|at| LineOut {
                path: at.path.clone(),
                lines: at.lines(),
                round: at.round,
                severity: c.severity.map(|s| s.as_str().to_string()),
                state: if c.resolved.is_some() { "resolved" } else { "open" }.into(),
                code: if cut { String::new() } else { at.code.clone() },
                resolved_by: c.resolved.as_ref().map(|(by, _)| by.clone()),
            }),
            body,
            questions,
            answers,
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct LogOut {
    pub author: String,
    pub at: String,
    pub text: String,
}

impl From<&WorkLogEntry> for LogOut {
    fn from(l: &WorkLogEntry) -> Self {
        LogOut { author: l.author.clone(), at: iso(l.created_at), text: l.body.trim().to_string() }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct DependencyOut {
    pub id: String,
    pub title: String,
    /// The summary of the work: the last comment of the author at or before its first code round.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub work_summary: Option<String>,
    /// `true` when `work_summary` is cut at 1 KiB.
    #[serde(skip_serializing_if = "is_false")]
    pub work_summary_cut: bool,
    /// The last comment of the author, when it is not `work_summary`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub last_comment: Option<String>,
    /// `true` when `last_comment` is cut at 1 KiB.
    #[serde(skip_serializing_if = "is_false")]
    pub last_comment_cut: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<DependencyCommitOut>,
    #[serde(skip_serializing_if = "is_zero")]
    pub commits_more: i64,
}

#[derive(Serialize, JsonSchema)]
pub struct DependencyCommitOut {
    pub sha: String,
    pub subject: String,
}

impl From<DependencyResult> for DependencyOut {
    fn from(dep: DependencyResult) -> Self {
        let (work_summary, work_summary_cut) = body_and_cut(dep.work_summary);
        let (last_comment, last_comment_cut) = body_and_cut(dep.last_comment);
        Self {
            id: dep.reference,
            title: dep.title,
            work_summary,
            work_summary_cut,
            last_comment,
            last_comment_cut,
            commits: dep.commits.into_iter().map(|(sha, subject)| DependencyCommitOut { sha, subject }).collect(),
            commits_more: dep.commits_more,
        }
    }
}

/// The body of a comment of a dependency and `true` when it is cut.
fn body_and_cut(c: Option<DependencyComment>) -> (Option<String>, bool) {
    c.map(|c| (Some(c.body), c.cut)).unwrap_or((None, false))
}

/// A full task. An absent field is empty. The times are ISO 8601 in UTC.
#[derive(Serialize, JsonSchema)]
pub struct TaskFull {
    #[serde(flatten)]
    pub task: TaskOut,
    pub created_by: String,
    pub created_at: String,
    /// When the task entered its status.
    pub status_at: String,
    /// The last signal of the owner, when the lease is expired.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub no_signal_since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "WorkflowOut")]
    pub workflow: Option<WorkflowOut>,
    /// The URL of the issue that made the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub issue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "RequestOut")]
    pub pull_request: Option<RequestOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "PlanContextOut")]
    pub plan: Option<PlanContextOut>,
    /// The tasks that wait on this task.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<LinkedTask>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dependency_results: Vec<DependencyOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subtasks: Vec<LinkedTask>,
    /// The last changes, newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<ChangeOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<RoundOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<StepOut>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<CommentOut>,
    /// The work log, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<LogOut>,
    /// The number of older log lines that are not in `log`.
    #[serde(skip_serializing_if = "is_zero")]
    pub log_older: i64,
    /// How to read the parts that are not here.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub message: Option<String>,
}

/// The pull request or the merge request of a task.
#[derive(Serialize, JsonSchema)]
pub struct RequestOut {
    pub url: String,
    /// For example `CI failed, changes requested`.
    pub state: String,
    pub message: String,
}

impl TaskFull {
    pub fn new(view: &CardView, dependencies: Vec<DependencyResult>) -> Self {
        let d = &view.detail;
        let blocks = d.blocks.iter();
        let subtasks = d.subtasks.iter();
        TaskFull {
            task: (&d.task).into(),
            created_by: d.task.created_by.clone(),
            created_at: iso(d.task.created_at),
            status_at: iso(d.task.status_at),
            no_signal_since: format::no_signal(d, now()).map(|(_, lease)| iso(lease)),
            workflow: d.shown_run().map(|run| WorkflowOut {
                rule: run.rule.as_str().into(),
                agent: run.choice.agent.clone(),
                state: run.state.as_str().into(),
                reason: filled(&run.reason),
            }),
            issue: d.issue.as_ref().map(|i| i.url.clone()),
            pull_request: d.request.as_ref().map(|r| RequestOut {
                url: r.url.clone(),
                state: r.text(),
                message: format::REQUEST.into(),
            }),
            plan: d.plan.as_ref().map(|p| {
                let (goal, goal_cut) = format::goal_start(&p.goal);
                PlanContextOut {
                    id: p.id,
                    position: p.position,
                    total: p.total,
                    goal,
                    goal_cut,
                    decisions: filled(&p.summary),
                    branch: p.branch.clone(),
                    shared_branch: p.shared_branch,
                    plan_review: p.plan_review,
                    message: format::plan_message(p),
                }
            }),
            blocks: blocks
                .map(|b| LinkedTask { id: b.reference.clone(), status: b.status.into(), title: None })
                .collect(),
            dependency_results: dependencies.into_iter().map(Into::into).collect(),
            subtasks: subtasks
                .map(|t| LinkedTask { id: t.reference.clone(), status: t.status.into(), title: Some(t.title.clone()) })
                .collect(),
            changes: d.changes.iter().take(format::MAX_CHANGES).map(ChangeOut::from).collect(),
            description: filled(&d.task.description),
            files: d
                .attachments
                .iter()
                .map(|a| FileOut { id: a.id, path: a.file.clone(), name: a.name.clone(), size: a.size })
                .collect(),
            code: d
                .rounds
                .iter()
                .map(|r| RoundOut {
                    round: r.round,
                    branch: r.branch.clone(),
                    base: r.base.clone(),
                    commits: if r.branch.is_some() {
                        Vec::new()
                    } else {
                        r.commits.iter().map(|c| c.sha.clone()).collect()
                    },
                    commit_count: r.commits.len(),
                    file_count: r.files.len(),
                    added: r.added,
                    removed: r.removed,
                    check_secs: r.check_secs,
                    check: r.check.as_ref().map(RoundCheck::text),
                })
                .collect(),
            steps: d.task.steps.iter().map(StepOut::from).collect(),
            comments: view.comments().map(|(c, cut)| CommentOut::new(c, cut, &d.comment_list)).collect(),
            log: d.logs.iter().map(LogOut::from).collect(),
            log_older: view.old_logs,
            message: view.message.clone(),
        }
    }
}

/// The accepted notes of a project.
#[derive(Serialize, JsonSchema)]
pub struct MemoryOut {
    pub project: String,
    pub notes: Vec<String>,
    /// What to do with the notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub message: Option<String>,
}

impl MemoryOut {
    pub fn new(key: &str, notes: &[Note]) -> Self {
        MemoryOut {
            project: key.into(),
            notes: notes.iter().map(|n| n.body.clone()).collect(),
            message: (!notes.is_empty()).then(|| kartaro_core::MEMORY_RULE.into()),
        }
    }
}

/// The reply of `manage_member`.
#[derive(Serialize, JsonSchema)]
pub struct TeamChangeOut {
    /// The ID of the member that changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "i64")]
    pub member: Option<i64>,
    /// The question that the human must confirm first.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "i64")]
    pub question: Option<i64>,
    pub team: Vec<TeamMemberOut>,
    /// The permitted models, with the highest effort.
    pub models: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct TeamMemberOut {
    pub id: i64,
    pub name: String,
    pub use_for: String,
    /// The command, the model and the effort.
    pub agent: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reserve: String,
}

impl TeamChangeOut {
    pub fn new(outcome: Option<MemberOutcome>, team: &[Member], models: &[AllowedModel]) -> Self {
        let (member, question) = match outcome {
            Some(MemberOutcome::Done(id)) => (Some(id), None),
            Some(MemberOutcome::Asked(id)) => (None, Some(id)),
            None => (None, None),
        };
        let team = team.iter().map(|m| TeamMemberOut {
            id: m.id,
            name: m.name.clone(),
            use_for: m.use_for.clone(),
            agent: format::choice(&m.choice),
            reserve: format::choice(&m.reserve),
        });
        TeamChangeOut {
            member,
            question,
            team: team.collect(),
            models: models.iter().map(AllowedModel::text).collect(),
        }
    }
}

/// The own memory of an agent: a member of a team or the coordinator.
#[derive(Serialize, JsonSchema)]
pub struct MyMemoryOut {
    pub notes: Vec<MyNoteOut>,
}

#[derive(Serialize, JsonSchema)]
pub struct MyNoteOut {
    pub id: i64,
    pub note: String,
}

impl MyMemoryOut {
    pub fn new(notes: &[(i64, String)]) -> Self {
        MyMemoryOut { notes: notes.iter().map(|(id, note)| MyNoteOut { id: *id, note: note.clone() }).collect() }
    }
}

/// One review note of another card.
#[derive(Serialize, JsonSchema)]
pub struct ReviewNoteOut {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub path: Option<String>,
    pub text: String,
}

/// The review notes of the other cards of the project, for the reviewer.
#[derive(Serialize, JsonSchema)]
pub struct ReviewHistoryOut {
    pub notes: Vec<ReviewNoteOut>,
    /// The suggestions for the memory that exist already.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggested_before: Vec<String>,
    /// What to do with the notes.
    pub message: String,
}

impl From<ReviewHistory> for ReviewHistoryOut {
    fn from(h: ReviewHistory) -> Self {
        let notes = h.notes.into_iter().map(|n| ReviewNoteOut { id: n.reference, path: n.path, text: n.body });
        ReviewHistoryOut {
            notes: notes.collect(),
            suggested_before: h.suggestions,
            message: format::REPEAT_RULE.into(),
        }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct BranchOut {
    pub name: String,
    /// The branch where the work started.
    pub base: String,
}

#[derive(Default, Serialize, JsonSchema)]
pub struct DetailOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "TaskFull")]
    pub task: Option<TaskFull>,
    /// The branch that Kartaro made for the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "BranchOut")]
    pub branch: Option<BranchOut>,
    /// The memory of the project, with the first task of each project.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "MemoryOut")]
    pub memory: Option<MemoryOut>,
    /// Only for the reviewer that Kartaro started.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ReviewHistoryOut")]
    pub review_history: Option<ReviewHistoryOut>,
    /// Only with `run`, for the reviewer of the run that reviewed the card before.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ChangesOut")]
    pub changes_since: Option<ChangesOut>,
    /// Why there is no task.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub message: Option<String>,
}

impl DetailOut {
    /// The reply of `next_task` when it gives no task.
    pub fn no_task(text: String) -> Reply<Self> {
        Reply::new(text.clone(), DetailOut { message: Some(text), ..Default::default() })
    }
}

/// The changes since the code round that the reviewer read last.
#[derive(Serialize, JsonSchema)]
pub struct ChangesOut {
    /// The code round that the reviewer read last.
    pub base_round: i64,
    /// The latest code round of the card.
    pub last_round: i64,
    /// The changes of the rounds after the base. `None` when Kartaro does not know them, or when they are
    /// over `limit`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub text: Option<String>,
    /// The size of the changes in bytes. 0 when Kartaro does not know them.
    #[schemars(with = "i64")]
    pub bytes: usize,
    /// The limit of the size of the changes in the reply.
    #[schemars(with = "i64")]
    pub limit: usize,
    /// `true` when the changes are over the limit.
    pub too_large: bool,
    /// The command that reads the changes, when they are over the limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub command: Option<String>,
}

impl From<&ChangesSince> for ChangesOut {
    fn from(c: &ChangesSince) -> Self {
        ChangesOut {
            base_round: c.base_round,
            last_round: c.last_round,
            text: c.text.clone(),
            bytes: c.bytes,
            limit: MAX_CHANGES_BYTES,
            too_large: c.too_large,
            command: c.command.clone(),
        }
    }
}

/// One task of a plan.
#[derive(Serialize, JsonSchema)]
pub struct PlanTaskOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_change: Option<bool>,
    /// The stable number of the task, for `card` and `waits_on`.
    pub card: i64,
    pub title: String,
    /// The name of the member of the team that does the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub member: Option<String>,
    /// The exact reviewers of the task. Absent: the task follows the project. Empty: none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Vec<String>")]
    pub reviewers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub priority: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_on: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// The human left this task out: it will not be created.
    #[serde(skip_serializing_if = "is_false")]
    pub left_out: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub added_by_human: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub changed_by_human: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub human_comment: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct PlanChangeSent {
    pub plan: i64,
    pub revision: i64,
    pub message: String,
}

#[derive(Serialize, JsonSchema)]
pub struct PlanOut {
    pub id: i64,
    pub project: String,
    pub state: String,
    pub goal: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub decisions: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub decisions_changed_by_human: bool,
    /// The comment of the human on the whole plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub human_comment: Option<String>,
    /// The open plans that must finish before a task of this plan starts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waits_on_plans: Vec<i64>,
    pub tasks: Vec<PlanTaskOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<serde_json::Value>,
    /// The human has changes that they did not send yet.
    #[serde(skip_serializing_if = "is_false")]
    pub unsent_changes: bool,
    /// The last review of the draft by the reviewer agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<DraftReviewOut>,
    /// The answers of the human to the questions about the plan.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct DraftReviewOut {
    pub round: i64,
    pub verdict: String,
    pub comment: String,
    pub points: Vec<CardPointOut>,
    pub replies: Vec<CardPointOut>,
}

#[derive(Serialize, JsonSchema)]
pub struct CardPointOut {
    pub card: i64,
    pub comment: String,
}

impl DraftReviewOut {
    /// `None` while the review has no verdict.
    pub fn new(r: &kartaro_core::DraftReview) -> Option<Self> {
        let points = |list: &[kartaro_core::CardPoint]| {
            list.iter().map(|p| CardPointOut { card: p.card, comment: p.comment.clone() }).collect()
        };
        Some(Self {
            round: r.round,
            verdict: r.verdict?.as_str().into(),
            comment: r.comment.clone(),
            points: points(&r.points),
            replies: points(&r.replies),
        })
    }
}

impl PlanOut {
    pub fn new(
        p: &Plan,
        team: &[Member],
        wf: &Workflow,
        targets: &[kartaro_core::PlanChangeTarget],
        proposal: Option<serde_json::Value>,
    ) -> Self {
        let draft = format::sent_draft(p);
        let decisions = filled(&draft.summary);
        let tasks = draft.items.iter().enumerate();
        PlanOut {
            id: p.id,
            project: p.project.clone(),
            state: p.state.as_str().into(),
            goal: p.goal.clone(),
            decisions_changed_by_human: decisions.is_some() && draft.summary != p.summary,
            decisions,
            human_comment: filled(&draft.notes),
            waits_on_plans: p.waits_on.iter().filter(|w| w.open).map(|w| w.id).collect(),
            proposal,
            tasks: tasks
                .map(|(i, d)| {
                    let target = targets.iter().find(|t| t.position == i + 1);
                    PlanTaskOut {
                        reference: target.map(|t| t.reference.clone()),
                        status: target.map(|t| t.status.as_str().to_string()),
                        can_change: target.map(|t| t.can_change),
                        card: d.item.id,
                        title: d.item.title.clone(),
                        member: format::member_name(team, d.item.member).map(str::to_string),
                        reviewers: wf.choice_names(d.item.reviewers.as_ref(), team),
                        priority: priority(d.item.priority),
                        tags: d.item.tags.clone(),
                        waits_on: format::card_numbers(&draft, &d.item.waits_on),
                        description: filled(&d.item.description),
                        steps: d.item.steps.clone(),
                        left_out: d.skip,
                        added_by_human: d.origin.is_none(),
                        changed_by_human: draft.edited(p, i),
                        human_comment: filled(&d.comment),
                    }
                })
                .collect(),
            unsent_changes: format::unsent_changes(p),
            review: None,
            answers: Vec::new(),
        }
    }
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
// No doc on a variant: it makes `oneOf` in the schema.
pub enum Outcome {
    Answered,
    Timeout,
    Left,
    NoQuestion,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChatOutcome {
    Answered,
    Declined,
    Cancelled,
    Timeout,
}

#[derive(Serialize, JsonSchema)]
pub struct ChatOut {
    /// The number of the question, for wait_for_chat_answer.
    pub question: i64,
    pub outcome: ChatOutcome,
    /// One answer for each question, in the same order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<AnswerOut>,
    /// What happened when there is no answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub message: Option<String>,
}

impl ChatOut {
    /// `text` is the text reply of the same `end`.
    pub fn new(question: i64, end: &TalkAnswer, text: &str) -> Self {
        let (outcome, answers) = match end {
            TalkAnswer::Answered(q, a) => (ChatOutcome::Answered, answers(q, a)),
            TalkAnswer::Declined => (ChatOutcome::Declined, Vec::new()),
            TalkAnswer::Cancelled => (ChatOutcome::Cancelled, Vec::new()),
            TalkAnswer::Timeout => (ChatOutcome::Timeout, Vec::new()),
        };
        let message = answers.is_empty().then(|| text.to_string());
        ChatOut { question, outcome, answers, message }
    }
}

#[derive(Serialize, JsonSchema)]
pub struct DecisionOut {
    pub id: String,
    /// `timeout`: the task still waits. `left`: the task left `awaiting_human` without an answer.
    pub outcome: Outcome,
    /// The status of the task after the wait. Absent for a plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<StatusOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub answered_by: Option<String>,
    /// One answer for each question, in the same order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<AnswerOut>,
    /// What happened when there is no answer, or an answer with only a text.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub message: Option<String>,
}

impl DecisionOut {
    pub fn plan(plan: i64, question: Option<&kartaro_core::PlanQuestion>, text: &str) -> Self {
        let answered = question.and_then(|q| Some((q, q.answers.as_deref()?)));
        DecisionOut {
            id: format!("plan {plan}"),
            outcome: if answered.is_some() { Outcome::Answered } else { Outcome::Timeout },
            status: None,
            answered_by: None,
            message: answered.is_none().then(|| text.to_string()),
            answers: answered.map(|(q, a)| answers(&q.questions, a)).unwrap_or_default(),
        }
    }

    /// `text` is the text reply of the same `end`.
    pub fn new(id: String, end: &WaitEnd, text: &str, status: Status) -> Self {
        let mut out = DecisionOut {
            id,
            status: Some(status.into()),
            outcome: match end {
                WaitEnd::Answer(..) => Outcome::Answered,
                WaitEnd::Timeout => Outcome::Timeout,
                WaitEnd::Left => Outcome::Left,
                WaitEnd::NoQuestion => Outcome::NoQuestion,
            },
            answered_by: None,
            answers: Vec::new(),
            message: None,
        };
        if let WaitEnd::Answer(question, answer) = end {
            out.answered_by = Some(answer.author.clone());
            out.answers = answers(&question.questions, &answer.answers);
            if out.answers.is_empty() {
                out.message = filled(&answer.body);
            }
        } else {
            out.message = Some(text.into());
        }
        out
    }
}

#[derive(Serialize, JsonSchema)]
pub struct WaitedTask {
    pub id: String,
    /// The status at the call.
    pub from: StatusOut,
    /// The first new status. Absent on a timeout.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "StatusOut")]
    pub to: Option<StatusOut>,
    #[serde(skip_serializing_if = "is_false")]
    pub timeout: bool,
}

#[derive(Serialize, JsonSchema)]
pub struct WaitedOut {
    pub tasks: Vec<WaitedTask>,
}

impl WaitedOut {
    pub fn new(results: &[(String, Status, Option<Status>)]) -> Self {
        let tasks = results.iter().map(|(id, from, to)| WaitedTask {
            id: id.clone(),
            from: (*from).into(),
            to: to.map(StatusOut::from),
            timeout: to.is_none(),
        });
        WaitedOut { tasks: tasks.collect() }
    }
}

/// The confirmation of a write on a task.
#[derive(Serialize, JsonSchema)]
pub struct TaskDone {
    pub id: String,
    pub message: String,
}

impl TaskDone {
    pub fn reply(id: String, text: String) -> Reply<Self> {
        Reply::new(text.clone(), TaskDone { id, message: text })
    }
}

#[derive(Serialize, JsonSchema)]
pub struct NoteSent {
    pub project: String,
    pub message: String,
}

/// The reply of `start_plan`.
#[derive(Serialize, JsonSchema)]
pub struct PlanStarted {
    pub plan: i64,
    pub goal: String,
    pub instructions: String,
}

#[derive(Serialize, JsonSchema)]
pub struct PlanSent {
    pub plan: i64,
    #[schemars(with = "i64")]
    pub task_count: usize,
    pub message: String,
}
