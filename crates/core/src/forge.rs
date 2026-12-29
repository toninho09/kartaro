//! The git server of a project: GitHub or GitLab, in the cloud or in the network of a company (P-90).
//!
//! Kartaro calls `gh api` or `glab api`. Thus the official CLI keeps the login, the proxy and the
//! certificates, and Kartaro saves no token. This module runs the CLI. `github` and `gitlab` make the
//! requests and read the JSON.
//! Doc: docs/business-rules/projects/services.md

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::check::PipeReader;
use crate::{Error, connect, platform, repo};

mod github;
mod gitlab;

/// The time limit of one request.
const LIMIT: Duration = Duration::from_secs(30);
/// The wait for the last output after the end of the CLI.
const GRACE: Duration = Duration::from_millis(500);
/// The issues in one page of the list.
pub const ISSUE_PAGE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    GitHub,
    GitLab,
}

impl ForgeKind {
    /// The kind of a public host. The kind of a private host is a choice of the human.
    pub fn of_host(host: &str) -> Option<Self> {
        match host.to_ascii_lowercase().as_str() {
            "github.com" => Some(Self::GitHub),
            "gitlab.com" => Some(Self::GitLab),
            _ => None,
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "github" => Some(Self::GitHub),
            "gitlab" => Some(Self::GitLab),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
        }
    }

    /// The CLI that Kartaro calls.
    pub fn bin(self) -> &'static str {
        match self {
            Self::GitHub => "gh",
            Self::GitLab => "glab",
        }
    }

    /// The command that the user runs to log in.
    pub fn login_command(self) -> String {
        format!("{} auth login", self.bin())
    }
}

/// How the approved code of a project goes to its target branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    /// Kartaro merges in the local repository (P-34).
    #[default]
    Local,
    /// The human opens a pull request or a merge request, and the server merges.
    Request,
}

/// The column of a card after its request opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnOpen {
    #[default]
    Review,
    Done,
}

/// What occurs when the CI fails or a person asks for changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnProblem {
    #[default]
    Ask,
    Agent,
}

/// The settings of the git server of a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForgeSettings {
    pub delivery: Delivery,
    /// `None`: the kind of the host is not known.
    pub kind: Option<ForgeKind>,
    /// The host of the API, with its port. The host of SSH can be different.
    pub host: String,
    /// The full path of the repository, for example `group/subgroup/api`.
    pub path: String,
    /// The git remote that gets the branches.
    pub remote: String,
    /// The name of the branch on the server. It can have `{key}` and `{number}`.
    pub branch_template: String,
    pub on_open: OnOpen,
    pub on_problem: OnProblem,
    pub draft: bool,
    pub squash: bool,
    pub delete_branch: bool,
}

impl Default for ForgeSettings {
    fn default() -> Self {
        Self {
            delivery: Delivery::Local,
            kind: None,
            host: String::new(),
            path: String::new(),
            remote: "origin".into(),
            branch_template: "kartaro/{key}-{number}".into(),
            on_open: OnOpen::Review,
            on_problem: OnProblem::Ask,
            draft: false,
            squash: false,
            delete_branch: true,
        }
    }
}

impl ForgeSettings {
    /// Fills the empty kind, host and path from the remote of the repository in `folder`.
    pub fn with_remote(mut self, folder: &Path) -> Self {
        if (self.host.is_empty() || self.path.is_empty())
            && let Some(url) = repo::git(folder, &["remote", "get-url", &self.remote])
            && let Some((host, path)) = split_remote(&url)
        {
            if self.host.is_empty() {
                self.host = host;
            }
            if self.path.is_empty() {
                self.path = path;
            }
        }
        self.kind = self.kind.or_else(|| ForgeKind::of_host(&self.host));
        self
    }

    /// `true` when Kartaro knows the server and the repository.
    pub fn is_known(&self) -> bool {
        self.kind.is_some() && !self.host.is_empty() && !self.path.is_empty()
    }

