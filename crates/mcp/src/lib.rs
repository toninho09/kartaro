//! kartaro-mcp: the MCP server for agents.
//!
//! The server talks stdio. It opens the same SQLite file as the GUI.
//! Each reply has a compact text and the same data as structured content.
//! Doc: docs/mcp/tools.md
//! Doc: docs/mcp/flows.md

mod format;
mod output;
mod schema;
#[cfg(test)]
mod scope_tests;
mod socket;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kartaro_core::ToolProfile;
use kartaro_core::acp::TalkTools;
use kartaro_core::{
    Actor, AgentChoice, Answer, CardRead, CardView, CodeChange, CodeSpec, CoordinatorNoteChange, Error,
    MAX_HEADER_CHARS, MAX_NOTE_CHARS, MAX_NOTES, MAX_OPTIONS, MAX_PLAN_ITEMS, MAX_QUESTIONS, MAX_STEPS, MAX_TEXT_BYTES,
    MemberChange, MemberDraft, MemberOutcome, NewTask, PlanDep, PlanOp, Project, Question, QuestionOption, ReviewPoint,
    RoundCheck, Service, Severity, Status, Steer, Step, TalkAnswer, TalkQuestion, TaskUpdate, Verdict, WaitEnd, check,
    check_questions, parse_priority, repo,
};
use kartaro_core::{gui_client, journal};
use output::{
    BranchOut, ChatOut, DecisionOut, DetailOut, FocusOut, MemoryOut, MyMemoryOut, NoteSent, PlanOut, PlanSent,
    PlanStarted, ProjectOut, ProjectsOut, Reply, TaskDone, TaskFull, TaskOut, TaskReply, TasksOut, TeamChangeOut,
    WaitedOut,
};
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, Implementation, JsonObject, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{Peer, RoleServer, ServiceExt, tool, tool_handler, tool_router};
use serde::Deserialize;

pub use format::{task_detail, task_line};
pub use socket::{SOCKET_VAR, Sandbox, relay, serve_sandbox, socket_path};

mod args;
mod share;

pub use args::{
    AnswerArg, AnswerQuestionArgs, AskArgs, AskChatArgs, CardPointArg, CodeArg, CoordinatorMemoryArgs, CreateArgs,
    CreateStatusArg, DecidePlanArgs, DecisionArg, DetailArgs, GetPlanArgs, IdArg, ListArgs, LogArgs, ManageMemberArgs,
    MemberAgentArg, MemberArg, MemberEditArg, MemoryArgs, MyMemoryArgs, NextArgs, NoteChangeArg, OptionArg, PlanArgs,
    PlanOpArg, PlanTaskArg, PointArg, QuestionArg, RememberArgs, ReviewArgs, ReviewPlanArgs, ReviseDraftArgs,
    SeverityArg, StartPlanArgs, SteerArg, SteerTaskArgs, StepArg, UpdateArgs, UpdateStatusArg, VerdictArg, WaitArgs,
    WaitChatArgs, WaitTasksArgs,
};
use args::{FileArg, ProposePlanChangeArgs};
use share::Copies;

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
    /// The projects whose memory this connection got already.
    remembered: Arc<Mutex<HashSet<i64>>>,
    profile: ToolProfile,
    chat: Option<Talk>,
    /// The member of the team of the agent, and the tools with `my_memory`.
    member: Option<(i64, Arc<ToolRouter<KartaroMcp>>)>,
    /// The agent is in a sandbox, and this server is not: it opens no path that the agent sends.
    remote: bool,
    /// The only project of an agent in a sandbox (M-42).
    scope: Option<String>,
    /// The folder of the copies of the attachments, and its path in the sandbox.
    copies: Option<Copies>,
}

/// The conversation of this server and the tools that it adds.
#[derive(Clone)]
struct Talk {
    chat: Chat,
    tools: TalkTools,
    router: Arc<ToolRouter<KartaroMcp>>,
}

/// The conversation of the agent, with its ID. `TalkTools` selects the tools that the server gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chat {
    /// The server has only the tools of the conversation. The agent has the board tools from its own settings.
    Only(i64),
    /// The server has the tools of the conversation and the board tools.
    Also(i64),
}

/// The default maximum number of tasks of `list_tasks`.
const LIST_LIMIT: usize = 200;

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

