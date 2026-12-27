//! Folders of the user and program files.

use std::io;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Security::Cryptography::ProcessPrng;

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

/// The profile folder of the user is already private.
pub fn make_private(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Makes a new file, with the access of its folder. It fails when the file exists.
pub fn create_private(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::options().write(true).create_new(true).open(path)
}

/// The file has the access of the data folder.
pub fn restrict_to_user(_: &Path) -> io::Result<()> {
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

/// Opens the log of an agent, to write after its end. Git Bash cannot write to a file that is open only to
/// append ("Bad file descriptor").
pub fn open_log(path: &Path) -> io::Result<std::fs::File> {
    let mut file = std::fs::File::options().create(true).truncate(false).write(true).open(path)?;
    io::Seek::seek(&mut file, io::SeekFrom::End(0))?;
    Ok(file)
}

/// Fills `bytes` with random values.
pub fn random_bytes(bytes: &mut [u8]) -> io::Result<()> {
    // SAFETY: the pointer and the length are from the same slice.
    let ok = unsafe { ProcessPrng(bytes.as_mut_ptr(), bytes.len()) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}
