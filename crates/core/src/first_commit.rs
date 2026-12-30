//! The git state of a folder, and the first commit of a folder that has none (P-106). The dialog of a new
//! project uses it. Nothing here changes a folder, except [`start`].
//! Doc: docs/business-rules/projects/services.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::repo::{git, run};
use crate::{Error, platform};

/// A file larger than this gets an alert.
pub const LARGE_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// The folders that a tool makes. The preview gives one alert for each.
const GENERATED: [&str; 2] = ["node_modules", "target"];
const MESSAGE: &str = "Initial commit";

/// The git state of a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderState {
    NoRepository,
    NoCommits,
    /// The repository of the folder has commits. The folder can be a subfolder of it.
    Ready,
}

/// Why a path of the preview is suspect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertReason {
    /// The name of the file is the usual name of a file with secrets.
    Secret,
    /// The file is larger than [`LARGE_FILE_BYTES`].
    Large,
    /// A generated folder with this number of files in the preview.
    Generated { files: usize },
}

/// A suspect file or folder. It does not stop the commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// Relative to the root, with `/`.
    pub path: String,
    pub reason: AlertReason,
}

/// What the first commit of a folder gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// The folder that gets the commit: the root of the repository, or the folder itself.
    pub root: PathBuf,
    /// Relative to `root`, with `/`, in order.
    pub files: Vec<String>,
    pub alerts: Vec<Alert>,
}

/// Gives the git state of `dir`. An error tells that git is not installed or cannot read the folder.
pub fn folder_state(dir: &Path) -> Result<FolderState, Error> {
    Ok(inspect(dir)?.0)
}

/// Lists the files of the first commit of `dir`. It does not change the folder.
pub fn preview(dir: &Path) -> Result<Preview, Error> {
    preview_with_home(dir, platform::user_home().as_deref())
}

/// Makes the repository when there is none, and makes the first commit with the files that the user
/// confirmed. It makes no commit when the files of the folder are not the same as `confirmed`.
pub fn start(dir: &Path, confirmed: &[String]) -> Result<(), Error> {
    start_with_home(dir, confirmed, platform::user_home().as_deref())
}

fn preview_with_home(dir: &Path, home: Option<&Path>) -> Result<Preview, Error> {
    let listing = list(dir, home)?;
    let alerts = alerts(&listing.root, &listing.files);
    Ok(Preview { root: listing.root, files: listing.files, alerts })
}

fn start_with_home(dir: &Path, confirmed: &[String], home: Option<&Path>) -> Result<(), Error> {
    let listing = list(dir, home)?;
    let root = &listing.root;
    // Before `git init`, so that a missing identity leaves no `.git` in the folder.
    for ident in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
        run(root, &["var", ident]).map_err(|_| {
            Error::Invalid(
                "git does not know who you are; set it with `git config --global user.name \"Your Name\"` \
                 and `git config --global user.email \"you@example.com\"`, then try again"
                    .into(),
            )
        })?;
    }
    let mut confirmed = confirmed.to_vec();
    confirmed.sort();
    if confirmed != listing.files {
        return Err(Error::Invalid("the files of the folder changed; look at the list again and confirm it".into()));
    }
    if listing.state == FolderState::NoRepository {
        run(root, &["init", "-q"])?;
    }
    if !listing.untracked.is_empty() {
        // A file and not arguments: a long list is more than the system accepts.
        let temp = TempDir::new()?;
        let paths = temp.0.join("paths");
        std::fs::write(&paths, listing.untracked.join("\0")).map_err(temp_error)?;
        let from = format!("--pathspec-from-file={}", paths.display());
        run(root, &["--literal-pathspecs", "add", &from, "--pathspec-file-nul"])?;
    }
    let mut commit = vec!["commit", "-q", "-m", MESSAGE];
    if listing.files.is_empty() {
        commit.push("--allow-empty");
    }
    run(root, &commit)?;
    Ok(())
}

/// The state of `dir`, and the root of its repository. With no repository, the root is `dir`. The root
/// is a real path, with no links.
fn inspect(dir: &Path) -> Result<(FolderState, PathBuf), Error> {
    let real = real_folder(dir)?;
    if git(&real, &["--version"]).is_none() {
        return Err(Error::Invalid("git is not installed; install git and try again".into()));
    }
    let top = match run(&real, &["rev-parse", "--show-toplevel"]) {
        Ok(top) => top,
        // Git has a repository here but cannot use it: another owner, a bare repository or a `.git` folder.
        Err(e) if git(&real, &["rev-parse", "--git-dir"]).is_some() => return Err(e),
        Err(e) if real.ancestors().any(|a| a.join(".git").exists()) => return Err(e),
        Err(_) => return Ok((FolderState::NoRepository, real)),
    };
    let root = real_folder(Path::new(top.trim_end_matches(['\r', '\n'])))?;
    let commits = run(&root, &["rev-list", "-n", "1", "--all"])?;
    let state = if commits.trim().is_empty() { FolderState::NoCommits } else { FolderState::Ready };
    Ok((state, root))
}