    /// Removes spaces and checks each field. A value goes in the arguments of `git`, `gh` or `glab`.
    pub fn checked(mut self) -> Result<Self, Error> {
        let bad = |text: &str| Err(Error::Invalid(text.into()));
        self.host = clean_host(&self.host);
        self.path = self.path.trim().trim_matches('/').trim_end_matches(".git").to_string();
        self.remote = self.remote.trim().to_string();
        self.branch_template = self.branch_template.trim().to_string();
        let plain = |s: &str, more: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
        if !plain(&self.host, ".-:") || self.host.starts_with('-') {
            return bad("the host must be a name such as git.example.com or git.example.com:8443");
        }
        let parts = self.path.split('/').count();
        if !self.path.is_empty()
            && (parts < 2
                || !plain(&self.path, "/._-")
                || self.path.split('/').any(|p| p.is_empty() || p == "." || p == ".."))
        {
            return bad("the path must be the full path of the repository, such as group/project");
        }
        if self.kind == Some(ForgeKind::GitHub) && parts > 2 {
            return bad("a GitHub path has an owner and a repository only");
        }
        if self.remote.is_empty() || self.remote.starts_with('-') || !plain(&self.remote, "._-/") {
            return bad("the git remote is not valid");
        }
        if !self.branch_template.contains("{number}") {
            return bad("the branch name must have {number}, so each card has its own branch");
        }
        if !valid_branch(&self.branch("key", "1")) {
            return bad("the branch name is not valid in git");
        }
        if self.delivery == Delivery::Request && (self.kind.is_none() || self.host.is_empty() || self.path.is_empty()) {
            return bad("select the kind, the host and the path of the git server first");
        }
        Ok(self)
    }

    /// The name of a branch on the server. `number` is the number of a card, or `plan<id>`.
    pub fn branch(&self, key: &str, number: &str) -> String {
        self.branch_template.replace("{key}", key).replace("{number}", number)
    }

    /// "PR" or "MR".
    pub fn short_name(&self) -> &'static str {
        if self.kind == Some(ForgeKind::GitLab) { "MR" } else { "PR" }
    }
}

/// The rules of `git check-ref-format` for the branches that Kartaro makes.
fn valid_branch(name: &str) -> bool {
    !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.contains("..")
        && !name.contains("//")
        && !name.contains("@{")
        && !name.split('/').any(|p| p.starts_with('.') || p.ends_with(".lock"))
        && name.chars().all(|c| !c.is_whitespace() && !c.is_control() && !"~^:?*[\\{}".contains(c))
}

/// Removes the scheme and the path of a host that the user pasted from the browser.
fn clean_host(host: &str) -> String {
    let host = host.trim();
    let host = host.split_once("://").map_or(host, |(_, rest)| rest);
    host.split('/').next().unwrap_or_default().to_ascii_lowercase()
}

/// The host of the API and the full path from the URL of a remote. The path keeps its capital letters.
/// The port of an SSH URL is not the port of the API, so it goes away. `None` for a local folder.
pub fn split_remote(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (ssh, rest) = match url.split_once("://") {
        Some(("http" | "https", rest)) => (false, rest.to_string()),
        Some(("ssh" | "git+ssh", rest)) => (true, rest.to_string()),
        Some(_) => return None,
        None => {
            // scp-like syntax. One letter is a drive of Windows.
            let (host, path) = url.split_once(':')?;
            if host.contains('/') || host.len() < 2 {
                return None;
            }
            (true, format!("{host}/{}", path.trim_start_matches('/')))
        }
    };
    let (host, path) = rest.split_once('/')?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if ssh { host.split(':').next()? } else { host };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    (!host.is_empty() && !path.is_empty()).then(|| (host.to_ascii_lowercase(), path.to_string()))
}

/// The result of "Test connection".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub user: String,
    /// The path as the server writes it.
    pub path: String,
    pub default_branch: String,
    pub can_push: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Issue {
    pub number: i64,
    pub title: String,
    pub body: String,
    pub url: String,
    pub author: String,
    pub labels: Vec<String>,
    pub assignees: Vec<String>,
    pub milestone: String,
}

/// The filters of the list of issues. An empty field is no filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueQuery {
    pub search: String,
    pub label: String,
    pub assignee: String,
    pub milestone: String,
    /// The first page is 1.
    pub page: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IssuePage {
    pub issues: Vec<Issue>,
    pub more: bool,
}

