//! Finds the repository identity of a directory.
//!
//! A project links to one or more identities. An identity is a normalized git
//! remote (`github.com/acme/api`) or, without a remote, `path:/abs/dir`.

use std::path::Path;
use std::process::Command;

/// Returns the identities of the repository at `dir`, best match first.
/// The list is empty only when `dir` does not exist.
pub fn identities(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(remotes) = git(dir, &["remote"]) {
        let mut names: Vec<&str> = remotes.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        // `origin` first, then the other remotes.
        names.sort_by_key(|n| *n != "origin");
        for name in names {
            if let Some(url) = git(dir, &["remote", "get-url", name]) {
                let id = normalize_remote(url.trim());
                if !id.is_empty() && !out.contains(&id) {
                    out.push(id);
                }
            }
        }
    }
    let root = git(dir, &["rev-parse", "--show-toplevel"])
        .map(|s| s.trim().to_string())
        .or_else(|| dir.canonicalize().ok().map(|p| p.display().to_string()));
    if let Some(root) = root {
        out.push(format!("path:{root}"));
    }
    out
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Normalizes a git remote URL or a path argument to one identity.
///
/// `git@github.com:Acme/api.git`, `https://user@github.com/Acme/api` and
/// `ssh://git@github.com/Acme/api.git` all become `github.com/acme/api`.
pub fn normalize_remote(url: &str) -> String {
    let mut s = url.trim().trim_end_matches('/').to_string();
    if s.starts_with("path:") {
        return s;
    }
    if let Some(i) = s.find("://") {
        s = s[i + 3..].to_string();
    } else if let Some((host, path)) = s.split_once(':') {
        // scp-like syntax: user@host:path
        if !host.contains('/') {
            s = format!("{host}/{path}");
        }
    }
    if let Some(i) = s.find('@')
        && i < s.find('/').unwrap_or(usize::MAX)
    {
        s = s[i + 1..].to_string();
    }
    let s = s.strip_suffix(".git").unwrap_or(&s);
    // Remove a port from the host.
    let (host, path) = s.split_once('/').unwrap_or((s, ""));
    let host = host.split(':').next().unwrap_or(host);
    format!("{host}/{path}").trim_end_matches('/').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_common_forms() {
        for url in [
            "git@github.com:Acme/api.git",
            "https://github.com/Acme/api",
            "https://user@github.com/Acme/api.git/",
            "ssh://git@github.com:22/Acme/api.git",
        ] {
            assert_eq!(normalize_remote(url), "github.com/acme/api", "{url}");
        }
        assert_eq!(normalize_remote("path:/tmp/x"), "path:/tmp/x");
    }
}