/// A question is about one card or about one plan.
fn one_target(id: Option<&str>, plan: Option<i64>, run: Option<i64>) -> Result<(), String> {
    match plan {
        Some(_) if id.is_some() => Err("error: give id or plan, not both".into()),
        Some(_) if run.is_some() => Err("error: run is for the review of a card, not for a plan".into()),
        _ => Ok(()),
    }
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
        Ok(KartaroMcp {
            db_path,
            cwd,
            svc: Arc::new(Mutex::new(svc)),
            remembered: Arc::default(),
            profile: ToolProfile::All,
            chat: None,
            member: None,
            remote: false,
            scope: None,
            copies: None,
        })
    }

    /// The same server with the board tools of `profile`. Call it before `with_chat` and `with_member`.
    pub fn with_profile(self, profile: ToolProfile) -> KartaroMcp {
        KartaroMcp { profile, ..self }
    }

    /// The same server with the tools of a conversation.
    pub fn with_chat(self, chat: Option<Chat>) -> Result<KartaroMcp, Error> {
        let Some(chat) = chat else { return Ok(self) };
        let (Chat::Only(id) | Chat::Also(id)) = chat;
        let tools = {
            let svc = self.svc.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            TalkTools { coordinator: svc.is_coordinator(id)?, ..TalkTools::of(&svc.session(id)?) }
        };
        let router = Arc::new(schema::talk_router(matches!(chat, Chat::Also(_)).then_some(self.profile), tools));
        Ok(KartaroMcp { chat: Some(Talk { chat, tools, router }), ..self })
    }

    /// The same server with `my_memory`, when `member` is a member of a team that is not archived.
    /// A server with only the tools of a conversation does not get it: the agent has a board server too.
    pub fn with_member(self, member: Option<i64>) -> KartaroMcp {
        if matches!(&self.chat, Some(Talk { chat: Chat::Only(_), .. })) {
            return self;
        }
        let member = member.filter(|&id| {
            let svc = self.svc.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            svc.member(id).is_ok_and(|member| member.archived_at.is_none())
        });
        let Some(id) = member else { return self };
        let router = Arc::new(schema::with_member_tools(self.router().clone()));
        KartaroMcp { member: Some((id, router)), ..self }
    }

    /// The server for an agent in a sandbox (M-41), limited to `project`, else to the project of the
    /// folder (M-42).
    fn sandboxed(self, project: Option<&str>) -> Result<KartaroMcp, Error> {
        let key = {
            let mut svc = self.svc.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let key = match project {
                Some(key) => key.to_string(),
                None => self.project(&svc, None)?.key,
            };
            svc.restrict(&key)?;
            key
        };
        Ok(KartaroMcp { remote: true, scope: Some(key), ..self })
    }

    /// Puts a copy of each attachment that a reply names in `folder`, which the sandbox shows at `shown`.
    fn sharing(self, folder: PathBuf, shown: PathBuf) -> KartaroMcp {
        KartaroMcp { copies: Some(Copies { folder, shown }), ..self }
    }

    /// A separate connection for a wait, with the same limit.
    fn connection(path: &Path, scope: Option<&str>) -> Result<Service, String> {
        let mut svc = Service::open(path).map_err(err)?;
        if let Some(key) = scope {
            svc.restrict(key).map_err(err)?;
        }
        Ok(svc)
    }

    fn router(&self) -> &ToolRouter<KartaroMcp> {
        let tools = self.chat.as_ref().map_or_else(|| schema::router(self.profile), |talk| &talk.router);
        self.member.as_ref().map_or(tools, |(_, router)| router)
    }

    fn chat_id(&self) -> Result<i64, String> {
        match self.chat.as_ref().map(|talk| talk.chat) {
            Some(Chat::Only(id) | Chat::Also(id)) => Ok(id),
            None => Err("error: this server has no conversation".into()),
        }
    }

    /// Waits for the answer in the conversation, like `wait`.
    async fn wait_chat(&self, question: i64, timeout_s: Option<u64>) -> ToolResult<ChatOut> {
        let end = self.chat_answer(question, timeout_s).await?;
        let text = format::chat_answer(question, &end, wait_time(timeout_s).unwrap_or_default().as_secs());
        let data = ChatOut::new(question, &end, &text);
        Ok(Reply::new(text, data))
    }

    async fn chat_answer(&self, question: i64, timeout_s: Option<u64>) -> Result<TalkAnswer, String> {
        let (session, limit, path) = (self.chat_id()?, wait_time(timeout_s), self.db_path.clone());
        let scope = self.scope.clone();
        tokio::task::spawn_blocking(move || {
            Self::connection(&path, scope.as_deref())?.wait_for_answer(session, question, limit).map_err(err)
        })
        .await
        .map_err(|e| format!("error: {e}"))?
    }

    fn with<T>(&self, f: impl FnOnce(&mut Service) -> Result<T, Error>) -> Result<T, String> {
        let mut svc = self.svc.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut svc).map_err(err)
    }

    /// The reply with a full task. The first task of a project in this connection also has the memory of the
    /// project. With `run`, the run of a reviewer that reviewed the card before, the reply has the changes
    /// since the code round that the reviewer read last. With `since`, it has only what is new, and with
    /// `comments` only these comments.
    fn detail(&self, svc: &Service, args: DetailArgs) -> Result<Reply<DetailOut>, Error> {
        let DetailArgs { id: reference, run, since, comments } = args;
        let reference = reference.as_str();
        let changes_since = match run {
            Some(run) => svc.run_changes_since(reference, run)?,
            None => None,
        };
        let read = match (since, comments) {
            (Some(_), Some(_)) => return Err(Error::Invalid("send `since` or `comments`, not the two".into())),
            (Some(since), None) => CardRead::Since(since),
            (None, Some(ids)) => CardRead::Comments(ids),
            (None, None) => CardRead::Recent { reviewed: changes_since.as_ref().map(|c| c.base_round) },
        };
        let view = CardView::new(svc.task_detail(reference)?, &read)?;
        let d = &view.detail;
        if let CardRead::Comments(_) = read {
            let text = format::task_detail(&view, &[]);
            return Ok(Reply::new(
                text,
                DetailOut { task: Some(TaskFull::new(&view, Vec::new())), ..Default::default() },
            ));
        }
        let branch = svc.card_branch(reference)?;
        let dependencies = match read {
            CardRead::Since(_) => Vec::new(),
            _ => svc.dependency_results(d.task.id)?,
        };
        let mut text = format::task_detail(&view, &dependencies);
        if let Some((name, base)) = &branch {
            text += &format!("\n\nbranch: {name} (base {base})");
        }
        if let Some(c) = &changes_since {
            text += &format!("\n\n{}", format::changes_since(c));
        }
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
        let history = svc.review_history(reference)?;
        if let Some(history) = &history {
            text += &format!("\n\n{}", format::review_history(&d.task.project, history));
        }
        let review_history = history.map(Into::into);
        Ok(Reply::new(
            text,
            DetailOut {
                task: Some(TaskFull::new(&view, dependencies)),
                branch: branch.map(|(name, base)| BranchOut { name, base }),
                memory,
                review_history,
                changes_since: changes_since.as_ref().map(Into::into),
                message: None,
            },
        ))
    }

    /// Waits for the human answer on a separate connection, so the wait does not block other tools.
    async fn wait(&self, id: String, timeout_s: Option<u64>) -> ToolResult<DecisionOut> {
        let limit = wait_time(timeout_s);
        let path = self.db_path.clone();
        let reference = id.clone();
        let scope = self.scope.clone();
        let (end, task) = tokio::task::spawn_blocking(move || -> Result<(WaitEnd, kartaro_core::Task), String> {
            let mut svc = Self::connection(&path, scope.as_deref())?;
            let end = svc.wait_for_decision(&reference, limit).map_err(err)?;
            let task = svc.task(&reference).map_err(err)?;
            Ok((end, task))
        })
        .await
        .map_err(|e| format!("error: {e}"))??;
        let text = match &end {
            WaitEnd::Answer(question, answer) => {
                format!("{}\n{}", format::decision(&id, question, answer), format::next_step(&task))
            }
            WaitEnd::NoQuestion => format::no_question(&id),
            WaitEnd::Timeout => format!(
                "no answer after {}s; {id} waits in awaiting_human; call wait_for_decision",
                limit.unwrap_or_default().as_secs()
            ),
            WaitEnd::Left => format!("{}. {}", format::left_awaiting_human(&id), format::next_step(&task)),
        };
        let data = DecisionOut::new(id, &end, &text, task.status);
        Ok(Reply::new(text, data))
    }

    /// `wait` for a question about a plan.
    async fn wait_plan(&self, plan: i64, timeout_s: Option<u64>) -> ToolResult<DecisionOut> {
        let limit = wait_time(timeout_s);
        let (path, scope) = (self.db_path.clone(), self.scope.clone());
        let question = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let mut svc = Self::connection(&path, scope.as_deref())?;
            svc.wait_for_plan_answer(plan, limit).map_err(err)
        })
        .await
        .map_err(|e| format!("error: {e}"))??;
        let text = format::plan_decision(plan, question.as_ref());
        let data = DecisionOut::plan(plan, question.as_ref(), &text);
        Ok(Reply::new(text, data))
    }

    /// Waits until all the tasks changed status, or the limit. Uses a separate connection, like `wait`.
    async fn wait_tasks(&self, ids: Vec<String>, timeout_s: Option<u64>) -> ToolResult<WaitedOut> {
        if ids.is_empty() {
            return Err("give at least one task ID".into());
        }
        let limit = wait_time(timeout_s);
        let (path, scope) = (self.db_path.clone(), self.scope.clone());
        let results = tokio::task::spawn_blocking(move || -> Result<Vec<(String, Status, Option<Status>)>, String> {
            let svc = Self::connection(&path, scope.as_deref())?;
            let mut waiting = Vec::new();
            let mut checkpoints = Vec::new();
            for id in &ids {
                match svc.status_checkpoint(id) {
                    Ok((t, cursor)) => {
                        if !checkpoints.iter().any(|&(id, _)| id == t.id) {
                            checkpoints.push((t.id, cursor));
                            // A finished task does not change its status, so the wait does not include it.
                            let new = matches!(t.status, Status::Done | Status::Archived).then_some(t.status);
                            waiting.push((t.reference, t.status, new));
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
                    for ((reference, _, new), &(id, cursor)) in waiting.iter_mut().zip(&checkpoints) {
                        if new.is_none() {
                            *new = svc.status_after(id, cursor).map_err(err)?;
                            // A deleted task never changes its status.
                            if new.is_none() && svc.task_by_id(id).map_err(err)?.is_none() {
                                return Err(format!("{reference} was deleted; wait for the other tasks without it"));
                            }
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

    // The project comes from the git remote of the folder; fallback `path:<repo root>`.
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
        description = "The task that the human has open in the Kartaro GUI. Use it when the human says \"this task\" without a reference.",
        output_schema = schema_for_output::<FocusOut>()
    )]
    async fn focus(&self) -> ToolResult<FocusOut> {
        // The socket read blocks. It runs on a thread, so the other tools continue.
        let path = kartaro_core::db::gui_socket_path();
        let reference = tokio::task::spawn_blocking(move || gui_focus_at(&path)).await.unwrap_or(None);
        // The human can have a card of another project open.
        let reference = self.with(|svc| Ok(reference.filter(|r| svc.can_use(r))))?;
        Ok(Reply::new(format::focus(reference.as_deref()), FocusOut { id: reference }))
    }

    #[tool(
        description = "List the projects. `*` marks the project of the current repo.",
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
        description = "Claim the next ready task and move it to doing, by priority and board order. Returns the full task.",
        output_schema = schema_for_output::<DetailOut>()
    )]
    async fn next_task(&self, peer: Peer<RoleServer>, Parameters(args): Parameters<NextArgs>) -> ToolResult<DetailOut> {
        let agent = agent_name(&peer)?;
        let query = args.query.as_deref().map(str::trim).filter(|q| !q.is_empty()).unwrap_or("");
        let filter = replace_mine(query, &agent);
        self.with(|svc| {
            let p = self.project(svc, args.project.as_deref())?;
            match svc.next_task(&agent, p.id, &filter) {
                Ok(Some(t)) => self.detail(svc, DetailArgs { id: t.reference, run: None, since: None, comments: None }),
                Ok(None) => {
                    let what = if query.is_empty() { String::new() } else { format!(" for {query}") };
                    let own = svc.list_tasks(Some(p.id), &format!("status:doing owner:{agent}"), None)?;
                    let next = match own.iter().map(|t| t.reference.as_str()).collect::<Vec<_>>() {
                        own if own.is_empty() => "end your work".to_string(),
                        own => format!("you have {} in doing: continue", own.join(", ")),
                    };
                    Ok(DetailOut::no_task(format!("no task ready in {}{what}; {next}", p.key)))
                }
                // A paused project and the WIP limit are replies, not errors, for the agent.
                Err(e @ (Error::Paused(_) | Error::WipLimit { .. })) => Ok(DetailOut::no_task(e.to_string())),
                Err(e) => Err(e),
            }
        })
    }

    #[tool(
        description = "List tasks, one line each.",
        output_schema = schema_for_output::<TasksOut>()
    )]
    // `list_tasks` cuts the list at 200 rows and says how many more exist.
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
        description = "Get one task with description and comments. `id` is the task reference: {\"id\": \"api#12\"}. With `run`, a reviewer gets the changes since the code round that it read last. Old comments are cut: `comments` gives their full text. With `since`, you get only what is new after that comment.",
        output_schema = schema_for_output::<DetailOut>()
    )]
    async fn get_task(&self, Parameters(args): Parameters<DetailArgs>) -> ToolResult<DetailOut> {
        self.with(|svc| self.detail(svc, args))
    }

    #[tool(
        description = "Suggest one short note for the project memory: a decision of the human, a problem that reviews find again, or a rule that later tasks need and the repository does not say. The human accepts it. No passwords, task state or facts from the code.",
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
            // Pi has one server for the board and the conversation, so this tool can know the coordinator.
            let saved = match self.chat_id() {
                Ok(chat) if svc.is_coordinator(chat)? && svc.coordinator_project(chat)? == p.key => {
                    svc.coordinator_project_note(&actor, chat, &args.note)?
                }
                _ => {
                    svc.add_note(&actor, &p.key, &args.note)?;
                    false
                }
            };
            let text = if saved {
                format!("saved in the memory of {}", p.key)
            } else {
                format!("the note waits for the human in {}", p.key)
            };
            Ok(Reply::new(text.clone(), NoteSent { project: p.key, message: text }))
        })
    }

    #[tool(
        description = "Read the decisions and rules that the human accepted. The first task of a project already shows them.",
        output_schema = schema_for_output::<MemoryOut>()
    )]
    // The first read of each project in a connection ends with the memory.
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
        let priority = args.priority.as_deref().map(args::priority).transpose().map_err(err)?.flatten();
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
                reviewers: None,
            };
            let task = svc.create_task(&actor, &p.key, new)?;
            Ok(TaskReply::reply(format!("created {}", format::task_line(&task)), &task))
        })
    }

    #[tool(
        description = "Change a task and add a comment in one call. In a project linked to a repo, status review needs `code`. It can run the check command of the project first: on a failure the task does not move and you get the end of the output. Status todo gives the task back. After a timeout, see get_task.",
        output_schema = schema_for_output::<TaskReply>()
    )]
    // `update_task` reads the attachments before the service lock.
    async fn update_task(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<UpdateArgs>,
    ) -> ToolResult<TaskReply> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let priority = args.priority.as_deref().map(args::priority).transpose().map_err(err)?;
        let up = TaskUpdate {
            // Only a human selects the agent of a card.
            agent: None,
            reviewers: None,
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
            check_commands: None,
        };
        // The service lock does not wait for git: read the code before the lock.
        let mut notice = None;
        let code = match args.code.map(|code| self.with(|svc| code.spec(svc, &args.id))).transpose()? {
            None => None,
            Some((None, _)) => Some(CodeChange::None),
            Some((Some(spec), other_base)) => {
                notice = other_base;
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
        // Before the check and the write: a refused call changes nothing.
        if self.remote && args.attachments.as_ref().is_some_and(|paths| !paths.is_empty()) {
            return Err("error: this server is outside the sandbox and opens no file path".into());
        }
        let sent = args
            .files
            .unwrap_or_default()
            .into_iter()
            .map(FileArg::read)
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        let mut up = TaskUpdate { code, ..up };
        // The check of the project runs before the lock. A failure does not move the card.
        if let Some(commands) = self.with(|svc| svc.check_for(&actor, &args.id, &up))? {
            let used = commands.clone();
            let dir = self.cwd.clone();
            // The check runs code of the agent, so it has the sandbox of the project (A-41).
            let data = self.db_path.parent().unwrap_or(Path::new("")).to_path_buf();
            let (sandbox, check_mode, check_on_failure) = self.with(|svc| {
                let project = svc.task_detail(&args.id)?.task.project;
                let p = svc.project(&project)?;
                Ok((svc.project_sandbox(&project)?, p.check_mode, p.check_on_failure))
            })?;
            let outcome = tokio::task::spawn_blocking(move || {
                let sandbox = sandbox.map(|s| s.policy(&dir, "", &data, None)).transpose().map_err(err)?;
                let run =
                    check::run_commands(&dir, &commands, check_mode, check_on_failure, sandbox.as_ref(), || false);
                run.ok_or_else(|| "error: the check stopped".to_string())
            })
            .await
            .map_err(|e| format!("error: {e}"))??;
            self.with(|svc| svc.record_check_failure(&actor, &args.id, &outcome))?;
            if !outcome.passed {
                return Err(format!("error: {}", check::log_text(&outcome, MAX_TEXT_BYTES)));
            }
            up.check = Some(outcome.secs);
            up.check_commands = Some(used);
        }
        // The service lock does not wait for the disk: read the files before the lock. The check can make them.
        let mut files = args
            .attachments
            .unwrap_or_default()
            .into_iter()
            .map(|p| Service::read_attachment(Path::new(&p)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        files.extend(sent);
        self.with(|svc| {
            // The change and the files go in one transaction. A bad change changes nothing.
            let to_review = up.status == Some(Status::Review);
            let task = svc.update_task_with_files(&actor, &args.id, up, &files)?;
            let pending = (to_review && task.check == Some(RoundCheck::Pending)).then(|| {
                "check pending; Kartaro runs it now. End your work: a failure sends the card back to todo.".into()
            });
            let notes: Vec<String> = notice.into_iter().chain(pending).collect();
            let notice = (!notes.is_empty()).then(|| notes.join("\n"));
            Ok(TaskReply::with_message(format::task_line(&task), &task, notice))
        })
    }

    #[tool(
        description = "Give the verdict of your code review. Only when Kartaro started you as the reviewer. approve: the human decides next, or Kartaro merges the task if the project is automatic. changes: the task goes back to the author if the project permits it, else it stays in review with your comment.",
        output_schema = schema_for_output::<TaskReply>()
    )]
    // `review_task` works only during an active review run.
    async fn review_task(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<ReviewArgs>,
    ) -> ToolResult<TaskReply> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let verdict = Verdict::from(args.verdict);
        let points: Vec<ReviewPoint> = args.points.unwrap_or_default().into_iter().map(ReviewPoint::from).collect();
        self.with(|svc| {
            let comment = args.comment.as_deref().unwrap_or_default();
            let task = svc.review_task(&actor, &args.id, verdict, comment, args.run, &points)?;
            Ok(TaskReply::reply(format::task_line(&task), &task))
        })
    }

    #[tool(
        description = "Send the draft of a plan, or a new draft after a request for changes. It needs the plan number from your prompt or from start_plan. It creates no task: the human changes and approves the draft. A new call replaces the whole draft.",
        output_schema = schema_for_output::<PlanSent>()
    )]
    // `propose_plan` sends the full draft in one call.
    async fn propose_plan(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<PlanArgs>,
    ) -> ToolResult<PlanSent> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            let tasks =
                args.tasks.into_iter().map(|task| task.into_task(svc, args.plan)).collect::<Result<Vec<_>, _>>()?;
            let plan = svc.propose_plan_tasks(&actor, args.plan, args.summary.as_deref(), &tasks)?;
            let task_count = plan.items.len();
            let next = if svc.draft_review_running(plan.id)? { "its review" } else { "the human" };
            let text = format!("plan {} has {task_count} tasks and waits for {next}", plan.id);
            Ok(Reply::new(text.clone(), PlanSent { plan: plan.id, task_count, message: text }))
        })
    }

    #[tool(
        description = "Send a proposal for an approved plan without waiting for the human. Read get_plan first. Give id, the reference of your card, if you work on a card. Only the planner can omit id. Do not send another proposal after a refusal unless the human asks again.",
        output_schema = schema_for_output::<output::PlanChangeSent>()
    )]
    async fn propose_plan_change(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<ProposePlanChangeArgs>,
    ) -> ToolResult<output::PlanChangeSent> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            let operations = args
                .operations
                .into_iter()
                .map(|op| op.into_operation(svc, args.plan))
                .collect::<Result<Vec<_>, _>>()?;
            let change = svc.propose_plan_ops(&actor, args.plan, args.id.as_deref(), &args.reason, &operations)?;
            let text = format::plan_change_sent(&change, svc.draft_review_running(change.plan)?);
            Ok(Reply::new(
                text.clone(),
                output::PlanChangeSent { plan: change.plan, revision: change.revision, message: text },
            ))
        })
    }

    #[tool(
        description = "Give the verdict of your review of a plan draft. Only when Kartaro started you as the reviewer of the plan. approve: the human or the coordinator decides next. changes: the planner answers.",
        output_schema = schema_for_output::<PlanSent>()
    )]
    async fn review_plan(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<ReviewPlanArgs>,
    ) -> ToolResult<PlanSent> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let verdict = Verdict::from(args.verdict);
        let points: Vec<_> = args.points.unwrap_or_default().into_iter().map(Into::into).collect();
        self.with(|svc| {
            svc.review_plan(&actor, args.plan, verdict, args.comment.as_deref().unwrap_or_default(), &points)?;
            let task_count = svc.plan(args.plan)?.items.len();
            let text = format!("plan {} has the verdict {}. Your work is done", args.plan, verdict.as_str());
            Ok(Reply::new(text.clone(), PlanSent { plan: args.plan, task_count, message: text }))
        })
    }

    #[tool(
        description = "Change your draft of a plan after a review of the reviewer agent, and reply to the comments. Only the planner. Read get_plan first. One call for each review.",
        output_schema = schema_for_output::<PlanSent>()
    )]
    async fn revise_draft(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<ReviseDraftArgs>,
    ) -> ToolResult<PlanSent> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let replies: Vec<_> = args.replies.unwrap_or_default().into_iter().map(Into::into).collect();
        self.with(|svc| {
            let ops = args
                .operations
                .unwrap_or_default()
                .into_iter()
                .map(|op| op.into_operation(svc, args.plan))
                .collect::<Result<Vec<_>, _>>()?;
            let plan = svc.revise_draft(&actor, args.plan, &ops, &replies, args.summary.as_deref())?;
            let task_count = plan.items.len();
            let text = format!("plan {} has {task_count} tasks and goes back to the reviewer", plan.id);
            Ok(Reply::new(text.clone(), PlanSent { plan: plan.id, task_count, message: text }))
        })
    }

    #[tool(
        description = "Read a plan with the changes and the comments of the human. Use it when the human asks for changes, or to see the whole plan of your task.",
        output_schema = schema_for_output::<PlanOut>()
    )]
    // `get_plan` gives the draft with the changes and the comments of the human.
    async fn get_plan(&self, Parameters(args): Parameters<GetPlanArgs>) -> ToolResult<PlanOut> {
        self.with(|svc| {
            let mut plan = svc.plan(args.plan)?;
            // The reviewer reads the draft that the human sees.
            if svc.draft_review_running(plan.id)? {
                plan = plan.with_news_sent();
            }
            let team = svc.team(&plan.project)?;
            let wf = svc.workflow(&plan.project)?;
            let targets = svc.plan_change_targets(plan.id)?;
            let change = svc.plan_change(plan.id)?.filter(|c| {
                matches!(c.state, kartaro_core::PlanChangeState::Pending | kartaro_core::PlanChangeState::Refused)
            });
            let proposal =
                change.as_ref().map(serde_json::to_value).transpose().map_err(|e| Error::Invalid(e.to_string()))?;
            let review = svc.draft_reviews(plan.id)?.pop();
            let questions = svc.plan_questions(plan.id)?;
            let mut text = format::plan(&plan, &team, &wf, &targets, proposal.as_ref());
            text.push_str(&format::draft_review(review.as_ref(), &questions));
            let mut data = PlanOut::new(&plan, &team, &wf, &targets, proposal);
            data.review = review.as_ref().and_then(output::DraftReviewOut::new);
            data.answers = format::plan_answers(&questions);
            Ok(Reply::new(text, data))
        })
    }

    #[tool(
        description = "Add one short line to the work log of a task. As each write of the owner, it renews your claim: without a write for 2 hours, the task shows a warning.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn log(&self, peer: Peer<RoleServer>, Parameters(args): Parameters<LogArgs>) -> ToolResult<TaskDone> {
        let actor = Actor::Agent(agent_name(&peer)?);
        self.with(|svc| {
            svc.add_log(&actor, &args.id, &args.text)?;
            let text = format::logged(&args.id);
            Ok(TaskDone::reply(args.id, text))
        })
    }

    #[tool(
        description = "Ask 1 to 4 questions that stay on the board: about your doing task (give id), one you review (give id and run), or the plan that you make (give plan). Blocks. On timeout, call wait_for_decision.",
        output_schema = schema_for_output::<DecisionOut>()
    )]
    // `ask_human` takes 1–4 questions with options, like the question tool of agent harnesses.
    async fn ask_human(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<AskArgs>,
    ) -> ToolResult<DecisionOut> {
        one_target(args.id.as_deref(), args.plan, args.run)?;
        let agent = agent_name(&peer)?;
        let questions: Vec<Question> = args.questions.into_iter().map(Question::from).collect();
        if let Some(plan) = args.plan {
            self.with(|svc| svc.ask_plan_question(&agent, plan, &questions).map(drop))?;
            return self.wait_plan(plan, args.timeout_s).await;
        }
        let id = args.id.ok_or("error: give id or plan")?;
        let reference = self.with(|svc| {
            let task = match args.run {
                Some(run) => svc.ask_reviewer(&agent, &id, run, &questions)?,
                None => svc.ask_human(&agent, &id, &questions)?,
            };
            Ok(task.reference)
        })?;
        self.wait(reference, args.timeout_s).await
    }

    #[tool(
        description = "Wait for the answer to your last ask_human, after a timeout or when your client ended that call. Returns at once when the human already answered.",
        output_schema = schema_for_output::<DecisionOut>()
    )]
    async fn wait_for_decision(&self, Parameters(args): Parameters<WaitArgs>) -> ToolResult<DecisionOut> {
        one_target(args.id.as_deref(), args.plan, None)?;
        match (args.plan, args.id) {
            (Some(plan), _) => self.wait_plan(plan, args.timeout_s).await,
            (None, Some(id)) => self.wait(id, args.timeout_s).await,
            (None, None) => Err("error: give id or plan".into()),
        }
    }

    #[tool(
        description = "Wait until all the tasks change status, or timeout_s.",
        output_schema = schema_for_output::<WaitedOut>()
    )]
    async fn wait_for_tasks(&self, Parameters(args): Parameters<WaitTasksArgs>) -> ToolResult<WaitedOut> {
        self.wait_tasks(args.ids, args.timeout_s).await
    }
}

