//! The rows of the menu for `@` (P-128): the files and folders of the conversation. The core reads and
//! searches them, out of the thread of the interface.
//! Doc: docs/gui/agents/conversations.md

use std::ops::Range;
use std::sync::Arc;

use gpui::{Context, Task, Window};
use gpui_component::IconName;
use kartaro_core::files;

use super::Conversation;
use super::menu::{MenuItem, command_word};

/// The word of the cursor that starts with `@`.
#[derive(Debug, PartialEq)]
pub(super) struct Word {
    /// The bytes of the word in the text, with the `@`.
    pub range: Range<usize>,
    /// The path that the word has, without `@` and quotes.
    pub query: String,
}

/// The word with `@` at `cursor`: at the start of the text or after a space. `@"…` can have spaces.
pub(super) fn word_at(text: &str, cursor: usize) -> Option<Word> {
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

/// The new text and the new cursor after the choice of `path` for the word in `range`. A file gets a space
/// after it. A folder does not, and the cursor stays in the word, so the menu shows its content.
pub(super) fn insert(text: &str, range: Range<usize>, path: &str) -> (String, usize) {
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
fn after_quotes(text: &str, cursor: usize, word: &Word) -> Option<(String, usize)> {
    let end = word.range.end;
    if cursor + 1 != end || !text[cursor..].starts_with('"') {
        return None;
    }
    let space = if text[end..].starts_with(' ') { "" } else { " " };
    Some((format!("{}{space}{}", &text[..end], &text[end..]), end + 1))
}

/// What the menu of `@` knows. The default is a closed menu.
#[derive(Default)]
pub(super) struct Mentions {
    /// Where the word starts.
    at: usize,
    query: Option<String>,
    /// The files of the folder. They are read one time each time the menu opens.
    list: Option<Arc<Vec<String>>>,
    found: Vec<String>,
    load: Option<Task<()>>,
    search: Option<Task<()>>,
}

impl Conversation {
    /// The word with `@` at the cursor, when the menu of the commands is not the one that applies.
    pub(super) fn mention(&self, cx: &gpui::App) -> Option<Word> {
        let input = self.input.as_ref()?.read(cx);
        let (text, cursor) = (input.value(), input.cursor());
        if command_word(&text, cursor).is_some() {
            return None;
        }
        word_at(&text, cursor)
    }

    /// Moves the cursor out of the quotes of the word of `@`.
    pub(super) fn leave_quotes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(word), Some(input)) = (self.mention(cx), self.input.clone()) else { return };
        input.update(cx, |input, cx| {
            let Some((text, cursor)) = after_quotes(&input.value(), input.cursor(), &word) else { return };
            input.replace_all(text, window, cx);
            let position = gpui_component::input::RopeExt::offset_to_position(input.text(), cursor);
            input.set_cursor_position(position, window, cx);
        });
    }

    /// The rows for the word at the cursor.
    pub(super) fn mention_items(&self, cx: &gpui::App) -> Vec<MenuItem> {
        let Some(word) = self.mention(cx).filter(|w| w.range.start == self.mentions.at) else {
            return Vec::new();
        };
        let item = |path: &str| {
            let folder = path.ends_with('/');
            let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
            let icon = Some(if folder { IconName::Folder } else { IconName::File });
            MenuItem { icon, label: name.into(), detail: path.into() }
        };
        // During a search, the rows of the text before stay only if they agree with the text of now.
        files::search(&self.mentions.found, &word.query).into_iter().map(item).collect()
    }

    /// Follows the text and the cursor of the field. The list is read when the menu opens.
    pub(super) fn sync_mentions(&mut self, cx: &mut Context<Self>) {
        let Some(word) = self.mention(cx).filter(|_| !self.menu.closed()) else {
            self.mentions = Mentions::default();
            return;
        };
        if self.mentions.load.is_none() || self.mentions.at != word.range.start {
            let folder = self.session.folder.clone();
            let load = cx.spawn(async move |this, cx| {
                let list = cx.background_executor().spawn(async move { files::list(&folder) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.mentions.list = Some(Arc::new(list));
                    this.search_mentions(cx);
                });
            });
            self.mentions = Mentions { at: word.range.start, load: Some(load), ..Mentions::default() };
        }
        if self.mentions.query.as_ref() != Some(&word.query) {
            self.mentions.query = Some(word.query);
            self.search_mentions(cx);
        }
    }

    fn search_mentions(&mut self, cx: &mut Context<Self>) {
        let (Some(list), Some(query)) = (self.mentions.list.clone(), self.mentions.query.clone()) else { return };
        self.mentions.search = Some(cx.spawn(async move |this, cx| {
            let text = query.clone();
            let found = cx
                .background_executor()
                .spawn(async move { files::search(&list, &text).into_iter().map(String::from).collect::<Vec<_>>() });
            let found = found.await;
            let _ = this.update(cx, |this, cx| this.show_mentions(&query, found, cx));
        }));
    }

    /// Shows the result of the search for `query`, when the text did not change after its start.
    pub(super) fn show_mentions(&mut self, query: &str, found: Vec<String>, cx: &mut Context<Self>) {
        if self.mentions.query.as_deref() != Some(query) {
            return;
        }
        self.mentions.found = found;
        self.menu.text_changed();
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
