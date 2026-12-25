use super::*;
use crate::repo::{TEST_GIT, TestGit};
use crate::{Autonomy, AutonomySetup, Concurrency, Service};

/// A temp folder with a git config of its own. `home` is the home of the user, `dir` the folder of the
/// project.
struct Bench {
    _temp: TempDir,
    home: PathBuf,
    dir: PathBuf,
}

impl Bench {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let base = platform::real_path(&temp.0).unwrap();
        let (home, dir) = (base.join("home"), base.join("project"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let bench = Self { _temp: temp, home, dir };
        bench.config("[user]\nname = Tester\nemail = t@example.com\n");
        bench
    }

    /// Writes the git config of the user and uses it in this thread.
    fn config(&self, text: &str) {
        let file = self.home.join("gitconfig");
        std::fs::write(&file, text).unwrap();
        let set = |value: &Path| Some(value.as_os_str().to_owned());
        let mut env = vec![
            ("GIT_CONFIG_GLOBAL", set(&file)),
            ("GIT_CONFIG_NOSYSTEM", Some("1".into())),
            ("HOME", set(&self.home)),
            ("XDG_CONFIG_HOME", set(&self.home)),
        ];
        for name in ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL", "EMAIL"] {
            env.push((name, None));
        }
        TEST_GIT.set(Some(TestGit { program: "git", env }));
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        run(&self.dir, args).unwrap().trim().to_string()
    }

    fn preview(&self) -> Result<Preview, Error> {
        preview_with_home(&self.dir, Some(&self.home))
    }

    fn start(&self, files: &[String]) -> Result<(), Error> {
        start_with_home(&self.dir, files, Some(&self.home))
    }

    /// The preview and the start. Gives the files of the commit.
    fn commit(&self) -> String {
        self.start(&self.preview().unwrap().files).unwrap();
        assert_eq!(self.git(&["log", "--format=%s"]), "Initial commit");
        assert_eq!(folder_state(&self.dir).unwrap(), FolderState::Ready);
        self.git(&["ls-tree", "-r", "--name-only", "HEAD"])
    }

    fn refused(&self, dir: &Path, home: &Path) -> String {
        let preview = preview_with_home(dir, Some(home)).unwrap_err().to_string();
        let start = start_with_home(dir, &[], Some(home)).unwrap_err().to_string();
        assert_eq!(preview, start);
        preview
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        TEST_GIT.set(None);
    }
}

#[test]
fn the_states_of_a_folder() {
    let b = Bench::new();
    assert_eq!(folder_state(&b.dir).unwrap(), FolderState::NoRepository);
    b.git(&["init", "-q"]);
    assert_eq!(folder_state(&b.dir).unwrap(), FolderState::NoCommits);
    b.write("sub/a", "a");
    b.git(&["add", "-A"]);
    b.git(&["commit", "-q", "-m", "a"]);
    let sub = b.dir.join("sub");
    assert_eq!(folder_state(&sub).unwrap(), FolderState::Ready);
    // A folder with commits does not change.
    assert!(b.refused(&sub, &b.home).contains("already has commits"));
    assert!(!sub.join(".git").exists());
    assert_eq!(b.git(&["rev-list", "--count", "HEAD"]), "1");

    assert!(folder_state(&b.dir.join("none")).unwrap_err().to_string().contains("is not a folder"));
    assert!(folder_state(&b.dir.join(".git")).is_err());
}

#[test]
fn no_git_is_its_own_error() {
    let b = Bench::new();
    TEST_GIT.set(Some(TestGit { program: "kartaro-no-git", env: Vec::new() }));
    assert!(folder_state(&b.dir).unwrap_err().to_string().contains("git is not installed"));
}

#[test]
fn the_preview_obeys_gitignore_and_changes_nothing() {
    let b = Bench::new();
    b.write(".gitignore", "*.log\nbuild/\n");
    b.write("src/main.rs", "fn main() {}");
    b.write("x.log", "x");
    b.write("build/out", "x");
    b.write("a b [1].txt", "x");
    let preview = b.preview().unwrap();
    assert_eq!(preview.root, b.dir);
    assert_eq!(preview.files, [".gitignore", "a b [1].txt", "src/main.rs"]);
    assert_eq!(preview.alerts, []);
    assert!(!b.dir.join(".git").exists());
    assert_eq!(b.commit(), ".gitignore\na b [1].txt\nsrc/main.rs");
}

#[test]
fn an_empty_folder_gets_an_empty_commit() {
    let b = Bench::new();
    assert_eq!(b.preview().unwrap().files, Vec::<String>::new());
    assert_eq!(b.commit(), "");
}

#[test]
fn a_repository_with_no_commits_keeps_its_index() {
    let b = Bench::new();
    b.git(&["init", "-q"]);
    b.write(".gitignore", "*.log\n");
    b.write("forced.log", "x");
    b.write("sub/staged", "old");
    b.git(&["add", "-f", "forced.log", "sub/staged"]);
    b.write("sub/staged", "new");
    b.write("sub/other", "x");
    let index = b.git(&["ls-files", "--stage"]);
    // A subfolder uses the root of the repository.
    let preview = preview_with_home(&b.dir.join("sub"), Some(&b.home)).unwrap();
    assert_eq!(preview.root, b.dir);
    assert_eq!(preview.files, [".gitignore", "forced.log", "sub/other", "sub/staged"]);
    assert_eq!(b.git(&["ls-files", "--stage"]), index);
    assert_eq!(b.commit(), ".gitignore\nforced.log\nsub/other\nsub/staged");
    assert_eq!(b.git(&["show", "HEAD:sub/staged"]), "old");
}