/// The tools of a conversation.
#[tool_router(router = chat_router, vis = "pub(crate)")]
impl KartaroMcp {
    #[tool(
        description = "Ask the human 1 to 4 questions in this conversation. Use it for all that you need to know to continue. For a decision about a task that must stay on its card, use ask_human. Blocks until the answer or timeout_s. On a timeout, call wait_for_chat_answer.",
        output_schema = schema_for_output::<ChatOut>()
    )]
    async fn ask_in_chat(&self, Parameters(args): Parameters<AskChatArgs>) -> ToolResult<ChatOut> {
        let session = self.chat_id()?;
        let questions: Vec<Question> = args.questions.into_iter().map(Question::from).collect();
        let id = self.with(|svc| {
            check_questions(&questions)?;
            svc.ask_question(session, &TalkQuestion::new(questions))
        })?;
        self.wait_chat(id, args.timeout_s).await
    }

    #[tool(
        description = "Wait for the answer to an ask_in_chat, after a timeout or when your client ended that call.",
        output_schema = schema_for_output::<ChatOut>()
    )]
    async fn wait_for_chat_answer(&self, Parameters(args): Parameters<WaitChatArgs>) -> ToolResult<ChatOut> {
        let question = match args.question {
            Some(id) => id,
            None => {
                let session = self.chat_id()?;
                self.with(|svc| svc.last_question(session))?
            }
        };
        self.wait_chat(question, args.timeout_s).await
    }
}

