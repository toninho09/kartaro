//! The first commit of a folder: the human confirms the files that go in it.

use kartaro_app::first_commit::{Committed, Listed, commit, list};

use super::*;

#[test]
fn the_first_commit_has_only_the_files_that_the_human_saw() {
    let b = Bench::new("first-commit");
    let dir = b.dir.join("new");
    std::fs::create_dir(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "a@b.c"]);
    git(&dir, &["config", "user.name", "a"]);
    std::fs::write(dir.join("a"), "one").unwrap();
    let Listed::Files(seen) = list(&dir).unwrap() else { panic!("the folder has no commit") };
    assert_eq!(seen.files, ["a"]);

    // A new file after the list: the human confirms again.
    std::fs::write(dir.join("b"), "two").unwrap();
    let Committed::Changed(now) = commit(&dir, &seen.files) else { panic!("the files are different") };
    assert_eq!(now.files, ["a", "b"]);
    assert!(matches!(commit(&dir, &now.files), Committed::Done));
    assert_eq!(git(&dir, &["ls-files"]), "a\nb");

    // The folder has a commit now.
    assert!(matches!(list(&dir).unwrap(), Listed::Ready));
    let Committed::Failed(why) = commit(&dir, &now.files) else { panic!("a second first commit") };
    assert!(why.contains("already has commits"), "{why}");
    assert!(list(&b.dir.join("missing")).is_err());
}
