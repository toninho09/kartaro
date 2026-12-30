//! The conversations of the agent CLIs (P-39): the arguments that start or continue one, and the
//! search for its ID in the files of the CLI. Kartaro only reads these files. They can change with
//! a new version of the CLI: then the search finds nothing and "Continue" is not available.
//! Doc: docs/business-rules/workflow/conversations.md

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};

use crate::config::{AgentOption, RunMode};
use crate::cursor;
use crate::journal::OrLog;
use crate::workflow::AgentChoice;
use crate::{Error, Service, models, platform};

/// What an agent works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionOwner {
    Run(i64),
    Plan(i64),
    /// "Run agent" of a task (P-45).
    Task(i64),
    /// The agent that a schedule started (P-52).
    Schedule(i64),
    /// A conversation of a project with no card (P-89). The value is the ID of the conversation itself.
    Chat(i64),
    /// The agent that reviews the draft of a plan.
    DraftReview(i64),
}

/// One conversation of an agent CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSession {
    /// The member of the team in this conversation, while the member is not archived (P-133).
    pub member: Option<i64>,
    pub id: i64,
    pub owner: SessionOwner,
    /// The key of the project.
    pub project: String,
    /// The first line of the first message of a `Chat`. Else empty.
    pub title: String,
    /// The CLI, for example `claude`.
    pub agent: String,
    /// The ID that the CLI knows. Empty: not known, so the agent cannot continue.
    pub session: String,
    pub folder: PathBuf,
    /// The branch, when `folder` is the worktree of a "Run agent" (P-149).
    pub branch: Option<String>,
    pub created_at: i64,
    /// The last start of the process.
    pub started_at: i64,
    /// Kartaro does not know the end of the process.
    pub running: bool,
    /// Kartaro talks to the agent with ACP (P-80).
    pub acp: bool,
    /// The turn of an ACP agent: `working`, or `idle` when it waits for a message. Else empty.
    pub turn: String,
    /// A conversation of a project has an answer that the human did not see.
    pub unread: bool,
    /// The human keeps this conversation of a project at the top of the list.
    pub pinned: bool,
}

impl AgentSession {
    /// `true` when an agent in `mode` can find this conversation (P-80).
    pub fn continues_in(&self, mode: RunMode) -> bool {
        let same = self.acp == (mode == RunMode::Acp);
        !self.session.is_empty() && (same || crate::acp::shares_conversations(&self.agent))
    }
}

/// A CLI creates its conversation at the first prompt. The user can need some time to trust the folder.
const FIND_SECS: i64 = 600;

/// `true` when the arguments of the command select a conversation already.
fn selects_session(agent: &str, words: &[&str]) -> bool {
    let flags: &[&str] = match agent {
        "claude" => &["--session-id", "--resume", "-r", "--continue", "-c"],
        "pi" => &["--session-id", "--session", "--resume", "-r", "--continue", "-c", "--no-session"],
        "opencode" => &["--session", "-s", "--continue", "-c"],
        "agy" => &["--conversation", "--resume", "-r", "--continue", "-c"],
        "codex" => &["resume", "fork"],
        "cursor-agent" => &["--new-session-id", "--resume", "--continue"],
        "gemini" => &["--session-id", "--session-file", "--resume", "-r"],
        "commandcode" => &["--session", "--resume", "-r", "--continue", "-c", "--no-session", "--fork-session"],
        "copilot" => &["--session-id", "--resume", "-r", "--continue", "--connect"],
        "junie" => &["--session-id", "--resume", "--fork-session"],
        "grok" => &["--session-id", "-s", "--resume", "-r", "--continue", "-c", "--fork-session"],
        _ => return true,
    };
    words.iter().any(|w| flags.contains(&w.split('=').next().unwrap_or(w)))
}

