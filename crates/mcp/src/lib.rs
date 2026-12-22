//! kartaro-mcp: the MCP server for agents.
//!
//! The server talks stdio. It opens the same SQLite file as the GUI.
//! Each reply has a compact text and the same data as structured content (M-29).

mod format;
mod output;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kartaro_core::{
    Actor, CodeChange, CodeSpec, Error, MAX_HEADER_CHARS, MAX_NOTE_CHARS, MAX_OPTIONS, MAX_PLAN_ITEMS, MAX_QUESTIONS,
    MAX_STEPS, MAX_TEXT_BYTES, NewTask, PlanItem, Project, Question, QuestionOption, Service, Status, Step, TaskUpdate,
    Verdict, WaitEnd, check, parse_priority, plan::MAX_SUMMARY_BYTES, repo,
};
use output::{
    DecisionOut, DetailOut, FocusOut, MemoryOut, NoteSent, PlanOut, PlanSent, ProjectOut, ProjectsOut, Reply, TaskDone,
    TaskFull, TaskOut, TaskReply, TasksOut, WaitedOut,
};
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{Peer, RoleServer, ServiceExt, tool, tool_handler, tool_router};
use serde::Deserialize;

pub use format::{task_detail, task_line};

/// Maximum wait for one `ask_human`, `wait_for_decision` or `wait_for_tasks` call.
const MAX_WAIT_S: u64 = 300;
/// Default wait for one `ask_human`, `wait_for_decision` or `wait_for_tasks` call.
const DEFAULT_WAIT_S: u64 = 120;

/// The limit of a wait from `timeout_s`: 0 waits with no limit, 1 to 300 s is the limit and
/// the default is 120 s.
fn wait_time(timeout_s: Option<u64>) -> Option<Duration> {
    match timeout_s.unwrap_or(DEFAULT_WAIT_S) {
        0 => None,
        secs => Some(Duration::from_secs(secs.min(MAX_WAIT_S))),
    }
}

/// An error is only a text.
type ToolResult<T> = Result<Reply<T>, String>;

#[derive(Clone)]
pub struct KartaroMcp {
    db_path: PathBuf,
    cwd: PathBuf,
    svc: Arc<Mutex<Service>>,
    /// The projects whose memory this connection got already (P-43).
    remembered: Arc<Mutex<HashSet<i64>>>,
}

/// Status accepted when creating a task.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CreateStatusArg {
    Backlog,
    Todo,
}

impl From<CreateStatusArg> for Status {
    fn from(s: CreateStatusArg) -> Self {
        match s {
            CreateStatusArg::Backlog => Status::Backlog,
            CreateStatusArg::Todo => Status::Todo,
        }
    }
}

/// Status accepted when updating a task (`awaiting_human` requires `ask_human`).
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatusArg {
    Backlog,
    Todo,
    Doing,
    Review,
    Done,
    Archived,
}

impl From<UpdateStatusArg> for Status {
    fn from(s: UpdateStatusArg) -> Self {
        match s {
            UpdateStatusArg::Backlog => Status::Backlog,
            UpdateStatusArg::Todo => Status::Todo,
            UpdateStatusArg::Doing => Status::Doing,
            UpdateStatusArg::Review => Status::Review,
            UpdateStatusArg::Done => Status::Done,
            UpdateStatusArg::Archived => Status::Archived,
        }
    }
}

/// Verdict accepted by `review_task`.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VerdictArg {
    Approve,
    Changes,
}

