//! Agent CLI registration and status, shared by the CLI `connect` and the GUI Settings (A-17).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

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
    /// The arguments after the binary that register the server.
    pub args: Vec<String>,
    /// The command to copy and run in a terminal.
    pub command: String,
    /// The config file of the CLI, relative to the home folder.
    pub config: &'static str,
}

/// The three agent CLIs. `exe` is the path of the `kartaro` binary.
pub fn targets(exe: &str) -> Vec<ConnectTarget> {
    let specs: [(&'static str, &'static str, &'static str, &[&str]); 3] = [
        ("claude", "Claude Code", ".claude.json", &["mcp", "add", "--scope", "user", "kartaro", "--", exe, "mcp"]),
        ("codex", "Codex", ".codex/config.toml", &["mcp", "add", "kartaro", "--", exe, "mcp"]),
        ("gemini", "Gemini CLI", ".gemini/settings.json", &["mcp", "add", "--scope", "user", "kartaro", exe, "mcp"]),
    ];
    specs
        .into_iter()
        .map(|(bin, name, config, args)| {
            let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
            let command = format!("{bin} {}", args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" "));
            ConnectTarget { bin, name, args, command, config }
        })
        .collect()
}

/// Quotes a shell word when it has characters that are not plain.
fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@+".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The home folder of the user.
pub fn user_home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// The state of the server in the config file of `target`, under the home folder `home`.
pub fn status(target: &ConnectTarget, home: &Path) -> ConnectState {
    let path = home.join(target.config);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ConnectState::NotConnected,
        Err(_) => return ConnectState::Unknown,
    };
    if target.config.ends_with(".toml") { status_toml(&text) } else { status_json(&text) }
}

fn status_json(text: &str) -> ConnectState {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return ConnectState::Unknown;
    };
    let Some(root) = value.as_object() else {
        return ConnectState::Unknown;
    };
    match root.get("mcpServers") {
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
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
        // fish separates `$PATH` with a space. The join makes the PATH.
        let is_fish = Path::new(&shell).file_name().is_some_and(|s| s == "fish");
        let print_path = if is_fish { "(string join : $PATH)" } else { "\"$PATH\"" };
        let output = Command::new(&shell).args(["-lc", &format!("printf '__KARTARO_PATH__%s' {print_path}")]).output();
        let shell_path = match output {
            Ok(out) if out.status.success() => {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kartaro-connect-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn target(config: &'static str) -> ConnectTarget {
        targets("/usr/local/bin/kartaro").into_iter().find(|t| t.config == config).unwrap()
    }

    #[test]
    fn commands_for_the_three_clis() {
        let all = targets("/Applications/Kartaro App/kartaro");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].bin, "claude");
        assert_eq!(all[0].command, "claude mcp add --scope user kartaro -- '/Applications/Kartaro App/kartaro' mcp");
        assert_eq!(all[1].command, "codex mcp add kartaro -- '/Applications/Kartaro App/kartaro' mcp");
        assert_eq!(all[2].command, "gemini mcp add --scope user kartaro '/Applications/Kartaro App/kartaro' mcp");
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

        // Gemini: JSON `mcpServers` in settings.json.
        let gemini_dir = home.join(".gemini");
        std::fs::create_dir_all(&gemini_dir).unwrap();
        std::fs::write(gemini_dir.join("settings.json"), r#"{"mcpServers": {"kartaro": {}}}"#).unwrap();
        assert_eq!(status(&gemini, &home), ConnectState::Connected);
        std::fs::write(gemini_dir.join("settings.json"), "[mcp_servers]\nkartaro = {}\n").unwrap();
        assert_eq!(status(&gemini, &home), ConnectState::Unknown);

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
}
