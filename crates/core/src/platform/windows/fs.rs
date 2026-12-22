//! Folders of the user and program files.

use std::io;
use std::path::{Path, PathBuf};

/// The home folder of the user.
pub fn user_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// The path in the environment variable `name`. An empty value is the same as no value. `HOME` is the
/// home folder of the user on each system.
pub fn env_path(name: &str) -> Option<PathBuf> {
    if name == "HOME" {
        return user_home();
    }
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// The program `bin` in the folder `dir`. Windows runs only a file with a known extension, so npm can put
/// a shell script without an extension next to the `.cmd` file.
pub fn program_in(dir: &Path, bin: &str) -> Option<PathBuf> {
    const EXTENSIONS: [&str; 4] = ["exe", "com", "cmd", "bat"];
    let path = dir.join(bin);
    let known = path.extension().is_some_and(|e| EXTENSIONS.iter().any(|known| e.eq_ignore_ascii_case(known)));
    if known && path.is_file() {
        return Some(path);
    }
    EXTENSIONS.iter().map(|e| dir.join(format!("{bin}.{e}"))).find(|p| p.is_file())
}

/// The extension tells which file is a program, so there is nothing to change.
pub fn make_executable(_: &Path) -> io::Result<()> {
    Ok(())
}

/// The full path without links. Many programs do not read the prefix `\\?\` of `canonicalize`.
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    dunce::canonicalize(path)
}

/// A folder that always exists.
pub fn root_dir() -> PathBuf {
    let mut root = std::env::var_os("SystemDrive").unwrap_or_else(|| "C:".into());
    root.push("\\");
    root.into()
}
