//! The sandbox of macOS: `sandbox-exec` with the profile of `seatbelt.rs`. Apple marks `sandbox-exec` as
//! deprecated (A-37).
//! Doc: docs/architecture/sandbox.md

use std::ffi::OsString;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::docker::docker_sockets;
use super::{codex_sandbox, env_path, quote, real_path, seatbelt};
use crate::sandbox::{OUTSIDE_MARK, Policy};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// "Operation not permitted".
const EPERM: i32 = 1;

/// The MCP socket of the sandbox of this process, found with no variable (A-47). macOS cannot give the socket
/// a fixed path. The profile hides the folders of the other sandboxes, and in the folder of this one only the
/// mark. Outside, the mark is visible, so this process does not use the socket of an agent.
pub fn sandbox_socket() -> Option<PathBuf> {
    let folders = std::fs::read_dir("/private/tmp").ok()?.flatten();
    folders
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("kartaro-mcp-"))
        .map(|entry| entry.path())
        .find(|folder| {
            // The profile gives EPERM. The permissions of a file give EACCES, so no other process can make this.
            let hidden = folder.join(OUTSIDE_MARK).symlink_metadata().is_err_and(|e| e.raw_os_error() == Some(EPERM));
            hidden && std::fs::read_dir(folder).is_ok()
        })
        .map(|folder| folder.join("mcp.sock"))
}

/// The MCP server makes the copies of the attachments in its own folder, at the same path (M-43).
pub const SANDBOX_FILES: Option<&str> = None;

/// The Keychain of macOS stays open, so no socket is necessary.
pub(crate) fn session_bus(_var: impl Fn(&str) -> Option<PathBuf>, _home: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// The sockets of Docker and Podman. The profile denies Apple Events and LaunchServices for the other
/// services.
pub(crate) fn service_sockets(var: impl Fn(&str) -> Option<PathBuf>, home: &Path) -> Vec<PathBuf> {
    let docker = ["/var/run/docker.sock", "/var/run/podman"].map(PathBuf::from);
    let own = [".docker/run", ".docker/desktop", ".local/share/containers/podman"].map(|p| home.join(p));
    docker.into_iter().chain(own).chain(docker_sockets(&var, home)).collect()
}

/// The CLIs that use their own sandbox in place of the one of the system. macOS refuses a sandbox in another
/// one, so Codex cannot start its own in ours (A-45).
pub(crate) const OWN_SANDBOX: &[&str] = &["codex"];

/// What the user can do when `sandbox_ready` fails.
pub(crate) const SANDBOX_FIX: &str = "turn the sandbox of the projects off";

/// An error with the reason when this computer cannot make a sandbox. It runs a real one.
pub fn sandbox_ready() -> Result<(), String> {
    let out = Command::new(SANDBOX_EXEC)
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {SANDBOX_EXEC}: {e}"))?;
    match out.status.success() {
        true => Ok(()),
        false => Err(format!("sandbox-exec cannot make a sandbox: {}", String::from_utf8_lossy(&out.stderr).trim())),
    }
}

/// Replaces this process with `command` in the sandbox of `policy`. The standard streams, the terminal, the
/// process group and the exit code stay. It returns only when the sandbox cannot start.
pub fn sandbox_exec(policy: &Policy, command: &[OsString]) -> io::Error {
    sandbox_command(policy, command).map_or_else(|e| e, |mut sandbox| sandbox.exec())
}

/// The program that runs `command` in the sandbox of `policy`.
pub(crate) fn sandbox_command(policy: &Policy, command: &[OsString]) -> io::Result<Command> {
    // `/tmp` and `TMPDIR` go through links to `/private`.
    let temp: Vec<PathBuf> =
        [Some("/tmp".into()), env_path("TMPDIR")].into_iter().flatten().filter_map(|p| real_path(&p).ok()).collect();
    // The rules name real paths.
    let socket = policy.socket.as_ref().and_then(|path| real_path(path).ok());
    let policy = &Policy { socket, ..policy.clone() };
    if policy.own {
        return codex_command(policy, command);
    }
    match seatbelt::profile(policy, &temp) {
        Ok(profile) => {
            let mut sandbox = Command::new(SANDBOX_EXEC);
            sandbox.args(["-p", &profile, "--"]).args(command);
            Ok(with_environment(sandbox, policy))
        }
        Err(why) => Err(io::Error::new(io::ErrorKind::InvalidInput, why)),
    }
}

/// Codex with its own sandbox (A-45). `command` is a shell that puts its arguments in the command of Codex
/// (`run::own_sandbox_template`). The ACP adapter does not use the arguments.
fn codex_command(policy: &Policy, command: &[OsString]) -> io::Result<Command> {
    let invalid = |why: String| io::Error::new(io::ErrorKind::InvalidInput, why);
    let (program, args) = command.split_first().ok_or_else(|| invalid("no command".into()))?;
    let settings = codex_sandbox::settings(policy, &std::env::current_exe()?).map_err(invalid)?;
    let servers = codex_sandbox::adapter_servers(&settings);
    let settings = codex_sandbox::arguments(&settings).map_err(invalid)?;
    let mut codex = Command::new(program);
    codex.args(args).arg("sh").args(&settings);
    // The adapter starts this script in place of Codex. It is next to the log, where no agent can write.
    if let Some(log) = &policy.log {
        let real = std::env::var("CODEX_PATH").unwrap_or_else(|_| "codex".into());
        let words: Vec<String> = settings.iter().map(|word| quote(word)).collect();
        let script = log.with_extension("codex");
        std::fs::write(&script, format!("#!/bin/sh\nexec {} \"$@\" {}\n", quote(&real), words.join(" ")))?;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))?;
        codex.env("CODEX_PATH", script).env("CODEX_CONFIG", servers);
    }
    // These select another sandbox in the ACP adapter.
    codex.env_remove("INITIAL_AGENT_MODE").env_remove("CODEX_ACP_EXTERNAL_SANDBOX");
    Ok(with_environment(codex, policy))
}

fn with_environment(mut command: Command, policy: &Policy) -> Command {
    command.current_dir(&policy.dir);
    for name in &policy.unset {
        command.env_remove(name);
    }
    if let Some(socket) = &policy.socket {
        command.env("KARTARO_MCP_SOCKET", socket);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_gets_its_settings_in_the_arguments_and_in_the_script_of_the_adapter() {
        let dir = std::env::temp_dir().join(format!("kartaro-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let log = Some(dir.join("run-1.log"));
        let policy = Policy { dir: dir.clone(), log, own: true, unset: vec!["GH_TOKEN".into()], ..Policy::default() };
        let shell = |script: &str| ["/bin/sh", "-c", script].map(OsString::from);
        let run = |script: &str| {
            let out = sandbox_command(&policy, &shell(script)).unwrap().output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        let direct = run(r#"printf '%s\n' "$@""#);
        assert!(direct.contains("default_permissions=\"kartaro\""), "{direct}");
        let script = run(r#"cat "$CODEX_PATH"; echo; echo "$CODEX_CONFIG""#);
        assert!(script.contains(r#"exec codex "$@" -c "#) && script.contains("kartaro-chat"), "{script}");
        assert!(sandbox_command(&policy, &[]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
