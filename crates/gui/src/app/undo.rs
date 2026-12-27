//! Undo for the changes of the human (G-24).

use gpui::{Context, Window};
use kartaro_core::{Task, TaskUpdate};

use super::KartaroApp;

impl KartaroApp {
    /// Shows the error of a failed write. A successful write adds an entry to the Undo stack
    /// for the fields that changed (`up`).
    pub(super) fn record_human(
        &mut self,
        before: Option<Task>,
        result: Result<Task, kartaro_core::Error>,
        up: TaskUpdate,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(after) => {
                if let Some(before) = before {
                    self.undo_stack.edited(&before, &after, &up, self.batch);
                }
                true
            }
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        }
    }

    /// The column and row of the task `reference` on the board, when it is visible.
    pub(super) fn find_card(&self, reference: &str) -> Option<(usize, usize)> {
        self.board
            .columns
            .iter()
            .enumerate()
            .find_map(|(c, col)| col.iter().position(|t| t.reference == reference).map(|r| (c, r)))
    }

    /// Reverts the last human change, or shows why it cannot.
    pub(super) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut stack = std::mem::take(&mut self.undo_stack);
        let result = self.try_write(cx, |svc| Ok(stack.undo(svc)));
        self.undo_stack = stack;
        let done = match result.map_err(|e| e.to_string()).flatten() {
            Ok(done) => done,
            Err(e) => return self.error(e, cx),
        };
        self.notice(done.text, cx);
        if let Some((col, row)) = self.find_card(&done.reference) {
            self.select(col, row, window, cx);
        }
    }
}
