//! Agent CLI registration and status, shared by the CLI `connect` and the GUI Settings (A-17).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::check::{PIPE_GRACE, PipeReader};

/// The path of this program for a config file or a new process.
pub fn kartaro_exe() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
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
    /// The arguments after the binary that register the server. Empty for OpenCode and
    /// Cursor CLI: Kartaro writes their config files (G-89, P-46).
    pub args: Vec<String>,
    /// The command to copy and run in a terminal. For OpenCode and Cursor CLI, the
    /// JSON entry to paste.
    pub command: String,
    /// The config file of the CLI, relative to the home folder.
    pub config: &'static str,
}

/// The agent CLIs with MCP. `exe` is the path of the `kartaro` binary. Pi needs a version
/// with `pi mcp` (G-99).
pub fn targets(exe: &str) -> Vec<ConnectTarget> {
    let specs: [(&'static str, &'static str, &'static str, &[&str]); 5] = [
        ("claude", "Claude Code", ".claude.json", &["mcp", "add", "--scope", "user", "kartaro", "--", exe, "mcp"]),
        ("codex", "Codex", ".codex/config.toml", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        ("agy", "Antigravity CLI", ".gemini/config/mcp_config.json", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        ("gemini", "Gemini CLI", ".gemini/settings.json", &["mcp", "add", "--scope", "user", "kartaro", exe, "mcp"]),
        ("pi", "Pi", ".pi/agent/mcp.json", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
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
/// for it. A CLI with arguments runs them. For OpenCode and Cursor CLI, Kartaro adds the
/// server to the config file and keeps the other keys (G-89, P-46). The error is one short line.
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

/// Quotes a shell word when it has characters that are not plain.
pub(crate) fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@+".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The config file of `target`. `CLAUDE_CONFIG_DIR` and `CODEX_HOME` change the folder,
/// as in the CLIs. Without `HOME` and without these variables, the file is not known.
pub fn config_file(target: &ConnectTarget) -> Option<PathBuf> {
    config_file_with(target, |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from))
}

/// `config_file` with `var` to read the environment variables.
fn config_file_with(target: &ConnectTarget, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let custom = match target.bin {
        "claude" => var("CLAUDE_CONFIG_DIR").map(|d| d.join(".claude.json")),
        "codex" => var("CODEX_HOME").map(|d| d.join("config.toml")),
        "pi" => var("PI_CODING_AGENT_DIR").map(|d| d.join("mcp.json")),
        "opencode" => var("XDG_CONFIG_HOME").map(|d| d.join("opencode/opencode.json")),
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
        "codex" => status_toml(&text),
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
    path.split(':')
        .filter(|dir| !dir.is_empty())
        .map(|dir| Path::new(dir).join(bin))
        .find(|candidate| is_executable(candidate))
}

/// `true` when `path` is a file that the user can run.
fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

static LOGIN_PATH: OnceLock<String> = OnceLock::new();

/// The PATH of the login shell, merged with the PATH of the process.
/// A GUI app opened from the Dock does not get the PATH of the shell (A-17).
/// The value is read one time and kept.
pub fn login_shell_path() -> &'static str {
    LOGIN_PATH.get_or_init(|| {
        let current = std::env::var("PATH").unwrap_or_default();
        let shell = std::env::var("SHELL")
            .unwrap_or_else(|_| if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/sh" }.to_string());
        // fish separates `$PATH` with a space. The join makes the PATH.
        let is_fish = Path::new(&shell).file_name().is_some_and(|s| s == "fish");
        let print_path = if is_fish { "(string join : $PATH)" } else { "\"$PATH\"" };
        let mut command = Command::new(&shell);
        command.args(["-lc", &format!("printf '__KARTARO_PATH__%s' {print_path}")]);
        let shell_path = match output_with_limit(command, Duration::from_secs(5)) {
            Some(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                text.rsplit_once("__KARTARO_PATH__").map(|(_, path)| path.trim().to_string()).unwrap_or_default()
            }
            _ => String::new(),
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in shell_path.split(':').chain(current.split(':')) {
            if !part.is_empty() && !parts.contains(&part) {
                parts.push(part);
            }
        }
        parts.join(":")
    })
}

/// Runs `command` and returns its output. A command that runs longer than `limit` stops,
/// for example a shell startup file that waits for the network. Then the result is `None`.
pub(crate) fn output_with_limit(mut command: Command, limit: Duration) -> Option<Output> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // A child with much output waits until this side reads it.
    let reader = PipeReader::new(child.stdout.take()?);
    let end = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = reader.finish(PIPE_GRACE);
                return Some(Output { status, stdout, stderr: Vec::new() });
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
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kartaro-connect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The state of `target` with its config file under `home`.
    fn status(target: &ConnectTarget, home: &Path) -> ConnectState {
        super::status(target, &home.join(target.config))
    }

    fn target(config: &'static str) -> ConnectTarget {
        targets("/usr/local/bin/kartaro").into_iter().find(|t| t.config == config).unwrap()
    }

    #[test]
    fn an_appimage_gives_its_own_file() {
        let exe = Path::new("/tmp/.mount_kartaro/usr/bin/kartaro");
        let file = Some(OsString::from("/home/me/Kartaro.AppImage"));
        assert_eq!(
            appimage(exe, Some("/tmp/.mount_kartaro".into()), file.clone()),
            Some("/home/me/Kartaro.AppImage".into())
        );
        // The variables of another AppImage, for example an editor.
        assert_eq!(appimage(exe, Some("/tmp/.mount_editor".into()), file.clone()), None);
        assert_eq!(appimage(exe, Some("".into()), file), None);
        assert_eq!(appimage(exe, None, None), None);
        assert!(kartaro_exe().unwrap().is_absolute());
    }

    #[test]
    fn commands_for_the_clis() {
        let all = targets("/Applications/Kartaro App/kartaro");
        assert_eq!(all.len(), 7);
        assert!(all[6].args.is_empty());
        assert_eq!(all[6].command, r#""kartaro": {"command":"/Applications/Kartaro App/kartaro","args":["mcp"]}"#);
        assert!(all[5].args.is_empty());
        assert_eq!(
            all[5].command,
            r#""kartaro": {"type":"local","command":["/Applications/Kartaro App/kartaro","mcp"],"enabled":true}"#
        );
        assert_eq!(all[0].bin, "claude");
        assert_eq!(all[0].command, "claude mcp add --scope user kartaro -- '/Applications/Kartaro App/kartaro' mcp");
        assert_eq!(all[1].command, "codex mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
        assert_eq!(all[2].command, "agy mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
        assert_eq!(all[3].command, "gemini mcp add --scope user kartaro '/Applications/Kartaro App/kartaro' mcp");
        assert_eq!(all[4].command, "pi mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
    }

    #[test]
    fn detects_the_state_of_each_config_file() {
        let home = dir("states");
        let claude = target(".claude.json");
        let codex = target(".codex/config.toml");
        let gemini = target(".gemini/settings.json");

        // No files: not connected.
        assert_eq!(status(&claude, &home), ConnectState::NotConnected);
        // Claude: JSON `mcpServers`.
        std::fs::write(home.join(".claude.json"), r#"{"numStartups": 3, "mcpServers": {"other": {}}}"#).unwrap();
        assert_eq!(status(&claude, &home), ConnectState::NotConnected);
        std::fs::write(
            home.join(".claude.json"),
            r#"{"numStartups": 3, "mcpServers": {"kartaro": {"command": "kartaro"}}}"#,
        )
        .unwrap();
        assert_eq!(status(&claude, &home), ConnectState::Connected);
        std::fs::write(home.join(".claude.json"), "{bad json").unwrap();
        assert_eq!(status(&claude, &home), ConnectState::Unknown);
        std::fs::write(home.join(".claude.json"), r#"{"mcpServers": []}"#).unwrap();
        assert_eq!(status(&claude, &home), ConnectState::Unknown);

        // Codex: TOML `mcp_servers`.
        let codex_dir = home.join(".codex");
        std::fs::create_dir_all(&codex_dir).unwrap();
        std::fs::write(codex_dir.join("config.toml"), "model = \"gpt-5\"\n").unwrap();
        assert_eq!(status(&codex, &home), ConnectState::NotConnected);
        std::fs::write(codex_dir.join("config.toml"), "[mcp_servers.kartaro]\ncommand = \"/bin/kartaro\"\n").unwrap();
        assert_eq!(status(&codex, &home), ConnectState::Connected);
        std::fs::write(codex_dir.join("config.toml"), "not = [valid").unwrap();
        assert_eq!(status(&codex, &home), ConnectState::Unknown);
        std::fs::write(codex_dir.join("config.toml"), "mcp_servers = \"oops\"\n").unwrap();
        assert_eq!(status(&codex, &home), ConnectState::Unknown);

        // Antigravity CLI: an empty file, then JSON `mcpServers`.
        let agy = target(".gemini/config/mcp_config.json");
        let agy_file = home.join(agy.config);
        std::fs::create_dir_all(agy_file.parent().unwrap()).unwrap();
        std::fs::write(&agy_file, "").unwrap();
        assert_eq!(status(&agy, &home), ConnectState::NotConnected);
        std::fs::write(&agy_file, r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
        assert_eq!(status(&agy, &home), ConnectState::Connected);
        // Gemini: JSON `mcpServers` in settings.json.
        let gemini_dir = home.join(".gemini");
        std::fs::create_dir_all(&gemini_dir).unwrap();
        std::fs::write(gemini_dir.join("settings.json"), r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
        assert_eq!(status(&gemini, &home), ConnectState::Connected);
        std::fs::write(gemini_dir.join("settings.json"), "[mcp_servers]\nkartaro = {}\n").unwrap();
        assert_eq!(status(&gemini, &home), ConnectState::Unknown);

        // Pi: JSON `mcpServers` in mcp.json.
        let pi = target(".pi/agent/mcp.json");
        assert_eq!(status(&pi, &home), ConnectState::NotConnected);
        std::fs::create_dir_all(home.join(".pi/agent")).unwrap();
        std::fs::write(home.join(".pi/agent/mcp.json"), r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
        assert_eq!(status(&pi, &home), ConnectState::Connected);

        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn opencode_registration_keeps_the_other_keys() {
        let home = dir("opencode");
        let opencode = target(".config/opencode/opencode.json");
        let file = home.join(opencode.config);
        assert_eq!(status(&opencode, &home), ConnectState::NotConnected);
        // A missing file is created.
        add_server("opencode", &file, "/bin/kartaro").unwrap();
        assert_eq!(status(&opencode, &home), ConnectState::Connected);
        // The other keys and servers stay, in their order.
        std::fs::write(&file, r#"{"theme": "dark", "mcp": {"other": {"type": "remote"}}}"#).unwrap();
        assert_eq!(status(&opencode, &home), ConnectState::NotConnected);
        add_server("opencode", &file, "/bin/kartaro").unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.find("theme").unwrap() < text.find("other").unwrap());
        assert!(text.contains("\"command\": [\n        \"/bin/kartaro\""));
        assert_eq!(status(&opencode, &home), ConnectState::Connected);
        // A file with comments does not change.
        std::fs::write(&file, "{ // comment\n}").unwrap();
        assert!(add_server("opencode", &file, "/bin/kartaro").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ // comment\n}");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn cursor_registration_keeps_the_other_servers() {
        let home = dir("cursor");
        let cursor = target(".cursor/mcp.json");
        let file = home.join(cursor.config);
        add_server(cursor.bin, &file, "/bin/kartaro").unwrap();
        assert_eq!(status(&cursor, &home), ConnectState::Connected);
        std::fs::write(&file, r#"{"mcpServers": {"other": {"url": "http://x"}}}"#).unwrap();
        assert_eq!(status(&cursor, &home), ConnectState::NotConnected);
        add_server(cursor.bin, &file, "/bin/kartaro").unwrap();
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(json["mcpServers"]["other"]["url"], "http://x");
        assert_eq!(json["mcpServers"]["kartaro"], serde_json::json!({ "command": "/bin/kartaro", "args": ["mcp"] }));
        std::fs::write(&file, "").unwrap();
        add_server(cursor.bin, &file, "/bin/kartaro").unwrap();
        assert_eq!(status(&cursor, &home), ConnectState::Connected);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn finds_a_binary_on_a_path() {
        let home = dir("path");
        let bin = home.join("tool");
        std::fs::write(&bin, "").unwrap();
        assert_eq!(find_on_path("tool", &home.display().to_string()), None, "a file without the run bit");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = format!("{}:/nonexistent", home.display());
        assert_eq!(find_on_path("tool", &path), Some(bin));
        assert_eq!(find_on_path("other", &path), None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn state_labels() {
        assert_eq!(ConnectState::Connected.label(), "Connected");
        assert_eq!(ConnectState::NotConnected.label(), "Not connected");
        assert_eq!(ConnectState::Unknown.label(), "Unknown");
    }

    #[test]
    fn config_file_follows_the_variables() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| PathBuf::from(v))
        };
        let claude = target(".claude.json");
        let codex = target(".codex/config.toml");
        let gemini = target(".gemini/settings.json");
        let opencode = target(".config/opencode/opencode.json");
        let home = vars(&[("HOME", "/h")]);
        assert_eq!(config_file_with(&claude, home), Some(PathBuf::from("/h/.claude.json")));
        assert_eq!(config_file_with(&gemini, home), Some(PathBuf::from("/h/.gemini/settings.json")));
        let custom =
            vars(&[("HOME", "/h"), ("CLAUDE_CONFIG_DIR", "/c"), ("CODEX_HOME", "/x"), ("XDG_CONFIG_HOME", "/g")]);
        assert_eq!(config_file_with(&claude, custom), Some(PathBuf::from("/c/.claude.json")));
        assert_eq!(config_file_with(&codex, custom), Some(PathBuf::from("/x/config.toml")));
        assert_eq!(config_file_with(&opencode, custom), Some(PathBuf::from("/g/opencode/opencode.json")));
        assert_eq!(config_file_with(&gemini, custom), Some(PathBuf::from("/h/.gemini/settings.json")));
        let pi = target(".pi/agent/mcp.json");
        assert_eq!(config_file_with(&pi, home), Some(PathBuf::from("/h/.pi/agent/mcp.json")));
        assert_eq!(config_file_with(&pi, vars(&[("PI_CODING_AGENT_DIR", "/p")])), Some(PathBuf::from("/p/mcp.json")));
        assert_eq!(config_file_with(&claude, vars(&[])), None);
    }

    #[test]
    fn a_folder_as_config_file_is_unknown() {
        let home = dir("folder");
        let claude = target(".claude.json");
        std::fs::create_dir_all(home.join(".claude.json")).unwrap();
        assert_eq!(status(&claude, &home), ConnectState::Unknown);
        // A config file that is not a JSON object.
        std::fs::remove_dir_all(home.join(".claude.json")).unwrap();
        std::fs::write(home.join(".claude.json"), "[1]").unwrap();
        assert_eq!(status(&claude, &home), ConnectState::Unknown);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn opencode_config_with_an_unexpected_format() {
        let home = dir("opencode-format");
        let file = home.join("opencode.json");
        std::fs::write(&file, "[]").unwrap();
        assert!(add_server("opencode", &file, "/bin/kartaro").unwrap_err().contains("unexpected format"));
        std::fs::write(&file, r#"{"mcp": []}"#).unwrap();
        assert!(add_server("opencode", &file, "/bin/kartaro").unwrap_err().contains("unexpected format"));
        // A folder in the place of the file cannot be read.
        let folder = home.join("folder.json");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(add_server("opencode", &folder, "/bin/kartaro").is_err());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn add_server_keeps_the_link_and_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("kartaro-connect-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (real, link) = (dir.join("real.json"), dir.join("link.json"));
        std::fs::write(&real, r#"{"key": 1}"#).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        add_server("opencode", &link, "/bin/kartaro").unwrap();
        assert!(link.is_symlink());
        let text = std::fs::read_to_string(&real).unwrap();
        assert!(text.contains("\"key\": 1") && text.contains("kartaro"), "{text}");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn add_server_keeps_a_link_to_a_file_that_does_not_exist() {
        let dir = std::env::temp_dir().join(format!("kartaro-connect-dangling-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (real, link) = (dir.join("real.json"), dir.join("link.json"));
        // The target is relative, as most managers of the dot files make it.
        std::os::unix::fs::symlink("real.json", &link).unwrap();
        add_server("opencode", &link, "/bin/kartaro").unwrap();
        assert!(link.is_symlink());
        let text = std::fs::read_to_string(&real).unwrap();
        assert!(text.contains("kartaro"), "{text}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Writes an executable shell script `name` in `dir`. A shell writes it: when this process has the file
    /// open, a process that another test starts can keep it open, and Linux then refuses to run it
    /// (`Text file busy`).
    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let file = dir.join(name);
        let write = "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"";
        let status = Command::new("/bin/sh").args(["-c", write, "sh"]).arg(&file).arg(body).status();
        assert!(status.unwrap().success());
        file
    }

    #[cfg(unix)]
    #[test]
    fn register_runs_the_cli_and_gives_its_error() {
        let home = dir("register");
        let claude = target(".claude.json");
        let ok = script(&home, "ok", "exit 0");
        assert_eq!(register(&claude, &ok, "/bin/kartaro", "/usr/bin:/bin"), Ok(()));
        let failed = script(&home, "failed", "echo 'kartaro exists' >&2\necho 'second line' >&2\nexit 1");
        assert_eq!(register(&claude, &failed, "/bin/kartaro", "/usr/bin:/bin"), Err("kartaro exists".into()));
        let silent = script(&home, "silent", "exit 3");
        let error = register(&claude, &silent, "/bin/kartaro", "/usr/bin:/bin").unwrap_err();
        assert!(error.contains('3'), "{error}");
        assert!(register(&claude, &home.join("missing"), "/bin/kartaro", "").is_err());
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn output_with_limit_stops_a_slow_command() {
        let mut slow = Command::new("/bin/sleep");
        slow.arg("5");
        let started = Instant::now();
        assert!(output_with_limit(slow, Duration::from_millis(50)).is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
        let mut fast = Command::new("/bin/echo");
        fast.arg("hi");
        assert_eq!(output_with_limit(fast, Duration::from_secs(5)).unwrap().stdout, b"hi\n");
        // More than the buffer of a pipe.
        let mut large = Command::new("/bin/sh");
        large.args(["-c", "head -c 300000 /dev/zero"]);
        assert_eq!(output_with_limit(large, Duration::from_secs(5)).unwrap().stdout.len(), 300_000);
    }

    #[test]
    fn login_shell_path_keeps_the_process_path() {
        let path = login_shell_path();
        for part in std::env::var("PATH").unwrap_or_default().split(':').filter(|p| !p.is_empty()) {
            assert!(path.split(':').any(|p| p == part), "{part} is not in {path}");
        }
        assert_eq!(path.split(':').count(), path.split(':').collect::<std::collections::HashSet<_>>().len());
    }
}
