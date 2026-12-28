use std::path::PathBuf;
use std::process::Command;

use gpui::{TestAppContext, VisualTestContext};

use crate::app::conversation::menu::tests::talk;

/// A folder with a repository: the files that the menu shows.
fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-mentions-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "a").unwrap();
    std::fs::write(dir.join("notes.md"), "a").unwrap();
    assert!(Command::new("git").arg("-C").arg(&dir).args(["init", "-q"]).status().unwrap().success());
    dir
}

#[gpui::test]
fn a_folder_shows_its_content_and_a_file_ends_the_word(cx: &mut TestAppContext) {
    let dir = repo("folder");
    let (talk, input, sent, cx) = talk(cx);
    talk.update(cx, |t, _| t.data.session.folder = dir.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.value().to_string());
    let rows = |cx: &mut VisualTestContext| {
        talk.read_with(cx, |t, cx| t.mention_items(cx).into_iter().map(|i| i.detail).collect::<Vec<_>>())
    };
    cx.simulate_input("see @sr");
    cx.run_until_parked();
    assert_eq!(rows(cx), ["src/", "src/main.rs"]);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!((text(cx).as_str(), rows(cx)), ("see @src/", vec!["src/main.rs".to_string()]));
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert_eq!((text(cx).as_str(), sent.get()), ("see @src/main.rs ", 0));
    assert!(rows(cx).is_empty());

    // A result for an old text does not show.
    cx.simulate_input("@no");
    cx.run_until_parked();
    talk.update(cx, |t, cx| t.show_mentions("n", vec!["old".into()], cx));
    assert_eq!(rows(cx), ["notes.md"]);

    // Rows of the text before that do not agree with the text of now do not show.
    talk.update(cx, |t, cx| t.show_mentions("no", vec!["src/".into(), "notes.md".into()], cx));
    assert_eq!(rows(cx), ["notes.md"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn esc_leaves_the_quotes_of_a_folder(cx: &mut TestAppContext) {
    let dir = repo("quotes");
    std::fs::create_dir(dir.join("my dir")).unwrap();
    std::fs::write(dir.join("my dir/a.rs"), "a").unwrap();
    let (talk, input, sent, cx) = talk(cx);
    talk.update(cx, |t, _| t.data.session.folder = dir.clone());
    cx.simulate_input("@myd");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.simulate_input("and");
    cx.run_until_parked();
    assert_eq!((input.read_with(cx, |i, _| i.value().to_string()), sent.get()), ("@\"my dir/\" and".into(), 0));
    std::fs::remove_dir_all(&dir).unwrap();
}
