//! The menu of the message field of a conversation: the commands of the agent (P-126) and the files of its
//! folder for `@` (P-128).

use std::ops::Range;

use kartaro_core::files;

use crate::conversation::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Folder,
    File,
}

/// One row of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// The name. A choice of a command puts it in the field.
    pub label: String,
    /// The description of a command, or the path of a file.
    pub detail: String,
}

/// The first word of `text` without its `/`, when the message is a command and the cursor is in that word.
pub fn command_word(text: &str, cursor: usize) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    let word = &rest[..rest.find(char::is_whitespace).unwrap_or(rest.len())];
    (cursor <= word.len() + 1).then_some(word)
}

/// The commands for `word`, with no difference of case: first the names that start with it, then the
/// names that contain it.
pub fn commands(commands: &[Command], word: &str) -> Vec<Item> {
    let word = word.to_lowercase();
    let mut found: Vec<(bool, &Command)> = commands
        .iter()
        .filter_map(|c| {
            let name = c.name.to_lowercase();
            name.contains(&word).then(|| (!name.starts_with(&word), c))
        })
        .collect();
    // The sort keeps the order of the agent in each part.
    found.sort_by_key(|(inside, _)| *inside);
    let item = |c: &Command| Item {
        kind: Kind::Command,
        label: format!("/{}", c.name),
        detail: c.description.split_whitespace().collect::<Vec<_>>().join(" "),
    };
    found.into_iter().map(|(_, c)| item(c)).collect()
}

/// The word of the cursor that starts with `@`.
#[derive(Debug, PartialEq, Eq)]
pub struct Word {
    /// The bytes of the word in the text, with the `@`.
    pub range: Range<usize>,
    /// The path that the word has, without `@` and quotes.
    pub query: String,
}

/// The word with `@` at `cursor`, when the menu of the commands is not the one that applies.
pub fn mention(text: &str, cursor: usize) -> Option<Word> {
    if command_word(text, cursor).is_some() { None } else { word_at(text, cursor) }
}

/// The word with `@` at `cursor`: at the start of the text or after a space. `@"…` can have spaces.
fn word_at(text: &str, cursor: usize) -> Option<Word> {
    let starts = |at: usize| text[..at].chars().next_back().is_none_or(char::is_whitespace);
    let before = text.get(..cursor)?;
    if let Some(at) = before.rfind("@\"")
        && starts(at)
        && let Some(typed) = before.get(at + 2..)
        && !typed.contains(['"', '\n'])
    {
        let line = text[cursor..].split('\n').next().unwrap_or_default();
        // A quote with text after it is not the end of this word.
        let closes = line.find('"').filter(|end| line[end + 1..].chars().next().is_none_or(char::is_whitespace));
        let (more, quote) = closes.map_or((0, 0), |end| (end, 1));
        let query = text[at + 2..cursor + more].to_string();
        return Some(Word { range: at..cursor + more + quote, query });
    }
    let start = before.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(at, c)| at + c.len_utf8());
    let end = text[cursor..].find(char::is_whitespace).map_or(text.len(), |at| cursor + at);
    let query = text[start..end].strip_prefix('@')?;
    (cursor > start).then(|| Word { range: start..end, query: query.into() })
}

/// The rows for the paths of `list` that agree with `query`.
pub fn files(list: &[String], query: &str) -> Vec<Item> {
    let item = |path: &str| Item {
        kind: if path.ends_with('/') { Kind::Folder } else { Kind::File },
        label: path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().into(),
        detail: path.into(),
    };
    files::search(list, query).into_iter().map(item).collect()
}

/// The new text and the new cursor after the choice of `item`: it takes the place of the first word, or of
/// the word with `@`.
pub fn choose(text: &str, cursor: usize, item: &Item) -> (String, usize) {
    if let Some(word) = mention(text, cursor) {
        return insert(text, word.range, &item.detail);
    }
    // At most one space goes away: the new lines after the word stay.
    let rest = text.find(char::is_whitespace).map_or("", |at| &text[at..]);
    let start = format!("{} ", item.label);
    (format!("{start}{}", rest.strip_prefix(' ').unwrap_or(rest)), start.len())
}

