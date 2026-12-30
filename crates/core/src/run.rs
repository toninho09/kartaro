//! "Run agent" (G-86): starts an agent CLI for a task, in a terminal window or with no window.
//! In `RunMode::Kartaro` (G-87) it only writes the script. The GUI runs it in its own terminal.
//! The agent claims the task itself. Kartaro only starts the command.
//! Doc: docs/gui/task-dialog/fields.md

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::Error;
use crate::config::{RunMode, TerminalApp};
use crate::platform::{self, quote, script_text};
use crate::sandbox::Policy;
use crate::{RuleKind, Service, SessionOwner};

/// The set of board tools that the MCP server gives an agent (M-d20261230-2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolProfile {
    #[default]
    All,
    Work,
    Review,
    Plan,
    DraftReview,
}

impl ToolProfile {
    pub const VALUES: [Self; 5] = [Self::All, Self::Work, Self::Review, Self::Plan, Self::DraftReview];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Work => "work",
            Self::Review => "review",
            Self::Plan => "plan",
            Self::DraftReview => "plan_review",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::VALUES.into_iter().find(|p| p.as_str() == name)
    }

    /// The profile of the agent that Kartaro starts for `owner`.
    pub fn of(svc: &Service, owner: SessionOwner) -> Result<Self, Error> {
        Ok(match owner {
            SessionOwner::Run(id) if svc.run(id)?.rule == RuleKind::Review => Self::Review,
            SessionOwner::Run(_) | SessionOwner::Task(_) => Self::Work,
            SessionOwner::Plan(_) => Self::Plan,
            SessionOwner::DraftReview(_) => Self::DraftReview,
            SessionOwner::Schedule(_) | SessionOwner::Chat(_) => Self::All,
        })
    }
}

/// One start of an agent.
#[derive(Clone, Copy)]
pub struct RunRequest<'a> {
    /// The task reference, for example `api#3`.
    pub reference: &'a str,
    /// The CLI, for example `claude`.
    pub bin: &'a str,
    pub mode: RunMode,
    /// The command template. `{prompt}` becomes the quoted prompt.
    pub template: &'a str,
    /// The prompt, with the reference in it.
    pub prompt: &'a str,
    /// The repo folder. The command runs in it.
    pub repo: &'a Path,
    /// The folder of the scripts and the logs (`<home>/runs`).
    pub runs: &'a Path,
    /// The `kartaro` binary. A headless run calls `kartaro log` at the end.
    pub exe: &'a Path,
    pub terminal: TerminalApp,
    /// The conversation of "Run agent" (P-45). The script saves its end.
    pub session: Option<i64>,
    /// The script runs the setup of the worktree of `session` before the agent (P-149).
    pub setup: bool,
    /// The sandbox of the agent, from `Service::sandbox_policy`. Only the command of the agent is in it.
    pub sandbox: Option<&'a Policy>,
    /// The member of the team of the agent. The script sets `KARTARO_MEMBER`, else it removes it (P-133).
    pub member: Option<i64>,
    /// The script sets `KARTARO_TOOLS`, else (`All`) it removes it.
    pub profile: ToolProfile,
}

/// The files of a start.
#[derive(Debug)]
pub struct Started {
    pub script: PathBuf,
    /// The output of a headless run. `None` in terminal mode.
    pub log: Option<PathBuf>,
}

/// The command line: the template with the quoted prompt in place of `{prompt}`. An empty
/// prompt (the agent of a project, G-91) removes `{prompt}` and the flag in front of it, for
/// example `gemini -i {prompt}` becomes `gemini`. The option that skips the permissions stays (P-79).
pub fn command_line(template: &str, prompt: &str) -> String {
    if !prompt.is_empty() {
        return template.replace("{prompt}", &quote(prompt));
    }
    let mut words: Vec<&str> = Vec::new();
    let bin = template.split_whitespace().next().and_then(|w| Path::new(w).file_name()?.to_str()).unwrap_or_default();
    for word in template.split_whitespace() {
        if word == "{prompt}" {
            if words.last().is_some_and(|w| w.starts_with('-') && !crate::session::skips(bin, w)) {
                words.pop();
            }
        } else {
            words.push(word);
        }
    }
    words.join(" ")
}