#[test]
fn the_suspect_files_get_an_alert() {
    let b = Bench::new();
    let secrets = [".env", ".env.local", "a.pem", "b.key", "id_ed25519", "sub/id_rsa"];
    for path in secrets.iter().chain(&[".env.example", ".env.sample", ".env.template", "target"]) {
        b.write(path, "x");
    }
    b.write("node_modules/a/index.js", "x");
    b.write("node_modules/b/node_modules/c.pem", "x");
    b.write("web/target/out", "x");
    let big = std::fs::File::create(b.dir.join("big")).unwrap();
    big.set_len(LARGE_FILE_BYTES + 1).unwrap();
    std::fs::File::create(b.dir.join("limit")).unwrap().set_len(LARGE_FILE_BYTES).unwrap();

    let alert = |path: &str, reason| Alert { path: path.into(), reason };
    let mut expected: Vec<Alert> = secrets[..3].iter().map(|p| alert(p, AlertReason::Secret)).collect();
    expected.push(alert("b.key", AlertReason::Secret));
    expected.push(alert("big", AlertReason::Large));
    expected.extend(secrets[4..].iter().map(|p| alert(p, AlertReason::Secret)));
    expected.push(alert("node_modules", AlertReason::Generated { files: 2 }));
    expected.push(alert("web/target", AlertReason::Generated { files: 1 }));
    assert_eq!(b.preview().unwrap().alerts, expected);
    // An alert does not stop the commit.
    assert!(b.commit().contains(".env"));
}

#[test]
fn the_home_and_the_root_of_a_disk_are_refused() {
    let b = Bench::new();
    assert!(b.refused(&b.dir, &b.dir).contains("home folder"));
    assert!(b.refused(&platform::root_dir(), &b.home).contains("root of a disk"));
    assert!(!b.dir.join(".git").exists());
    // The root that gets the commit counts, not the folder.
    b.git(&["init", "-q"]);
    b.write("sub/a", "a");
    assert!(b.refused(&b.dir.join("sub"), &b.dir).contains("home folder"));
}

#[test]
fn a_repository_in_the_folder_is_refused_unless_ignored() {
    for commits in [false, true] {
        for outer in [false, true] {
            let b = Bench::new();
            let inner = b.dir.join("libs/inner");
            std::fs::create_dir_all(&inner).unwrap();
            run(&inner, &["init", "-q"]).unwrap();
            b.write("libs/inner/a", "a");
            if commits {
                run(&inner, &["add", "-A"]).unwrap();
                run(&inner, &["commit", "-q", "-m", "a"]).unwrap();
            }
            if outer {
                b.git(&["init", "-q"]);
            }
            let message = b.refused(&b.dir, &b.home);
            assert!(message.contains(&inner.display().to_string()), "{message}");
            assert_eq!(b.dir.join(".git").exists(), outer);
            // A staged reference to the repository is the same.
            if outer && commits {
                b.git(&["add", "libs/inner"]);
                assert!(b.refused(&b.dir, &b.home).contains("another git repository"));
                b.git(&["rm", "-q", "-f", "--cached", "libs/inner"]);
            }
            b.write(".gitignore", "libs/\n");
            assert_eq!(b.commit(), ".gitignore");
        }
    }
}

#[test]
fn a_list_that_changed_makes_no_commit() {
    let b = Bench::new();
    b.write("a", "a");
    let files = b.preview().unwrap().files;
    b.write("b", "b");
    assert!(b.start(&files).unwrap_err().to_string().contains("changed"));
    assert!(!b.dir.join(".git").exists());
}

#[test]
fn no_identity_leaves_no_repository() {
    let b = Bench::new();
    b.config("[user]\nuseConfigOnly = true\n");
    let message = b.start(&[]).unwrap_err().to_string();
    assert!(message.contains("user.name") && message.contains("user.email"), "{message}");
    assert!(!b.dir.join(".git").exists());
}

#[test]
fn a_failed_commit_can_run_again() {
    let b = Bench::new();
    b.write("a", "a");
    let user = "[user]\nname = T\nemail = t@example.com\n";
    b.config(&format!("{user}[commit]\ngpgSign = true\n[gpg]\nprogram = kartaro-no-gpg\n"));
    assert!(b.start(&["a".into()]).is_err());
    assert_eq!(folder_state(&b.dir).unwrap(), FolderState::NoCommits);
    b.config(user);
    assert_eq!(b.commit(), "a");
}

#[test]
fn a_new_project_of_the_folder_has_worktrees() {
    let b = Bench::new();
    b.commit();
    let mut s = Service::open_in_memory().unwrap();
    let setup = AutonomySetup {
        mode: Autonomy::Assisted,
        author: "claude".into(),
        installed: vec!["claude".into(), "codex".into()],
    };
    s.create_project_with("api", "", Some(("path:x", Some(&b.dir))), &setup).unwrap();
    assert_eq!(s.workflow("api").unwrap().concurrency, Concurrency::Worktree);
}