impl From<VerdictArg> for Verdict {
    fn from(v: VerdictArg) -> Self {
        match v {
            VerdictArg::Approve => Verdict::Approve,
            VerdictArg::Changes => Verdict::Changes,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RememberArgs {
    /// One decision or rule, at most 1000 characters. Say when it applies.
    #[schemars(length(min = 1, max = MAX_NOTE_CHARS))]
    pub note: String,
    /// Project key. Leave empty for the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryArgs {
    /// Project key. Leave empty for the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NextArgs {
    /// Search that limits the claim. Examples: `tag:auth`, `priority:<=P1`, `is:mine`. Empty = any ready task.
    pub query: Option<String>,
    /// Project key. Leave empty to use the project of the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// Search. Examples: `tag:auth`, `status:todo,doing`, `priority:<=P1`, `is:waiting`, `-is:human`, `owner:claude`, `tag:a OR tag:b`, `updated:<7d`, free text. Empty = open tasks.
    pub query: Option<String>,
    /// Project key. Leave empty for the current repo. Use `*` for all projects.
    pub project: Option<String>,
    /// Maximum number of tasks in the reply. The default is 200.
    #[schemars(range(min = 1))]
    pub limit: Option<usize>,
}

/// The default maximum number of tasks of `list_tasks`.
const LIST_LIMIT: usize = 200;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdArg {
    /// Task ID, for example `api#12`.
    pub id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogArgs {
    /// Task ID, for example `api#12`.
    pub id: String,
    /// One short line of work, for example `make check: ok`.
    #[schemars(length(min = 1))]
    pub text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: String,
    /// Markdown.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3. Empty counts as P2.
    pub priority: Option<String>,
    /// `todo` (default) or `backlog`.
    pub status: Option<CreateStatusArg>,
    /// Task IDs this task waits on, for example `["api#3"]`.
    pub waits_on: Option<Vec<String>>,
    /// The checklist steps.
    #[schemars(length(max = MAX_STEPS))]
    pub steps: Option<Vec<StepArg>>,
    /// The parent task, for example `api#3`. The new task is a subtask of it.
    pub parent: Option<String>,
    /// Project key. Leave empty for the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanArgs {
    /// The number of the plan from your prompt.
    pub plan: i64,
    /// The decisions and the limits that all the tasks must follow, at most 4 KiB. Each task shows them. Empty keeps the last text.
    #[schemars(length(max = MAX_SUMMARY_BYTES))]
    pub summary: Option<String>,
    /// The whole plan, in the order of the work: 1 to 50 tasks.
    #[schemars(length(min = 1, max = MAX_PLAN_ITEMS))]
    pub tasks: Vec<PlanTaskArg>,
}

/// One task of a plan.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanTaskArg {
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: String,
    /// Markdown: what to do and how to check it.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3. Empty counts as P2.
    pub priority: Option<String>,
    /// The checklist steps.
    #[schemars(length(max = MAX_STEPS))]
    pub steps: Option<Vec<String>>,
    /// The positions in this list of the tasks that must finish first, for example `[1, 2]`.
    pub waits_on: Option<Vec<usize>>,
    /// In a new draft: the position of this task in the last draft or in `get_plan`. Empty for a new task.
    pub was: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetPlanArgs {
    /// The number of the plan from your prompt.
    pub plan: i64,
}

/// One step of the checklist of a task.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepArg {
    pub text: String,
    /// `true` when the step is done.
    #[serde(default)]
    pub done: bool,
}

fn plan_item(arg: PlanTaskArg) -> Result<PlanItem, String> {
    let priority = match arg.priority.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(p) => Some(parse_priority(p).map_err(err)?),
    };
    Ok(PlanItem {
        title: arg.title,
        description: arg.description.unwrap_or_default(),
        tags: arg.tags.unwrap_or_default(),
        priority,
        steps: arg.steps.unwrap_or_default(),
        waits_on: arg.waits_on.unwrap_or_default(),
        was: arg.was,
    })
}

impl From<StepArg> for Step {
    fn from(s: StepArg) -> Self {
        Step { text: s.text, done: s.done }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// Task ID, for example `api#12`.
    pub id: String,
    /// backlog, todo, doing, review, done, archived. `todo` gives the task back.
    pub status: Option<UpdateStatusArg>,
    /// Comment added in the same change. Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub comment: Option<String>,
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: Option<String>,
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    /// Replaces all tags.
    pub tags: Option<Vec<String>>,
    /// P0..P3, or `none`.
    pub priority: Option<String>,
    /// Replaces all dependencies.
    pub waits_on: Option<Vec<String>>,
    /// Replaces the whole checklist.
    #[schemars(length(max = MAX_STEPS))]
    pub steps: Option<Vec<StepArg>>,
    /// The parent task, for example `api#3`. An empty text removes the parent.
    pub parent: Option<String>,
    /// Local file paths to attach. Adds to the existing attachments. Max 10 MB each.
    pub attachments: Option<Vec<String>>,
    /// The code of the task for the human review. Send it with or before status review.
    pub code: Option<CodeArg>,
    /// The comment IDs of the line notes that you solved, for example `[41, 42]`. Only for your own task.
    pub resolve_notes: Option<Vec<i64>>,
}

/// The code of a task: give `commits`, or `branch` with `base`, or `none: true`.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeArg {
    /// Only the commits of this task (SHAs, oldest or newest first). Use it when the branch has
    /// other work.
    #[schemars(length(min = 1))]
    pub commits: Option<Vec<String>>,
    /// A branch whose commits after `base` are all the work of this task.
    #[schemars(length(min = 1))]
    pub branch: Option<String>,
    /// The base of `branch`, for example `main`. Needed with `branch`.
    #[schemars(length(min = 1))]
    pub base: Option<String>,
    /// `true` when the task has no code (docs, research).
    pub none: Option<bool>,
}

impl CodeArg {
    /// The spec to read, or `None` for `none: true`. Exactly one form is allowed.
    fn spec(self) -> Result<Option<CodeSpec>, Error> {
        let none = self.none == Some(true);
        match (self.commits, self.branch, none) {
            (Some(commits), None, false) if self.base.is_none() => Ok(Some(CodeSpec::Commits(commits))),
            (None, Some(branch), false) => match self.base {
                Some(base) => Ok(Some(CodeSpec::Branch { branch, base })),
                None => Err(Error::Invalid("code with a branch needs base, for example main".into())),
            },
            (None, None, true) if self.base.is_none() => Ok(None),
            _ => Err(Error::Invalid("give code as commits, or branch and base, or none: true".into())),
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewArgs {
    /// Task ID, for example `api#12`.
    pub id: String,
    /// `approve` or `changes`.
    pub verdict: VerdictArg,
    /// The result of the review. For each problem, give the file, the line and what to change.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub comment: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskArgs {
    /// Task ID. You must own it (status doing).
    pub id: String,
    /// 1 to 4 questions. The human answers all of them at once.
    #[schemars(length(min = 1, max = MAX_QUESTIONS))]
    pub questions: Vec<QuestionArg>,
    /// Seconds to wait for the answer, 0 to 300. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionArg {
    /// Very short label, max 12 characters, for example "Auth" or "Approach".
    #[schemars(length(max = MAX_HEADER_CHARS))]
    pub header: Option<String>,
    /// The complete question. Give the context needed to decide. End it with a question mark.
    #[schemars(length(min = 1))]
    pub question: String,
    /// 2 to 4 choices when there are clear choices; at most 4. Put your recommended choice first.
    /// The human can always type another answer, so do not add an "Other" choice.
    #[schemars(length(max = MAX_OPTIONS))]
    pub options: Option<Vec<OptionArg>>,
    /// The human can select more than one option. Needs 2 or more options.
    pub multi_select: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionArg {
    /// 1 to 5 words.
    #[schemars(length(min = 1))]
    pub label: String,
    /// What this choice means, or its trade-offs.
    pub description: Option<String>,
}

impl From<QuestionArg> for Question {
    fn from(q: QuestionArg) -> Question {
        Question {
            header: q.header.unwrap_or_default().trim().to_string(),
            question: q.question,
            options: q
                .options
                .unwrap_or_default()
                .into_iter()
                .map(|o| QuestionOption {
                    label: o.label.trim().to_string(),
                    description: o.description.unwrap_or_default(),
                })
                .collect(),
            multi_select: q.multi_select.unwrap_or(false),
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitArgs {
    /// Task ID.
    pub id: String,
    /// Seconds to wait, 0 to 300. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitTasksArgs {
    /// Task IDs to wait on, for example `["api#3", "api#7"]`.
    #[schemars(length(min = 1))]
    pub ids: Vec<String>,
    /// Seconds to wait, 0 to 300. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateCommentArgs {
    /// Task ID, for example `api#12`.
    pub id: String,
    /// Comment ID from `get_task`, for example `3`.
    pub comment_id: i64,
    /// New text. Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub body: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommentIdArgs {
    /// Task ID, for example `api#12`.
    pub id: String,
    /// Comment ID from `get_task`, for example `3`.
    pub comment_id: i64,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttachmentArgs {
    /// Task ID, for example `api#12`.
    pub id: String,
    /// Attachment ID from `get_task`, for example `3`.
    pub attachment_id: i64,
}

fn err(e: Error) -> String {
    format!("error: {e}")
}

/// The name of the client agent, from `clientInfo.name`. An empty name is `agent`.
/// A name that is not valid gives an error (`Actor::agent`).
fn agent_name(peer: &Peer<RoleServer>) -> Result<String, String> {
    let name = peer.peer_info().map(|info| info.client_info.name.clone()).unwrap_or_default();
    let name = if name.trim().is_empty() { "agent".into() } else { name };
    Actor::agent(&name).map(|actor| actor.name().to_string()).map_err(err)
}

/// Replaces the `is:mine` and `owner:me` tokens with `owner:"<agent>"`.
/// The replacement works on tokens, not on substrings: `xis:mine` does not change.
/// The name is in double quotes, thus a name with spaces stays one token.
fn replace_mine(query: &str, agent: &str) -> String {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in query.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                cur.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
        .into_iter()
        .map(|t| {
            let (dash, name) = match t.strip_prefix('-') {
                Some(rest) => ("-", rest),
                None => ("", t.as_str()),
            };
            if name == "is:mine" || name == "owner:me" { format!("{dash}owner:\"{agent}\"") } else { t }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl KartaroMcp {
    pub fn new(db_path: PathBuf, cwd: PathBuf) -> Result<KartaroMcp, Error> {
        let mut svc = Service::open(&db_path)?;
        // Save the folder of the agent as the repo folder of its project, for "Run agent" (A-21).
        svc.remember_repo_path(&cwd)?;
        Ok(KartaroMcp { db_path, cwd, svc: Arc::new(Mutex::new(svc)), remembered: Arc::default() })
    }

    fn with<T>(&self, f: impl FnOnce(&mut Service) -> Result<T, Error>) -> Result<T, String> {
        let mut svc = self.svc.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut svc).map_err(err)
    }

    /// The reply with a full task. The first task of a project in this connection also has the memory of the
    /// project (P-43).
    fn detail(&self, svc: &Service, reference: &str) -> Result<Reply<DetailOut>, Error> {
        let d = svc.task_detail(reference)?;
        let mut text = format::task_detail(&d);
        let mut memory = None;
        let mut seen = self.remembered.lock().unwrap_or_else(|p| p.into_inner());
        if !seen.contains(&d.task.project_id) {
            let notes = svc.memory(&d.task.project)?;
            if !notes.is_empty() {
                text += &format!("\n\n{}", format::memory(&d.task.project, &notes));
                memory = Some(MemoryOut::new(&d.task.project, &notes));
            }
            seen.insert(d.task.project_id);
        }
        Ok(Reply::new(text, DetailOut { task: Some(TaskFull::from(&d)), memory, message: None }))
    }

    /// Waits for the human answer on a separate connection, so the wait does not block other tools.
    async fn wait(&self, id: String, timeout_s: Option<u64>) -> ToolResult<DecisionOut> {
        let limit = wait_time(timeout_s);
        let path = self.db_path.clone();
        let reference = id.clone();
        let end = tokio::task::spawn_blocking(move || -> Result<WaitEnd, String> {
            Service::open(&path).map_err(err)?.wait_for_decision(&reference, limit).map_err(err)
        })
        .await
        .map_err(|e| format!("error: {e}"))??;
        let text = match &end {
            WaitEnd::Answer(question, answer) => format::decision(&id, question, answer),
            WaitEnd::NoQuestion => format::no_question(&id),
            WaitEnd::Timeout => format!(
                "no answer after {}s; {id} waits in awaiting_human; call wait_for_decision",
                limit.unwrap_or_default().as_secs()
            ),
            WaitEnd::Left => format::left_awaiting_human(&id),
        };
        let data = DecisionOut::new(id, &end, &text);
        Ok(Reply::new(text, data))
    }

    /// Waits until all the tasks changed status, or the limit. Uses a separate connection, like `wait`.
    async fn wait_tasks(&self, ids: Vec<String>, timeout_s: Option<u64>) -> ToolResult<WaitedOut> {
        if ids.is_empty() {
            return Err("give at least one task ID".into());
        }
        let limit = wait_time(timeout_s);
        let path = self.db_path.clone();
        let results = tokio::task::spawn_blocking(move || -> Result<Vec<(String, Status, Option<Status>)>, String> {
            let svc = Service::open(&path).map_err(err)?;
            let mut waiting = Vec::new();
            let mut checkpoints = Vec::new();
            for id in &ids {
                match svc.status_checkpoint(id) {
                    Ok((t, cursor)) => {
                        if !checkpoints.iter().any(|&(id, _)| id == t.id) {
                            checkpoints.push((t.id, cursor));
                            waiting.push((t.reference, t.status, None));
                        }
                    }
                    Err(Error::NotFound(_)) => return Err(format!("{id} not found")),
                    Err(e) => return Err(err(e)),
                }
            }
            let end = limit.map(|limit| std::time::Instant::now() + limit);
            let mut watch = svc.watch();
            let mut version = -1;
            loop {
                if waiting.iter().all(|(_, _, new)| new.is_some()) {
                    break;
                }
                let left = end.map(|end| end.saturating_duration_since(std::time::Instant::now()));
                let v = svc.wait_change(&mut watch, version, left).map_err(err)?;
                if v != version {
                    version = v;
                    for ((_, _, new), &(id, cursor)) in waiting.iter_mut().zip(&checkpoints) {
                        if new.is_none() {
                            *new = svc.status_after(id, cursor).map_err(err)?;
                        }
                    }
                }
                if end.is_some_and(|end| std::time::Instant::now() >= end) {
                    break;
                }
            }
            Ok(waiting)
        })
        .await
        .map_err(|e| format!("error: {e}"))??;
        Ok(Reply::new(format::waited_tasks(&results), WaitedOut::new(&results)))
    }

    fn project(&self, svc: &Service, key: Option<&str>) -> Result<Project, Error> {
        match key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => svc.project(k),
            None => svc.resolve_project(&self.cwd)?.ok_or_else(|| {
                Error::NotFound(format!(
                    "no project is linked to {}. Pass project, or ask the human to run `kartaro project link <key>` in this repo",
                    self.cwd.display()
                ))
            }),
        }
    }
}

#[tool_router]
impl KartaroMcp {
    #[tool(
        description = "The task the human has open in the Kartaro GUI. Use it when the human says \"this task\" or asks what you think without a reference. Returns \"the human is looking at api#12\" or \"no card open\".",
        output_schema = schema_for_output::<FocusOut>()
    )]
    async fn focus(&self) -> ToolResult<FocusOut> {
        // The socket read blocks. It runs on a thread, so the other tools continue.
        let path = kartaro_core::db::gui_socket_path();
        let reference = tokio::task::spawn_blocking(move || gui_focus_at(&path)).await.unwrap_or(None);
        Ok(Reply::new(format::focus(reference.as_deref()), FocusOut { id: reference }))
    }

    #[tool(
        description = "List projects: key, open task count, linked repos. `*` marks the project of the current repo.",
        output_schema = schema_for_output::<ProjectsOut>()
    )]
    async fn list_projects(&self) -> ToolResult<ProjectsOut> {
        self.with(|svc| {
            let current = svc.resolve_project(&self.cwd)?.map(|p| p.id);
            let projects = svc.list_projects()?;
            let list = projects.iter().map(|p| ProjectOut::new(p, Some(p.id) == current)).collect();
            let lines: Vec<String> = projects
                .iter()
                .map(|p| {
                    let mark = if Some(p.id) == current { "*" } else { " " };
                    format!("{mark}{} \"{}\" open:{} repos:{}", p.key, p.name, p.open_tasks, p.repos.join(","))
                })
                .collect();
            let text = if lines.is_empty() { "no projects".into() } else { lines.join("\n") };
            Ok(Reply::new(text, ProjectsOut { projects: list }))
        })
    }

    #[tool(
        description = "Claim the next task and move it to doing. Order: priority, then board order. Skips human-only and waiting tasks. An optional query limits the selection with the search syntax. Returns the full task.",
        output_schema = schema_for_output::<DetailOut>()
    )]
    async fn next_task(&self, peer: Peer<RoleServer>, Parameters(args): Parameters<NextArgs>) -> ToolResult<DetailOut> {
        let agent = agent_name(&peer)?;
        let query = args.query.as_deref().map(str::trim).filter(|q| !q.is_empty()).unwrap_or("");
        let filter = replace_mine(query, &agent);
        self.with(|svc| {
            let p = self.project(svc, args.project.as_deref())?;
            match svc.next_task(&agent, p.id, &filter) {
                Ok(Some(t)) => self.detail(svc, &t.reference),
                Ok(None) if query.is_empty() => Ok(DetailOut::no_task(format!("no task ready in {}", p.key))),
                Ok(None) => Ok(DetailOut::no_task(format!("no task ready in {} for {query}", p.key))),
                // A paused project and the WIP limit are replies, not errors, for the agent.
                Err(e @ (Error::Paused(_) | Error::WipLimit { .. })) => Ok(DetailOut::no_task(e.to_string())),
                Err(e) => Err(e),
            }
        })
    }

    #[tool(
        description = "List tasks, one line each. Uses the board search syntax. `is:mine` and `owner:me` mean tasks owned by you.",
        output_schema = schema_for_output::<TasksOut>()
    )]
    async fn list_tasks(&self, peer: Peer<RoleServer>, Parameters(args): Parameters<ListArgs>) -> ToolResult<TasksOut> {
        let agent = agent_name(&peer)?;
        self.with(|svc| {
            let pid = match args.project.as_deref().map(str::trim) {
                Some("*") => None,
                key => Some(self.project(svc, key)?.id),
            };
            let query = args.query.as_deref().filter(|q| !q.trim().is_empty()).unwrap_or("is:open");
            let query = replace_mine(query, &agent);
            let limit = args.limit.unwrap_or(LIST_LIMIT);
            let tasks = svc.list_tasks(pid, &query, Some(limit))?;
            let mut more = 0;
            let mut lines: Vec<String> = tasks.iter().map(format::task_line).collect();
            if lines.len() == limit {
                // The list is cut: say how many tasks the query does not show.
                more = svc.count_tasks(pid, &query)?.saturating_sub(lines.len());
                if more > 0 {
                    lines.push(format!("... {more} more; add a query"));
                }
            }
            let text = if lines.is_empty() { "no tasks".into() } else { lines.join("\n") };
            let tasks = tasks.iter().map(TaskOut::from).collect();
            Ok(Reply::new(text, TasksOut { tasks, more: i64::try_from(more).unwrap_or(i64::MAX) }))
        })
    }

    #[tool(
        description = "Get one task with description and comments.",
        output_schema = schema_for_output::<DetailOut>()
    )]
    async fn get_task(&self, Parameters(args): Parameters<IdArg>) -> ToolResult<DetailOut> {
        self.with(|svc| self.detail(svc, &args.id))
    }

    #[tool(
        description = "Suggest one short note for the memory of the project. The human accepts it, then each agent reads it. Use it for a decision of the human or a rule that the repository does not say and that later tasks need. Do not send passwords, the state of a task, or what the code already shows.",
        output_schema = schema_for_output::<NoteSent>()
    )]
    async fn remember(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<RememberArgs>,
    ) -> ToolResult<NoteSent> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            let p = self.project(svc, args.project.as_deref())?;
            svc.add_note(&actor, &p.key, &args.note)?;
            let text = format!("the note waits for the human in {}", p.key);
            Ok(Reply::new(text.clone(), NoteSent { project: p.key, message: text }))
        })
    }

    #[tool(
        description = "Read the memory of the project: the decisions and rules that the human accepted. The first task that you read has it already.",
        output_schema = schema_for_output::<MemoryOut>()
    )]
    async fn get_memory(&self, Parameters(args): Parameters<MemoryArgs>) -> ToolResult<MemoryOut> {
        self.with(|svc| {
            let p = self.project(svc, args.project.as_deref())?;
            let notes = svc.memory(&p.key)?;
            Ok(Reply::new(format::memory(&p.key, &notes), MemoryOut::new(&p.key, &notes)))
        })
    }

    #[tool(
        description = "Create a task in todo or backlog.",
        output_schema = schema_for_output::<TaskReply>()
    )]
    async fn create_task(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<CreateArgs>,
    ) -> ToolResult<TaskReply> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let status = args.status.map(Status::from);
        let priority = match args.priority.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(p) => Some(parse_priority(p).map_err(err)?),
        };
        self.with(|svc| {
            let p = self.project(svc, args.project.as_deref())?;
            let new = NewTask {
                title: args.title,
                description: args.description.unwrap_or_default(),
                tags: args.tags.unwrap_or_default(),
                priority,
                status,
                waits_on: args.waits_on.unwrap_or_default(),
                human: false,
                steps: args.steps.unwrap_or_default().into_iter().map(Step::from).collect(),
                parent: args.parent.filter(|p| !p.trim().is_empty()),
            };
            let task = svc.create_task(&actor, &p.key, new)?;
            Ok(TaskReply::reply(format!("created {}", format::task_line(&task)), &task))
        })
    }

    #[tool(
        description = "Change a task and add a comment in one atomic call. Use status review when your work is done, with code: the commits of this task (also on a branch with other work), or branch and base. In a project linked to a repo, review needs new code or code none: true. When the project has a check command, the move to review runs it in your folder first; on a failure the task does not move and you get the end of the output. Use status todo to give the task back.",
        output_schema = schema_for_output::<TaskReply>()
    )]
    async fn update_task(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<UpdateArgs>,
    ) -> ToolResult<TaskReply> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let priority = match args.priority.as_deref().map(str::trim) {
            None => None,
            Some("none") | Some("") => Some(None),
            Some(p) => Some(Some(parse_priority(p).map_err(err)?)),
        };
        let up = TaskUpdate {
            // Only a human selects the agent of a card (P-41).
            agent: None,
            status: args.status.map(Status::from),
            comment: args.comment,
            title: args.title,
            description: args.description,
            tags: args.tags,
            priority,
            waits_on: args.waits_on,
            human: None,
            steps: args.steps.map(|list| list.into_iter().map(Step::from).collect()),
            position: None,
            code: None,
            notes: Vec::new(),
            resolve_notes: args.resolve_notes.unwrap_or_default(),
            parent: args.parent.map(|p| Some(p).filter(|p| !p.trim().is_empty())),
            check: None,
        };
        // The service lock does not wait for git: read the code before the lock.
        let code = match args.code.map(CodeArg::spec).transpose().map_err(err)? {
            None => None,
            Some(None) => Some(CodeChange::None),
            Some(Some(spec)) => {
                let dir = self.cwd.clone();
                let last = self.with(|svc| svc.last_round_range(&args.id))?;
                let read = move || {
                    let mut snap = repo::snapshot(&dir, &spec)?;
                    snap.since = last.and_then(|last| repo::since(&dir, &last, &snap));
                    Ok::<_, Error>(snap)
                };
                let snap = tokio::task::spawn_blocking(read).await.map_err(|e| format!("error: {e}"))?.map_err(err)?;
                Some(CodeChange::Round(snap))
            }
        };
        let mut up = TaskUpdate { code, ..up };
        // The check of the project runs before the lock (P-29). A failure does not move the card.
        if let Some((command, timeout)) = self.with(|svc| svc.check_for(&actor, &args.id, &up))? {
            let dir = self.cwd.clone();
            let outcome = tokio::task::spawn_blocking(move || check::run(&dir, &command, timeout))
                .await
                .map_err(|e| format!("error: {e}"))?;
            if !outcome.passed {
                self.with(|svc| svc.record_check_failure(&actor, &args.id, &outcome))?;
                return Err(format!("error: {}", outcome.report()));
            }
            up.check = Some(outcome.secs);
        }
        // The service lock does not wait for the disk: read the files before the lock.
        let files = args
            .attachments
            .unwrap_or_default()
            .into_iter()
            .map(|p| Service::read_attachment(Path::new(&p)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        self.with(|svc| {
            // The change and the files go in one transaction. A bad change changes nothing.
            let task = svc.update_task_with_files(&actor, &args.id, up, &files)?;
            Ok(TaskReply::reply(format::task_line(&task), &task))
        })
    }

    #[tool(
        description = "Give the verdict of your code review. Use it only when Kartaro started you to review the task. approve: the task stays in review for the human. changes: the task goes back to the author when the project permits it, else it stays in review with your comment.",
        output_schema = schema_for_output::<TaskReply>()
    )]
    async fn review_task(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<ReviewArgs>,
    ) -> ToolResult<TaskReply> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let verdict = Verdict::from(args.verdict);
        self.with(|svc| {
            let task = svc.review_task(&actor, &args.id, verdict, &args.comment)?;
            Ok(TaskReply::reply(format::task_line(&task), &task))
        })
    }

    #[tool(
        description = "Send the draft of a plan. Use it only when Kartaro started you to make a plan. No task is created: the human changes and approves the draft. A second call replaces the whole draft.",
        output_schema = schema_for_output::<PlanSent>()
    )]
    async fn propose_plan(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<PlanArgs>,
    ) -> ToolResult<PlanSent> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let items = args.tasks.into_iter().map(plan_item).collect::<Result<Vec<_>, _>>()?;
        self.with(|svc| {
            let plan = svc.propose_plan(&actor, args.plan, args.summary.as_deref(), &items)?;
            let task_count = plan.items.len();
            let text = format!("plan {} has {task_count} tasks and waits for the human", plan.id);
            Ok(Reply::new(text.clone(), PlanSent { plan: plan.id, task_count, message: text }))
        })
    }

    #[tool(
        description = "Read a plan: the goal, the decisions, the draft with the changes of the human, and the comments of the human. Call it when the human asks for changes to your plan, or to see the whole plan of your task.",
        output_schema = schema_for_output::<PlanOut>()
    )]
    async fn get_plan(&self, Parameters(args): Parameters<GetPlanArgs>) -> ToolResult<PlanOut> {
        self.with(|svc| {
            let plan = svc.plan(args.plan)?;
            Ok(Reply::new(format::plan(&plan), PlanOut::from(&plan)))
        })
    }

    #[tool(
        description = "Renew the lease of a task you own. Call it while you work on a long task. Without a signal for 2 hours, the task shows a no-signal warning.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn heartbeat(&self, peer: Peer<RoleServer>, Parameters(args): Parameters<IdArg>) -> ToolResult<TaskDone> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            let t = svc.heartbeat(&actor, &args.id)?;
            let text = format::heartbeat(&t.reference);
            Ok(TaskDone::reply(t.reference, None, None, text))
        })
    }

    #[tool(
        description = "Add one short line to the work log of a task. Use it for the steps of the work, separate from comments. The log is append-only.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn log(&self, peer: Peer<RoleServer>, Parameters(args): Parameters<LogArgs>) -> ToolResult<TaskDone> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            svc.add_log(&actor, &args.id, &args.text)?;
            let text = format::logged(&args.id);
            Ok(TaskDone::reply(args.id, None, None, text))
        })
    }

    #[tool(
        description = "Ask the human 1 to 4 questions about a task you own (status doing), like a question tool of your harness. The task moves to awaiting_human and the human answers in the Kartaro board. Blocks until the answer or timeout_s (0 waits with no limit). After the answer, the task is back in doing. On timeout, the task stays in awaiting_human: call wait_for_decision.",
        output_schema = schema_for_output::<DecisionOut>()
    )]
    async fn ask_human(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<AskArgs>,
    ) -> ToolResult<DecisionOut> {
        let agent = agent_name(&peer)?;
        let questions: Vec<Question> = args.questions.into_iter().map(Question::from).collect();
        let reference = self.with(|svc| Ok(svc.ask_human(&agent, &args.id, &questions)?.reference))?;
        self.wait(reference, args.timeout_s).await
    }

    #[tool(
        description = "Wait for the human answer to your last ask_human. Returns the answer at once when the human already answered. Use it also after ask_human ended without the answer, for example when your client ended the call. Blocks up to timeout_s (0 waits with no limit). When the answer comes, the task is back in doing.",
        output_schema = schema_for_output::<DecisionOut>()
    )]
    async fn wait_for_decision(&self, Parameters(args): Parameters<WaitArgs>) -> ToolResult<DecisionOut> {
        self.wait(args.id, args.timeout_s).await
    }

    #[tool(
        description = "Wait until all the tasks change status, or timeout_s (0 waits with no limit). Use it to wait on other tasks. One line for each task: `api#7 doing→review` or `api#7 timeout`.",
        output_schema = schema_for_output::<WaitedOut>()
    )]
    async fn wait_for_tasks(&self, Parameters(args): Parameters<WaitTasksArgs>) -> ToolResult<WaitedOut> {
        self.wait_tasks(args.ids, args.timeout_s).await
    }

    #[tool(
        description = "Edit one of your note comments on a task. Use the comment id from get_task. Question and answer comments do not change.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn update_comment(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<UpdateCommentArgs>,
    ) -> ToolResult<TaskDone> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            let c = svc.update_comment(&actor, &args.id, args.comment_id, &args.body)?;
            let text = format::comment_changed(&args.id, c.id, "updated");
            Ok(TaskDone::reply(args.id, Some(c.id), None, text))
        })
    }

    #[tool(
        description = "Delete one of your note comments on a task. Use the comment id from get_task. Question and answer comments do not change.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn delete_comment(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<CommentIdArgs>,
    ) -> ToolResult<TaskDone> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            svc.delete_comment(&actor, &args.id, args.comment_id)?;
            let text = format::comment_changed(&args.id, args.comment_id, "deleted");
            Ok(TaskDone::reply(args.id, Some(args.comment_id), None, text))
        })
    }

    #[tool(
        description = "Delete an attachment of a task. Use the attachment id from get_task. Any agent can delete an attachment.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn delete_attachment(&self, Parameters(args): Parameters<AttachmentArgs>) -> ToolResult<TaskDone> {
        self.with(|svc| {
            svc.delete_attachment(&args.id, args.attachment_id)?;
            let text = format::attachment_deleted(&args.id, args.attachment_id);
            Ok(TaskDone::reply(args.id, None, Some(args.attachment_id), text))
        })
    }
}

