//! The local connection between the GUI and its clients: a Unix socket.

use std::io;
use std::os::unix::fs::PermissionsExt;
pub use std::os::unix::net::{UnixListener as Listener, UnixStream as Stream};
use std::path::Path;

/// Listens on `path` and replaces an old socket file. Only the user can connect.
pub fn bind(path: &Path) -> io::Result<Listener> {
    let _ = std::fs::remove_file(path);
    let listener = Listener::bind(path)?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(listener)
}