/// The new text and the new cursor after the choice of `path` for the word in `range`. A file gets a space
/// after it. A folder does not, and the cursor stays in the word, so the menu shows its content.
fn insert(text: &str, range: Range<usize>, path: &str) -> (String, usize) {
    let quote = if path.contains(char::is_whitespace) { "\"" } else { "" };
    let folder = path.ends_with('/');
    let start = format!("{}@{quote}{path}", &text[..range.start]);
    let rest = &text[range.end..];
    let (middle, cursor) =
        if folder { (quote.to_string(), start.len()) } else { (format!("{quote} "), start.len() + quote.len() + 1) };
    let rest = if folder { rest } else { rest.strip_prefix(' ').unwrap_or(rest) };
    (start + &middle + rest, cursor)
}

/// The new text and the new cursor when the human closes the menu with the cursor before the quote that
/// closes the word: the cursor goes after the quote and a space, thus more text is not in the path.
pub fn leave_quotes(text: &str, cursor: usize) -> Option<(String, usize)> {
    let end = mention(text, cursor)?.range.end;
    if cursor + 1 != end || !text[cursor..].starts_with('"') {
        return None;
    }
    let space = if text[end..].starts_with(' ') { "" } else { " " };
    Some((format!("{}{space}{}", &text[..end], &text[end..]), end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<Command> {
        names.iter().map(|n| Command { name: (*n).into(), ..Command::default() }).collect()
    }

    #[test]
    fn names_that_start_with_the_word_come_first() {
        let list = list(&["review", "pr-review", "Release", "compact"]);
        let labels = |word| commands(&list, word).into_iter().map(|i| i.label).collect::<Vec<_>>();
        assert_eq!(labels("RE"), ["/review", "/Release", "/pr-review"]);
        assert_eq!(labels(""), ["/review", "/pr-review", "/Release", "/compact"]);
        assert!(labels("none").is_empty());
    }

    #[test]
    fn the_menu_is_only_for_the_first_word_of_a_command() {
        assert_eq!(command_word("/", 1), Some(""));
        assert_eq!(command_word("/com", 4), Some("com"));
        assert_eq!(command_word("/com now", 2), Some("com"));
        assert_eq!(command_word("/com now", 5), None);
        assert_eq!(command_word("/com\nnow", 6), None);
        assert_eq!(command_word("say /com", 8), None);
        assert_eq!(command_word("", 0), None);
    }

    #[test]
    fn a_command_takes_the_place_of_the_first_word() {
        let item = &commands(&list(&["compact"]), "co")[0];
        assert_eq!(choose("/co", 3, item), ("/compact ".into(), 9));
        assert_eq!(choose("/co now", 3, item), ("/compact now".into(), 9));
        assert_eq!(choose("/co\nfix the test", 3, item), ("/compact \nfix the test".into(), 9));
    }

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
        // A quote with text after it does not close the word.
        assert_eq!(word_at("@\" he said \"x\"", 2), word(0..2, ""));
        assert_eq!(word_at("name@email.com", 14), None);
        assert_eq!(word_at("@a b", 4), None);
        assert_eq!(word_at("@a", 0), None);
        // A path in a command is not a file of the menu.
        assert_eq!(mention("/@a", 3), None);
    }

    #[test]
    fn a_choice_changes_only_the_word() {
        let chosen = |text: &str, cursor, path: &str| choose(text, cursor, &files(&[path.into()], "")[0]);
        assert_eq!(chosen("see @re now", 7, "src/a.rs"), ("see @src/a.rs now".into(), 14));
        assert_eq!(chosen("@re\nnext", 3, "a.rs"), ("@a.rs \nnext".into(), 6));
        assert_eq!(chosen("@rel", 4, "docs/Meu relatório.md"), ("@\"docs/Meu relatório.md\" ".into(), 26));
        assert_eq!(chosen("@s x", 2, "src/"), ("@src/ x".into(), 5));
        // The cursor stays before the quote that closes the path.
        assert_eq!(chosen("@my", 3, "my dir/"), ("@\"my dir/\"".into(), 9));
    }

    #[test]
    fn a_row_has_the_name_and_the_path() {
        let rows = files(&["src/".into(), "src/main.rs".into()], "sr");
        let row = |kind, label: &str, detail: &str| Item { kind, label: label.into(), detail: detail.into() };
        assert_eq!(rows, [row(Kind::Folder, "src", "src/"), row(Kind::File, "main.rs", "src/main.rs")]);
    }

    #[test]
    fn the_cursor_leaves_the_quotes_on_the_same_line() {
        assert_eq!(leave_quotes("@\"my dir/\"\nfoo", 9), Some(("@\"my dir/\" \nfoo".into(), 11)));
        assert_eq!(leave_quotes("@\"my dir/\" foo", 9), Some(("@\"my dir/\" foo".into(), 11)));
        assert_eq!(leave_quotes("@src/", 5), None);
    }
}