/// The tool of a conversation of a project. It is the only way for an agent to open a plan.
#[tool_router(router = plan_router, vis = "pub(crate)")]
impl KartaroMcp {
    #[tool(
        description = "Open a plan in Kartaro from this conversation. Only when the human asks for a plan or for a set of tasks in Kartaro. It is not your own plan mode, and create_task does not replace it. The reply has the plan number and the instructions: follow them, then send the draft with propose_plan. To change a draft, call propose_plan, not this tool.",
        output_schema = schema_for_output::<PlanStarted>()
    )]
    async fn start_plan(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<StartPlanArgs>,
    ) -> ToolResult<PlanStarted> {
        let (actor, chat) = (Actor::Agent(agent_name(&peer)?), self.chat_id()?);
        self.with(|svc| {
            let plan = svc.start_chat_plan(&actor, chat, &args.goal)?;
            // Some clients show only the structured content, so the note is a part of the instructions.
            let instructions = format!("{}\n\n{NO_PROPOSE_PLAN}", svc.plan_instructions(&plan)?);
            let text = format::plan_started(plan.id, &instructions);
            Ok(Reply::new(text, PlanStarted { plan: plan.id, goal: plan.goal, instructions }))
        })
    }
}

/// The tools of the coordinator of a project (M-43). The conversation comes from Kartaro, never from an argument.
#[tool_router(router = coordinator_router, vis = "pub(crate)")]
impl KartaroMcp {
    #[tool(
        description = "Decide a plan in place of the human. Read it with get_plan first. approve on a draft creates its tasks, and the agents start. On an approved plan, set change to true to approve or refuse the open proposal.",
        output_schema = schema_for_output::<PlanSent>()
    )]
    async fn decide_plan(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<DecidePlanArgs>,
    ) -> ToolResult<PlanSent> {
        let (actor, chat) = (Actor::Agent(agent_name(&peer)?), self.chat_id()?);
        let approve = args.decision == DecisionArg::Approve;
        self.with(|svc| {
            let text = if args.change {
                svc.coordinator_decide_change(&actor, chat, (args.plan, args.revision), approve, &args.reason)?;
                format::change_decided(args.plan, args.revision, approve)
            } else if approve {
                let tasks = svc.coordinator_approve_plan(&actor, chat, args.plan, args.revision, &args.reason)?;
                format::plan_approved(args.plan, &tasks)
            } else {
                return Err(Error::Invalid("to change a draft, send it again with propose_plan".into()));
            };
            let task_count = svc.plan(args.plan)?.items.len();
            Ok(Reply::new(text.clone(), PlanSent { plan: args.plan, task_count, message: text }))
        })
    }

    #[tool(
        description = "Answer the open questions of a task in place of the human. Give one answer for each question, in their order. The agent of the task continues.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn answer_question(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<AnswerQuestionArgs>,
    ) -> ToolResult<TaskDone> {
        let (actor, chat) = (Actor::Agent(agent_name(&peer)?), self.chat_id()?);
        let answers: Vec<Answer> = args.answers.into_iter().map(Answer::from).collect();
        self.with(|svc| {
            let task = svc.coordinator_answer(&actor, chat, &args.id, &answers, &args.reason)?;
            let text = format::answered(&task);
            Ok(TaskDone::reply(task.reference, text))
        })
    }

    #[tool(
        description = "Move a task that does not go on. retry: its agent continues its conversation. fresh: a new conversation starts. stop: ends the run that works now. The number of new starts has a limit. The agent reads the guidance.",
        output_schema = schema_for_output::<TaskDone>()
    )]
    async fn steer_task(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<SteerTaskArgs>,
    ) -> ToolResult<TaskDone> {
        let (actor, chat) = (Actor::Agent(agent_name(&peer)?), self.chat_id()?);
        let steer = Steer::from(args.action);
        self.with(|svc| {
            let key = svc.coordinator_project(chat)?;
            let member = args.member.map(|name| svc.member_named(&key, &name)).transpose()?;
            let task = svc.coordinator_steer(&actor, chat, &args.id, steer, (&args.guidance, member))?;
            let text = format::steered(&task, steer);
            Ok(TaskDone::reply(task.reference, text))
        })
    }

    #[tool(
        description = "The team of the project. With no argument, it lists the members and the models that you can use. Give create, edit or archive to make one change, with its reason. When the human must confirm, the call waits for the answer. If the reply has a question number, there is no answer yet: send the same change again with question.",
        output_schema = schema_for_output::<TeamChangeOut>()
    )]
    async fn manage_member(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<ManageMemberArgs>,
    ) -> ToolResult<TeamChangeOut> {
        let (actor, chat) = (Actor::Agent(agent_name(&peer)?), self.chat_id()?);
        let change = match (args.create, args.edit, args.archive) {
            (None, None, None) => None,
            (Some(draft), None, None) => Some(MemberChange::Create(draft.into())),
            (None, Some(edit), None) => Some(MemberChange::Edit(edit.id, edit.member.into())),
            (None, None, Some(id)) => Some(MemberChange::Archive(id)),
            _ => return Err("error: give only one of create, edit or archive".into()),
        };
        let reason = args.reason.unwrap_or_default();
        let mut outcome = args.question.map(MemberOutcome::Asked);
        if let Some(change) = &change {
            if outcome.is_none() {
                outcome = Some(self.with(|svc| svc.coordinator_member(&actor, chat, change, &reason, None))?);
            }
            // Not each agent has a tool that waits for an answer, so this tool waits.
            if let Some(MemberOutcome::Asked(id)) = outcome
                && !matches!(self.chat_answer(id, None).await?, TalkAnswer::Timeout)
            {
                outcome = Some(self.with(|svc| svc.coordinator_member(&actor, chat, change, &reason, Some(id)))?);
            }
        }
        self.with(|svc| {
            let project = svc.project(&svc.coordinator_project(chat)?)?;
            let team = svc.team(&project.key)?;
            let text = format::team_change(outcome, &team, &project.coordinator.models);
            Ok(Reply::new(text, TeamChangeOut::new(outcome, &team, &project.coordinator.models)))
        })
    }

    #[tool(
        description = "Your notes for your next conversations: the goals, the decisions and the next steps. With no argument, it lists the notes with their IDs. Give add, change or delete to make one change. With project: true, add writes the note in the memory of the project, which all the agents read.",
        output_schema = schema_for_output::<MyMemoryOut>()
    )]
    async fn coordinator_memory(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<CoordinatorMemoryArgs>,
    ) -> ToolResult<MyMemoryOut> {
        let (actor, chat) = (Actor::Agent(agent_name(&peer)?), self.chat_id()?);
        self.with(|svc| {
            let key = svc.coordinator_project(chat)?;
            let mut head = "";
            let change = match (args.add, args.change, args.delete) {
                (None, None, None) if !args.project => None,
                (Some(note), None, None) if args.project => {
                    let saved = svc.coordinator_project_note(&actor, chat, &note)?;
                    head = format::project_note(saved);
                    None
                }
                _ if args.project => return Err(Error::Invalid("project: true works only with add".into())),
                (Some(note), None, None) => Some(CoordinatorNoteChange::Add(note)),
                (None, Some(change), None) => Some(CoordinatorNoteChange::Edit(change.id, change.note)),
                (None, None, Some(id)) => Some(CoordinatorNoteChange::Delete(id)),
                _ => return Err(Error::Invalid("give only one of add, change or delete".into())),
            };
            if let Some(change) = change {
                svc.change_coordinator_notes(&actor, &key, Some(chat), &change)?;
            }
            let notes: Vec<(i64, String)> = svc.coordinator_notes(&key)?.into_iter().map(|n| (n.id, n.body)).collect();
            let text = format!("{head}{}", format::my_memory(&notes));
            Ok(Reply::new(text, MyMemoryOut::new(&notes)))
        })
    }
}

