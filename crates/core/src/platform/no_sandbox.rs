//! The systems with no sandbox yet.

use std::ffi::OsString;
use std::io;

use crate::sandbox::Policy;

const NOT_AVAILABLE: &str = "the sandbox is not available on this system";

/// Always an error: there is no sandbox.
pub fn sandbox_ready() -> Result<(), String> {
    Err(NOT_AVAILABLE.into())
}

/// Never runs `command` without the sandbox.
pub fn sandbox_exec(_policy: &Policy, _command: &[OsString]) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, NOT_AVAILABLE)
}
