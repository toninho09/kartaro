//! A `Policy` as a profile of the sandbox of macOS (SBPL). This file only makes text, so its tests also
//! run on Linux. `sandbox_macos.rs` runs the profile.
//! Doc: docs/architecture/sandbox.md

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::sandbox::{OUTSIDE_MARK, Policy};

/// The devices that a command and its terminal write to.
const DEVICES: &str = r##"(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty") (literal "/dev/ptmx") (literal "/dev/dtracehelper") (subpath "/dev/fd") (regex #"^/dev/ttys[0-9]+$"))"##;

/// The other ways to a process outside the sandbox: Apple Events, the start of an app with LaunchServices and
/// the SSH agent of launchd.
const SERVICES: [&str; 3] = [
    "(deny appleevent-send)",
    "(deny lsopen)",
    r##"(deny network-outbound (remote unix-socket (path-regex #"/com\.apple\.launchd\.[^/]+/Listeners$")))"##,
];

/// The profile of `policy`. The folders in `temp` are writable too. All paths must be real paths. In SBPL
/// the last rule that matches wins, so the order is important. The network stays open, and so does the
/// Keychain.
pub(super) fn profile(policy: &Policy, temp: &[PathBuf]) -> Result<String, String> {
    let mut rules = vec!["(version 1)".to_string(), "(allow default)".into(), "(deny file-write*)".into()];
    let writable: Vec<&PathBuf> = policy.writable.iter().chain(temp).collect();
    for path in &writable {
        rules.push(format!("(allow file-write* (subpath {}))", text(path)?));
    }
    rules.push(DEVICES.into());
    if let Some(data) = &policy.private {
        rules.push(format!("(deny file-read* file-write* (subpath {}))", text(data)?));
        // A connection to a socket is not an access to its file, so `gui.sock` needs its own rule.
        rules.push(format!("(deny network-outbound (remote unix-socket (subpath {})))", text(data)?));
        let inside = |p: &&PathBuf| p.starts_with(data);
        for path in policy.read_only.iter().filter(inside) {
            rules.push(format!("(allow file-read* (subpath {}))", text(path)?));
        }
        for path in policy.writable.iter().filter(inside) {
            rules.push(format!("(allow file-read* file-write* (subpath {}))", text(path)?));
            // For example the socket of a test database of the agent.
            rules.push(format!("(allow network-outbound (remote unix-socket (subpath {})))", text(path)?));
        }
        // git and the shell read the folders above an allowed path.
        let above: BTreeSet<&Path> = policy
            .writable
            .iter()
            .chain(&policy.read_only)
            .filter(inside)
            .flat_map(|p| p.ancestors().skip(1).filter(|folder| folder.starts_with(data)))
            .collect();
        // Node reads the metadata of its streams at the start, and stops when it cannot. The log is one.
        for path in above.into_iter().chain(policy.log.as_deref()) {
            rules.push(format!("(allow file-read-metadata (literal {}))", text(path)?));
        }
    }
    for path in &policy.read_only {
        rules.push(format!("(deny file-write* (subpath {}))", text(path)?));
    }
    for path in &policy.hidden {
        rules.push(format!("(deny file-read* file-write* (subpath {}))", text(path)?));
        // To run a file is not a read of it.
        rules.push(format!("(deny process-exec* (subpath {}))", text(path)?));
        rules.push(format!("(deny network-outbound (remote unix-socket (subpath {})))", text(path)?));
    }
    rules.extend(SERVICES.map(String::from));
    // The rules name paths. A folder that moves takes its content to a path with no rule, so the writable
    // folders and the folders above a protected path cannot move.
    let mut fixed: BTreeSet<&Path> = policy.writable.iter().map(PathBuf::as_path).collect();
    for path in policy.read_only.iter().chain(&policy.hidden).chain(&policy.private) {
        fixed.extend(path.ancestors().skip(1).filter(|folder| writable.iter().any(|w| folder.starts_with(w))));
    }
    for path in fixed {
        rules.push(format!("(deny file-write-unlink (literal {}))", text(path)?));
    }
    if let Some(socket) = &policy.socket {
        // The agent reads the copies of its attachments, not the ones of another agent, and changes none.
        rules.push(r##"(deny file-read* file-write* (regex #"^/private/tmp/kartaro-mcp-"))"##.into());
        if let Some(folder) = socket.parent() {
            rules.push(format!("(allow file-read* (subpath {}))", text(folder)?));
            // Tells `kartaro mcp` that it is in this sandbox (`sandbox_socket`).
            rules.push(format!("(deny file-read* (literal {}))", text(&folder.join(OUTSIDE_MARK))?));
        }
        // The agent connects to its own MCP server, and not to the server of another agent (M-41).
        rules.push(
            r##"(deny network-outbound (remote unix-socket (path-regex #"^/private/tmp/kartaro-mcp-")))"##.into(),
        );
        rules.push(format!("(allow network-outbound (remote unix-socket (path-literal {})))", text(socket)?));
    }
    Ok(rules.join("\n"))
}

/// A path as a string of SBPL.
fn text(path: &Path) -> Result<String, String> {
    let path = path.to_str().ok_or_else(|| format!("the path {} is not UTF-8", path.display()))?;
    Ok(format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_rules_protect_and_hide() {
        let policy = Policy {
            writable: vec!["/w".into()],
            read_only: vec!["/w/git/hooks".into()],
            hidden: vec!["/home/.ssh".into(), "/tmp/a/b/key".into()],
            dir: "/w".into(),
            ..Policy::default()
        };
        let profile = profile(&policy, &["/tmp".into()]).unwrap();
        let expected = [
            "(version 1)",
            "(allow default)",
            "(deny file-write*)",
            r#"(allow file-write* (subpath "/w"))"#,
            r#"(allow file-write* (subpath "/tmp"))"#,
            DEVICES,
            r#"(deny file-write* (subpath "/w/git/hooks"))"#,
            r#"(deny file-read* file-write* (subpath "/home/.ssh"))"#,
            r#"(deny process-exec* (subpath "/home/.ssh"))"#,
            r#"(deny network-outbound (remote unix-socket (subpath "/home/.ssh")))"#,
            r#"(deny file-read* file-write* (subpath "/tmp/a/b/key"))"#,
            r#"(deny process-exec* (subpath "/tmp/a/b/key"))"#,
            r#"(deny network-outbound (remote unix-socket (subpath "/tmp/a/b/key")))"#,
            SERVICES[0],
            SERVICES[1],
            SERVICES[2],
            r#"(deny file-write-unlink (literal "/tmp"))"#,
            r#"(deny file-write-unlink (literal "/tmp/a"))"#,
            r#"(deny file-write-unlink (literal "/tmp/a/b"))"#,
            r#"(deny file-write-unlink (literal "/w"))"#,
            r#"(deny file-write-unlink (literal "/w/git"))"#,
        ];
        assert_eq!(profile.lines().collect::<Vec<_>>(), expected);
        let with_socket = Policy { socket: Some("/private/tmp/kartaro-mcp-1/mcp.sock".into()), ..policy };
        let with_socket = super::profile(&with_socket, &["/tmp".into()]).unwrap();
        let last =
            r#"(allow network-outbound (remote unix-socket (path-literal "/private/tmp/kartaro-mcp-1/mcp.sock")))"#;
        assert_eq!(with_socket.lines().last(), Some(last));
    }

    #[test]
    fn the_data_folder_shows_only_the_folder_of_the_run() {
        let policy = Policy {
            writable: vec!["/d/worktrees/a".into(), "/repo".into()],
            read_only: vec!["/d/worktrees/a/.git".into()],
            private: Some("/d".into()),
            socket: Some("/private/tmp/kartaro-mcp-1/mcp.sock".into()),
            log: Some("/d/runs/run-1.log".into()),
            ..Policy::default()
        };
        let profile = profile(&policy, &[]).unwrap();
        let order = [
            r#"(deny file-read* file-write* (subpath "/d"))"#,
            r#"(deny network-outbound (remote unix-socket (subpath "/d")))"#,
            r#"(allow file-read* file-write* (subpath "/d/worktrees/a"))"#,
            r#"(allow network-outbound (remote unix-socket (subpath "/d/worktrees/a")))"#,
            r#"(allow file-read-metadata (literal "/d/worktrees"))"#,
            r#"(allow file-read-metadata (literal "/d/runs/run-1.log"))"#,
            r#"(deny file-write* (subpath "/d/worktrees/a/.git"))"#,
            r##"(deny file-read* file-write* (regex #"^/private/tmp/kartaro-mcp-"))"##,
            r#"(allow file-read* (subpath "/private/tmp/kartaro-mcp-1"))"#,
            r#"(deny file-read* (literal "/private/tmp/kartaro-mcp-1/outside"))"#,
        ];
        let at: Vec<usize> = order.iter().map(|rule| profile.find(rule).expect(rule)).collect();
        assert!(at.is_sorted(), "{profile}");
    }

    #[test]
    fn escapes_quotes_and_backslashes_and_refuses_other_bytes() {
        assert_eq!(text(Path::new(r#"/a "b"\c"#)).unwrap(), r#""/a \"b\"\\c""#);
        // No rule without a path: `(deny file-write*)` with no filter denies everything.
        let empty = profile(&Policy::default(), &[]).unwrap();
        assert_eq!(empty.lines().count(), 4 + SERVICES.len());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/\xff"));
            let policy = Policy { hidden: vec![path], ..Policy::default() };
            assert!(profile(&policy, &[]).unwrap_err().contains("not UTF-8"));
        }
    }
}
