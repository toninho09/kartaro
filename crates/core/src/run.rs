//! "Run agent" (G-86): starts an agent CLI for a task, in a terminal window or with no window.
//! In `RunMode::Kartaro` (G-87) it only writes the script. The GUI runs it in its own terminal.
//! The agent claims the task itself. Kartaro only starts the command.

use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::Error;
use crate::check::{group_alive, signal_group};
use crate::config::{RunMode, TerminalApp};
use crate::connect::quote;

/// One start of an agent.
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
/// example `gemini -i {prompt}` becomes `gemini`.
pub fn command_line(template: &str, prompt: &str) -> String {
    if !prompt.is_empty() {
        return template.replace("{prompt}", &quote(prompt));
    }
    let mut words: Vec<&str> = Vec::new();
    for word in template.split_whitespace() {
        if word == "{prompt}" {
            if words.last().is_some_and(|w| w.starts_with('-')) {
                words.pop();
            }
        } else {
            words.push(word);
        }
    }
    words.join(" ")
}

/// The process ID of the script of a conversation of "Run agent" (P-45).
fn pid_file(runs: &Path, session: i64) -> PathBuf {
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
    let alive = Command::new("ps")
        .args(["-ww", "-o", "args=", "-p", pid.trim()])
        .output()
        .map_or(true, |out| String::from_utf8_lossy(&out.stdout).contains(&*runs.to_string_lossy()));
    if !alive {
        let _ = std::fs::remove_file(&file);
    }
    alive
}

/// `true` when the process `pid` runs `script`. The system can give the ID of an old process to a new
/// one, so this compares the command.
pub(crate) fn process_runs(pid: u32, script: &Path) -> bool {
    Command::new("ps")
        .args(["-ww", "-o", "args=", "-p", &pid.to_string()])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(&*script.to_string_lossy()))
}