macro_rules! text_enum {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name {
            #[default]
            $($(#[$vdoc])* $variant),+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            /// The value of a saved text. An unknown text gives the first value.
            pub fn parse(text: &str) -> Self {
                match text { $($text => Self::$variant,)+ _ => Self::default() }
            }
        }
    };
}

text_enum! {
    /// The state of a pull request or a merge request.
    RequestState { Open = "open", Merged = "merged", Closed = "closed" }
}
text_enum! {
    /// The result of the CI for the last commit.
    CiState {
        /// The server did not tell, or the pipeline was cancelled.
        Unknown = "unknown",
        /// The commit has no CI.
        None = "none",
        Running = "running",
        Passed = "passed",
        Failed = "failed",
    }
}
text_enum! {
    /// The result of the review by people.
    ReviewState { Unknown = "unknown", Pending = "pending", Approved = "approved", Changes = "changes" }
}

/// A new pull request or merge request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewRequest {
    /// The branch on the server.
    pub branch: String,
    pub target: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    /// GitLab only. On GitHub, the person who merges selects it.
    pub squash: bool,
    /// GitLab only. On GitHub, a setting of the repository does it.
    pub delete_branch: bool,
}

/// What the server knows about a request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestStatus {
    pub number: i64,
    pub url: String,
    pub state: RequestState,
    pub draft: bool,
    /// The last commit of the branch on the server.
    pub head: String,
    pub ci: CiState,
    pub review: ReviewState,
    pub conflict: bool,
    /// The commit in the target that has the code. Empty when it is not merged.
    pub merge_commit: String,
    /// The open comments of the review.
    pub notes: Vec<RequestNote>,
    /// The jobs of the CI that failed.
    pub jobs: Vec<FailedJob>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestNote {
    pub id: i64,
    pub author: String,
    /// The author can push to the repository. Only these notes start an agent with no human.
    pub trusted: bool,
    /// Empty for a note that is not on a file.
    pub file: String,
    pub line: Option<i64>,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FailedJob {
    /// The ID for the log. `None`: the job is in another system, for example Jenkins.
    pub id: Option<i64>,
    pub name: String,
    pub url: String,
}

/// The login of the CLI of a git server, as `auth status` says it. Kartaro keeps no token of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliLogin {
    NotInstalled,
    NoLogin,
    /// The account and the host of each login.
    LoggedIn(Vec<(String, String)>),
    /// The CLI did not run, or did not end in time.
    Unknown,
}

/// Runs `auth status` of the CLI that `path` has. It waits for the network: never call it on the thread
/// of the interface.
pub fn cli_login(kind: ForgeKind, path: &str) -> CliLogin {
    let Some(program) = connect::find_on_path(kind.bin(), path) else { return CliLogin::NotInstalled };
    let mut command = Command::new(program);
    command
        .args(["auth", "status"])
        .env("PATH", path)
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GLAB_CHECK_UPDATE", "false")
        .env("NO_PROMPT", "1")
        .env("NO_COLOR", "1")
        .current_dir(platform::root_dir());
    let Ok(Some((_, stdout, stderr))) = output(command, None, LIMIT) else { return CliLogin::Unknown };
    // The versions of the CLIs write to different streams. One host that fails gives a failed exit, also
    // when another one has a login.
    let lines = || stdout.lines().chain(stderr.lines());
    let accounts: Vec<_> = lines().filter_map(account).collect();
    if !accounts.is_empty() {
        CliLogin::LoggedIn(accounts)
    } else if lines().any(|line| NO_ANSWER.iter().any(|sign| line.contains(sign))) {
        CliLogin::Unknown
    } else {
        CliLogin::NoLogin
    }
}

/// The text of `auth status` when the server did not answer: `gh`, then the network errors of Go.
const NO_ANSWER: [&str; 3] = ["Timeout trying to log in", "dial tcp", "error connecting to"];

/// The account and the host of a line `Logged in to <host> as <user>`, or `... account <user>`.
fn account(line: &str) -> Option<(String, String)> {
    let mut words = line.split_once("Logged in to ")?.1.split_whitespace();
    let host = words.next()?;
    let user = words.find(|word| !matches!(*word, "as" | "account"))?;
    Some((user.into(), host.into()))
}

/// The connection to one repository on a git server. Each method waits for the network: do not call it
/// on the thread of the GUI.
#[derive(Clone, Debug)]
pub struct Client {
    kind: ForgeKind,
    host: String,
    path: String,
    program: PathBuf,
}