/// The tool of a member of a team. The member comes from `KARTARO_MEMBER`, never from an argument.
#[tool_router(router = member_router, vis = "pub(crate)")]
impl KartaroMcp {
    #[tool(
        description = "Your own memory as a member of the team: short notes for your future work. You change it with no approval. With no argument, it lists the notes with their IDs. Give add, change or delete to make one change. For a note for the whole project, use remember: it waits for the human.",
        output_schema = schema_for_output::<MyMemoryOut>()
    )]
    async fn my_memory(
        &self,
        peer: Peer<RoleServer>,
        Parameters(args): Parameters<MyMemoryArgs>,
    ) -> ToolResult<MyMemoryOut> {
        let actor = Actor::Agent(agent_name(&peer)?);
        let (member, _) = self.member.as_ref().ok_or("error: this server has no member")?;
        let member = *member;
        self.with(|svc| {
            match (args.add, args.change, args.delete) {
                (None, None, None) => {}
                (Some(note), None, None) => {
                    svc.add_member_note(&actor, member, &note)?;
                }
                (None, Some(change), None) => svc.update_member_note(&actor, member, change.id, &change.note)?,
                (None, None, Some(id)) => svc.delete_member_note(&actor, member, id)?,
                _ => return Err(Error::Invalid("give only one of add, change or delete".into())),
            }
            let notes: Vec<(i64, String)> =
                svc.active_member_notes(member)?.into_iter().map(|n| (n.id, n.body)).collect();
            Ok(Reply::new(format::my_memory(&notes), MyMemoryOut::new(&notes)))
        })
    }
}

