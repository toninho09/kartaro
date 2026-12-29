//! Agent CLI registration and status, shared by the CLI `connect` and the GUI Settings (A-17).
//! Doc: docs/gui/settings/agents.md

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use crate::check::{PIPE_GRACE, PipeReader};
use crate::platform::{self, quote};

/// The path of this program for a config file or a new process. An error when its file went away: another
/// `kartaro` of the PATH can be an old version that cannot open the database (P-107).
pub fn kartaro_exe() -> Result<PathBuf, crate::Error> {
    let gone = |path: &Path, e: std::io::Error| {
        crate::Error::Invalid(format!("cannot find the program {}: {e}; start Kartaro again", path.display()))
    };
    let exe = platform::current_exe().map_err(|e| gone(Path::new("kartaro"), e))?;
    let exe = platform::real_path(&exe).map_err(|e| gone(&exe, e))?;
    Ok(appimage(&exe, std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE")).unwrap_or(exe))
}

/// The AppImage file, when `exe` runs from one. The folder of `exe` (`APPDIR`) then goes away when
/// Kartaro stops. A program that another AppImage started has the variables of that AppImage.
fn appimage(exe: &Path, appdir: Option<OsString>, appimage: Option<OsString>) -> Option<PathBuf> {
    let appdir = PathBuf::from(appdir.filter(|dir| !dir.is_empty())?);
    exe.starts_with(appdir).then_some(PathBuf::from(appimage?))
}

/// The state of the Kartaro server in an agent CLI configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectState {
    /// The config file has the `kartaro` server.
    Connected,
    /// The config file does not exist or has no `kartaro` server.
    NotConnected,
    /// The config file has an unexpected format.
    Unknown,
}

impl ConnectState {
    /// The text of the state, for example `Connected`.
    pub fn label(self) -> &'static str {
        match self {
            ConnectState::Connected => "Connected",
            ConnectState::NotConnected => "Not connected",
            ConnectState::Unknown => "Unknown",
        }
    }
}

/// One agent CLI: the binary, the registration arguments and the config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectTarget {
    /// The binary name, for example `claude`.
    pub bin: &'static str,
    /// The name in the UI, for example `Claude Code`.
    pub name: &'static str,
    /// The arguments after the binary that register the server. Empty for OpenCode,
    /// Cursor CLI and Junie: Kartaro writes their config files (G-89, P-46, P-86).
    pub args: Vec<String>,
    /// The command to copy and run in a terminal. For OpenCode, Cursor CLI and Junie, the
    /// JSON entry to paste.
    pub command: String,
    /// The config file of the CLI, relative to the home folder.
    pub config: &'static str,
}

