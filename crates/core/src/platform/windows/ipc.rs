//! The local connection between the GUI and its clients: a Unix socket, which Windows 10 1803 and later have.

use std::io;
use std::path::Path;
pub use uds_windows::{UnixListener as Listener, UnixStream as Stream};

/// Listens on `path` and replaces an old socket file. The folder of the user protects the file.
pub fn bind(path: &Path) -> io::Result<Listener> {
    let _ = std::fs::remove_file(path);
    Listener::bind(path)
}