/// The profile that `KARTARO_TOOLS` names. `All` when the variable is absent or not known.
pub fn profile_from_env() -> ToolProfile {
    std::env::var("KARTARO_TOOLS").ok().and_then(|name| ToolProfile::parse(&name)).unwrap_or_default()
}

/// The member of the team that `KARTARO_MEMBER` names.
pub fn member_from_env() -> Option<i64> {
    std::env::var("KARTARO_MEMBER").ok()?.parse().ok()
}

/// Sends `focus` on the GUI socket `path` and reads the reply line.
/// `None` when the GUI is closed, the socket is absent or no card dialog is open.
fn gui_focus_at(path: &std::path::Path) -> Option<String> {
    match gui_client::request(path, "focus") {
        gui_client::Reply::Line(reference) if !reference.is_empty() => Some(reference),
        _ => None,
    }
}

// What the client tells the model about the server. Each profile takes the sentences of its tools.
macro_rules! intro {
    () => {
        "Kartaro is the task board you share with humans."
    };
}
macro_rules! progress {
    () => {
        " If the task has steps, mark each one done with update_task (steps) as soon as you finish it, and write a short line with log when you start a new part: the human sees them on the card. Comment on progress with update_task."
    };
}
macro_rules! ask {
    () => {
        " If you need a human decision, call ask_human: it shows your questions on the card and blocks until the answer (on timeout or when your client ends the call, call wait_for_decision). Ask only what you cannot decide; give options when there are clear choices."
    };
}
macro_rules! done {
    () => {
        " When done, set status review (humans approve) and send code: the commits of the task, or the branch of the task, or none: true when there is no code. Each new code replaces the one that the task shows: always send all the commits of the task, also those of earlier rounds (after a rebase or amend, their new SHAs), never only the new ones. If the project has a check command, that move runs it first and fails when the check fails: fix the code and try again. If the reply says `check pending`, end your work: Kartaro runs the check, and a failure sends the card back to todo. Never take tasks marked human."
    };
}
macro_rules! memory {
    () => {
        " The first task of a project shows its memory: follow it."
    };
}
macro_rules! note {
    () => {
        " Suggest a new note with remember when the human decides something that later tasks need."
    };
}
macro_rules! project {
    () => {
        " The project comes from the current git repo; pass project only to override."
    };
}
macro_rules! open {
    () => {
        " To open a task in the board for the human, print `kartaro open <id>`."
    };
}
// The agent sends all the commits of the task, not only the new ones.
const INSTRUCTIONS: &str = concat!(
    intro!(),
    " Work loop: next_task claims a task (status doing).",
    progress!(),
    ask!(),
    done!(),
    memory!(),
    note!(),
    project!(),
    open!(),
    " Call focus to know the task the human has open in the board."
);
// The profiles `all`, `work`, `review` and `plan` select the tools and the instructions.
const WORK_INSTRUCTIONS: &str = concat!(
    intro!(),
    " Read your card with get_task and move it to doing with update_task.",
    progress!(),
    ask!(),
    done!(),
    memory!(),
    note!()
);
const REVIEW_INSTRUCTIONS: &str = concat!(
    intro!(),
    " You review a card. Read it with get_task. Decide only with review_task, and do not change the status of the card.",
    ask!(),
    memory!(),
    note!()
);
const PLAN_PROFILE_INSTRUCTIONS: &str = concat!(
    intro!(),
    " You make a plan. Read the project memory with get_memory and read the repository. Send the plan with propose_plan; \
     for a change to an approved plan, use propose_plan_change; \
     after a review of your draft, use revise_draft. Ask the human with ask_human and the plan number. Do not create cards: the human approves the plan first.",
    note!(),
    project!()
);
const DRAFT_REVIEW_INSTRUCTIONS: &str = concat!(
    intro!(),
    " You review the draft of a plan. Read it with get_plan and read the repository. Do not change files. \
     End with review_plan.",
    note!(),
    project!()
);
const CHAT_INSTRUCTIONS: &str = "The human reads this conversation in Kartaro. When you need an answer from them to continue, call ask_in_chat, and do not end your turn with a question.";
/// The agent gets `propose_plan` from the MCP server in its own settings.
const NO_PROPOSE_PLAN: &str =
    "If you have no propose_plan tool, ask the human to connect Kartaro in Settings → Agents.";
