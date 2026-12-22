//! The shell, the script of an agent and the PATH.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use super::super::DEFAULT_SHELL;
use crate::connect::output_with_limit;
use crate::run::{RunRequest, command_line, pid_file};

/// The command that runs `text` with the shell.
pub fn shell_command(text: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", text]);
    command
}

/// Quotes a shell word when it has characters that are not plain.
pub(crate) fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@+".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The script with the name `stem` in the folder `runs`.
pub(crate) fn script_path(runs: &Path, stem: &str) -> PathBuf {
    runs.join(format!("{stem}.sh"))
}

/// The program that runs `script`, and its arguments.
pub fn script_program(script: &Path) -> (String, Vec<String>) {
    ("/bin/sh".to_string(), vec![script.to_string_lossy().to_string()])
}

/// The text of the script that runs the agent.
pub(crate) fn script_text(req: &RunRequest, log: Option<&Path>) -> String {
    let mut text = String::from("#!/bin/sh\n");
    text += &format!("export PATH={}\n", quote(login_shell_path()));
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
