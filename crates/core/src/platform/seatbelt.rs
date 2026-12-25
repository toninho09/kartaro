//! A `Policy` as a profile of the sandbox of macOS (SBPL). This file only makes text, so its tests also
//! run on Linux. `sandbox_macos.rs` runs the profile.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::sandbox::Policy;

/// The devices that a command and its terminal write to.
const DEVICES: &str = r##"(allow file-write* (literal "/dev/null") (literal "/dev/zero") (literal "/dev/tty") (literal "/dev/ptmx") (literal "/dev/dtracehelper") (subpath "/dev/fd") (regex #"^/dev/ttys[0-9]+$"))"##;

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
    for path in &policy.read_only {
        rules.push(format!("(deny file-write* (subpath {}))", text(path)?));
    }
    for path in &policy.hidden {
        rules.push(format!("(deny file-read* file-write* (subpath {}))", text(path)?));
    }
    // The rules name paths. A folder that moves takes its content to a path with no rule, so the writable
    // folders and the folders above a protected path cannot move.
    let mut fixed: BTreeSet<&Path> = policy.writable.iter().map(PathBuf::as_path).collect();
    for path in policy.read_only.iter().chain(&policy.hidden) {
        fixed.extend(path.ancestors().skip(1).filter(|folder| writable.iter().any(|w| folder.starts_with(w))));
    }
    for path in fixed {
        rules.push(format!("(deny file-write-unlink (literal {}))", text(path)?));
    }
    if let Some(socket) = &policy.socket {
        // The agent connects to its own MCP server, and not to the server of another agent (M-37).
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
            r#"(deny file-read* file-write* (subpath "/tmp/a/b/key"))"#,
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
    fn escapes_quotes_and_backslashes_and_refuses_other_bytes() {
        assert_eq!(text(Path::new(r#"/a "b"\c"#)).unwrap(), r#""/a \"b\"\\c""#);
        // No rule without a path: `(deny file-write*)` with no filter denies everything.
        let empty = profile(&Policy::default(), &[]).unwrap();
        assert_eq!(empty.lines().count(), 4);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let path = PathBuf::from(std::ffi::OsStr::from_bytes(b"/\xff"));
            let policy = Policy { hidden: vec![path], ..Policy::default() };
            assert!(profile(&policy, &[]).unwrap_err().contains("not UTF-8"));
        }
    }
}
