//! The rows of the menu for `@` (P-128): the files and folders of the conversation. The core reads and
//! searches them, out of the thread of the interface.

use std::sync::Arc;

use gpui::{Context, Task, Window};
use kartaro_app::completion::{self, Item, Word};
use kartaro_core::files;

use super::Conversation;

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
        completion::mention(&input.value(), input.cursor())
    }

    /// Moves the cursor out of the quotes of the word of `@`.
    pub(super) fn leave_quotes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.input.clone() else { return };
        input.update(cx, |input, cx| {
            let Some((text, cursor)) = completion::leave_quotes(&input.value(), input.cursor()) else { return };
            input.replace_all(text, window, cx);
            let position = gpui_component::input::RopeExt::offset_to_position(input.text(), cursor);
            input.set_cursor_position(position, window, cx);
        });
    }

    /// The rows for the word at the cursor.
    pub(super) fn mention_items(&self, cx: &gpui::App) -> Vec<Item> {
        let Some(word) = self.mention(cx).filter(|w| w.range.start == self.mentions.at) else {
            return Vec::new();
        };
        // During a search, the rows of the text before stay only if they agree with the text of now.
        completion::files(&self.mentions.found, &word.query)
    }

    /// Follows the text and the cursor of the field. The list is read when the menu opens.
    pub(super) fn sync_mentions(&mut self, cx: &mut Context<Self>) {
        let Some(word) = self.mention(cx).filter(|_| !self.menu.closed()) else {
            self.mentions = Mentions::default();
            return;
        };
        if self.mentions.load.is_none() || self.mentions.at != word.range.start {
            let folder = self.data.session.folder.clone();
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
