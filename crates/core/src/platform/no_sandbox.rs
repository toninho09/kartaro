//! The systems with no sandbox.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sandbox::Policy;

const NOT_AVAILABLE: &str = "the sandbox is not available on this system";

/// There is no sandbox, so there is no socket in one.
pub fn sandbox_socket() -> Option<PathBuf> {
    None
}

/// The MCP server makes the copies of the attachments in its own folder, at the same path (M-43).
pub const SANDBOX_FILES: Option<&str> = None;

/// No sandbox, so no socket to show.
pub(crate) fn session_bus(_var: impl Fn(&str) -> Option<PathBuf>, _home: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// No sandbox, so no socket to hide.
pub(crate) fn service_sockets(_var: impl Fn(&str) -> Option<PathBuf>, _home: &Path) -> Vec<PathBuf> {
    Vec::new()
}

/// The CLIs that use their own sandbox in place of the one of the system (A-45).
pub(crate) const OWN_SANDBOX: &[&str] = &[];

/// What the user can do when `sandbox_ready` fails.
pub(crate) const SANDBOX_FIX: &str = "turn the sandbox of the projects off";

/// Always an error: there is no sandbox.
pub fn sandbox_ready() -> Result<(), String> {
    Err(NOT_AVAILABLE.into())
}

/// Never runs `command` without the sandbox.
pub fn sandbox_exec(_policy: &Policy, _command: &[OsString]) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, NOT_AVAILABLE)
}

/// Always an error, like `sandbox_exec`.
pub(crate) fn sandbox_command(policy: &Policy, command: &[OsString]) -> io::Result<Command> {
    Err(sandbox_exec(policy, command))
}
