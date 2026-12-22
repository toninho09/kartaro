//! Folders of the user and permissions of files.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The home folder of the user.
pub fn user_home() -> Option<PathBuf> {
    env_path("HOME")
}

/// The path in the environment variable `name`. An empty value is the same as no value. `HOME` is the
/// home folder of the user on each system.
pub fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// `true` when `path` is a file that the user can run.
pub fn is_executable(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Lets the user run the file.
pub fn make_executable(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}
