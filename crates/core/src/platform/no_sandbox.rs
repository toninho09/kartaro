//! The systems with no sandbox.

use std::ffi::OsString;
use std::io;

use crate::sandbox::Policy;

const NOT_AVAILABLE: &str = "the sandbox is not available on this system";

/// There is no sandbox, so there is no socket in one.
pub const SANDBOX_SOCKET: Option<&str> = None;

/// The MCP server makes the copies of the attachments in its own folder, at the same path (M-43).
pub const SANDBOX_FILES: Option<&str> = None;

/// Always an error: there is no sandbox.
pub fn sandbox_ready() -> Result<(), String> {
    Err(NOT_AVAILABLE.into())
}

/// Never runs `command` without the sandbox.
pub fn sandbox_exec(_policy: &Policy, _command: &[OsString]) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, NOT_AVAILABLE)
}