const PLAN_INSTRUCTIONS: &str = "The human reads this conversation in Kartaro. When they ask for a plan or for a set of tasks in Kartaro, call start_plan first. It gives the number for propose_plan.";
const COORDINATOR_INSTRUCTIONS: &str = "You are the coordinator of the project. Decide with decide_plan, answer_question, steer_task and manage_member, and keep your notes with coordinator_memory. For a note in the memory of the project, use coordinator_memory with project: true, not remember. The human can stop your authority at any time: a refused call means that the human decides.";

#[tool_handler(router = self.router())]
impl rmcp::ServerHandler for KartaroMcp {
    // The instructions differ for each type of server, so `get_info` is written by hand.
    fn get_info(&self) -> ServerConfig {
        let mut parts = Vec::new();
        if !matches!(&self.chat, Some(Talk { chat: Chat::Only(_), .. })) {
            parts.push(match self.profile {
                ToolProfile::All => INSTRUCTIONS,
                ToolProfile::Work => WORK_INSTRUCTIONS,
                ToolProfile::Review => REVIEW_INSTRUCTIONS,
                ToolProfile::Plan => PLAN_PROFILE_INSTRUCTIONS,
                ToolProfile::DraftReview => DRAFT_REVIEW_INSTRUCTIONS,
            });
        } else if self.chat.as_ref().is_some_and(|t| t.tools.questions) {
            parts.push(CHAT_INSTRUCTIONS);
        }
        if self.chat.as_ref().is_some_and(|t| t.tools.plan) {
            parts.push(PLAN_INSTRUCTIONS);
        }
        if self.chat.as_ref().is_some_and(|t| t.tools.coordinator) {
            parts.push(COORDINATOR_INSTRUCTIONS);
        }
        let text = parts.join(" ");
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("kartaro", env!("CARGO_PKG_VERSION")))
            .with_instructions(text)
    }

    /// Runs a tool and writes the call in the service log (A-29).
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        let (tool, target) = (format!("mcp.{}", request.name), call_target(request.arguments.as_ref()));
        let agent = agent_name(&context.peer).unwrap_or_else(|_| "agent".into());
        let start = Instant::now();
        let mut result = self.router().call(ToolCallContext::new(self, request, context)).await;
        if let (Some(copies), Ok(CallToolResponse::Complete(reply))) = (&self.copies, &mut result) {
            copies.apply(&self.svc.lock().unwrap_or_else(|p| p.into_inner()), reply);
        }
        let failure = match &result {
            Ok(CallToolResponse::Complete(r)) if r.is_error == Some(true) => Some(
                r.content.iter().filter_map(|c| c.as_text()).map(|t| t.text.as_str()).collect::<Vec<_>>().join(" "),
            ),
            Ok(_) => None,
            Err(e) => Some(e.to_string()),
        };
        match failure {
            // The other lines can be the output of a check command. They are not for the log.
            Some(e) => journal::warn(
                &tool,
                &target.0,
                format!("{agent}{}: {}", target.1, e.lines().next().unwrap_or_default()),
            ),
            None => {
                journal::debug(&tool, &target.0, format!("{agent}{} ({} ms)", target.1, start.elapsed().as_millis()))
            }
        }
        result
    }
}