/// The process ID of the script of a conversation of "Run agent" (P-45).
pub(crate) fn pid_file(runs: &Path, session: i64) -> PathBuf {
    runs.join(format!("session-{session}.pid"))
}

/// The time that a terminal app has to start the script.
const START_SECS: i64 = 60;

/// `true` while the script of the conversation `session` runs. A closed terminal stops the script
/// before it can save the end, so the dispatcher asks here.
pub(crate) fn session_alive(runs: &Path, session: i64, started_at: i64) -> bool {
    let file = pid_file(runs, session);
    let Ok(pid) = std::fs::read_to_string(&file) else { return crate::now() - started_at < START_SECS };
    // The system can give the ID to another process, so look at the command too.
    let alive = pid
        .trim()
        .parse()
        .is_ok_and(|pid| platform::command_of(pid).map_or(true, |command| command.contains(&*runs.to_string_lossy())));
    if !alive {
        let _ = std::fs::remove_file(&file);
    }
    alive
}

/// `true` when the process `pid` runs `script`. The system can give the ID of an old process to a new
/// one, so this compares the command.
pub(crate) fn process_runs(pid: u32, script: &Path) -> bool {
    platform::command_of(pid).is_ok_and(|command| command.contains(&*script.to_string_lossy()))
}

/// Asks the process tree `group` to end, and kills it after `grace` (P-50).
pub(crate) fn stop_group(group: u32, grace: Duration) {
    let end = Instant::now() + grace;
    platform::ask_tree_to_stop(group);
    while platform::tree_alive(group) {
        if Instant::now() >= end {
            return platform::kill_tree(group);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Waits for the end of the process tree `group`, `limit` at most. It does not stop the tree
/// (P-40): a CLI can write its cost when it leaves, so the caller waits before it reads the use.
pub fn wait_tree(group: u32, limit: Duration) {
    let end = Instant::now() + limit;
    while platform::tree_alive(group) {
        if Instant::now() >= end {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A headless agent of "Run agent" that works now (G-120).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadlessAgent {
    /// The process, and the ID of its process tree.
    pub pid: u32,
    /// The task reference, or the key of the project (G-91).
    pub reference: String,
    pub agent: String,
    pub started_at: i64,
    pub member: Option<i64>,
    script: PathBuf,
}

impl HeadlessAgent {
    pub fn log(&self) -> PathBuf {
        self.script.with_extension("log")
    }

    /// Stops the agent and its children. It waits for their end, `grace` at most.
    pub fn stop(&self, grace: Duration) {
        if process_runs(self.pid, &self.script) {
            stop_group(self.pid, grace);
        }
    }
}

/// The headless agents of "Run agent" that work now, oldest first. It removes the files of the agents
/// that ended after the GUI quit.
pub fn headless_agents(runs: &Path) -> Vec<HeadlessAgent> {
    let Ok(files) = std::fs::read_dir(runs) else { return Vec::new() };
    let mut list: Vec<HeadlessAgent> = files
        .filter_map(|f| f.ok().map(|f| f.path()))
        .filter(|f| f.extension().is_some_and(|e| e == "agent"))
        .filter_map(|file| {
            let text = std::fs::read_to_string(&file).ok()?;
            let mut lines = text.lines();
            let agent = HeadlessAgent {
                pid: lines.next()?.parse().ok()?,
                reference: lines.next()?.to_string(),
                agent: lines.next()?.to_string(),
                started_at: lines.next()?.parse().ok()?,
                member: lines.next().and_then(|line| line.parse().ok()),
                script: platform::script_path(runs, &file.file_stem()?.to_string_lossy()),
            };
            let alive = process_runs(agent.pid, &agent.script);
            if !alive {
                let _ = std::fs::remove_file(&file);
            }
            alive.then_some(agent)
        })
        .collect();
    list.sort_by_key(|a| (a.started_at, a.pid));
    list
}

/// The command of a CLI with its own sandbox (A-45): with no option that selects another sandbox, and with
/// the arguments that `kartaro sandbox-exec` gives at the end. The error says why Kartaro cannot do it.
fn own_sandbox_template(bin: &str, template: &str) -> Result<String, String> {
    let words: Vec<&str> = template.split_whitespace().collect();
    let program = words.iter().find(|w| w.starts_with(['/', '~', '.']) || !w.contains('='));
    let runs = program.is_some_and(|w| Path::new(w).file_name().is_some_and(|name| name == bin));
    if !runs || words.contains(&"--") || template.contains(['|', ';', '&', '<', '>', '`', '$', '(', '#', '\n']) {
        return Err(format!(
            "the sandbox of the project is on, and Kartaro cannot add it to the command of {bin}: use a simple command, \
             with no shell operator, variable or `--`"
        ));
    }
    let mut kept = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        match word {
            "--sandbox" | "-s" | "--ask-for-approval" | "-a" => _ = words.next(),
            "--dangerously-bypass-approvals-and-sandbox" | "--yolo" | "--approve-for-me" | "--full-auto" => {}
            _ if ["--sandbox=", "--ask-for-approval="].iter().any(|option| word.starts_with(option)) => {}
            _ if !word.starts_with("--") && (word.starts_with("-s") || word.starts_with("-a")) => {}
            _ => kept.push(word),
        }
    }
    kept.push("\"$@\"");
    Ok(kept.join(" "))
}

/// Writes the script of an agent and, next to it, the policy of its sandbox. The cleanup of the old files
/// removes both, because they have the same name.
pub(crate) fn write_script(req: &RunRequest, script: &Path, log: Option<&Path>) -> std::io::Result<()> {
    let template;
    let mut req = *req;
    // The ACP adapter gets the settings from a script, so its command stays.
    if req.sandbox.is_some_and(|policy| policy.own) && req.mode != RunMode::Acp {
        template = own_sandbox_template(req.bin, req.template).map_err(std::io::Error::other)?;
        req.template = &template;
    }
    let policy = req.sandbox.map(|policy| (script.with_extension("policy"), policy));
    if let Some((file, policy)) = &policy {
        std::fs::write(file, serde_json::to_string(policy)?)?;
    }
    std::fs::write(script, script_text(&req, log, policy.as_ref().map(|(file, _)| file.as_path())))
}

/// Writes the script and starts it. A Kartaro run only writes the script. A terminal run opens a window of `req.terminal`; when the
/// terminal app does not open, the function gives an error. A headless run starts in its own
/// process tree, so it continues after the GUI quits.
pub fn start(req: &RunRequest) -> Result<Started, Error> {
    if req.mode == RunMode::Headless && req.prompt.is_empty() {
        return Err(Error::Invalid("a headless run needs a prompt".into()));
    }
    let io = |e: std::io::Error| Error::Invalid(format!("cannot start the agent: {e}"));
    platform::shell_ready().map_err(|e| io(std::io::Error::other(e)))?;
    std::fs::create_dir_all(req.runs).map_err(io)?;
    // Two starts can come in the same second, so the time is not sufficient.
    static STARTS: AtomicU32 = AtomicU32::new(1);
    let start = STARTS.fetch_add(1, Ordering::Relaxed);
    let stem = format!("{}-{}-{start}", req.reference.replace('#', "-"), crate::now());
    let script = platform::new_script_path(req.runs, &stem);
    let log = (req.mode == RunMode::Headless).then(|| req.runs.join(format!("{stem}.log")));
    write_script(req, &script, log.as_deref()).map_err(io)?;
    platform::make_executable(&script).map_err(io)?;
    match req.mode {
        RunMode::Kartaro | RunMode::Acp => {}
        RunMode::Terminal => platform::open_terminal(req.terminal, &script)?,
        RunMode::Headless => {
            let (program, args) = platform::script_program(&script);
            let mut command = Command::new(program);
            command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            let mut child = platform::spawn_tree(&mut command).map_err(io)?;
            // The view "Agents" finds the agent with this file (G-120).
            let file = script.with_extension("agent");
            let member = req.member.map(|id| id.to_string()).unwrap_or_default();
            let text = format!("{}\n{}\n{}\n{}\n{member}\n", child.id(), req.reference, req.bin, crate::now());
            let _ = std::fs::write(&file, text);
            // Collect the exit status, so the process does not stay as a zombie while the GUI runs.
            std::thread::spawn(move || {
                let _ = child.wait();
                let _ = std::fs::remove_file(file);
            });
        }
    }
    Ok(Started { script, log })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_prompt_removes_the_prompt_and_its_flag() {
        assert_eq!(command_line("claude {prompt}", ""), "claude");
        assert_eq!(command_line("gemini -i {prompt}", ""), "gemini");
        assert_eq!(command_line("gemini --yolo -i {prompt}", ""), "gemini --yolo");
        let skip = "/opt/claude --dangerously-skip-permissions";
        assert_eq!(command_line(&format!("{skip} {{prompt}}"), ""), skip);
        assert_eq!(command_line("opencode --prompt {prompt}", ""), "opencode");
        assert_eq!(command_line("claude --model opus {prompt}", ""), "claude --model opus");
        assert_eq!(command_line("claude {prompt}", "fix it"), "claude 'fix it'");
    }

    #[test]
    fn a_cli_with_its_own_sandbox_gets_the_arguments_and_no_other_sandbox() {
        let clean = |template: &str| own_sandbox_template("codex", template);
        assert_eq!(clean("codex exec {prompt}").unwrap(), "codex exec {prompt} \"$@\"");
        for options in [
            "--sandbox danger-full-access",
            "--sandbox=danger-full-access",
            "-s danger-full-access",
            "-sdanger-full-access",
            "--dangerously-bypass-approvals-and-sandbox",
            "--yolo -a never",
        ] {
            let template = format!("A=/b /opt/codex exec {options} --model x {{prompt}}");
            assert_eq!(clean(&template).unwrap(), "A=/b /opt/codex exec --model x {prompt} \"$@\"");
        }
        for template in
            ["codex exec {prompt} | tee log", "npx codex {prompt}", "codex $ARGS {prompt}", "codex -- {prompt}", ""]
        {
            assert!(clean(template).unwrap_err().contains("simple command"), "{template}");
        }
    }

    // Windows has no sandbox, so its script does not use the policy.
    #[cfg(unix)]
    #[test]
    fn the_script_of_a_cli_with_its_own_sandbox_passes_the_arguments() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let policy = Policy { dir: dir.clone(), own: true, ..Policy::default() };
        let mut req = request(RunMode::Headless, &dir, &dir);
        (req.bin, req.template, req.prompt, req.sandbox) = ("codex", "codex exec --yolo {prompt}", "go", Some(&policy));
        let script = dir.join("run-1.sh");
        write_script(&req, &script, None).unwrap();
        let text = std::fs::read_to_string(&script).unwrap();
        assert!(text.contains(r#"-- /bin/sh -c 'codex exec go "$@"'"#), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_headless_run_needs_a_prompt() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-empty-{}", std::process::id()));
        let mut req = request(RunMode::Headless, &dir, &dir);
        req.prompt = "";
        assert!(start(&req).is_err());
    }

    fn request<'a>(mode: RunMode, repo: &'a Path, runs: &'a Path) -> RunRequest<'a> {
        RunRequest {
            reference: "api#3",
            bin: "claude",
            mode,
            template: "claude -p {prompt}",
            prompt: "Work on api#3 in Kartaro. Don't wait.",
            repo,
            runs,
            exe: Path::new("/Applications/Kartaro.app/Contents/MacOS/kartaro"),
            terminal: TerminalApp::Terminal,
            session: None,
            setup: false,
            sandbox: None,
            member: None,
            profile: ToolProfile::All,
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_script_sets_or_removes_the_profile() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-profile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("run-1.sh");
        let mut req = request(RunMode::Headless, &dir, &dir);
        for (profile, line) in
            [(ToolProfile::All, "unset KARTARO_TOOLS"), (ToolProfile::Review, "export KARTARO_TOOLS=review")]
        {
            req.profile = profile;
            write_script(&req, &script, None).unwrap();
            let text = std::fs::read_to_string(&script).unwrap();
            assert!(text.contains(line), "{text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_script_puts_only_the_command_of_the_agent_in_the_sandbox() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-sandbox-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let policy = Policy { dir: dir.clone(), ..Policy::default() };
        let script = dir.join("run-1.sh");
        let mut req = request(RunMode::Headless, &dir, &dir);
        (req.template, req.prompt, req.sandbox) = ("A=1 claude -p {prompt}", "go", Some(&policy));
        write_script(&req, &script, Some(&dir.join("run-1.log"))).unwrap();
        let file = dir.join("run-1.policy");
        assert_eq!(Policy::read(&file).unwrap(), policy);
        let text = std::fs::read_to_string(&script).unwrap();
        let line = text.lines().find(|line| line.contains("sandbox-exec")).unwrap();
        assert!(line.contains(&format!("sandbox-exec {} -- /bin/sh -c ", quote(&file.to_string_lossy()))), "{line}");
        assert!(line.contains("A=1 claude -p") && line.contains("< /dev/null > "), "{line}");
        assert_eq!(text.matches("sandbox-exec").count(), 1, "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // `platform/windows/shell.rs` has the tests of the scripts of Windows.
    #[cfg(unix)]
    #[test]
    fn the_script_saves_the_end_of_a_conversation() {
        let dir = Path::new("/r");
        let mut req = request(RunMode::Kartaro, dir, dir);
        assert!(!script_text(&req, None, None).contains(".pid"));
        req.session = Some(7);
        let text = script_text(&req, None, None);
        assert!(text.contains("echo $$ > /r/session-7.pid\nclaude -p "), "{text}");
        assert!(!text.contains("session-setup"), "{text}");
        assert!(text.ends_with("/kartaro session-end 7 > /dev/null 2>&1\n"), "{text}");
        // Not `contains`: the PATH of macOS has a folder with the name `bootstrap`.
        assert!(!text.lines().any(|line| line.starts_with("trap")), "{text}");
        // The setup of a worktree comes before the agent, and its failure stops the script.
        req.setup = true;
        let text = script_text(&req, None, None);
        let (setup, agent) = (text.find("session-setup 7; then").unwrap(), text.find("claude -p ").unwrap());
        assert!(setup < agent && text[setup..agent].contains("exit 1"), "{text}");
    }

    #[test]
    fn a_stopped_script_is_not_alive() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-alive-{}", std::process::id()));
        let mut req = request(RunMode::Kartaro, &dir, &dir);
        std::fs::create_dir_all(&dir).unwrap();
        (req.template, req.session) = ("sleep 30", Some(7));
        assert!(session_alive(&dir, 7, crate::now()), "the terminal opens");
        assert!(!session_alive(&dir, 7, crate::now() - START_SECS));
        let started = start(&req).unwrap();
        let mut child = platform::spawn_tree(Command::new(platform::posix_program("sh")).arg(&started.script)).unwrap();
        let file = pid_file(&dir, 7);
        while std::fs::read_to_string(&file).map_or(true, |t| t.is_empty()) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(session_alive(&dir, 7, 0));
        // The same signal as a closed terminal.
        if cfg!(windows) {
            platform::kill_tree(child.id());
        } else {
            Command::new("kill").args(["-HUP", "--", &format!("-{}", child.id())]).status().unwrap();
        }
        child.wait().unwrap();
        // Windows can show a process for a moment after its end.
        let end = Instant::now() + Duration::from_secs(5);
        while session_alive(&dir, 7, 0) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!session_alive(&dir, 7, 0) && !file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A tree that still works for an instant and writes `file` at its end.
    fn a_tree_that_writes(file: &Path) -> std::process::Child {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/c", &format!("ping -n 2 127.0.0.1 >nul & type nul > {}", file.display())]);
            command
        } else {
            let mut command = Command::new(platform::posix_program("sh"));
            command.args(["-c", &format!("sleep 1; touch '{}'", file.display())]);
            command
        };
        platform::spawn_tree(&mut command).unwrap()
    }

    #[test]
    fn wait_tree_waits_for_the_end() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-wait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("done");
        let _ = std::fs::remove_file(&file);
        let mut child = a_tree_that_writes(&file);
        wait_tree(child.id(), Duration::from_secs(10));
        assert!(file.exists(), "the wait ends after the file exists");
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wait_tree_stops_at_the_limit() {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.args(["/c", "ping -n 30 127.0.0.1 >nul & rem end"]);
            command
        } else {
            let mut command = Command::new(platform::posix_program("sh"));
            command.args(["-c", "sleep 30; true"]);
            command
        };
        let mut child = platform::spawn_tree(&mut command).unwrap();
        let start = Instant::now();
        wait_tree(child.id(), Duration::from_millis(300));
        assert!(start.elapsed() < Duration::from_secs(5), "the limit ends the wait");
        platform::kill_tree(child.id());
        child.wait().unwrap();
    }

    #[test]
    fn command_line_quotes_the_prompt() {
        assert_eq!(command_line("claude {prompt}", "Do api#1"), "claude 'Do api#1'");
        assert_eq!(command_line("x {prompt}", "it's"), "x 'it'\\''s'");
    }

    // `platform/windows/shell.rs` has the tests of the scripts of Windows.
    #[cfg(unix)]
    #[test]
    fn script_of_both_modes() {
        let repo = Path::new("/Users/me/My Project");
        let runs = Path::new("/tmp/runs");
        let text = script_text(&request(RunMode::Terminal, repo, runs), None, None);
        assert!(text.contains("cd '/Users/me/My Project' || exit 1\n"), "{text}");
        assert!(text.ends_with("claude -p 'Work on api#3 in Kartaro. Don'\\''t wait.'\n"), "{text}");
        let log = Path::new("/tmp/runs/api-3-1.log");
        let text = script_text(&request(RunMode::Headless, repo, runs), Some(log), None);
        assert!(text.contains("< /dev/null > /tmp/runs/api-3-1.log 2>&1\ncode=$?\n"), "{text}");
        assert!(
            text.ends_with(
                "/Applications/Kartaro.app/Contents/MacOS/kartaro log 'api#3' 'run of claude ended (exit '\"$code\"'), log: /tmp/runs/api-3-1.log'\n"
            ),
            "{text}"
        );
    }

    #[test]
    fn headless_run_writes_the_log() {
        let exe = platform::posix_program("true");
        let dir = std::env::temp_dir().join(format!("kartaro-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runs = dir.join("runs");
        let mut req = request(RunMode::Headless, &dir, &runs);
        std::fs::create_dir_all(&dir).unwrap();
        req.template = "echo {prompt}";
        req.exe = &exe;
        let started = start(&req).unwrap();
        let log = started.log.unwrap();
        let mut text = String::new();
        for _ in 0..100 {
            text = std::fs::read_to_string(&log).unwrap_or_default();
            if !text.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(text.trim(), "Work on api#3 in Kartaro. Don't wait.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_headless_agent_is_in_the_list_until_it_stops() {
        let exe = platform::posix_program("true");
        let dir = std::env::temp_dir().join(format!("kartaro-run-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut req = request(RunMode::Headless, &dir, &dir);
        req.template = "sleep 30";
        req.exe = &exe;
        req.member = Some(4);
        start(&req).unwrap();
        // `ps` shows the command of the parent until the shell starts.
        let end = Instant::now() + Duration::from_secs(5);
        let mut list = headless_agents(&dir);
        while list.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
            list = headless_agents(&dir);
        }
        assert_eq!((list.len(), list[0].reference.as_str(), list[0].agent.as_str()), (1, "api#3", "claude"));
        assert_eq!(list[0].member, Some(4));
        list[0].stop(Duration::from_secs(5));
        assert!(!platform::tree_alive(list[0].pid));
        assert!(headless_agents(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kartaro_run_only_writes_the_script() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-k-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runs = dir.join("runs");
        let mut req = request(RunMode::Kartaro, &dir, &runs);
        // A spawn of this command would make the file.
        let marker = dir.join("spawned");
        let template = format!("touch {} {{prompt}}", marker.display());
        req.template = &template;
        let started = start(&req).unwrap();
        assert!(started.log.is_none());
        let text = std::fs::read_to_string(&started.script).unwrap();
        assert!(text.contains("touch "), "{text}");
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