/// The argument of `option` for the CLI in this command. The value comes after it. `None`: the CLI has none.
pub(crate) fn argument(agent: &str, command: &str, option: AgentOption) -> Option<&'static str> {
    let runs = command.split(' ').any(|w| w == "run");
    match (option, agent) {
        (
            AgentOption::Model,
            "claude" | "codex" | "agy" | "gemini" | "opencode" | "pi" | "cursor-agent" | "commandcode" | "copilot"
            | "junie" | "grok",
        ) => Some("--model"),
        // Cursor CLI has no such argument: `cursor_effort` moves the value into the model.
        (AgentOption::Effort, "claude" | "agy" | "cursor-agent" | "commandcode" | "junie" | "grok") => Some("--effort"),
        (AgentOption::Effort, "copilot") => Some("--reasoning-effort"),
        (AgentOption::Effort, "pi") => Some("--thinking"),
        // The terminal of OpenCode has no option for the effort.
        (AgentOption::Effort, "opencode") if runs => Some("--variant"),
        (AgentOption::Effort, "codex") => Some(CODEX_EFFORT),
        (AgentOption::Profile, "claude" | "agy" | "opencode" | "copilot" | "junie" | "grok") => Some("--agent"),
        _ => None,
    }
}

/// Codex has a key of its config file for the effort: `-c model_reasoning_effort=high`.
const CODEX_EFFORT: &str = "model_reasoning_effort";

/// The efforts that the lists show for the CLI. OpenCode accepts the ones of the model.
pub fn efforts(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => &["low", "medium", "high", "xhigh", "max"],
        "agy" => &["none", "low", "medium", "high", "xhigh", "max"],
        "pi" => &["off", "minimal", "low", "medium", "high", "xhigh", "max"],
        "codex" => &["low", "medium", "high", "xhigh", "max"],
        "opencode" => &["minimal", "low", "medium", "high", "xhigh", "max"],
        // Each model of Command Code accepts some of them.
        "commandcode" => &["off", "low", "medium", "high", "xhigh", "max"],
        // Each model accepts some of them.
        "copilot" | "junie" | "cursor-agent" => &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
        "gemini" => &[],
        _ => &["low", "medium", "high"],
    }
}

/// The command with the options of `choice` (P-41, P-44). An option replaces the same option of the
/// command, or its field, for example `{model}`. An empty option changes nothing. An error is better
/// than a run with different options.
pub fn with_choice(template: &str, choice: &AgentChoice) -> Result<String, Error> {
    let command = with_options(template, choice)?;
    if choice.agent == "opencode" && !choice.options().is_empty() && models::opencode_major() >= 2 {
        return opencode_2(&command);
    }
    if choice.agent == "cursor-agent" && !choice.effort.is_empty() {
        return cursor_effort(&command, models::cursor_names);
    }
    Ok(command)
}

fn with_options(template: &str, choice: &AgentChoice) -> Result<String, Error> {
    let mut command = template.trim().to_string();
    // Each option goes to the same place, so the last one comes first in the command.
    for (option, name, value) in [
        (AgentOption::Effort, "effort", &choice.effort),
        (AgentOption::Model, "model", &choice.model),
        (AgentOption::Profile, "agent profile", &choice.profile),
    ] {
        let agent = &choice.agent;
        if command.contains(option.field()) {
            if value.is_empty() {
                return Err(Error::Invalid(format!("the command of {agent} needs a value for {}", option.field())));
            }
            command = command.replace(option.field(), &platform::quote(value));
        } else if !value.is_empty() {
            let bin = Path::new(command.split(' ').next().unwrap_or_default()).file_name().unwrap_or_default();
            let argument = argument(agent, &command, option).filter(|_| bin == agent.as_str());
            let Some(argument) = argument else {
                return Err(Error::Invalid(format!("the command of {agent} cannot take the {name} {value}")));
            };
            command = with_argument(&command, argument, &platform::quote(value));
        }
    }
    Ok(command)
}