/// Sends `focus` on the GUI socket `path` and reads the reply line (G-47).
/// `None` when the GUI is closed, the socket is absent or no card dialog is open.
fn gui_focus_at(path: &std::path::Path) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    let mut stream = UnixStream::connect(path).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream.write_all(b"focus\n").ok()?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).ok()?;
    let reference = line.trim();
    (!reference.is_empty()).then(|| reference.to_string())
}

#[tool_handler(
    name = "kartaro",
    instructions = "Kartaro is the task board you share with humans. Work loop: next_task claims a task (status doing). If the task has steps, mark each one done with update_task (steps) as soon as you finish it, and write a short line with log when you start a new part: the human sees them on the card. Comment on progress with update_task. If you need a human decision, call ask_human: it shows your questions on the card and blocks until the answer (on timeout or when your client ends the call, call wait_for_decision). Ask only what you cannot decide; give options when there are clear choices. When done, set status review (humans approve) and send code: the commits of the task, or a branch with its base, or none: true when there is no code. If the project has a check command, that move runs it first and fails when the check fails: fix the code and try again. Never take tasks marked human. The first task of a project shows its memory: follow it. Suggest a new note with remember when the human decides something that later tasks need. The project comes from the current git repo; pass project only to override. To open a task in the board for the human, print `kartaro open <id>`. Call focus to know the task the human has open in the board."
)]
impl rmcp::ServerHandler for KartaroMcp {}