fn real_folder(dir: &Path) -> Result<PathBuf, Error> {
    match platform::real_path(dir) {
        Ok(real) if real.is_dir() => Ok(real),
        _ => Err(Error::Invalid(format!("{} is not a folder", dir.display()))),
    }
}

struct Listing {
    state: FolderState,
    root: PathBuf,
    files: Vec<String>,
    /// The files of `files` that are not in the index.
    untracked: Vec<String>,
}

/// The files of the first commit, or the reason why the folder cannot have one.
fn list(dir: &Path, home: Option<&Path>) -> Result<Listing, Error> {
    let (state, root) = inspect(dir)?;
    if state == FolderState::Ready {
        return Err(Error::Invalid("the repository of this folder already has commits".into()));
    }
    // Before the list of files: the home or a disk can have millions of files.
    let is_home = home.and_then(|h| platform::real_path(h).ok()).is_some_and(|h| h == root);
    if is_home || root.parent().is_none() {
        return Err(Error::Invalid(format!(
            "{} is your home folder or the root of a disk; choose the folder of the project",
            root.display()
        )));
    }
    let (cached, untracked) = if state == FolderState::NoRepository {
        // A repository in a temp folder reads the `.gitignore` files and leaves the folder as it is.
        let temp = TempDir::new()?;
        run(&temp.0, &["init", "-q"])?;
        let git_dir = format!("--git-dir={}", temp.0.join(".git").display());
        let work_tree = format!("--work-tree={}", root.display());
        (String::new(), run(&root, &[&git_dir, &work_tree, "ls-files", "-z", "--others", "--exclude-standard"])?)
    } else {
        (
            run(&root, &["ls-files", "-z", "--stage"])?,
            run(&root, &["ls-files", "-z", "--others", "--exclude-standard"])?,
        )
    };
    let entries = |text: &str| text.split_terminator('\0').map(String::from).collect::<Vec<_>>();
    let untracked = entries(&untracked);
    let mut files = untracked.clone();
    // Git gives a repository in the folder as `path/`, or as an index entry with the mode 160000.
    let mut inner = untracked.iter().find_map(|path| path.strip_suffix('/').map(String::from));
    for entry in entries(&cached) {
        if let Some((info, path)) = entry.split_once('\t') {
            if info.starts_with("160000 ") {
                inner = Some(path.into());
            }
            files.push(path.into());
        }
    }
    if let Some(inner) = inner {
        return Err(Error::Invalid(format!(
            "there is another git repository in this folder: {}; choose that folder",
            root.join(inner).display()
        )));
    }
    files.sort();
    files.dedup();
    Ok(Listing { state, root, files, untracked })
}

fn alerts(root: &Path, files: &[String]) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut generated: BTreeMap<String, usize> = BTreeMap::new();
    for path in files {
        let parts: Vec<&str> = path.split('/').collect();
        let (name, folders) = parts.split_last().map_or(("", &[][..]), |(name, folders)| (*name, folders));
        if let Some(i) = folders.iter().position(|f| GENERATED.contains(f)) {
            *generated.entry(parts[..=i].join("/")).or_default() += 1;
            continue;
        }
        let mut alert = |reason| alerts.push(Alert { path: path.clone(), reason });
        if is_secret(name) {
            alert(AlertReason::Secret);
        }
        if root.join(path).symlink_metadata().is_ok_and(|m| m.len() > LARGE_FILE_BYTES) {
            alert(AlertReason::Large);
        }
    }
    alerts.extend(generated.into_iter().map(|(path, files)| Alert { path, reason: AlertReason::Generated { files } }));
    alerts
}

fn is_secret(name: &str) -> bool {
    let env = name == ".env"
        || name.starts_with(".env.") && ![".env.example", ".env.sample", ".env.template"].contains(&name);
    env || name.ends_with(".pem") || name.ends_with(".key") || name == "id_rsa" || name == "id_ed25519"
}

fn temp_error(e: std::io::Error) -> Error {
    Error::Invalid(format!("cannot write a temp file: {e}"))
}

/// A new temp folder. The drop removes it.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, Error> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("kartaro-first-commit-{}-{n}-{nanos}", std::process::id()));
        std::fs::create_dir(&dir).map_err(temp_error)?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