impl Client {
    pub fn new(settings: &ForgeSettings) -> Result<Self, Error> {
        let kind = settings
            .kind
            .ok_or_else(|| Error::Invalid("select GitHub or GitLab in the settings of the project".into()))?;
        let bin = kind.bin();
        let program = connect::find_on_path(bin, platform::login_shell_path()).ok_or_else(|| {
            Error::Invalid(format!("{bin} is not installed; install the CLI of {} and log in", kind.name()))
        })?;
        Self::with_program(settings, program)
    }

    /// `new` with the program of the CLI, for the tests.
    pub fn with_program(settings: &ForgeSettings, program: PathBuf) -> Result<Self, Error> {
        let missing = || Error::Invalid("the git server of the project has no host or no path".into());
        let kind = settings.kind.ok_or_else(missing)?;
        if settings.host.is_empty() || settings.path.is_empty() {
            return Err(missing());
        }
        Ok(Self { kind, host: settings.host.clone(), path: settings.path.clone(), program })
    }

    pub fn kind(&self) -> ForgeKind {
        self.kind
    }

    /// Checks the CLI, the login, the repository and the permission.
    pub fn test(&self) -> Result<Connection, Error> {
        match self.kind {
            ForgeKind::GitHub => github::test(self),
            ForgeKind::GitLab => gitlab::test(self),
        }
    }

    /// The open issues, the newest first.
    pub fn issues(&self, query: &IssueQuery) -> Result<IssuePage, Error> {
        match self.kind {
            ForgeKind::GitHub => github::issues(self, query),
            ForgeKind::GitLab => gitlab::issues(self, query),
        }
    }

    pub fn issue(&self, number: i64) -> Result<Issue, Error> {
        match self.kind {
            ForgeKind::GitHub => github::issue(self, number),
            ForgeKind::GitLab => gitlab::issue(self, number),
        }
    }

    /// The open request of a branch on the server.
    pub fn find_request(&self, branch: &str) -> Result<Option<(i64, String)>, Error> {
        match self.kind {
            ForgeKind::GitHub => github::find_request(self, branch),
            ForgeKind::GitLab => gitlab::find_request(self, branch),
        }
    }

    /// Opens a request and gives its number and its URL.
    pub fn create_request(&self, new: &NewRequest) -> Result<(i64, String), Error> {
        match self.kind {
            ForgeKind::GitHub => github::create_request(self, new),
            ForgeKind::GitLab => gitlab::create_request(self, new),
        }
    }

    pub fn request(&self, number: i64) -> Result<RequestStatus, Error> {
        match self.kind {
            ForgeKind::GitHub => github::request(self, number),
            ForgeKind::GitLab => gitlab::request(self, number),
        }
    }

    /// The last lines of the log of a job.
    pub fn job_log(&self, id: i64) -> Result<String, Error> {
        let endpoint = match self.kind {
            ForgeKind::GitHub => format!("repos/{}/actions/jobs/{id}/logs", self.path),
            ForgeKind::GitLab => format!("projects/{}/jobs/{id}/trace", encode(&self.path)),
        };
        Ok(last_lines(&self.call_text("GET", &endpoint, None)?))
    }

    fn get(&self, endpoint: &str) -> Result<Value, Error> {
        self.call("GET", endpoint, None)
    }

    /// One request. The body goes through stdin, so it is not in the list of processes.
    fn call(&self, method: &str, endpoint: &str, body: Option<&Value>) -> Result<Value, Error> {
        let text = self.call_text(method, endpoint, body)?;
        serde_json::from_str(&text)
            .map_err(|_| Error::Invalid(format!("{} gave a reply that is not JSON", self.kind.name())))
    }

    fn call_text(&self, method: &str, endpoint: &str, body: Option<&Value>) -> Result<String, Error> {
        let bin = self.kind.bin();
        let mut command = Command::new(&self.program);
        command.args(["api", "--method", method, endpoint]);
        match self.kind {
            ForgeKind::GitHub => command.args(["--hostname", &self.host]),
            // `glab api --hostname` refuses a port (glab 1.141). The variable takes it.
            ForgeKind::GitLab => command.env("GITLAB_HOST", &self.host),
        };
        if body.is_some() {
            command.args(["--input", "-"]);
            if self.kind == ForgeKind::GitLab {
                command.args(["--header", "Content-Type: application/json"]);
            }
        }
        // No question, no color, no pager and no text about a new version.
        command
            .env("PATH", platform::login_shell_path())
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GLAB_CHECK_UPDATE", "false")
            .env("NO_PROMPT", "1")
            .env("NO_COLOR", "1")
            // The remote of the current folder must not select a different server.
            .current_dir(platform::root_dir());
        let (done, stdout, stderr) = output(command, body.map(Value::to_string), LIMIT)
            .map_err(|e| Error::Invalid(format!("cannot run {bin}: {e}")))?
            .ok_or_else(|| Error::Invalid(format!("{} did not answer in {} s", self.host, LIMIT.as_secs())))?;
        if done {
            return Ok(stdout);
        }
        Err(Error::Invalid(self.failure(&stdout, &stderr)))
    }