/// Asks the process group to end, and kills it after `grace` (P-50).
pub(crate) fn stop_group(group: u32, grace: Duration) {
    let end = Instant::now() + grace;
    signal_group(group, "TERM");
    while group_alive(group) {
        if Instant::now() >= end {
            return signal_group(group, "KILL");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A headless agent of "Run agent" that works now (G-120).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadlessAgent {
    /// The process, and the ID of its process group.
    pub pid: u32,
    /// The task reference, or the key of the project (G-91).
    pub reference: String,
    pub agent: String,
    pub started_at: i64,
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
                script: file.with_extension("sh"),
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

/// The text of the script that runs the agent.
pub(crate) fn script_text(req: &RunRequest, log: Option<&Path>) -> String {
    let mut text = String::from("#!/bin/sh\n");
    text += &format!("export PATH={}\n", quote(crate::connect::login_shell_path()));
    // The agent and `kartaro log` must open the same board as the GUI.
    if let Some(home) = std::env::var_os("KARTARO_HOME") {
        text += &format!("export KARTARO_HOME={}\n", quote(&home.to_string_lossy()));
    }
    text += &format!("cd {} || exit 1\n", quote(&req.repo.to_string_lossy()));
    // Do not trap a signal here: a closed terminal must stop the script and the agent.
    let pid_file = req.session.map(|id| quote(&pid_file(req.runs, id).to_string_lossy()));
    if let Some(file) = &pid_file {
        text += &format!("echo $$ > {file}\n");
    }
    let command = command_line(req.template, req.prompt);
    match log {
        None => text += &format!("{command}\n"),
        Some(log) => {
            let log = log.to_string_lossy();
            text += &format!("{command} < /dev/null > {} 2>&1\n", quote(&log));
            text += "code=$?\n";
            text += &format!(
                "{} log {} {}\"$code\"{}\n",
                quote(&req.exe.to_string_lossy()),
                quote(req.reference),
                quote(&format!("run of {} ended (exit ", req.bin)),
                quote(&format!("), log: {log}"))
            );
        }
    }
    if let (Some(id), Some(file)) = (req.session, pid_file) {
        text += &format!("rm -f {file}\n");
        text += &format!("{} session-end {id} > /dev/null 2>&1\n", quote(&req.exe.to_string_lossy()));
    }
    text
}

/// Writes the script and starts it. A Kartaro run only writes the script. A terminal run opens a window of `req.terminal`; when the
/// terminal app does not open, the function gives an error. A headless run starts in its own
/// process group, so it continues after the GUI quits.
pub fn start(req: &RunRequest) -> Result<Started, Error> {
    if req.mode == RunMode::Headless && req.prompt.is_empty() {
        return Err(Error::Invalid("a headless run needs a prompt".into()));
    }
    let io = |e: std::io::Error| Error::Invalid(format!("cannot start the agent: {e}"));
    std::fs::create_dir_all(req.runs).map_err(io)?;
    // Two starts can come in the same second, so the time is not sufficient.
    static STARTS: AtomicU32 = AtomicU32::new(1);
    let start = STARTS.fetch_add(1, Ordering::Relaxed);
    let stem = format!("{}-{}-{start}", req.reference.replace('#', "-"), crate::now());
    let script = req.runs.join(format!("{stem}.sh"));
    let log = (req.mode == RunMode::Headless).then(|| req.runs.join(format!("{stem}.log")));
    std::fs::write(&script, script_text(req, log.as_deref())).map_err(io)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).map_err(io)?;
    match req.mode {
        RunMode::Kartaro => {}
        RunMode::Terminal => open_terminal(req.terminal, &script)?,
        RunMode::Headless => {
            let mut child = Command::new("/bin/sh")
                .arg(&script)
                .process_group(0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(io)?;
            // The view "Agents" finds the agent with this file (G-120).
            let file = script.with_extension("agent");
            let text = format!("{}\n{}\n{}\n{}\n", child.id(), req.reference, req.bin, crate::now());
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

/// Opens a window of the terminal app that runs the script.
#[cfg(target_os = "macos")]
fn open_terminal(app: TerminalApp, script: &Path) -> Result<(), Error> {
    let mut command = match app {
        TerminalApp::Terminal => {
            let mut c = Command::new("open");
            c.args(["-a", "Terminal"]).arg(script);
            c
        }
        TerminalApp::Iterm2 => {
            let path = script.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
            let mut c = Command::new("osascript");
            c.args([
                "-e",
                &format!("tell application \"iTerm2\" to create window with default profile command \"{path}\""),
            ]);
            c
        }
        TerminalApp::Ghostty => {
            let mut c = Command::new("open");
            c.args(["-na", "Ghostty", "--args", "-e"]).arg(script);
            c
        }
    };
    launch(&mut command, app)
}

/// The terminals of Linux and the arguments before the script. The first one that exists opens.
#[cfg(not(target_os = "macos"))]
const LINUX_TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("ptyxis", &["--"]),
    ("gnome-terminal", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("wezterm", &["start", "--"]),
    ("ghostty", &["-e"]),
    ("xterm", &["-e"]),
];

/// Opens a window of the terminal app that runs the script (G-95).
#[cfg(not(target_os = "macos"))]
fn open_terminal(app: TerminalApp, script: &Path) -> Result<(), Error> {
    let chosen = std::env::var("TERMINAL").unwrap_or_default();
    open_first(&terminal_list(app, &chosen), app, script)
}

/// The terminals to try, in order. `Terminal` is `chosen` (`$TERMINAL`), then `LINUX_TERMINALS`.
#[cfg(not(target_os = "macos"))]
fn terminal_list(app: TerminalApp, chosen: &str) -> Vec<(&str, &'static [&'static str])> {
    if app == TerminalApp::Ghostty {
        return vec![("ghostty", &["-e"])];
    }
    let mut list = LINUX_TERMINALS.to_vec();
    if !chosen.is_empty() {
        let name = Path::new(chosen).file_name().unwrap_or_default();
        let known = LINUX_TERMINALS.iter().find(|(bin, _)| name == *bin);
        list.insert(0, (chosen, known.map_or(&["-e"], |(_, args)| args)));
    }
    list
}

/// Opens the first terminal of `list` that exists. The terminal runs until the user closes it,
/// so the function does not wait for its end.
#[cfg(not(target_os = "macos"))]
fn open_first(list: &[(&str, &[&str])], app: TerminalApp, script: &Path) -> Result<(), Error> {
    for (bin, args) in list {
        let mut command = Command::new(bin);
        command.args(*args).arg(script).process_group(0);
        match command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::Invalid(format!("cannot open {bin}: {e}"))),
        }
    }
    Err(Error::Invalid(format!("cannot open {}: no terminal app found", app.label())))
}

/// Starts the launcher of a terminal run (`open` or `osascript`) and waits for its end. The
/// launcher exits with 0 when the terminal app opens. Else the error has the text of the launcher.
#[cfg(target_os = "macos")]
fn launch(command: &mut Command, app: TerminalApp) -> Result<(), Error> {
    let cannot = |text: String| Error::Invalid(format!("cannot open {}: {text}", app.label()));
    let out = command.output().map_err(|e| cannot(e.to_string()))?;
    let text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(())
    } else if text.is_empty() {
        Err(cannot(out.status.to_string()))
    } else {
        Err(cannot(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_prompt_removes_the_prompt_and_its_flag() {
        assert_eq!(command_line("claude {prompt}", ""), "claude");
        assert_eq!(command_line("gemini -i {prompt}", ""), "gemini");
        assert_eq!(command_line("opencode --prompt {prompt}", ""), "opencode");
        assert_eq!(command_line("claude --model opus {prompt}", ""), "claude --model opus");
        assert_eq!(command_line("claude {prompt}", "fix it"), "claude 'fix it'");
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
        }
    }

    #[test]
    fn the_script_saves_the_end_of_a_conversation() {
        let dir = Path::new("/r");
        let mut req = request(RunMode::Kartaro, dir, dir);
        assert!(!script_text(&req, None).contains(".pid"));
        req.session = Some(7);
        let text = script_text(&req, None);
        assert!(text.contains("echo $$ > /r/session-7.pid\nclaude -p "), "{text}");
        assert!(text.ends_with("/kartaro session-end 7 > /dev/null 2>&1\n"), "{text}");
        // Not `contains`: the PATH of macOS has a folder with the name `bootstrap`.
        assert!(!text.lines().any(|line| line.starts_with("trap")), "{text}");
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
        let mut child = Command::new("/bin/sh").arg(&started.script).process_group(0).spawn().unwrap();
        let file = pid_file(&dir, 7);
        while std::fs::read_to_string(&file).map_or(true, |t| t.is_empty()) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(session_alive(&dir, 7, 0));
        // The same signal as a closed terminal.
        Command::new("kill").args(["-HUP", "--", &format!("-{}", child.id())]).status().unwrap();
        child.wait().unwrap();
        assert!(!session_alive(&dir, 7, 0) && !file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_line_quotes_the_prompt() {
        assert_eq!(command_line("claude {prompt}", "Do api#1"), "claude 'Do api#1'");
        assert_eq!(command_line("x {prompt}", "it's"), "x 'it'\\''s'");
    }

    #[test]
    fn script_of_both_modes() {
        let repo = Path::new("/Users/me/My Project");
        let runs = Path::new("/tmp/runs");
        let text = script_text(&request(RunMode::Terminal, repo, runs), None);
        assert!(text.contains("cd '/Users/me/My Project' || exit 1\n"), "{text}");
        assert!(text.ends_with("claude -p 'Work on api#3 in Kartaro. Don'\\''t wait.'\n"), "{text}");
        let log = Path::new("/tmp/runs/api-3-1.log");
        let text = script_text(&request(RunMode::Headless, repo, runs), Some(log));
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
        let dir = std::env::temp_dir().join(format!("kartaro-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runs = dir.join("runs");
        let mut req = request(RunMode::Headless, &dir, &runs);
        std::fs::create_dir_all(&dir).unwrap();
        req.template = "echo {prompt}";
        req.exe = Path::new("/usr/bin/true");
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
        let dir = std::env::temp_dir().join(format!("kartaro-run-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut req = request(RunMode::Headless, &dir, &dir);
        req.template = "sleep 30";
        req.exe = Path::new("/usr/bin/true");
        start(&req).unwrap();
        // `ps` shows the command of the parent until the shell starts.
        let end = Instant::now() + Duration::from_secs(5);
        let mut list = headless_agents(&dir);
        while list.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
            list = headless_agents(&dir);
        }
        assert_eq!((list.len(), list[0].reference.as_str(), list[0].agent.as_str()), (1, "api#3", "claude"));
        list[0].stop(Duration::from_secs(5));
        assert!(!group_alive(list[0].pid));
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn terminal_variable_comes_first() {
        assert_eq!(terminal_list(TerminalApp::Terminal, ""), LINUX_TERMINALS);
        assert_eq!(terminal_list(TerminalApp::Ghostty, "kitty"), [("ghostty", &["-e"] as &[&str])]);
        // A known terminal keeps its arguments, also with a path. Another one gets `-e`.
        let list = terminal_list(TerminalApp::Terminal, "/opt/bin/wezterm");
        assert_eq!(list[0], ("/opt/bin/wezterm", &["start", "--"] as &[&str]));
        assert_eq!(list[1..], *LINUX_TERMINALS);
        assert_eq!(terminal_list(TerminalApp::Terminal, "myterm")[0], ("myterm", &["-e"] as &[&str]));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn opens_the_first_terminal_that_exists() {
        let dir = std::env::temp_dir().join(format!("kartaro-run-t-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("opened");
        let missing: (&str, &[&str]) = ("/no/such/terminal", &["-e"]);
        // `touch` stands for the terminal: it gets the path as the script.
        open_first(&[missing, ("touch", &["--"])], TerminalApp::Terminal, &file).unwrap();
        for _ in 0..100 {
            if file.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(file.exists());
        let err = open_first(&[missing], TerminalApp::Ghostty, &file).unwrap_err();
        assert_eq!(err.to_string(), "cannot open Ghostty: no terminal app found");
        // A folder is not a program: the error is not "not found".
        let folder = dir.to_string_lossy();
        let err = open_first(&[(&folder, &[])], TerminalApp::Terminal, &file).unwrap_err();
        assert!(err.to_string().starts_with(&format!("cannot open {folder}: ")), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn launcher_error_has_its_text() {
        let mut ok = Command::new("/usr/bin/true");
        launch(&mut ok, TerminalApp::Ghostty).unwrap();
        // A launcher that fails gives its stderr, for example when the app is not installed.
        let mut bad = Command::new("/bin/sh");
        bad.args(["-c", "echo 'no such app' >&2; exit 1"]);
        let err = launch(&mut bad, TerminalApp::Ghostty).unwrap_err();
        assert_eq!(err.to_string(), "cannot open Ghostty: no such app");
        // A launcher with no output gives its exit status.
        let mut quiet = Command::new("/bin/sh");
        quiet.args(["-c", "exit 3"]);
        let err = launch(&mut quiet, TerminalApp::Iterm2).unwrap_err();
        assert_eq!(err.to_string(), "cannot open iTerm2: exit status: 3");
    }
}
