//! The client of the Agent Client Protocol: JSON-RPC on the standard input and output of an
//! agent, one JSON value for each line. The messages stay `serde_json` values, because the agents
//! send fields and updates that the schema does not have.
//! Doc: docs/business-rules.md

pub(crate) mod form;

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub(crate) use form::Asks;
use form::Form;
pub use form::TalkTools;

use crate::cursor::Name;
use crate::journal::{self, OrLog};
use crate::{
    AcpRequest, AcpRequestKind, AgentChoice, Answer, Error, Service, TalkQuestion, connect, db, files, platform,
};

/// The time between two looks at the database.
const POLL: Duration = Duration::from_millis(250);
/// The time that an agent has to answer a request that is not a prompt.
const START_LIMIT: Duration = Duration::from_secs(120);
/// The time that a conversation stays open after the end of its work.
const CLOSE_GRACE: Duration = Duration::from_secs(30);

/// The file with the events of the conversation `session`: one JSON value for each line.
pub fn events_path(home: &Path, session: i64) -> PathBuf {
    crate::dispatch::runs_dir(home).join(format!("acp-{session}.jsonl"))
}

/// Writes the error of a process that failed in the events, so the conversation shows it. `output` is its
/// error output: the last line has the cause.
pub(crate) fn write_failure(events: &Path, output: &str) -> std::io::Result<()> {
    let line = output.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or("no error text");
    let text = format!("The process of the agent failed: {}", line.trim_start_matches("Error: "));
    let at = crate::now();
    let lines = format!("{}\n{}\n", json!({"kind": "error", "text": text, "at": at}), json!({"kind": "end", "at": at}));
    platform::open_log(events)?.write_all(lines.as_bytes())
}

/// Tells the conversation that the setup of its worktree starts (`on`) or ends.
pub(crate) fn write_setup(events: &Path, on: bool) -> std::io::Result<()> {
    let line = format!("{}\n", json!({"kind": "worktree_setup", "on": on, "at": crate::now()}));
    platform::open_log(events)?.write_all(line.as_bytes())
}

/// The end of the first message to an agent with the tools in its own settings. It can have another question
/// tool, which fails in a conversation. The conversation does not show this text.
const ASK_HINT: &str = "To ask the human a question in this conversation, use only the Kartaro tool `ask_in_chat`. \
    Other question tools do not work here. Decisions about a task still use `ask_human`.";

/// What the process needs to know at its start. It is in a file next to the script.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Job {
    pub prompt: String,
    /// The text before the first prompt. The view of the conversation shows it apart. Empty = none.
    #[serde(default)]
    pub context: String,
    /// The context of the member. It goes with the first turn, also when that is a command. Empty = none.
    #[serde(default)]
    pub member_context: String,
    pub choice: AgentChoice,
    /// Kartaro permits each request one time.
    pub skip: bool,
    /// The agent must use its own sandbox with the rules of Kartaro (A-45).
    #[serde(default)]
    pub own_sandbox: bool,
}

/// Why a conversation ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// Its work is finished, or the human closed it.
    Closed,
    /// `Limits::stop` gave `true`.
    Stopped,
    Failed(String),
}

/// A request of the agent that waits for the human.
enum Asked {
    Permission,
    Form(Form),
    /// A permission request with a question: its parameters.
    Choice(Value),
}

/// How the owner of a conversation limits it.
pub(crate) struct Limits<'a> {
    /// Stops the agent at once. The value is `true` while the agent waits for the human.
    pub stop: &'a dyn Fn(&Service, bool) -> bool,
    /// The work is finished. The conversation closes when no turn runs.
    pub finished: &'a dyn Fn(&Service) -> bool,
    /// Closes at the end of the turn, with no wait for a message.
    pub one_turn: bool,
    /// An error of the agent ends the conversation. Without it, the human can write again.
    pub fail: bool,
    /// The time that a finished conversation stays open.
    pub grace: Duration,
    /// A conversation of a project: after `grace` with no work, `close_idle_chat` decides, not
    /// `finished`. An agent that cannot continue stays open.
    pub idle_chat: bool,
}

impl Limits<'_> {
    pub(crate) const GRACE: Duration = CLOSE_GRACE;
}