/// Runs the MCP server on stdin/stdout until the client closes it.
pub fn serve_stdio(db_path: PathBuf) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let server = KartaroMcp::new(db_path, cwd)?;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = rt.block_on(async move {
        let running = server.serve(rmcp::transport::stdio()).await?;
        running.waiting().await?;
        Ok(())
    });
    // A drop of the runtime waits for the blocking waits (`timeout_s: 0` has no limit).
    // When the client closes stdin, the process stops after one second.
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_returns_none_when_the_socket_is_absent() {
        let path = std::env::temp_dir().join("kartaro-test-no-socket.sock");
        let _ = std::fs::remove_file(&path);
        assert_eq!(gui_focus_at(&path), None);
    }

    #[test]
    fn focus_reads_the_reply_line() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        let path = std::env::temp_dir().join(format!("kartaro-test-focus-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "focus");
            stream.write_all(b"api#12\n").unwrap();
        });
        assert_eq!(gui_focus_at(&path), Some("api#12".into()));
        server.join().unwrap();
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn replace_mine_keeps_a_name_with_spaces_in_one_token() {
        assert_eq!(
            replace_mine("is:mine -owner:me tag:x", "claude code"),
            "owner:\"claude code\" -owner:\"claude code\" tag:x"
        );
        assert_eq!(replace_mine("owner:claude", "claude"), "owner:claude");
        assert_eq!(replace_mine("is:mine OR no:owner", "claude"), "owner:\"claude\" OR no:owner");
    }
}
