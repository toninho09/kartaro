//! The sandbox of macOS: `sandbox-exec` with the profile of `seatbelt.rs`. Apple marks `sandbox-exec` as
//! deprecated (A-37).

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{env_path, real_path, seatbelt};
use crate::sandbox::Policy;

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// macOS cannot give the socket another path in the sandbox: only the variable gives it.
pub const SANDBOX_SOCKET: Option<&str> = None;

/// The MCP server makes the copies of the attachments in its own folder, at the same path (M-43).
pub const SANDBOX_FILES: Option<&str> = None;

/// The Keychain of macOS stays open, so no socket is necessary.
pub(crate) fn session_bus(_var: impl Fn(&str) -> Option<PathBuf>, _home: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// The sockets of Docker and Podman. The profile denies Apple Events and LaunchServices for the other
/// services.
pub(crate) fn service_sockets(_var: impl Fn(&str) -> Option<PathBuf>, home: &Path) -> Vec<PathBuf> {
    let docker = ["/var/run/docker.sock", "/var/run/podman"].map(PathBuf::from);
    let own = [".docker/run", ".docker/desktop", ".local/share/containers/podman"].map(|p| home.join(p));
    docker.into_iter().chain(own).collect()
}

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
    match seatbelt::profile(policy, &temp) {
        Ok(profile) => {
            let mut sandbox = Command::new(SANDBOX_EXEC);
            sandbox.args(["-p", &profile, "--"]).args(command).current_dir(&policy.dir);
            for name in &policy.unset {
                sandbox.env_remove(name);
            }
            if let Some(socket) = &policy.socket {
                sandbox.env("KARTARO_MCP_SOCKET", socket);
            }
            Ok(sandbox)
        }
        Err(why) => Err(io::Error::new(io::ErrorKind::InvalidInput, why)),
    }
}