/// The command for OpenCode 2 from the command for OpenCode 1. In the version 2, the full terminal
/// takes no profile and no model, but `opencode mini` does. The effort is a part of the model.
pub(crate) fn opencode_2(command: &str) -> Result<String, Error> {
    let mut words: Vec<String> = command.split(' ').map(String::from).collect();
    if let Some(i) = words.iter().position(|w| w == "--variant") {
        let effort = words.drain(i..words.len().min(i + 2)).next_back().unwrap_or_default();
        let (at, start) = match words.iter().position(|w| w == "--model" || w == "-m") {
            Some(i) => (i + 1, ""),
            None => (words.iter().position(|w| w.starts_with("--model=")).unwrap_or(words.len()), "--model="),
        };
        let Some(word) = words.get_mut(at) else {
            return Err(Error::Invalid(format!("OpenCode 2 needs a model for the effort {effort}")));
        };
        let model = word[start.len()..].trim_matches('\'');
        *word = format!("{start}{}", platform::quote(&format!("{model}#{effort}")));
    }
    let subcommand = words.get(1).is_some_and(|w| matches!(w.as_str(), "run" | "mini"));
    if !subcommand
        && words.iter().any(|w| matches!(w.as_str(), "--agent" | "--model" | "-m") || w.starts_with("--model="))
    {
        words.insert(1, "mini".into());
        // `opencode mini` does not have this option, so it asks for permissions (P-79).
        words.retain(|w| !skips("opencode", w));
    }
    Ok(words.join(" "))
}

/// The command for Cursor CLI: the effort is a part of the name of the model, for example `gpt-5.5-high` (P-147).
/// `names` gives the list of the CLI. In a name with `[...]`, the effort is a parameter.
fn cursor_effort(command: &str, names: impl Fn() -> Result<Vec<String>, Error>) -> Result<String, Error> {
    let mut words: Vec<String> = command.split(' ').map(String::from).collect();
    // The command has a field for the effort.
    let Some(i) = words.iter().position(|w| w == "--effort") else { return Ok(command.to_string()) };
    let effort = words.drain(i..words.len().min(i + 2)).next_back().unwrap_or_default();
    let (at, start) = match words.iter().position(|w| w == "--model") {
        Some(i) => (i + 1, ""),
        None => (words.iter().position(|w| w.starts_with("--model=")).unwrap_or(words.len()), "--model="),
    };
    let Some(word) = words.get_mut(at) else {
        return Err(Error::Invalid(format!("Cursor CLI needs a model for the effort {effort}")));
    };
    let model = word[start.len()..].trim_matches('\'');
    let Some((name, old)) = model.trim_end_matches(']').split_once('[') else {
        let names = names()?;
        let full = cursor::with_effort(&names, model, &effort)
            .ok_or_else(|| Error::Invalid(format!("Cursor CLI has no model {model} with the effort {effort}")))?;
        *word = format!("{start}{}", platform::quote(full));
        return Ok(words.join(" "));
    };
    let mut options: Vec<&str> = old.split(',').filter(|o| !o.is_empty() && !o.starts_with("effort=")).collect();
    let new = format!("effort={effort}");
    options.push(&new);
    *word = format!("{start}{}", platform::quote(&format!("{name}[{}]", options.join(","))));
    Ok(words.join(" "))
}

/// The options that skip the permissions of the CLI (P-79). Kartaro adds the first one. The others
/// have the same result. Pi has no permissions.
fn skip_arguments(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" | "agy" => &["--dangerously-skip-permissions"],
        "codex" => &["--dangerously-bypass-approvals-and-sandbox", "--yolo"],
        "opencode" => &["--auto"],
        "gemini" => &["--yolo", "-y"],
        "cursor-agent" => &["--force", "-f", "--yolo"],
        "commandcode" => &["--yolo", "--dangerously-skip-permissions"],
        "copilot" => &["--yolo", "--allow-all"],
        "junie" => &["--brave"],
        "grok" => &["--always-approve"],
        _ => &[],
    }
}

/// `true` when `word` is an option that skips the permissions of the CLI.
pub(crate) fn skips(agent: &str, word: &str) -> bool {
    skip_arguments(agent).contains(&word)
}

/// The command with the option that skips the permissions (P-79). `None`: the command cannot take it.
pub(crate) fn with_skip(agent: &str, command: &str) -> Option<String> {
    let argument = skip_arguments(agent).first()?;
    let mut words: Vec<&str> = command.trim().split(' ').collect();
    if Path::new(words[0]).file_name()? != agent {
        return None;
    }
    if words.iter().any(|w| skips(agent, w)) {
        return Some(words.join(" "));
    }
    // The CLI stops when the command has one of these options too.
    let conflicts: &[&str] = match agent {
        "codex" => &["-a", "--ask-for-approval", "--approve-for-me"],
        "gemini" => &["--approval-mode"],
        // The small terminal of OpenCode does not have the option.
        "opencode" => &["mini"],
        // Junie has the option only in a terminal.
        "junie" => &["--task"],
        "grok" => &["--permission-mode"],
        _ => &[],
    };
    if words.iter().any(|w| conflicts.contains(&w.split('=').next().unwrap_or(w))) {
        return None;
    }
    words.insert(options_start(&words), argument);
    Some(words.join(" "))
}

