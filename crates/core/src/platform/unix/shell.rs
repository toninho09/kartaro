//! The shell, the script of an agent and the PATH.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

pub(crate) use super::super::posix_script::quote;
use super::super::{DEFAULT_SHELL, posix_script};
use crate::config::WindowsShell;
use crate::connect::output_with_limit;
use crate::run::RunRequest;

/// The command that runs `text` with the shell.
pub fn shell_command(text: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", text]);
    command
}

/// The script with the name `stem` in the folder `runs`.
pub(crate) fn script_path(runs: &Path, stem: &str) -> PathBuf {
    runs.join(format!("{stem}.sh"))
}

/// The path to write the script of a new start.
pub(crate) fn new_script_path(runs: &Path, stem: &str) -> PathBuf {
    script_path(runs, stem)
}

/// The program that runs `script`, and its arguments.
pub fn script_program(script: &Path) -> (String, Vec<String>) {
    ("/bin/sh".to_string(), vec![script.to_string_lossy().to_string()])
}

/// The text of the script that runs the agent.
pub(crate) fn script_text(req: &RunRequest, log: Option<&Path>, policy: Option<&Path>) -> String {
    posix_script::text(req, log, Some(login_shell_path()), "$$", policy)
}

/// `Ok` when the shell of the agents and of the checks exists. A Unix system always has `sh`.
pub(crate) fn shell_ready() -> Result<(), String> {
    Ok(())
}

/// The choice of the shell is only for Windows.
pub fn use_shell(_: WindowsShell) {}

static LOGIN_PATH: OnceLock<String> = OnceLock::new();

/// The PATH of the login shell, merged with the PATH of the process.
/// A GUI app opened from the Dock does not get the PATH of the shell (A-17).
/// The value is read one time and kept.
pub fn login_shell_path() -> &'static str {
    LOGIN_PATH.get_or_init(|| {
        let current = std::env::var("PATH").unwrap_or_default();
        let shell = std::env::var("SHELL").unwrap_or_else(|_| DEFAULT_SHELL.to_string());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_shell_path_keeps_the_process_path() {
        let path = login_shell_path();
        for part in std::env::var("PATH").unwrap_or_default().split(':').filter(|p| !p.is_empty()) {
            assert!(path.split(':').any(|p| p == part), "{part} is not in {path}");
        }
        assert_eq!(path.split(':').count(), path.split(':').collect::<std::collections::HashSet<_>>().len());
    }
}
