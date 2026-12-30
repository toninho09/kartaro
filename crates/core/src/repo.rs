//! Finds the repository identity of a directory.
//!
//! A project links to one or more identities. An identity is a normalized git
//! remote (`github.com/acme/api`) or, without a remote, `path:/abs/dir`.
//! Doc: docs/data-model/general.md

use std::collections::HashMap;
use std::path::{MAIN_SEPARATOR, Path};
use std::process::Command;

use crate::Error;
use crate::diff;
use crate::model::{
    CodeCommit, CodeFile, CodeImage, CodeSnapshot, CodeSpec, MAX_CODE_IMAGE_BYTES, MAX_CODE_ROUND_IMAGE_BYTES,
};
use crate::platform;
use crate::service::guess_mime;

/// The limit of the patch of one code round: 2 MB (M-21).
pub const MAX_PATCH_BYTES: usize = 2 * 1024 * 1024;
/// A file with more changed lines than this shows only its counts.
pub const MAX_FILE_LINES: u32 = 5_000;
/// The tree with no files, the parent of a root commit.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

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
        .or_else(|| platform::real_path(dir).ok().map(|p| p.display().to_string()));
    if let Some(root) = root {
        out.push(path_identity(&root));
    }
    // A linked worktree also has the identity of its main repository.
    if let Some(main) = main_root(dir) {
        let id = path_identity(&main.display().to_string());
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The identity of the folder `path`. It has `/` on each system, as git prints it.
fn path_identity(path: &str) -> String {
    format!("path:{}", path.replace(MAIN_SEPARATOR, "/"))
}

/// The folder of the main repository of `dir`. `None` for a bare repository or no repository.
fn main_root(dir: &Path) -> Option<std::path::PathBuf> {
    let common = git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    let common = Path::new(common.trim());
    (common.file_name()? == ".git").then(|| common.parent().map(Path::to_path_buf))?
}

/// The program and the environment of git in the tests of this thread. So a test does not use the git
/// config of the machine.
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct TestGit {
    pub program: &'static str,
    pub env: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

#[cfg(test)]
thread_local!(pub(crate) static TEST_GIT: std::cell::RefCell<Option<TestGit>> = const { std::cell::RefCell::new(None) });

/// A git command that runs in `dir`.
fn command(dir: &Path) -> Command {
    #[cfg(test)]
    if let Some(test) = TEST_GIT.with_borrow(Clone::clone) {
        let mut command = Command::new(test.program);
        command.arg("-C").arg(dir);
        for (name, value) in test.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        return command;
    }
    let mut command = Command::new("git");
    command.arg("-C").arg(dir);
    command
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = command(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs git in `dir` and returns its output, or an error with the git message.
pub(crate) fn run(dir: &Path, args: &[&str]) -> Result<String, Error> {
    let out = run_bytes(dir, args)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Runs git in `dir` and returns the bytes of the standard output.
fn run_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let out = command(dir)
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .output()
        .map_err(|e| Error::Invalid(format!("cannot run git: {e}")))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = msg.lines().next().unwrap_or("git failed").trim();
        return Err(Error::Invalid(format!("git {}: {msg}", args.first().unwrap_or(&""))));
    }
    Ok(out.stdout)
}

/// The options of each `git diff`: renames, no color, no external tool, the `a/` and `b/` prefixes.
const DIFF: &[&str] = &[
    "diff",
    "-M",
    "--no-color",
    "--no-ext-diff",
    "--no-relative",
    "--submodule=short",
    "--src-prefix=a/",
    "--dst-prefix=b/",
];

/// Reads the code of `spec` from the repository at `dir` (M-21).
///
/// A list of commits gives only those commits, also on a branch with other work. A branch gives
/// the commits after the merge base with `base`. A binary file, a file with more than
/// [`MAX_FILE_LINES`] changed lines, a lock file and the files after [`MAX_PATCH_BYTES`] keep only
/// their counts. An image file also gives a copy of its new version in `images` (M-22).
pub fn snapshot(dir: &Path, spec: &CodeSpec) -> Result<CodeSnapshot, Error> {
    run(dir, &["rev-parse", "--git-dir"])
        .map_err(|_| Error::Invalid(format!("{} is not a git repository", dir.display())))?;
    let (branch, base, commits, range) = match spec {
        CodeSpec::Commits(list) => {
            if list.iter().all(|c| c.trim().is_empty()) {
                return Err(Error::Invalid("code needs at least one commit".into()));
            }
            let mut shas = Vec::new();
            for c in list.iter().map(|c| c.trim()).filter(|c| !c.is_empty()) {
                let sha = commit_sha(dir, c)?;
                if !shas.contains(&sha) {
                    shas.push(sha);
                }
            }
            let commits = order_commits(dir, commit_info(dir, &shas)?);
            let chain = commits.windows(2).all(|w| w[1].1.first() == Some(&w[0].0.sha));
            let range = chain.then(|| (parent(&commits[0].1), commits[commits.len() - 1].0.sha.clone()));
            (None, None, commits, range)
        }
        CodeSpec::Branch { branch, base } => {
            let (branch, base) = (branch.trim(), base.trim());
            if branch.is_empty() || base.is_empty() {
                return Err(Error::Invalid("code with a branch needs the branch and its base".into()));
            }
            let tip = commit_sha(dir, branch)?;
            let base_sha = commit_sha(dir, base)?;
            let merge_base = run(dir, &["merge-base", &base_sha, &tip])?.trim().to_string();
            let list = run(dir, &["rev-list", "--reverse", &format!("{base_sha}..{tip}")])?;
            let shas: Vec<String> = list.lines().map(String::from).collect();
            if shas.is_empty() {
                return Err(Error::Invalid(format!("{branch} has no commits after {base}")));
            }
            let mut commits = commit_info(dir, &shas)?;
            // Keep the order of rev-list.
            commits.sort_by_key(|(c, _)| shas.iter().position(|s| *s == c.sha));
            (Some(branch.to_string()), Some(base.to_string()), commits, Some((merge_base, tip)))
        }
    };

    // The file list and the counts: of the whole range, or the sum of the commits.
    let ranges: Vec<(String, String)> = match &range {
        Some(r) => vec![r.clone()],
        None => commits.iter().map(|(c, parents)| (parent(parents), c.sha.clone())).collect(),
    };
    let mut files: Vec<CodeFile> = Vec::new();
    for (from, to) in &ranges {
        for f in numstat(dir, from, to)? {
            match files.iter_mut().find(|x| x.path == f.path) {
                Some(x) => {
                    x.added += f.added;
                    x.removed += f.removed;
                    x.shown &= f.shown;
                }
                None => files.push(f),
            }
        }
    }
    hide_large(&mut files);
    // The patches leave out the files that do not show.
    let hidden = hidden_paths(&files);
    let patch_of = |from: &str, to: &str| patch(dir, from, to, &hidden);
    let combined = match &range {
        Some((from, to)) => Some(patch_of(from, to)?),
        None => None,
    };
    let mut commit_patches = Vec::with_capacity(commits.len());
    for (c, parents) in &commits {
        commit_patches.push(patch_of(&parent(parents), &c.sha)?);
    }

    // The size limit: the files in order, until the patch is too large.
    let sources: Vec<&str> = match &combined {
        Some(p) => vec![p.as_str()],
        None => commit_patches.iter().map(String::as_str).collect(),
    };
    limit_size(&mut files, &sources);

    // The images: a copy of the new version of each image file, in the limits (M-22). The first
    // revision that has the file wins: the end of the range or the last commit. A deleted image
    // gives the version before the range.
    let mut revs: Vec<String> = match &range {
        Some((_, to)) => vec![to.clone()],
        None => commits.iter().rev().map(|(c, _)| c.sha.clone()).collect(),
    };
    match &range {
        Some((from, _)) => revs.push(from.clone()),
        None => revs.push(parent(&commits[0].1)),
    }
    let mut images = Vec::new();
    let mut total = 0usize;
    for f in files.iter().filter(|f| !f.shown && guess_mime(&f.path).starts_with("image/")) {
        let Some((rev, size)) = file_at(dir, &revs, &f.path)? else { continue };
        let size = size as usize;
        if size > MAX_CODE_IMAGE_BYTES || total + size > MAX_CODE_ROUND_IMAGE_BYTES {
            continue;
        }
        let bytes = run_bytes(dir, &["show", &format!("{rev}:{}", f.path)])?;
        total += size;
        images.push(CodeImage { path: f.path.clone(), bytes });
    }

    let keep = |patch: &str| shown_only(&files, patch);
    let patch = combined.as_deref().map(keep);
    let commits = commits.into_iter().zip(commit_patches).map(|((c, _), p)| (c, keep(&p))).collect();
    Ok(CodeSnapshot { branch, base, commits, files, patch, images, range, since: None })
}

/// Hides the files with too many changed lines and the lock files.
fn hide_large(files: &mut [CodeFile]) {
    for f in files {
        if f.added + f.removed > MAX_FILE_LINES || is_lock_file(&f.path) {
            f.shown = false;
        }
    }
}

/// The arguments that leave the hidden files out of a diff.
fn hidden_paths(files: &[CodeFile]) -> Vec<String> {
    files.iter().filter(|f| !f.shown).map(|f| format!(":(top,exclude,literal){}", f.path)).collect()
}

fn patch(dir: &Path, from: &str, to: &str, hidden: &[String]) -> Result<String, Error> {
    let mut args: Vec<&str> = DIFF.to_vec();
    args.extend([from, to]);
    if !hidden.is_empty() {
        args.push("--");
        args.extend(hidden.iter().map(String::as_str));
    }
    run(dir, &args)
}

/// Hides the files after `MAX_PATCH_BYTES` of the patches.
fn limit_size(files: &mut [CodeFile], patches: &[&str]) {
    let mut sizes: HashMap<String, usize> = HashMap::new();
    for p in patches {
        for (path, text) in diff::chunks(p) {
            *sizes.entry(path).or_default() += text.len();
        }
    }
    let mut total = 0;
    for f in files.iter_mut().filter(|f| f.shown) {
        total += sizes.get(&f.path).copied().unwrap_or(0);
        if total > MAX_PATCH_BYTES {
            f.shown = false;
        }
    }
}

/// The parts of `patch` of the files that show.
fn shown_only(files: &[CodeFile], patch: &str) -> String {
    let shown = |path: &str| files.iter().any(|f| f.path == path && f.shown);
    diff::chunks(patch).into_iter().filter(|(path, _)| shown(path)).map(|(_, text)| text).collect()
}

/// The changes of the round `snap` since the round with the range `last` (P-58, P-c153).
///
/// After a rebase, git makes the last round again on the new base, so the changes of other cards
/// do not show. A conflict gives a tree with conflict markers: the changes show how the author
/// solved it. `None` when a commit is not there anymore, when the commits are not one chain, when
/// git fails, or when git is older than 2.40.
pub fn since(dir: &Path, last: &(String, String), snap: &CodeSnapshot) -> Option<String> {
    let ((from, to), (new_from, new_to)) = (last, snap.range.as_ref()?);
    let start =
        if from == new_from { to.clone() } else { replayed_tree(dir, &format!("--merge-base={from}"), new_from, to)? };
    let mut files = numstat(dir, &start, new_to).ok()?;
    hide_large(&mut files);
    let text = patch(dir, &start, new_to, &hidden_paths(&files)).ok()?;
    limit_size(&mut files, &[&text]);
    Some(shown_only(&files, &text))
}

/// The tree of the last round `to` on the new base `new_from`: `git merge-tree --write-tree` makes
/// the merge with no change to the folder. Git exits with 1 on a conflict: the first line is still
/// the tree, with the conflict markers in the files. `None` on each other exit code.
fn replayed_tree(dir: &Path, base: &str, new_from: &str, to: &str) -> Option<String> {
    let out = command(dir).args(["merge-tree", "--write-tree", base, new_from, to]).output().ok()?;
    if !matches!(out.status.code(), Some(0 | 1)) {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).lines().next().map(str::to_string)
}

/// The first revision of `revs` that has the file `path`, with the size of the file in bytes.
/// `None` when no revision has the file.
fn file_at(dir: &Path, revs: &[String], path: &str) -> Result<Option<(String, u64)>, Error> {
    for rev in revs {
        if let Ok(size) = run(dir, &["cat-file", "-s", &format!("{rev}:{path}")]) {
            return Ok(Some((rev.clone(), size.trim().parse().unwrap_or(u64::MAX))));
        }
    }
    Ok(None)
}

/// The full SHA of the commit `rev`.
fn commit_sha(dir: &Path, rev: &str) -> Result<String, Error> {
    if rev.starts_with('-') {
        return Err(Error::Invalid(format!("unknown commit {rev}")));
    }
    run(dir, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
        .map(|s| s.trim().to_string())
        .map_err(|_| Error::Invalid(format!("unknown commit {rev}")))
}

/// The first parent in `parents`, or the empty tree for a root commit.
fn parent(parents: &[String]) -> String {
    parents.first().cloned().unwrap_or_else(|| EMPTY_TREE.to_string())
}

/// The data of each commit in `shas`, with its parents.
fn commit_info(dir: &Path, shas: &[String]) -> Result<Vec<(CodeCommit, Vec<String>)>, Error> {
    let mut args =
        vec!["log", "--no-show-signature", "--no-walk=unsorted", "--format=%H%x1f%P%x1f%an%x1f%ct%x1f%s%x1e"];
    args.extend(shas.iter().map(String::as_str));
    let out = run(dir, &args)?;
    let mut list = Vec::new();
    for rec in out.split('\x1e').map(str::trim).filter(|r| !r.is_empty()) {
        let f: Vec<&str> = rec.split('\x1f').collect();
        if f.len() < 5 {
            continue;
        }
        let parents = f[1].split(' ').filter(|p| !p.is_empty()).map(String::from).collect();
        let commit = CodeCommit {
            sha: f[0].to_string(),
            subject: f[4].to_string(),
            author: f[2].to_string(),
            committed_at: f[3].parse().unwrap_or(0),
        };
        list.push((commit, parents));
    }
    Ok(list)
}

/// Orders commits oldest first: a commit comes after the listed commits that are its ancestors.
/// Commits that make one chain follow the chain.
fn order_commits(dir: &Path, mut commits: Vec<(CodeCommit, Vec<String>)>) -> Vec<(CodeCommit, Vec<String>)> {
    commits.sort_by_key(|(c, _)| c.committed_at);
    // The time has only seconds. For a short list, git tells which commit comes first.
    if commits.len() <= 30 {
        let ancestors = |i: usize| {
            commits
                .iter()
                .filter(|(o, _)| {
                    o.sha != commits[i].0.sha
                        && git(dir, &["merge-base", "--is-ancestor", &o.sha, &commits[i].0.sha]).is_some()
                })
                .count()
        };
        let counts: Vec<usize> = (0..commits.len()).map(ancestors).collect();
        let mut order: Vec<usize> = (0..commits.len()).collect();
        order.sort_by_key(|&i| counts[i]);
        let mut slots: Vec<Option<(CodeCommit, Vec<String>)>> = commits.into_iter().map(Some).collect();
        commits = order.into_iter().filter_map(|i| slots[i].take()).collect();
    }
    let is_listed = |sha: &str| commits.iter().any(|(c, _)| c.sha == sha);
    let roots: Vec<usize> =
        (0..commits.len()).filter(|&i| !commits[i].1.first().is_some_and(|p| is_listed(p))).collect();
    if roots.len() != 1 {
        return commits;
    }
    let mut order = vec![roots[0]];
    while order.len() < commits.len() {
        let last = &commits[*order.last().unwrap_or(&0)].0.sha;
        let next: Vec<usize> = (0..commits.len()).filter(|&i| commits[i].1.first() == Some(last)).collect();
        if next.len() != 1 {
            return commits;
        }
        order.push(next[0]);
    }
    let mut slots: Vec<Option<(CodeCommit, Vec<String>)>> = commits.into_iter().map(Some).collect();
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}

/// The changed files between `from` and `to`, with their counts. A binary file is not shown.
fn numstat(dir: &Path, from: &str, to: &str) -> Result<Vec<CodeFile>, Error> {
    let mut args: Vec<&str> = DIFF.to_vec();
    args.extend(["--numstat", "-z", from, to]);
    let out = run(dir, &args)?;
    let mut fields = out.split('\0');
    let mut files = Vec::new();
    while let Some(head) = fields.next() {
        if head.is_empty() {
            continue;
        }
        let mut parts = head.splitn(3, '\t');
        let (added, removed, path) =
            (parts.next().unwrap_or("-"), parts.next().unwrap_or("-"), parts.next().unwrap_or(""));
        // A rename has an empty path, then the old path and the new path.
        let (path, old_path) = if path.is_empty() {
            let old = fields.next().unwrap_or_default().to_string();
            let new = fields.next().unwrap_or_default().to_string();
            (new, Some(old))
        } else {
            (path.to_string(), None)
        };
        let binary = added == "-" || removed == "-";
        files.push(CodeFile {
            path,
            old_path,
            added: added.parse().unwrap_or(0),
            removed: removed.parse().unwrap_or(0),
            shown: !binary,
            image: None,
        });
    }
    Ok(files)
}

/// `true` for a lock file of a package manager. The patch leaves it out.
fn is_lock_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".lock") || name.ends_with("-lock.json") || name.ends_with("-lock.yaml") || name == "go.sum"
}

/// Normalizes a git remote URL or a path argument to one identity.
///
/// `git@github.com:Acme/api.git`, `https://user@github.com/Acme/api` and
/// `ssh://git@github.com/Acme/api.git` all become `github.com/acme/api`.
pub fn normalize_remote(url: &str) -> String {
    let mut s = url.trim().trim_end_matches('/').to_string();
    if let Some(path) = s.strip_prefix("path:") {
        return path_identity(path);
    }
    if let Some(i) = s.find("://") {
        s = s[i + 3..].to_string();
    } else if let Some((host, path)) = s.split_once(':') {
        // scp-like syntax: user@host:path. One letter is a drive of Windows, for example `C:/repo`.
        if !host.contains('/') && host.len() > 1 {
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
