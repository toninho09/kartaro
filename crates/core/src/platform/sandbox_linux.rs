//! The sandbox of Linux: a `Policy` as the arguments of `bwrap` (bubblewrap). The network stays open.
//! Doc: docs/architecture/sandbox.md

use std::ffi::OsString;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::docker::docker_sockets;
use crate::sandbox::{HIDDEN_MARK, Policy};

/// The start of each sandbox: all the disk is read only, and `/dev` and `/proc` are new. The new PID
/// namespace hides the other processes. There is no `--die-with-parent`: a stop ends the script at once, and
/// this option would then kill the agent before it can save its state.
const BASE: &[&str] = &["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--unshare-pid"];

/// The path of the MCP socket in the sandbox. `/dev` is new there, and only root can write the real one,
/// so no other user can put a socket at this path.
const SANDBOX_SOCKET: &str = "/dev/kartaro-mcp.sock";

/// The MCP socket of the sandbox of this process, found with no variable.
pub fn sandbox_socket() -> Option<PathBuf> {
    Some(PathBuf::from(SANDBOX_SOCKET)).filter(|path| path.exists())
}

/// The path in the sandbox of the copies of the attachments, which the MCP server makes.
pub const SANDBOX_FILES: Option<&str> = Some("/dev/kartaro-files");

fn user_folders(var: &impl Fn(&str) -> Option<PathBuf>, home: &Path) -> Vec<PathBuf> {
    let user = std::fs::metadata(home).ok().map(|data| PathBuf::from(format!("/run/user/{}", data.uid())));
    user.into_iter().chain(var("XDG_RUNTIME_DIR")).collect()
}

/// The sockets of the session D-Bus.
pub(crate) fn session_bus(var: impl Fn(&str) -> Option<PathBuf>, home: &Path) -> Vec<PathBuf> {
    user_folders(&var, home).into_iter().map(|folder| folder.join("bus")).collect()
}

/// The sockets of the services that run a command for a process outside the sandbox: the folder of the user
/// (D-Bus, systemd, Wayland, Podman), the system D-Bus, Docker and Podman.
pub(crate) fn service_sockets(var: impl Fn(&str) -> Option<PathBuf>, home: &Path) -> Vec<PathBuf> {
    let system = ["/run/dbus", "/run/docker.sock", "/run/podman"].map(PathBuf::from);
    let docker = [".docker/run", ".docker/desktop"].map(|folder| home.join(folder));
    let used = docker_sockets(&var, home);
    user_folders(&var, home).into_iter().chain(system).chain(docker).chain(used).collect()
}

/// The CLIs that use their own sandbox in place of the one of the system (A-45).
pub(crate) const OWN_SANDBOX: &[&str] = &[];

/// What the user can do when `sandbox_ready` fails.
pub(crate) const SANDBOX_FIX: &str = "install bubblewrap; when the system blocks user namespaces, permit them \
    for bwrap (docs/guide.md, Sandbox)";

/// An error with the reason when this computer cannot make a sandbox. It runs a real one, because `bwrap`
/// can exist while the system refuses the user namespaces.
pub fn sandbox_ready() -> Result<(), String> {
    ready("bwrap")
}

/// A stop sends these signals to the whole process group. `bwrap` ends on them and then kills all in the
/// sandbox, so the agent cannot save its state. Thus `bwrap` ignores them, and `env` sets them back for the
/// command. A kill of the group still ends the sandbox (A-40).
const IGNORE: &str = "trap '' HUP INT TERM; exec bwrap \"$@\"";
const RESTORE: &[&str] = &["env", "--default-signal=HUP,INT,TERM"];

