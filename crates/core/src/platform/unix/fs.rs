//! Folders of the user and permissions of files.

use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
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

/// The program `bin` in the folder `dir`, when the user can run it.
pub fn program_in(dir: &Path, bin: &str) -> Option<PathBuf> {
    let path = dir.join(bin);
    path.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then_some(path)
}

/// The full path without links.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// A folder that always exists.
pub fn root_dir() -> PathBuf {
    PathBuf::from("/")
}

/// Lets the user run the file.
pub fn make_executable(path: &Path) -> io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// Only the user can open the folder.
pub fn make_private(dir: &Path) -> io::Result<()> {
    if dir.metadata()?.permissions().mode() & 0o077 == 0 {
        return Ok(());
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Makes a new file that only the user can read and write. It fails when the file exists.
pub fn create_private(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::options().write(true).create_new(true).mode(0o600).open(path)
}

/// Removes the permissions of the file that are wider than the ones of `create_private`.
pub fn restrict_to_user(path: &Path) -> io::Result<()> {
    let mode = path.metadata()?.permissions().mode() & 0o777;
    if mode & !0o600 == 0 {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o600))
}

/// Opens the log of an agent, to write after its end.
pub fn open_log(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::options().create(true).append(true).open(path)
}

/// Fills `bytes` with random values.
pub fn random_bytes(bytes: &mut [u8]) -> io::Result<()> {
    io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, bytes)
}

/// The path of a small POSIX program for the tests, for example `true` or `sh`.
#[doc(hidden)]
pub fn posix_program(name: &str) -> PathBuf {
    let usr = Path::new("/usr/bin").join(name);
    if usr.exists() { usr } else { Path::new("/bin").join(name) }
}