/// The index of the first option. A subcommand has its own options.
fn options_start(words: &[&str]) -> usize {
    if words.get(1).is_some_and(|w| matches!(*w, "run" | "exec")) { 2 } else { 1 }
}

/// The command with `argument` and its quoted value.
fn with_argument(command: &str, argument: &str, value: &str) -> String {
    let mut words: Vec<&str> = command.split(' ').collect();
    let joined = format!("{argument}={value}");
    let prefix = format!("{argument}=");
    if let Some(i) = words.iter().position(|w| w.starts_with(&prefix)) {
        words[i] = &joined;
    } else if let Some(i) = words.iter().position(|w| *w == argument || argument == "--model" && *w == "-m") {
        words.splice(i + 1..words.len().min(i + 2), [value]);
    } else {
        let at = options_start(&words);
        let new = if argument == CODEX_EFFORT { ["-c", &joined] } else { [argument, value] };
        words.splice(at..at, new);
    }
    words.join(" ")
}

/// The words of a command that Kartaro can change: it starts with the CLI and has a prompt.
fn plain_words<'a>(agent: &str, template: &'a str) -> Option<Vec<&'a str>> {
    // The text stays the same except for the new arguments, so quotes with spaces are safe.
    let words: Vec<&str> = template.trim().split(' ').collect();
    let bin = Path::new(words[0]).file_name()?;
    let plain = bin == agent && words.contains(&"{prompt}") && !selects_session(agent, &words[1..]);
    plain.then_some(words)
}

/// The command that starts a conversation with the ID `id`. `None`: the CLI selects the ID itself.
fn start_command(agent: &str, template: &str, id: &str) -> Option<String> {
    let argument = match agent {
        // Gemini CLI has this argument since April 2026.
        "claude" | "pi" | "gemini" | "copilot" | "grok" => "--session-id",
        // The help of Cursor CLI does not show this argument.
        "cursor-agent" => "--new-session-id",
        _ => return None,
    };
    let mut words = plain_words(agent, template)?;
    words.splice(1..1, [argument, id]);
    Some(words.join(" "))
}

/// The command that continues the conversation `id`. `None`: not possible with this command.
fn resume_command(agent: &str, template: &str, mode: RunMode, id: &str) -> Option<String> {
    let mut words = plain_words(agent, template)?;
    let prompt = words.iter().position(|w| *w == "{prompt}")?;
    match agent {
        "claude" | "cursor-agent" | "gemini" | "commandcode" | "grok" => drop(words.splice(1..1, ["--resume", id])),
        "pi" => drop(words.splice(1..1, ["--session-id", id])),
        "agy" => drop(words.splice(1..1, ["--conversation", id])),
        // The value of `--resume` is optional, so it must be in the same word.
        "copilot" => {
            let resume = format!("--resume={id}");
            words.insert(1, &resume);
            return Some(words.join(" "));
        }
        "junie" if mode == RunMode::Headless => drop(words.splice(1..1, ["--session-id", id])),
        "junie" => drop(words.splice(1..1, ["--resume", "--session-id", id])),
        // Not tested with a real Codex: `codex resume <id> <prompt>` and `codex exec resume <id> <prompt>`.
        "codex" => drop(words.splice(prompt..prompt, ["resume", id])),
        "opencode" if mode == RunMode::Headless => {
            let run = words.iter().position(|w| *w == "run")? + 1;
            words.splice(run..run, ["--session", id]);
        }
        "opencode" if words[1] == "mini" => drop(words.splice(2..2, ["--session", id])),
        // `opencode --session <id> --prompt` opens the conversation and does not send the prompt.
        "opencode" => {
            if words[prompt - 1] != "--prompt" {
                return None;
            }
            words.remove(prompt - 1);
            words.splice(1..1, ["run", "-i", "--session", id]);
        }
        _ => return None,
    }
    Some(words.join(" "))
}

