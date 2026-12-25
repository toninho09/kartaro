//! The sandbox of Linux: a `Policy` as the arguments of `bwrap` (bubblewrap). The network stays open.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use crate::sandbox::Policy;

/// The start of each sandbox: all the disk is read only, and `/dev` and `/proc` are new. The new PID
/// namespace hides the other processes. There is no `--die-with-parent`: a stop ends the script at once, and
/// this option would then kill the agent before it can save its state.
const BASE: &[&str] = &["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--unshare-pid"];

/// The path of the MCP socket in the sandbox. `/dev` is new there, and only root can write the real one,
/// so no other user can put a socket at this path.
pub const SANDBOX_SOCKET: Option<&str> = Some("/dev/kartaro-mcp.sock");

/// An error with the reason when this computer cannot make a sandbox. It runs a real one, because `bwrap`
/// can exist while the system refuses the user namespaces.
pub fn sandbox_ready() -> Result<(), String> {
    ready("bwrap")
}

/// A stop sends these signals to the whole process group. `bwrap` ends on them and then kills all in the
/// sandbox, so the agent cannot save its state. Thus `bwrap` ignores them, and `env` sets them back for the
/// command. A kill of the group still ends the sandbox.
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
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", IGNORE, "sh"]).args(arguments(policy)).arg("--").args(RESTORE).args(command).exec()
}

/// The order is important: a later mount covers an earlier one.
fn arguments(policy: &Policy) -> Vec<OsString> {
    let mut args: Vec<OsString> = BASE.iter().map(OsString::from).collect();
    let mut add = |words: &[&std::ffi::OsStr]| args.extend(words.iter().map(|w| w.to_os_string()));
    add(&["--tmpfs".as_ref(), "/tmp".as_ref()]);
    if let (Some(socket), Some(inside)) = (&policy.socket, SANDBOX_SOCKET) {
        add(&["--bind".as_ref(), socket.as_ref(), inside.as_ref()]);
        add(&["--setenv".as_ref(), "KARTARO_MCP_SOCKET".as_ref(), inside.as_ref()]);
    }
    for path in &policy.writable {
        add(&["--bind".as_ref(), path.as_ref(), path.as_ref()]);
    }
    for path in &policy.read_only {
        add(&["--ro-bind".as_ref(), path.as_ref(), path.as_ref()]);
    }
    for path in &policy.hidden {
        if path.is_dir() {
            add(&["--tmpfs".as_ref(), path.as_ref(), "--remount-ro".as_ref(), path.as_ref()]);
        } else {
            add(&["--ro-bind".as_ref(), "/dev/null".as_ref(), path.as_ref()]);
        }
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
            talk: None,
            project: String::new(),
            writable: vec!["/w".into()],
            read_only: vec!["/w/r".into()],
            hidden: vec!["/".into(), "/w/file".into()],
            dir: "/w".into(),
        };
        let text = arguments(&policy).join(std::ffi::OsStr::new(" ")).to_string_lossy().into_owned();
        let end = "--tmpfs /tmp --bind /tmp/s/mcp.sock /dev/kartaro-mcp.sock --setenv KARTARO_MCP_SOCKET \
                   /dev/kartaro-mcp.sock --bind /w /w --ro-bind /w/r /w/r --tmpfs / --remount-ro / \
                   --ro-bind /dev/null /w/file --chdir /w";
        assert!(text.starts_with("--ro-bind / / ") && text.ends_with(end), "{text}");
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