    /// The reason of a request that failed, in one line, with the next step for the login.
    fn failure(&self, stdout: &str, stderr: &str) -> String {
        let (bin, host) = (self.kind.bin(), &self.host);
        let http = |code: &str| stderr.contains(&format!("HTTP {code}")) || stderr.contains(&format!("{code} "));
        if http("401") || stderr.contains("auth login") {
            return format!("{bin} has no valid login for {host}; run `{bin} auth login --hostname {host}`");
        }
        let detail = server_message(stdout).unwrap_or_else(|| {
            let line = stderr.lines().map(str::trim).find(|l| !l.is_empty() && *l != "ERROR");
            line.unwrap_or("no reason").to_string()
        });
        if http("404") {
            return format!("{host} does not find {} or this login cannot see it ({detail})", self.path);
        }
        format!("{host}: {detail}")
    }
}

/// Runs a command that waits for the network: if it passed, its stdout and its stderr. `None`: it did not
/// end in the time limit.
pub(crate) fn output(
    mut command: Command,
    input: Option<String>,
    limit: Duration,
) -> std::io::Result<Option<(bool, String, String)>> {
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = platform::spawn_tree(command.stdout(Stdio::piped()).stderr(Stdio::piped()))?;
    let closed = || std::io::Error::other("no output");
    let stdout = PipeReader::new(child.stdout.take().ok_or_else(closed)?);
    let stderr = PipeReader::new(child.stderr.take().ok_or_else(closed)?);
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // A program that stops early closes the pipe. Its exit code gives the reason.
        std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            None => {
                platform::kill_tree(child.id());
                let _ = child.wait();
                return Ok(None);
            }
        }
    };
    let text = |pipe: PipeReader| String::from_utf8_lossy(&pipe.finish(GRACE)).into_owned();
    Ok(Some((status.success(), text(stdout), text(stderr))))
}

/// The error text of a JSON reply of GitHub or GitLab.
fn server_message(stdout: &str) -> Option<String> {
    let json: Value = serde_json::from_str(stdout.trim()).ok()?;
    let mut parts = Vec::new();
    for key in ["message", "error", "error_description", "errors"] {
        texts(&json[key], &mut parts);
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// All the texts in a JSON value. GitLab gives an object with lists, and GitHub a list of objects.
fn texts(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) if !s.trim().is_empty() => out.push(s.trim().to_string()),
        Value::Array(list) => list.iter().for_each(|v| texts(v, out)),
        Value::Object(map) => match map.get("message") {
            Some(message) => texts(message, out),
            None => map.values().for_each(|v| texts(v, out)),
        },
        _ => {}
    }
}

/// The lines of a log that a comment for the agent has.
const LOG_LINES: usize = 60;
const LOG_CHARS: usize = 4000;

/// The end of a log without the colors, the marks of the sections and the text that `\r` replaces.
fn last_lines(log: &str) -> String {
    let mut plain = String::with_capacity(log.len());
    let mut chars = log.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            plain.push(c);
        } else if chars.next() == Some('[') {
            // A control sequence ends with a letter.
            chars.by_ref().find(|c| ('@'..='~').contains(c));
        }
    }
    let lines: Vec<&str> = plain
        .lines()
        .map(|l| l.trim_end_matches('\r').rsplit('\r').next().unwrap_or_default().trim_end())
        .filter(|l| !l.is_empty() && !l.starts_with("section_"))
        .collect();
    let text = lines[lines.len().saturating_sub(LOG_LINES)..].join("\n");
    text.chars().skip(text.chars().count().saturating_sub(LOG_CHARS)).collect()
}

/// Percent-encodes one part of a URL.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// The field `name` of each object of a list.
fn names(list: &Value, name: &str) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|v| v[name].as_str()).map(String::from).collect()
}

#[cfg(test)]
mod tests;