/// OpenCode 2 has no `run -i`. Its small terminal continues a conversation and sends the prompt.
fn opencode_2_resume(command: &str) -> String {
    let mini = command.replacen(" run -i --session ", " mini --session ", 1);
    if mini == command {
        return mini;
    }
    // `opencode mini` does not have the option that skips the permissions (P-79).
    let words: Vec<&str> = mini.split(' ').filter(|w| !skips("opencode", w)).collect();
    words.join(" ").replacen("{prompt}", "--prompt {prompt}", 1)
}

/// A random UUID (version 4).
fn new_id() -> Result<String, Error> {
    let mut b = [0u8; 16];
    crate::platform::random_bytes(&mut b).map_err(|e| Error::Invalid(format!("cannot make a session ID: {e}")))?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    Ok([&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-"))
}

/// `resume_command` for the installed version of the CLI.
fn continue_command(agent: &str, template: &str, mode: RunMode, id: &str) -> Option<String> {
    let command = resume_command(agent, template, mode, id)?;
    if agent == "opencode" && mode != RunMode::Headless && models::opencode_major() >= 2 {
        return Some(opencode_2_resume(&command));
    }
    Some(command)
}

/// `true` when a conversation of the agent can continue with this command.
pub(crate) fn can_resume(agent: &str, template: &str, mode: RunMode) -> bool {
    resume_command(agent, template, mode, "id").is_some()
}

/// The run `run` continues the conversation `s` of the author of the card (P-61). `None`: the
/// command cannot continue it, and nothing changes.
pub(crate) fn adopt(
    svc: &mut Service,
    s: &AgentSession,
    run: i64,
    template: &str,
    mode: RunMode,
) -> Result<Option<String>, Error> {
    let command = continue_command(&s.agent, template, mode, &s.session);
    if command.is_some() {
        svc.adopt_session(s.id, run)?;
    }
    Ok(command)
}

/// Saves the start of an agent and gives the command for it. With `resume`, the agent continues
/// the last conversation of `owner`.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    svc: &mut Service,
    owner: SessionOwner,
    agent: &str,
    template: &str,
    mode: RunMode,
    folder: &Path,
    resume: bool,
    member: Option<i64>,
) -> Result<String, Error> {
    if resume {
        let old = svc.last_session(owner)?.filter(|s| s.continues_in(mode));
        let command = old.as_ref().and_then(|s| continue_command(agent, template, mode, &s.session));
        let (Some(old), Some(command)) = (old, command) else {
            return Err(Error::Invalid("the agent cannot continue its conversation; start over".into()));
        };
        svc.resume_session(old.id)?;
        return Ok(command);
    }
    let id = new_id()?;
    let command = start_command(agent, template, &id);
    svc.open_session(owner, agent, member, command.as_ref().map_or("", |_| &id), folder)?;
    Ok(command.unwrap_or_else(|| template.to_string()))
}

/// The command that opens the conversation `s` of a task again, with no prompt: the human writes the next message.
pub fn continue_task(svc: &mut Service, s: &AgentSession, template: &str) -> Result<String, Error> {
    let command = prepare(svc, s.owner, &s.agent, template, RunMode::Kartaro, &s.folder, true, None)?;
    // Without a prompt, the full terminal of OpenCode can open the conversation.
    Ok(command.replacen(" run -i --session ", " --session ", 1))
}

/// The process of the conversation `id` ended (`kartaro session-end`). The script of "Run agent" calls it.
pub fn end(svc: &mut Service, id: i64) -> Result<(), Error> {
    match svc.unfinished_sessions()?.into_iter().find(|s| s.id == id) {
        Some(s) => finish(svc, &Stores::from_env(), &s, None),
        None => Ok(()),
    }
}

/// The agent process ended: finds the ID of its conversation, and saves its use and the end.
/// `end` is the end of the work. `None`: not known.
pub fn finish(svc: &mut Service, stores: &Stores, s: &AgentSession, end: Option<i64>) -> Result<(), Error> {
    save(svc, stores, s, end, true)
}

/// Saves the use of an agent that ended its work and whose process still runs.
pub(crate) fn measure(svc: &mut Service, stores: &Stores, s: &AgentSession, end: i64) -> Result<(), Error> {
    save(svc, stores, s, Some(end), false)
}

fn save(svc: &mut Service, stores: &Stores, s: &AgentSession, end: Option<i64>, ended: bool) -> Result<(), Error> {
    let id = if s.session.is_empty() {
        find_id(svc, stores, s)?
    } else if s.acp || stores.exists(&s.agent, &s.session) {
        s.session.clone()
    } else {
        String::new()
    };
    let usage = crate::usage::read(stores, &s.agent, &id);
    svc.save_session(s.id, &id, usage, end, ended)
}

/// The ID of a conversation that the CLI selected itself. Empty: not known.
fn find_id(svc: &Service, stores: &Stores, s: &AgentSession) -> Result<String, Error> {
    let known = svc.known_sessions(&s.agent)?;
    Ok(stores.find(&s.agent, &s.folder, s.created_at, &known).unwrap_or_default())
}

/// The last write in the conversation `s` or in its subagents. `None`: not known.
pub(crate) fn last_write(svc: &Service, stores: &Stores, s: &AgentSession) -> Result<Option<i64>, Error> {
    let id = if s.session.is_empty() { find_id(svc, stores, s)? } else { s.session.clone() };
    Ok(if id.is_empty() { None } else { stores.last_write(&s.agent, &id) })
}

/// The folders where the CLIs keep their conversations.
#[derive(Clone, Debug)]
pub struct Stores {
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub pi: PathBuf,
    pub opencode: PathBuf,
    pub agy: PathBuf,
    pub cursor: PathBuf,
    pub gemini: PathBuf,
    pub commandcode: PathBuf,
    pub copilot: PathBuf,
    pub junie: PathBuf,
    pub grok: PathBuf,
}

impl Stores {
    pub fn from_env() -> Self {
        Self::with(platform::env_path)
    }

    pub(crate) fn with(var: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let home = var("HOME").unwrap_or_default();
        let dir = |name: &str, default: &str| var(name).unwrap_or_else(|| home.join(default));
        Self {
            claude: dir("CLAUDE_CONFIG_DIR", ".claude").join("projects"),
            codex: dir("CODEX_HOME", ".codex").join("sessions"),
            pi: dir("PI_CODING_AGENT_DIR", ".pi/agent").join("sessions"),
            opencode: dir("XDG_DATA_HOME", ".local/share").join("opencode/opencode.db"),
            agy: home.join(".gemini/antigravity-cli"),
            cursor: var("CURSOR_CONFIG_DIR")
                .or_else(|| var("XDG_CONFIG_HOME").map(|d| d.join("cursor")))
                .unwrap_or_else(|| home.join(".cursor"))
                .join("chats"),
            gemini: var("GEMINI_CLI_HOME").unwrap_or_else(|| home.clone()).join(".gemini/tmp"),
            commandcode: home.join(".commandcode/projects"),
            copilot: dir("COPILOT_HOME", ".copilot").join("session-state"),
            junie: dir("JUNIE_HOME", ".junie").join("sessions"),
            grok: dir("GROK_HOME", ".grok"),
        }
    }

    /// The file of a conversation. OpenCode has one database for all of them.
    pub(crate) fn file(&self, agent: &str, id: &str) -> Option<PathBuf> {
        let (root, end) = match agent {
            "claude" => (&self.claude, format!("{id}.jsonl")),
            "commandcode" => (&self.commandcode, format!("{id}.jsonl")),
            "pi" => (&self.pi, format!("_{id}.jsonl")),
            "codex" => {
                let end = format!("-{id}.jsonl");
                return self.codex_files().find(|f| f.to_string_lossy().ends_with(&end));
            }
            "cursor-agent" => {
                return entries(&self.cursor).into_iter().map(|d| d.join(id).join("store.db")).find(|f| f.is_file());
            }
            "copilot" => return Some(self.copilot.join(id).join("events.jsonl")).filter(|f| f.is_file()),
            "junie" => return Some(self.junie.join(id).join("events.jsonl")).filter(|f| f.is_file()),
            // The version of Grok selects one of two places.
            "grok" => {
                let host = self.grok.join("agent-host/sessions").join(id).join("session.sqlite");
                let folders = entries(&self.grok.join("sessions")).into_iter();
                let all = std::iter::once(host).chain(folders.map(|d| d.join(id).join("updates.jsonl")));
                return all.into_iter().find(|f| f.is_file());
            }
            "agy" => return Some(self.agy.join("conversations").join(format!("{id}.db"))).filter(|f| f.is_file()),
            "gemini" => {
                // The name has only the start of the ID. The first line has all of it.
                let end = format!("-{}.jsonl", id.get(..8)?);
                let chats = entries(&self.gemini).into_iter().flat_map(|dir| entries(&dir.join("chats")));
                return chats
                    .filter(|f| f.to_string_lossy().ends_with(&end))
                    .find(|f| first_line(f).is_some_and(|meta| meta["sessionId"] == id));
            }
            _ => return None,
        };
        // One folder for each project.
        entries(root).into_iter().flat_map(|dir| entries(&dir)).find(|f| {
            let name = f.file_name().unwrap_or_default().to_string_lossy();
            if agent == "pi" { name.ends_with(&end) } else { name == end }
        })
    }

    /// The file of a conversation and the files of its subagents.
    pub(crate) fn with_subagents(&self, agent: &str, id: &str) -> Vec<PathBuf> {
        let Some(file) = self.file(agent, id) else { return Vec::new() };
        let subagents = match agent {
            "gemini" => file.with_file_name(id),
            _ => file.with_extension("").join("subagents"),
        };
        std::iter::once(file).chain(entries(&subagents)).collect()
    }

    /// The last write in a conversation or in its subagents. `None`: not known.
    pub(crate) fn last_write(&self, agent: &str, id: &str) -> Option<i64> {
        if agent == "opencode" {
            let conn = open(&self.opencode).ok()?;
            let table = if opencode_table(&conn, id) == "session" { "part" } else { "session_message" };
            let sql = format!("SELECT MAX(time_updated) / 1000 FROM {table} WHERE session_id = ?1");
            return conn.query_row(&sql, [id], |r| r.get(0)).ok()?;
        }
        // A database writes to its `-wal` file first.
        let wal = |f: &PathBuf| PathBuf::from(format!("{}-wal", f.display()));
        self.with_subagents(agent, id).iter().flat_map(|f| [modified(f), modified(&wal(f))]).flatten().max()
    }

    /// The CLIs whose ID comes from `find` have the conversation already.
    fn exists(&self, agent: &str, id: &str) -> bool {
        !matches!(agent, "claude" | "pi" | "cursor-agent" | "gemini" | "copilot" | "grok")
            || self.file(agent, id).is_some()
    }

    /// The conversation that the CLI started in `folder` at `since` or a short time after it.
    /// `None` when there is none, or more than one: a wrong conversation is worse than a new one.
    fn find(&self, agent: &str, folder: &Path, since: i64, known: &[String]) -> Option<String> {
        let time = since..=since + FIND_SECS;
        let mut ids = match agent {
            "opencode" => self.find_opencode(folder, &time).or_log("conversation.find")?,
            "agy" => self.find_agy(folder, &time).or_log("conversation.find")?,
            "codex" => self.find_codex(folder, &time),
            "commandcode" => self.find_commandcode(folder, &time),
            "junie" => self.find_junie(folder, &time),
            _ => return None,
        };
        ids.retain(|id| !known.contains(id));
        if ids.len() == 1 { ids.pop() } else { None }
    }

    fn find_opencode(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> rusqlite::Result<Vec<String>> {
        let conn = open(&self.opencode)?;
        let find = |table: &str| -> rusqlite::Result<Vec<String>> {
            let mut stmt = conn.prepare(&format!(
                "SELECT id FROM {table} WHERE directory = ?1 AND parent_id IS NULL AND time_created / 1000 BETWEEN ?2 AND ?3",
            ))?;
            stmt.query_map((folder.to_string_lossy(), time.start(), time.end()), |r| r.get(0))?.collect()
        };
        // A database has one of the tables, or both.
        let mut ids = match (find("session_v2"), find("session")) {
            (Ok(new), Ok(old)) => [new, old].concat(),
            (new, old) => new.or(old)?,
        };
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    /// The database has no start time, so the time comes from the file of the conversation.
    fn find_agy(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> rusqlite::Result<Vec<String>> {
        let conn = open(&self.agy.join("conversation_summaries.db"))?;
        let mut stmt = conn.prepare(
            "SELECT conversation_id, workspace_uris FROM conversation_summaries WHERE parent_conversation_id = ''",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let uri = format!("file://{}", folder.display());
        let mut ids = Vec::new();
        for row in rows {
            let (id, uris) = row?;
            let here = serde_json::from_str::<Vec<String>>(&uris).is_ok_and(|list| list.contains(&uri));
            let file = self.agy.join("conversations").join(format!("{id}.db"));
            if here && created(&file).is_some_and(|t| time.contains(&t)) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    fn codex_files(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let days = entries(&self.codex).into_iter().flat_map(|y| entries(&y)).flat_map(|m| entries(&m));
        days.flat_map(|d| entries(&d))
    }

    /// Codex keeps one file for each conversation in `sessions/<year>/<month>/<day>`. The first
    /// line has the ID and the folder. Not tested with a real Codex.
    fn find_codex(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> Vec<String> {
        let files = self.codex_files().filter(|f| created(f).is_some_and(|t| time.contains(&t)));
        let id = |file: PathBuf| {
            let meta = &first_line(&file)?["payload"];
            (meta["cwd"].as_str() == folder.to_str()).then(|| meta["id"].as_str().map(str::to_string))?
        };
        files.filter_map(id).collect()
    }

    /// The first line of a conversation of Command Code has its ID, its folder and its start time.
    /// The other files of the folder have no such line.
    fn find_commandcode(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> Vec<String> {
        let files = entries(&self.commandcode).into_iter().flat_map(|dir| entries(&dir));
        // A conversation that changed before `time` cannot start in it.
        let files = files.filter(|f| modified(f).is_some_and(|t| t >= *time.start()));
        let id = |file: PathBuf| {
            let meta = first_line(&file).filter(|m| m["type"] == "session")?;
            let start = meta["timestamp"].as_str()?.parse::<jiff::Timestamp>().ok()?.as_second();
            let here = meta["cwd"].as_str() == folder.to_str() && time.contains(&start);
            here.then(|| meta["id"].as_str().map(str::to_string))?
        };
        files.filter_map(id).collect()
    }

    /// Junie has an index with the ID, the folder and the start time of each conversation.
    fn find_junie(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> Vec<String> {
        let here = |line: &serde_json::Value| {
            line["projectDir"].as_str() == folder.to_str()
                && line["createdAt"].as_i64().is_some_and(|ms| time.contains(&(ms / 1000)))
        };
        let index = crate::usage::lines(&self.junie.join("index.jsonl")).filter(here);
        let mut ids: Vec<String> = index.filter_map(|l| l["sessionId"].as_str().map(str::to_string)).collect();
        ids.sort();
        ids.dedup();
        ids
    }
}

/// Opens a database of a CLI to read it.
pub(crate) fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(conn)
}

/// The table with the conversation `id`. OpenCode 2 has a new one and copied the old conversations to it.
pub(crate) fn opencode_table(conn: &Connection, id: &str) -> &'static str {
    let new = conn.query_row("SELECT EXISTS (SELECT 1 FROM session_v2 WHERE id = ?1)", [id], |r| r.get(0));
    if new.unwrap_or(false) { "session_v2" } else { "session" }
}

/// The JSON value in the first line of a file.
fn first_line(file: &Path) -> Option<serde_json::Value> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(file).ok()?).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map_or(Vec::new(), |list| list.flatten().map(|e| e.path()).collect())
}

/// The time of the last write in the file.
pub(crate) fn modified(file: &Path) -> Option<i64> {
    let time = std::fs::metadata(file).ok()?.modified().ok()?;
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// The time when the file was made. Some file systems do not have it.
fn created(file: &Path) -> Option<i64> {
    let time: SystemTime = std::fs::metadata(file).ok()?.created().ok()?;
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

#[cfg(test)]
mod tests;