/// The agent CLIs with MCP. `exe` is the path of the `kartaro` binary. Pi needs a version
/// with `pi mcp` (G-99).
pub fn targets(exe: &str) -> Vec<ConnectTarget> {
    let specs: [(&'static str, &'static str, &'static str, &[&str]); 8] = [
        ("claude", "Claude Code", ".claude.json", &["mcp", "add", "--scope", "user", "kartaro", "--", exe, "mcp"]),
        ("codex", "Codex", ".codex/config.toml", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        ("agy", "Antigravity CLI", ".gemini/config/mcp_config.json", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        ("gemini", "Gemini CLI", ".gemini/settings.json", &["mcp", "add", "--scope", "user", "kartaro", exe, "mcp"]),
        ("pi", "Pi", ".pi/agent/mcp.json", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        (
            "commandcode",
            "Command Code",
            ".commandcode/mcp.json",
            &["mcp", "add", "--scope", "user", "kartaro", "--", exe, "mcp"],
        ),
        ("copilot", "Copilot CLI", ".copilot/mcp-config.json", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        ("grok", "Grok", ".grok/config.toml", &["mcp", "add", "--scope", "user", "kartaro", "--", exe, "mcp"]),
    ];
    specs
        .into_iter()
        .map(|(bin, name, config, args)| {
            let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
            let command = format!("{bin} {}", args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
            ConnectTarget { bin, name, args, command, config }
        })
        .chain(
            [
                ("opencode", "OpenCode", ".config/opencode/opencode.json"),
                ("cursor-agent", "Cursor CLI", ".cursor/mcp.json"),
                ("junie", "Junie", ".junie/mcp/mcp.json"),
            ]
            .map(|(bin, name, config)| {
                let command = format!("\"kartaro\": {}", server_entry(bin, exe).1);
                ConnectTarget { bin, name, args: Vec::new(), command, config }
            }),
        )
        .collect()
}

/// For a CLI whose config file Kartaro writes: the object of the servers and the entry of Kartaro.
fn server_entry(bin: &str, exe: &str) -> (&'static str, serde_json::Value) {
    match bin {
        "opencode" => ("mcp", serde_json::json!({ "type": "local", "command": [exe, "mcp"], "enabled": true })),
        _ => ("mcpServers", serde_json::json!({ "command": exe, "args": ["mcp"] })),
    }
}

/// Registers the Kartaro server in `target`. `bin` is the path of the CLI and `path` the PATH
/// for it. A CLI with arguments runs them. For OpenCode, Cursor CLI and Junie, Kartaro adds
/// the server to the config file and keeps the other keys (G-89, P-46, P-86). The error is one short line.
pub fn register(target: &ConnectTarget, bin: &Path, exe: &str, path: &str) -> Result<(), String> {
    if target.args.is_empty() {
        let file = config_file(target).ok_or("the config file is not known (no HOME)")?;
        return add_server(target.bin, &file, exe);
    }
    let out = Command::new(bin).args(&target.args).env("PATH", path).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    match text.trim().lines().next() {
        Some(line) if !line.is_empty() => Err(line.to_string()),
        _ => Err(out.status.to_string()),
    }
}

/// Installs the ACP adapter of `bin` with the command of `acp::install_hint` (P-81). When npm cannot write in
/// its global folder, it installs in `~/.local`, if the PATH has `~/.local/bin`. It never uses `sudo`.
pub fn install_adapter(bin: &str, path: &str) -> Result<(), String> {
    let hint = crate::acp::install_hint(bin).ok_or_else(|| format!("{bin} needs no ACP adapter"))?;
    let mut words = hint.split(' ');
    let program = words.next().unwrap_or_default();
    let npm = find_on_path(program, path)
        .ok_or_else(|| format!("{program} is not installed. Install Node.js, then try again"))?;
    let args: Vec<&str> = words.collect();
    let run = |prefix: Option<&Path>| {
        let mut command = Command::new(&npm);
        command.args(&args).env("PATH", path).stdin(Stdio::null());
        if let Some(prefix) = prefix {
            command.arg("--prefix").arg(prefix);
        }
        command.output().map_err(|e| e.to_string())
    };
    let mut out = run(None)?;
    if !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("EACCES") {
        let local = platform::env_path("HOME").map(|home| home.join(".local"));
        let local = local.filter(|dir| std::env::split_paths(path).any(|p| p == dir.join("bin")));
        let Some(local) = local else {
            return Err(
                "npm cannot write in its global folder. Run the command in a terminal with the permission".into()
            );
        };
        out = run(Some(&local))?;
    }
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    // The first line of npm has only the error code.
    let mut lines = text.lines().map(|l| l.trim_start_matches("npm error ").trim());
    let line = lines.find(|l| !l.is_empty() && !l.starts_with("code ") && !l.starts_with("npm warn"));
    Err(line.map_or_else(|| out.status.to_string(), str::to_string))
}

/// Adds the Kartaro server to the config `file` of `bin`. A missing or empty file is created. A file
/// that is not plain JSON (for example with comments) does not change.
fn add_server(bin: &str, file: &Path, exe: &str) -> Result<(), String> {
    let new = || match bin {
        "opencode" => serde_json::json!({ "$schema": "https://opencode.ai/config.json" }),
        _ => serde_json::json!({}),
    };
    let mut root = match std::fs::read_to_string(file) {
        Ok(text) if text.trim().is_empty() => new(),
        Ok(text) => serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|_| format!("{} is not plain JSON; add the server by hand", file.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => new(),
        Err(e) => return Err(e.to_string()),
    };
    let not_object = || format!("{} has an unexpected format", file.display());
    let (key, entry) = server_entry(bin, exe);
    let servers = root.as_object_mut().ok_or_else(not_object)?.entry(key).or_insert_with(|| serde_json::json!({}));
    servers.as_object_mut().ok_or_else(not_object)?.insert("kartaro".into(), entry);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    replace_file(file, &(text + "\n")).map_err(|e| e.to_string())
}

/// Writes a temporary file, then renames it. A stop during the write does not lose the settings of the
/// user. A symbolic link stays a link, also when its file does not exist, and the file keeps its
/// permissions.
fn replace_file(file: &Path, text: &str) -> std::io::Result<()> {
    let file = match std::fs::canonicalize(file) {
        Ok(real) => real,
        // A link to a file that does not exist yet. Its target can be relative to the link.
        Err(_) => std::fs::read_link(file)
            .map_or_else(|_| file.to_path_buf(), |target| file.parent().unwrap_or(Path::new("")).join(target)),
    };
    let mut tmp = file.clone().into_os_string();
    tmp.push(".kartaro-tmp");
    let write = || {
        let mut out = std::fs::File::create(&tmp)?;
        if let Ok(old) = std::fs::metadata(&file) {
            out.set_permissions(old.permissions())?;
        }
        std::io::Write::write_all(&mut out, text.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(&tmp, &file)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// The config file of `target`. `CLAUDE_CONFIG_DIR` and `CODEX_HOME` change the folder,
/// as in the CLIs. Without `HOME` and without these variables, the file is not known.
pub fn config_file(target: &ConnectTarget) -> Option<PathBuf> {
    config_file_with(target, platform::env_path)
}

/// `config_file` with `var` to read the environment variables.
fn config_file_with(target: &ConnectTarget, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let custom = match target.bin {
        "claude" => var("CLAUDE_CONFIG_DIR").map(|d| d.join(".claude.json")),
        "codex" => var("CODEX_HOME").map(|d| d.join("config.toml")),
        "pi" => var("PI_CODING_AGENT_DIR").map(|d| d.join("mcp.json")),
        "opencode" => var("XDG_CONFIG_HOME").map(|d| d.join("opencode/opencode.json")),
        "copilot" => var("COPILOT_HOME").map(|d| d.join("mcp-config.json")),
        "junie" => var("JUNIE_HOME").map(|d| d.join("mcp/mcp.json")),
        "grok" => var("GROK_HOME").map(|d| d.join("config.toml")),
        _ => None,
    };
    custom.or_else(|| var("HOME").map(|home| home.join(target.config)))
}

/// The state of the server for `target`, from its config file (see `config_file`).
pub fn state(target: &ConnectTarget) -> ConnectState {
    config_file(target).map_or(ConnectState::Unknown, |file| status(target, &file))
}

/// The state of the server in the config file `path` of `target`.
pub fn status(target: &ConnectTarget, path: &Path) -> ConnectState {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ConnectState::NotConnected,
        Err(_) => return ConnectState::Unknown,
    };
    // Antigravity CLI makes an empty file before the first server.
    if text.trim().is_empty() {
        return ConnectState::NotConnected;
    }
    match target.bin {
        "codex" | "grok" => status_toml(&text),
        "opencode" => status_json(&text, "mcp"),
        _ => status_json(&text, "mcpServers"),
    }
}

/// The state from a JSON config whose servers are in the object `key`.
fn status_json(text: &str, key: &str) -> ConnectState {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return ConnectState::Unknown;
    };
    let Some(root) = value.as_object() else {
        return ConnectState::Unknown;
    };
    match root.get(key) {
        None => ConnectState::NotConnected,
        Some(serde_json::Value::Object(servers)) => {
            if servers.contains_key("kartaro") {
                ConnectState::Connected
            } else {
                ConnectState::NotConnected
            }
        }
        Some(_) => ConnectState::Unknown,
    }
}

fn status_toml(text: &str) -> ConnectState {
    let Ok(value) = toml::from_str::<toml::Value>(text) else {
        return ConnectState::Unknown;
    };
    let Some(root) = value.as_table() else {
        return ConnectState::Unknown;
    };
    match root.get("mcp_servers") {
        None => ConnectState::NotConnected,
        Some(toml::Value::Table(servers)) => {
            if servers.contains_key("kartaro") {
                ConnectState::Connected
            } else {
                ConnectState::NotConnected
            }
        }
        Some(_) => ConnectState::Unknown,
    }
}

/// Finds the file `bin` in the folders of `path`. Returns its path when it exists.
pub fn find_on_path(bin: &str, path: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .find_map(|dir| platform::program_in(&dir, bin))
}

/// Runs `command` and returns its output. A command that runs longer than `limit` stops,
/// for example a shell startup file that waits for the network. Then the result is `None`.
pub(crate) fn output_with_limit(mut command: Command, limit: Duration) -> Option<Output> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    // A child with much output waits until this side reads it.
    let reader = PipeReader::new(child.stdout.take()?);
    let errors = PipeReader::new(child.stderr.take()?);
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = reader.finish(PIPE_GRACE);
                return Some(Output { status, stdout, stderr: errors.finish(PIPE_GRACE) });
            }
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests;