/// The card or the project of a call, and its search. The other arguments can have the text of a card,
/// so they are not in the log.
fn call_target(args: Option<&JsonObject>) -> (String, String) {
    let text = |key: &str| args.and_then(|a| a.get(key)).and_then(|v| v.as_str()).unwrap_or_default();
    let ids = args.and_then(|a| a.get("ids")).and_then(|v| v.as_array());
    let ids = ids.map(|ids| ids.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(","));
    let reference =
        [text("id").to_string(), text("task").to_string(), ids.unwrap_or_default(), text("project").to_string()];
    let query = text("query");
    let query = if query.is_empty() { String::new() } else { format!(" query={query}") };
    (reference.into_iter().find(|r| !r.is_empty()).unwrap_or_default(), query)
}

/// Runs the MCP server on stdin/stdout until the client closes it.
// Each agent CLI starts its own MCP process on stdio (M-01).
pub fn serve_stdio(
    db_path: PathBuf,
    profile: ToolProfile,
    chat: Option<Chat>,
    member: Option<i64>,
) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let server = KartaroMcp::new(db_path, cwd)?.with_profile(profile).with_chat(chat)?.with_member(member);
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
        let path = std::env::temp_dir().join(format!("kartaro-test-focus-{}.sock", std::process::id()));
        let listener = kartaro_core::platform::ipc::bind(&path).unwrap();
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
