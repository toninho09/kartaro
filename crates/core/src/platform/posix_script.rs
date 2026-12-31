//! The script of an agent for a POSIX shell: `sh` on macOS and Linux, Git Bash on Windows.

use std::path::Path;

use crate::run::{RunRequest, ToolProfile, command_line, pid_file};

/// Quotes a shell word when it has characters that are not plain.
pub(crate) fn quote(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./=:@+".contains(c)) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The text of the script that runs the agent. `path` is the PATH for the agent; `None` keeps the PATH of
/// the process. `pid` is the shell text that gives the process ID of the script. With the file `policy`,
/// the command of the agent, and only it, runs in the sandbox.
pub(crate) fn text(
    req: &RunRequest,
    log: Option<&Path>,
    path: Option<&str>,
    pid: &str,
    policy: Option<&Path>,
) -> String {
    let mut text = String::from("#!/bin/sh\n");
    if let Some(path) = path {
        text += &format!("export PATH={}\n", quote(path));
    }
    // The agent and `kartaro log` must open the same board as the GUI.
    if let Some(home) = std::env::var_os("KARTARO_HOME") {
        text += &format!("export KARTARO_HOME={}\n", quote(&home.to_string_lossy()));
    }
    // An agent never gets the identity of another one.
    text += &match req.member {
        Some(id) => format!("export KARTARO_MEMBER={id}\n"),
        None => "unset KARTARO_MEMBER\n".into(),
    };
    text += &match req.profile {
        ToolProfile::All => "unset KARTARO_TOOLS\n".into(),
        profile => format!("export KARTARO_TOOLS={}\n", profile.as_str()),
    };
    text += &format!("cd {} || exit 1\n", quote(&req.repo.to_string_lossy()));
    // Do not trap a signal here: a closed terminal must stop the script and the agent.
    let pid_file = req.session.map(|id| quote(&pid_file(req.runs, id).to_string_lossy()));
    if let Some(file) = &pid_file {
        text += &format!("echo {pid} > {file}\n");
    }
    let end = req.session.zip(pid_file).map_or_else(String::new, |(id, file)| {
        let exe = quote(&req.exe.to_string_lossy());
        format!("rm -f {file}\n{exe} session-end {id} > /dev/null 2>&1\n")
    });
    if let Some(id) = req.session.filter(|_| req.setup) {
        text += &format!("if ! {} session-setup {id}; then\n{end}exit 1\nfi\n", quote(&req.exe.to_string_lossy()));
    }
    let mut command = command_line(req.template, req.prompt);
    if let Some(policy) = policy {
        // A shell in the sandbox reads the command, so its variables, quotes and operators work as before.
        command = format!(
            "{} sandbox-exec {} -- /bin/sh -c {}",
            quote(&req.exe.to_string_lossy()),
            quote(&policy.to_string_lossy()),
            quote(&command)
        );
    }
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
    text + &end
}