fn ready(bwrap: &str) -> Result<(), String> {
    let out = Command::new(bwrap).args(BASE).args(RESTORE).arg("true").stdin(Stdio::null()).output();
    match out {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => Err(format!("bwrap cannot make a sandbox: {}", String::from_utf8_lossy(&out.stderr).trim())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err("bwrap is not installed (package bubblewrap)".into()),
        Err(e) => Err(format!("cannot run bwrap: {e}")),
    }
}

/// Replaces this process with `command` in the sandbox of `policy`. The standard streams, the terminal, the
/// process group and the exit code stay. It returns only when the shell that starts `bwrap` cannot start.
pub fn sandbox_exec(policy: &Policy, command: &[OsString]) -> io::Error {
    sandbox_command(policy, command).map_or_else(|e| e, |mut sandbox| sandbox.exec())
}

/// The program that runs `command` in the sandbox of `policy`.
pub(crate) fn sandbox_command(policy: &Policy, command: &[OsString]) -> io::Result<Command> {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", IGNORE, "sh"]).args(arguments(policy)).arg("--").args(RESTORE).args(command);
    for name in &policy.unset {
        shell.env_remove(name);
    }
    Ok(shell)
}

/// The agent can rename a normal folder that has a read-only mount in it, and then make a new one with its
/// own files. A mount point cannot move. So each folder between a folder of `writable` and a protected path
/// is a writable mount too. `writable` and the result are on the same side of the data folder: a folder
/// outside it must not show what is in it. macOS refuses the move in its profile.
fn pinned(policy: &Policy, writable: &[PathBuf], inside: bool) -> Vec<PathBuf> {
    let data = policy.private.as_deref();
    let skipped = |folder: &Path| {
        data.is_some_and(|data| folder.starts_with(data) != inside || folder == data)
            || policy.read_only.iter().any(|r| folder.starts_with(r))
            || !writable.iter().any(|w| folder != w && folder.starts_with(w))
    };
    let folders = policy.read_only.iter().flat_map(|path| path.ancestors().skip(1));
    folders.filter(|folder| !skipped(folder)).map(Path::to_path_buf).collect()
}

/// The order is important: a later mount covers an earlier one.
/// `bwrap` runs without `--new-session`, so the terminal session and the process group of the agent stay (A-36).
fn arguments(policy: &Policy) -> Vec<OsString> {
    let mut args: Vec<OsString> = BASE.iter().map(OsString::from).collect();
    let mut add = |words: &[&std::ffi::OsStr]| args.extend(words.iter().map(|w| w.to_os_string()));
    add(&["--tmpfs".as_ref(), "/tmp".as_ref()]);
    if let Some(socket) = &policy.socket {
        add(&["--bind".as_ref(), socket.as_ref(), SANDBOX_SOCKET.as_ref()]);
        add(&["--setenv".as_ref(), "KARTARO_MCP_SOCKET".as_ref(), SANDBOX_SOCKET.as_ref()]);
    }
    if let (Some(socket), Some(files)) = (&policy.socket, SANDBOX_FILES) {
        let copies = socket.with_file_name("files");
        add(&["--ro-bind".as_ref(), copies.as_ref(), files.as_ref()]);
    }
    // First the mounts outside the data folder, then an empty data folder, then the mounts in it. Thus a
    // writable folder that contains the data folder does not show it.
    let private = |path: &PathBuf| policy.private.as_ref().is_some_and(|data| path.starts_with(data));
    for inside in [false, true] {
        if let (true, Some(data)) = (inside, &policy.private) {
            let mark = data.join(HIDDEN_MARK);
            add(&["--tmpfs".as_ref(), data.as_ref()]);
            add(&["--symlink".as_ref(), "hidden".as_ref(), mark.as_ref()]);
        }
        let mut writable: Vec<PathBuf> = policy.writable.iter().filter(|p| private(p) == inside).cloned().collect();
        writable.extend(pinned(policy, &writable, inside));
        // A folder comes before the folders in it, so its mount does not cover theirs.
        writable.sort();
        writable.dedup();
        for path in &writable {
            add(&["--bind".as_ref(), path.as_ref(), path.as_ref()]);
        }
        for path in policy.read_only.iter().filter(|p| private(p) == inside) {
            add(&["--ro-bind".as_ref(), path.as_ref(), path.as_ref()]);
        }
    }
    for path in &policy.hidden {
        if path.is_dir() {
            add(&["--tmpfs".as_ref(), path.as_ref()]);
            for shown in policy.shown.iter().filter(|p| p.starts_with(path)) {
                add(&["--bind".as_ref(), shown.as_ref(), shown.as_ref()]);
            }
            add(&["--remount-ro".as_ref(), path.as_ref()]);
        } else {
            add(&["--ro-bind".as_ref(), "/dev/null".as_ref(), path.as_ref()]);
        }
    }
    if let Some(data) = &policy.private {
        add(&["--remount-ro".as_ref(), data.as_ref()]);
    }
    add(&["--chdir".as_ref(), policy.dir.as_ref()]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_mount_covers_an_earlier_one() {
        let policy = Policy {
            socket: Some("/tmp/s/mcp.sock".into()),
            writable: vec!["/w".into()],
            read_only: vec!["/w/r".into()],
            hidden: vec!["/".into(), "/w/file".into()],
            dir: "/w".into(),
            ..Policy::default()
        };
        let text = arguments(&policy).join(std::ffi::OsStr::new(" ")).to_string_lossy().into_owned();
        let end = "--tmpfs /tmp --bind /tmp/s/mcp.sock /dev/kartaro-mcp.sock --setenv KARTARO_MCP_SOCKET \
                   /dev/kartaro-mcp.sock --ro-bind /tmp/s/files /dev/kartaro-files --bind /w /w --ro-bind /w/r /w/r \
                   --tmpfs / --remount-ro / \
                   --ro-bind /dev/null /w/file --chdir /w";
        assert!(text.starts_with("--ro-bind / / ") && text.ends_with(end), "{text}");
    }

    #[test]
    fn the_data_folder_is_empty_before_the_mounts_in_it() {
        let policy = Policy {
            writable: vec!["/d/worktrees/a".into(), "/home".into()],
            private: Some("/d".into()),
            dir: "/d/worktrees/a".into(),
            ..Policy::default()
        };
        let text = arguments(&policy).join(std::ffi::OsStr::new(" ")).to_string_lossy().into_owned();
        let end = "--bind /home /home --tmpfs /d --symlink hidden /d/.kartaro-sandbox --bind /d/worktrees/a \
                   /d/worktrees/a --remount-ro /d --chdir /d/worktrees/a";
        assert!(text.ends_with(end), "{text}");
    }

    #[test]
    fn ready_gives_the_reason_of_a_failure() {
        // `true` and `false` stand for a `bwrap` that works and one that the system refuses.
        assert_eq!(ready("true"), Ok(()));
        assert_eq!(ready("false"), Err("bwrap cannot make a sandbox: ".into()));
        assert_eq!(ready("/no/such/bwrap"), Err("bwrap is not installed (package bubblewrap)".into()));
        assert!(ready("/").unwrap_err().starts_with("cannot run bwrap: "));
        if let Err(why) = sandbox_ready() {
            assert!(why.contains("bwrap"), "{why}");
        }
    }
}