/// The conversation with one agent.
pub(crate) struct Talk<'a> {
    svc: &'a mut Service,
    /// The row in `agent_sessions`.
    row: i64,
    session: String,
    /// The folder of the conversation.
    folder: PathBuf,
    input: ChildStdin,
    lines: Receiver<String>,
    events: File,
    events_file: PathBuf,
    /// The error of the last turn, when the conversation continues after it.
    turn_error: Option<String>,
    /// How full the conversation is, 0 to 100. `None`: the agent did not tell it.
    context: Option<i64>,
    limits: Limits<'a>,
    skip: bool,
    next: i64,
    asks: Asks,
    /// The open requests of the agent: the row and the ID of the JSON-RPC request.
    asked: HashMap<i64, (Value, Asked)>,
    /// The names of the commands of the agent, from the last `available_commands_update`.
    commands: Vec<String>,
    /// `session/load` sends the old messages again.
    replay: bool,
    prompting: bool,
    /// The agent can continue this conversation in a new process.
    resumes: bool,
    /// The agent closed its input or its output.
    died: bool,
    polled: Instant,
}

impl<'a> Talk<'a> {
    pub(crate) fn new(
        svc: &'a mut Service,
        row: i64,
        (input, output): (ChildStdin, ChildStdout),
        events: &Path,
        skip: bool,
        limits: Limits<'a>,
    ) -> std::io::Result<Self> {
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            let mut line = Vec::new();
            while output.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                if sender.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                    break;
                }
                line.clear();
            }
        });
        // Before the agent sends its list, the list of the conversation is the last one in the events.
        let commands = last_commands(events);
        Ok(Self {
            commands,
            svc,
            row,
            session: String::new(),
            folder: PathBuf::new(),
            input,
            lines,
            events: platform::open_log(events)?,
            events_file: events.to_path_buf(),
            turn_error: None,
            context: None,
            limits,
            skip,
            next: 0,
            asks: Asks::Server,
            asked: HashMap::new(),
            replay: false,
            prompting: false,
            resumes: false,
            died: false,
            polled: Instant::now(),
        })
    }

    /// Starts or continues the conversation `old`, sends the prompt and waits for its end.
    pub(crate) fn run(&mut self, job: &Job, old: &str, folder: &Path) -> End {
        self.folder = folder.to_path_buf();
        let end = self.open(job, old, folder).and_then(|()| self.turns(job)).unwrap_or_else(|end| end);
        if let End::Failed(text) = &end {
            self.event(json!({"kind": "error", "text": text}));
        }
        self.svc.end_talk(self.row).or_log("acp.end");
        self.event(json!({"kind": "end"}));
        end
    }

    fn open(&mut self, job: &Job, old: &str, folder: &Path) -> Result<(), End> {
        let choice = &job.choice;
        let client = json!({"name": "kartaro", "title": "Kartaro", "version": env!("CARGO_PKG_VERSION")});
        self.asks = Asks::of(&choice.agent);
        let mut able = if self.asks == Asks::Form { json!({"elicitation": {"form": {}}}) } else { json!({}) };
        // Cursor has one value for each model with each effort. This flag gives the names of the models and a separate effort.
        if choice.agent == "cursor-agent" {
            able["_meta"] = json!({"parameterizedModelPicker": true});
        }
        let init = json!({"protocolVersion": 1, "clientCapabilities": able, "clientInfo": client});
        let agent = self.call("initialize", init)?;
        if agent["protocolVersion"] != 1 {
            return Err(End::Failed(format!("the agent has version {} of ACP, not 1", agent["protocolVersion"])));
        }
        let able = &agent["agentCapabilities"];
        let resume = able["sessionCapabilities"]["resume"].is_object();
        self.resumes = resume || able["loadSession"] == true;
        // The agent has the MCP server of Kartaro in its own settings. This one has only the tools of the conversation.
        let mut servers = Vec::new();
        let tools = TalkTools::of(&self.svc.session(self.row).map_err(failed)?);
        if tools.needs_server(self.asks) {
            let exe = connect::kartaro_exe().map_err(|e| End::Failed(e.to_string()))?;
            let env = json!([{"name": "KARTARO_HOME", "value": db::home_dir()}]);
            let args = ["mcp".to_string(), "--talk".into(), self.row.to_string()];
            servers.push(json!({"name": form::SERVER, "command": exe, "args": args, "env": env}));
        }
        let mut params = json!({"cwd": folder, "mcpServers": servers});
        let opened = if old.is_empty() {
            let new = self.call("session/new", params)?;
            self.session = new["sessionId"].as_str().unwrap_or_default().to_string();
            new
        } else {
            if !self.resumes {
                return Err(End::Failed("the agent cannot continue its conversation; start over".into()));
            }
            let method = if resume { "session/resume" } else { "session/load" };
            self.session = old.to_string();
            params["sessionId"] = old.into();
            self.replay = true;
            let result = self.call(method, params);
            self.replay = false;
            result?
        };
        if self.session.is_empty() {
            return Err(End::Failed("the agent gave no session ID".into()));
        }
        // An adapter that does not know the settings works with another sandbox, so the first turn does not start.
        let mode = format!("permission-profile:{}", crate::sandbox::CODEX_PROFILE);
        if job.own_sandbox && opened["modes"]["currentModeId"] != mode {
            return Err(End::Failed(
                "the sandbox of the project is on, but the agent does not use its rules; update `codex-acp`".into(),
            ));
        }
        self.svc.save_talk_id(self.row, &self.session).map_err(failed)?;
        // The answer of `session/set_config_option` has all the options with their current values.
        let mut options = opened["configOptions"].as_array().cloned().unwrap_or_default();
        let mut chosen = vec![("model", choice.model.clone()), ("effort", choice.effort.clone())];
        // The CLI also takes names such as `gemini-helium-high`. ACP has the model and the effort apart.
        if choice.agent == "agy" {
            let (model, effort) = crate::cursor::split_effort(&choice.model);
            let effort = if choice.effort.is_empty() { effort } else { &choice.effort };
            chosen = vec![("model", model.into()), ("effort", effort.into())];
        }
        if choice.agent == "cursor-agent" && !choice.model.is_empty() {
            let name = Name::parse(&choice.model);
            let effort = Some(choice.effort.clone()).filter(|e| !e.is_empty()).unwrap_or(name.effort);
            // The CLI lists the automatic model as `auto`, but its ACP option has the value `default`.
            let model = if name.model == "auto" { "default".into() } else { name.model };
            chosen = vec![("model", model), ("effort", effort), ("fast", name.fast.to_string())];
            chosen.extend(name.thinking.map(|on| ("thinking", on.to_string())));
        }
        for (name, value) in &chosen {
            if value.is_empty() {
                continue;
            }
            let Some(at) = option_at(&options, name) else {
                // Some models of Cursor CLI have a part of their name with no option: the agent cannot change it.
                if *name != "model" && *value != choice.effort {
                    continue;
                }
                return Err(End::Failed(format!("the agent cannot take the {name} {value}")));
            };
            let Some(full) = full_value(&options[at]["options"], value) else {
                let list = values(&options[at]["options"]).join(", ");
                return Err(End::Failed(format!("the agent cannot take the {name} {value}: its list has {list}")));
            };
            let value = full.to_string();
            if options[at]["currentValue"] == value {
                continue;
            }
            let params = json!({"sessionId": self.session, "configId": options[at]["id"], "value": value});
            let mut answer = self.call("session/set_config_option", params).map_err(|end| match end {
                End::Failed(e) => End::Failed(format!("the agent cannot take the {name} {value}: {e}")),
                end => end,
            })?;
            match answer["configOptions"].take() {
                Value::Array(all) if !all.is_empty() => options = all,
                // No list: the value that Kartaro applied stays.
                _ => options[at]["currentValue"] = value.into(),
            }
        }
        // The model and the effort in use. A later change comes as an `update` of the agent.
        let mut setup = json!({"kind": "setup"});
        for (key, value) in &chosen[..2] {
            let current = option_at(&options, key).and_then(|at| options[at]["currentValue"].as_str());
            if let Some(value) = current.or(Some(value)).filter(|v| !v.is_empty()) {
                setup[*key] = value.into();
            }
        }
        self.event(setup);
        Ok(())
    }

    fn turns(&mut self, job: &Job) -> Result<End, End> {
        let mut member = job.member_context.clone();
        let mut context = job.context.clone();
        let mut hint = if self.asks == Asks::Env { ASK_HINT } else { "" };
        let mut message = Some(job.prompt.clone()).filter(|p| !p.is_empty());
        let mut idle = Instant::now();
        let mut message_id = None;
        loop {
            if let Some(text) = message.take_if(|m| self.is_command(m)) {
                // A command goes first: only the context of the member goes with it, after it. The context of the
                // project, the news and the hint wait for a normal message.
                let id = message_id.take();
                let after = std::mem::take(&mut member);
                self.measured_turn(id, |talk| talk.turn("", &text, &after, ""))?;
                idle = Instant::now();
            } else if let Some(text) = message.take() {
                let news = self.svc.take_chat_news(self.row).map_err(failed)?;
                let before = [std::mem::take(&mut member), std::mem::take(&mut context), news];
                let before = before.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n");
                let hint = std::mem::take(&mut hint);
                let id = message_id.take();
                let change = match id {
                    Some(id) => self.svc.is_plan_change_message(id).map_err(failed)?.then_some(id),
                    None => None,
                };
                self.measured_turn(id, |talk| match change {
                    Some(id) => talk.plan_change_turn(id, &before, &text, hint),
                    None => talk.turn(&before, &text, "", hint),
                })?;
                idle = Instant::now();
            }
            self.svc.set_talk_turn(self.row, "idle").map_err(failed)?;
            let mut close = false;
            for r in self.svc.acp_requests(self.row).map_err(failed)? {
                match r.kind {
                    AcpRequestKind::Message if message.is_none() => {
                        message = Some(r.body);
                        message_id = Some(r.id);
                    }
                    // The next turn takes it.
                    AcpRequestKind::Message => continue,
                    AcpRequestKind::Question => {
                        self.settle(&r, true)?;
                        continue;
                    }
                    AcpRequestKind::Close => close = true,
                    // No turn works, so no human waits for it. The agent gets its answer.
                    AcpRequestKind::Permission => {
                        self.cancel(&r)?;
                        continue;
                    }
                    // The turn ended already.
                    AcpRequestKind::Cancel => {}
                }
                self.svc.close_acp_request(r.id).map_err(failed)?;
            }
            if close || message.is_none() && self.limits.one_turn {
                return Ok(End::Closed);
            }
            if message.is_none() {
                if idle.elapsed() >= self.limits.grace && self.may_close() {
                    return Ok(End::Closed);
                }
                self.wait(POLL)?;
            }
        }
    }

    fn plan_change_turn(&mut self, id: i64, context: &str, text: &str, hint: &str) -> Result<(), End> {
        let s = self.svc.session(self.row).map_err(failed)?;
        if !matches!(s.owner, crate::session::SessionOwner::Chat(_)) {
            let result = self.turn(context, text, "", hint);
            self.svc.finish_plan_change_message(id, None).map_err(failed)?;
            return result;
        }
        let start = Instant::now();
        let before = self.usage(&s);
        let result = self.turn(context, text, "", hint);
        let usage = self.usage(&s).since(&before);
        self.svc.finish_plan_change_message(id, Some((start.elapsed().as_secs() as i64, usage))).map_err(failed)?;
        result
    }

    /// The use of the conversation `s` until now.
    fn usage(&self, s: &crate::AgentSession) -> crate::usage::Usage {
        let stores = crate::session::Stores::from_env();
        let mut usage = crate::usage::read(&stores, &s.agent, &s.session).unwrap_or_default();
        usage.cost = usage.cost.or_else(|| last_cost(&self.events_file));
        usage
    }

    /// Runs one turn. The coordinator of a project saves the use and the end of each turn; `message` started it.
    fn measured_turn(
        &mut self,
        message: Option<i64>,
        turn: impl FnOnce(&mut Self) -> Result<(), End>,
    ) -> Result<(), End> {
        self.turn_error = None;
        if !self.svc.is_coordinator_chat(self.row).map_err(failed)? {
            return turn(self);
        }
        let s = self.svc.session(self.row).map_err(failed)?;
        let start = Instant::now();
        let before = self.usage(&s);
        // The process that fails here saves the failure at its end.
        turn(self)?;
        let error = self.turn_error.take();
        let stores = crate::session::Stores::from_env();
        let until = crate::quota::limit_until(&stores, &s.agent, &s.session, error.as_deref().unwrap_or_default());
        let end = crate::service::TurnEnd {
            secs: start.elapsed().as_secs() as i64,
            usage: self.usage(&s).since(&before),
            context: self.context,
            failed: error.is_some(),
            until,
        };
        self.svc.end_coordinator_turn(self.row, message, &end).map_err(failed)
    }

    /// The message starts with `/` and the name of a command that the agent has.
    fn is_command(&self, text: &str) -> bool {
        let name = text.strip_prefix('/').and_then(|t| t.split(char::is_whitespace).next());
        name.is_some_and(|name| self.commands.iter().any(|c| c == name))
    }

    fn may_close(&mut self) -> bool {
        if !self.limits.idle_chat {
            return (self.limits.finished)(self.svc);
        }
        let close = self.resumes && self.svc.close_idle_chat(self.row).or_log("acp.idle").unwrap_or_default();
        if close {
            journal::info("agent.idle", "", format!("conversation {}: closed because it was idle", self.row));
        }
        close
    }

    /// One prompt and its answer. The agent gets `context` before `text`, then `after` and `hint` after it. The
    /// conversation shows `context` and `after` apart, and does not show `hint`. Each `@path` of `text` also goes as a link, but not with a command.
    fn turn(&mut self, context: &str, text: &str, after: &str, hint: &str) -> Result<(), End> {
        self.svc.set_talk_turn(self.row, "working").map_err(failed)?;
        let mut full = text.to_string();
        if !context.is_empty() {
            self.event(json!({"kind": "context", "text": context}));
            full = format!("{context}\n\n{text}");
        }
        if !after.is_empty() {
            self.event(json!({"kind": "context", "text": after}));
            full = format!("{full}\n\n{after}");
        }
        if !hint.is_empty() {
            full = format!("{full}\n\n{hint}");
        }
        self.event(json!({"kind": "user", "text": text}));
        self.prompting = true;
        let mut prompt = vec![json!({"type": "text", "text": full})];
        if !self.is_command(text) {
            let link = |m: files::Mention| json!({"type": "resource_link", "uri": m.uri, "name": m.name});
            prompt.extend(files::mentions(&self.folder, text).into_iter().map(link));
        }
        let result = self.call("session/prompt", json!({"sessionId": self.session, "prompt": prompt}));
        self.prompting = false;
        // Nothing waits for these answers anymore.
        for r in self.svc.acp_requests(self.row).map_err(failed)? {
            match r.kind {
                AcpRequestKind::Permission => self.svc.close_acp_request(r.id).map_err(failed)?,
                AcpRequestKind::Question => self.settle(&r, true)?,
                _ => {}
            }
        }
        self.asked.clear();
        match result {
            Ok(end) => {
                self.event(json!({"kind": "turn", "reason": end["stopReason"]}));
                // No human reads the end of this conversation, so an unfinished work is a failure.
                if let Some(reason @ ("refusal" | "max_tokens" | "max_turn_requests")) = end["stopReason"].as_str()
                    && self.limits.one_turn
                {
                    return Err(End::Failed(format!("the agent stopped before the end: {reason}")));
                }
            }
            Err(End::Failed(e)) if !self.limits.fail && !self.died => {
                self.event(json!({"kind": "error", "text": e}));
                self.turn_error = Some(e);
            }
            Err(end) => return Err(end),
        }
        Ok(())
    }

    /// Sends a request and waits for its answer. It also does the requests of the agent.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, End> {
        self.next += 1;
        let (id, start) = (self.next, Instant::now());
        self.send(json!({"id": id, "method": method, "params": params}))?;
        loop {
            if let Some(mut message) = self.wait(POLL)?
                && message["id"] == id
            {
                if message["error"].is_object() {
                    return Err(End::Failed(error_text(&message["error"])));
                }
                return Ok(message["result"].take());
            }
            if !self.prompting && start.elapsed() > START_LIMIT {
                return Err(End::Failed(format!("the agent did not answer {method}")));
            }
        }
    }

    fn send(&mut self, mut message: Value) -> Result<(), End> {
        message["jsonrpc"] = "2.0".into();
        let sent = writeln!(self.input, "{message}").and_then(|()| self.input.flush());
        sent.map_err(|_| self.dead())
    }

    fn dead(&mut self) -> End {
        self.died = true;
        End::Failed("the agent process stopped".into())
    }

    /// Waits for one message. An answer to a request of Kartaro goes to the caller.
    fn wait(&mut self, time: Duration) -> Result<Option<Value>, End> {
        if self.polled.elapsed() >= POLL {
            self.polled = Instant::now();
            self.poll()?;
        }
        let line = match self.lines.recv_timeout(time) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => return Err(self.dead()),
        };
        // Some agents also write plain text there.
        let Ok(message) = serde_json::from_str::<Value>(&line) else { return Ok(None) };
        let Some(method) = message["method"].as_str() else { return Ok(Some(message)) };
        match (method, message.get("id")) {
            ("session/update", _) => {
                let update = &message["params"]["update"];
                if let (Some(used), Some(size @ 1..)) = (update["used"].as_i64(), update["size"].as_i64()) {
                    self.context = Some(used * 100 / size);
                }
                let commands = command_names(update);
                // A replay sends the old messages again, but the list of commands is the current one.
                if !self.replay || commands.is_some() {
                    self.event(json!({"kind": "update", "update": update}));
                }
                if let Some(commands) = commands {
                    self.commands = commands;
                }
            }
            ("session/request_permission", Some(id)) => self.ask(id.clone(), &message["params"])?,
            ("elicitation/create", Some(id)) if self.asks == Asks::Form => {
                self.ask_form(id.clone(), &message["params"])?;
            }
            ("$/cancel_request", None) => self.withdraw(&message["params"]["requestId"])?,
            (_, Some(id)) => {
                let error = json!({"code": -32601, "message": format!("Kartaro has no method {method}")});
                self.send(json!({"id": id, "error": error}))?;
            }
            _ => {}
        }
        Ok(None)
    }

    /// Reads what the human did while the agent works.
    fn poll(&mut self) -> Result<(), End> {
        let requests = self.svc.acp_requests(self.row).map_err(failed)?;
        let waits = !self.prompting || requests.iter().any(AcpRequest::waits);
        if (self.limits.stop)(self.svc, waits) {
            return Err(End::Stopped);
        }
        if !self.prompting {
            return Ok(());
        }
        for r in requests {
            match r.kind {
                // The next turn sends it.
                AcpRequestKind::Message => {}
                AcpRequestKind::Close => return Err(End::Closed),
                AcpRequestKind::Cancel => {
                    self.send(json!({"method": "session/cancel", "params": {"sessionId": self.session}}))?;
                    for open in self.svc.acp_requests(self.row).map_err(failed)? {
                        self.cancel(&open)?;
                    }
                    self.svc.close_acp_request(r.id).map_err(failed)?;
                    // The other rows of the list are not current now.
                    return Ok(());
                }
                AcpRequestKind::Question => self.settle(&r, false)?,
                AcpRequestKind::Permission => {
                    if r.answer.is_empty() {
                        continue;
                    }
                    if let Some((id, _)) = self.asked.remove(&r.id) {
                        self.permit(id, &r.answer)?;
                    }
                    self.svc.close_acp_request(r.id).map_err(failed)?;
                }
            }
        }
        Ok(())
    }

    /// Cancels a permission request or a question of the agent.
    fn cancel(&mut self, r: &AcpRequest) -> Result<(), End> {
        match r.kind {
            AcpRequestKind::Question => self.settle(r, true),
            AcpRequestKind::Permission => {
                if let Some((id, _)) = self.asked.remove(&r.id) {
                    self.send(cancelled(&id))?;
                }
                self.svc.close_acp_request(r.id).map_err(failed)
            }
            _ => Ok(()),
        }
    }

    /// The agent does not wait for the request `id` anymore.
    fn withdraw(&mut self, id: &Value) -> Result<(), End> {
        let Some(row) = self.asked.iter().find(|(_, (asked, _))| asked == id).map(|(row, _)| *row) else {
            return Ok(());
        };
        let list = self.svc.acp_requests(self.row).map_err(failed)?;
        list.iter().find(|r| r.id == row).map_or(Ok(()), |r| self.cancel(r))
    }

    /// Gives the answer of a question to the agent and keeps it in the events. A question with no answer
    /// stays open, unless `end`. The MCP server of a question tool reads the answer from the database.
    fn settle(&mut self, r: &AcpRequest, end: bool) -> Result<(), End> {
        if r.waits() && !end {
            return Ok(());
        }
        let answers: Option<Vec<Answer>> = serde_json::from_str(&r.answer).ok();
        let state = match answers.as_deref() {
            None => "cancelled",
            Some([]) => "declined",
            Some(_) => "answered",
        };
        let answers = answers.unwrap_or_default();
        if let Some((id, asked)) = self.asked.remove(&r.id) {
            let reply = match &asked {
                Asked::Form(form) if state == "answered" => json!({"id": id, "result": form.result(&answers)}),
                Asked::Form(_) => {
                    json!({"id": id, "result": {"action": if state == "declined" { "decline" } else { "cancel" }}})
                }
                Asked::Choice(params) => {
                    match if state == "declined" { form::skip(params) } else { form::chosen(params, &answers) } {
                        Some(option) => selected(&id, &option),
                        None => cancelled(&id),
                    }
                }
                Asked::Permission => cancelled(&id),
            };
            // At the end of a turn the agent can be gone.
            let sent = self.send(reply);
            if !end {
                sent?;
            }
        }
        let questions = r.question().unwrap_or_default().questions;
        self.event(json!({"kind": "question", "state": state, "questions": questions, "answers": answers}));
        self.svc.close_acp_request(r.id).map_err(failed)
    }

    /// The agent asks for a permission.
    fn ask(&mut self, id: Value, params: &Value) -> Result<(), End> {
        // "Skip permissions" must not answer a question, so this comes first.
        if let Some(question) = form::choice(params) {
            return self.save_question(id, &question, Asked::Choice(params.clone()));
        }
        let once = || params["options"].as_array()?.iter().find(|o| o["kind"] == "allow_once")?["optionId"].as_str();
        if (self.skip || form::own_tool(params))
            && let Some(option) = once()
        {
            return self.permit(id, option);
        }
        let body = json!({"toolCall": params["toolCall"], "options": params["options"]});
        let row = self.svc.ask_permission(self.row, &body.to_string()).map_err(failed)?;
        self.asked.insert(row, (id, Asked::Permission));
        Ok(())
    }

    /// The agent asks with a form.
    fn ask_form(&mut self, id: Value, params: &Value) -> Result<(), End> {
        match form::read(params) {
            Ok((question, form)) => self.save_question(id, &question, Asked::Form(form)),
            Err(e) => self.send(json!({"id": id, "error": {"code": -32602, "message": e}})),
        }
    }

    fn save_question(&mut self, id: Value, question: &TalkQuestion, asked: Asked) -> Result<(), End> {
        match self.svc.ask_question(self.row, question) {
            Ok(row) => {
                self.asked.insert(row, (id, asked));
                Ok(())
            }
            Err(Error::Invalid(e)) => self.send(json!({"id": id, "error": {"code": -32602, "message": e}})),
            Err(e) => Err(failed(e)),
        }
    }

    fn permit(&mut self, id: Value, option: &str) -> Result<(), End> {
        self.send(selected(&id, option))
    }

    /// Adds a line to the events. The GUI reads the file while it grows.
    fn event(&mut self, mut event: Value) {
        event["at"] = crate::now().into();
        writeln!(self.events, "{event}").or_log("acp.events");
    }
}

