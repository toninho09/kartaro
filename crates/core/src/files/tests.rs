use std::path::PathBuf;
use std::process::Command;

use super::*;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) {
    assert!(Command::new("git").arg("-C").arg(dir).args(args).status().unwrap().success(), "{args:?}");
}

#[test]
fn the_list_has_the_tracked_and_the_new_files_and_their_folders() {
    let dir = folder("list");
    git(&dir, &["init", "-q"]);
    write(&dir, ".gitignore", "target/\n");
    write(&dir, "src/deep/tracked.rs", "a");
    write(&dir, "gone.rs", "a");
    git(&dir, &["add", "."]);
    std::fs::remove_file(dir.join("gone.rs")).unwrap();
    write(&dir, "new.rs", "a");
    write(&dir, "target/ignored.rs", "a");
    write(&dir, "docs/Meu relatório.md", "a");
    assert_eq!(
        list(&dir),
        [".gitignore", "docs/", "docs/Meu relatório.md", "new.rs", "src/", "src/deep/", "src/deep/tracked.rs"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_without_git_has_an_empty_list() {
    let dir = folder("plain");
    write(&dir, "a.rs", "a");
    // A `.git` that is not a repository stops the search in the folders above.
    write(&dir, ".git", "gitdir: nowhere\n");
    assert!(list(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_search_puts_the_best_names_first() {
    let paths = ["a/m_a_i_n.rs", "main/x.rs", "src/domain.rs", "src/Main.rs", "main.rs", "other.rs"].map(String::from);
    assert_eq!(search(&paths, "MAIN"), ["main.rs", "src/Main.rs", "src/domain.rs", "main/x.rs", "a/m_a_i_n.rs"]);
    assert_eq!(search(&["src/".into(), "a/src.rs".into()], "src"), ["src/", "a/src.rs"]);
    let tree = ["src/", "src/a.rs", "lib/src/b.rs"].map(String::from);
    assert_eq!(search(&tree, "src/"), ["src/a.rs"]);
    let many: Vec<String> = (0..60).map(|i| format!("f{i}")).collect();
    assert_eq!(search(&many, "").len(), 50);
}

#[test]
fn a_mention_is_a_path_inside_the_folder() {
    let base = folder("mentions");
    let dir = base.join("in");
    write(&base, "out.rs", "a");
    write(&dir, "src/a.rs", "a");
    write(&dir, "my notes#.md", "a");
    let found = |text: &str| mentions(&dir, text).into_iter().map(|m| m.name).collect::<Vec<_>>();
    assert_eq!(found("@src/a.rs, then @src/a.rs. And @src!"), ["src/a.rs", "src/"]);
    assert_eq!(found("see\n@\"my notes#.md\""), ["my notes#.md"]);
    assert!(found("a@src/a.rs @none @../out.rs @. @ @\"open").is_empty());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(base.join("out.rs"), dir.join("link.rs")).unwrap();
        assert!(found("@link.rs").is_empty());
    }
    let uri = mentions(&dir, "@\"my notes#.md\"").remove(0).uri;
    assert!(uri.starts_with("file:///") && uri.ends_with("/in/my%20notes%23.md"), "{uri}");
    std::fs::remove_dir_all(&base).unwrap();
}
