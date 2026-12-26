use std::path::PathBuf;
use std::process::Command;

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::app::conversation::menu::tests::talk;

fn word(range: Range<usize>, query: &str) -> Option<Word> {
    Some(Word { range, query: query.into() })
}

#[test]
fn the_menu_is_for_a_word_that_starts_with_the_at_sign() {
    assert_eq!(word_at("@", 1), word(0..1, ""));
    assert_eq!(word_at("see @src/a now", 8), word(4..10, "src/a"));
    assert_eq!(word_at("a\n@relatório", 4), word(2..13, "relatório"));
    assert_eq!(word_at("@\"my dir/\" x", 9), word(0..10, "my dir/"));
    assert_eq!(word_at("see @\"my no", 11), word(4..11, "my no"));
    assert_eq!(word_at("name@email.com", 14), None);
    assert_eq!(word_at("@a b", 4), None);
    assert_eq!(word_at("@a", 0), None);
}

#[test]
fn a_choice_changes_only_the_word() {
    let chosen = |text: &str, cursor, path: &str| insert(text, word_at(text, cursor).unwrap().range, path);
    assert_eq!(chosen("see @re now", 7, "src/a.rs"), ("see @src/a.rs now".into(), 14));
    assert_eq!(chosen("@re\nnext", 3, "a.rs"), ("@a.rs \nnext".into(), 6));
    assert_eq!(chosen("@rel", 4, "docs/Meu relatório.md"), ("@\"docs/Meu relatório.md\" ".into(), 26));
    assert_eq!(chosen("@s x", 2, "src/"), ("@src/ x".into(), 5));
    // The cursor stays before the quote that closes the path.
    assert_eq!(chosen("@my", 3, "my dir/"), ("@\"my dir/\"".into(), 9));
}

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
    talk.update(cx, |t, _| t.session.folder = dir.clone());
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
    std::fs::remove_dir_all(&dir).unwrap();
}