/// The answer to a permission request.
fn selected(id: &Value, option: &str) -> Value {
    json!({"id": id, "result": {"outcome": {"outcome": "selected", "optionId": option}}})
}

fn cancelled(id: &Value) -> Value {
    json!({"id": id, "result": {"outcome": {"outcome": "cancelled"}}})
}

fn failed(e: Error) -> End {
    End::Failed(e.to_string())
}

fn error_text(error: &Value) -> String {
    let text = error["message"].as_str().unwrap_or("unknown error");
    match error["data"]["details"].as_str().or(error["data"]["message"].as_str()) {
        Some(details) => format!("{text}: {details}"),
        None if error["code"] == -32000 => format!("{text}: sign in with the CLI of the agent in a terminal"),
        None => text.to_string(),
    }
}

/// The position of the option `name` of a conversation.
fn option_at(options: &[Value], name: &str) -> Option<usize> {
    options.iter().position(|o| match name {
        "model" => o["category"] == "model",
        // Cursor CLI also gives the on/off option `thinking` this category.
        "effort" => o["category"] == "thought_level" && o["id"] != "thinking",
        _ => o["id"] == name,
    })
}

/// The value of an option with the name `name`. `None` when the option has a list and `name` is not in it.
/// Junie puts the provider before the name of a model, for example `v1:12:jetbrains-ai:gpt-6`, and has the values in groups.
fn full_value<'a>(options: &'a Value, name: &'a str) -> Option<&'a str> {
    let list = values(options);
    if list.is_empty() || list.contains(&name) {
        return Some(name);
    }
    // Cursor CLI has this second name for some models.
    if name == "xhigh" && list.contains(&"extra-high") {
        return Some("extra-high");
    }
    let mut found = list.into_iter().filter(|v| v.strip_suffix(name).is_some_and(|start| start.ends_with(':')));
    match (found.next(), found.next()) {
        (Some(value), None) => Some(value),
        _ => None,
    }
}

/// The `value` of each option of a list. The options can be in groups.
fn values(options: &Value) -> Vec<&str> {
    options
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|o| o["options"].as_array().map_or(std::slice::from_ref(o), Vec::as_slice))
        .filter_map(|o| o["value"].as_str())
        .collect()
}

/// The names in an `available_commands_update`. `None` for another update.
fn command_names(update: &Value) -> Option<Vec<String>> {
    if update["sessionUpdate"] != "available_commands_update" {
        return None;
    }
    let list = update["availableCommands"].as_array().into_iter().flatten();
    Some(list.filter_map(|c| c["name"].as_str()).map(String::from).collect())
}

/// The names in the last list of commands of the events. Empty when there is none.
fn last_commands(events: &Path) -> Vec<String> {
    let Ok(file) = File::open(events) else { return Vec::new() };
    let lines = BufReader::new(file).lines().map_while(Result::ok);
    let names = |line: String| command_names(&serde_json::from_str::<Value>(&line).ok()?["update"]);
    // Only the lines with a list are parsed: the file can be large.
    lines.filter(|l| l.contains("\"available_commands_update\"")).filter_map(names).last().unwrap_or_default()
}

/// The cost in the last usage update of the events, in US dollars. It counts from the start of the conversation.
pub(crate) fn last_cost(events: &Path) -> Option<f64> {
    let lines = BufReader::new(File::open(events).ok()?).lines().map_while(Result::ok);
    let cost = |line: String| {
        let update = &serde_json::from_str::<Value>(&line).ok()?["update"];
        (update["cost"]["currency"] == "USD").then(|| update["cost"]["amount"].as_f64())?
    };
    // Only the lines with a cost are parsed: the file can be large.
    lines.filter(|l| l.contains("\"cost\"")).filter_map(cost).last()
}

/// How to install the ACP adapter of `bin`, when it is a separate program.
pub fn install_hint(bin: &str) -> Option<&'static str> {
    match bin {
        "claude" => Some("npm install -g @agentclientprotocol/claude-agent-acp"),
        "codex" => Some("npm install -g @agentclientprotocol/codex-acp"),
        "pi" => Some("npm install -g pi-acp"),
        _ => None,
    }
}

/// `true` when the conversations of the CLI have the same ID in ACP and in its terminal. The other
/// CLIs were not tested, so their conversations continue only in the same mode.
pub(crate) fn shares_conversations(agent: &str) -> bool {
    matches!(agent, "claude" | "codex" | "opencode" | "commandcode" | "agy" | "junie" | "grok")
}

/// The open permission requests in `list`.
pub fn permissions(list: &[AcpRequest]) -> impl Iterator<Item = &AcpRequest> {
    list.iter().filter(|r| r.kind == AcpRequestKind::Permission && r.answer.is_empty())
}

/// The open questions in `list`.
pub fn questions(list: &[AcpRequest]) -> impl Iterator<Item = &AcpRequest> {
    list.iter().filter(|r| r.kind == AcpRequestKind::Question && r.answer.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effort_is_not_the_thinking_switch() {
        let option = |id: &str, category: &str| json!({"id": id, "category": category});
        let thinking = option("thinking", "thought_level");
        let options = [option("m", "model"), thinking.clone(), option("reasoning", "thought_level")];
        assert_eq!(
            ["model", "effort", "thinking", "fast"].map(|n| option_at(&options, n)),
            [Some(0), Some(2), Some(1), None]
        );
        assert_eq!(option_at(&[thinking], "effort"), None);
        assert_eq!(full_value(&json!([{"value": "high"}, {"value": "extra-high"}]), "xhigh"), Some("extra-high"));
    }

    #[test]
    fn an_error_tells_what_to_do() {
        let text = |error: Value| error_text(&error);
        assert_eq!(text(json!({"code": 1, "message": "a"})), "a");
        assert_eq!(text(json!({"code": 1, "message": "a", "data": {"details": "b"}})), "a: b");
        assert!(text(json!({"code": -32000, "message": "a"})).contains("sign in"));
        assert_eq!(text(json!({})), "unknown error");
    }

    #[test]
    fn a_model_can_have_its_provider_in_the_value() {
        let options = json!([
            {"group": "a", "options": [{"value": "mix"}, {"value": "v1:x:gpt-6"}, {"value": "v1:x:two"}]},
            {"group": "b", "options": [{"value": "v1:y:two"}]},
            {"value": "plain"},
        ]);
        let value = |name| full_value(&options, name);
        assert_eq!([value("gpt-6"), value("mix"), value("plain")], [Some("v1:x:gpt-6"), Some("mix"), Some("plain")]);
        // Two values end with the name, or the list does not have the name: the start fails.
        assert_eq!([value("two"), value("pt-6")], [None, None]);
        // No list: the option takes any value.
        assert_eq!(full_value(&Value::Null, "a"), Some("a"));
    }

    #[test]
    fn only_some_agents_need_an_adapter() {
        for bin in ["claude", "codex", "pi"] {
            assert!(install_hint(bin).is_some());
        }
        assert!(install_hint("opencode").is_none());
        assert!(shares_conversations("claude") && shares_conversations("grok") && !shares_conversations("gemini"));
    }
}
