//! Undo for the changes of the human (G-24).

use gpui::{Context, Window};
use kartaro_app::edit::Edit;
use kartaro_core::Task;

use super::KartaroApp;

impl KartaroApp {
    /// Runs a change of the human that Undo can revert. It shows the error of a failed write.
    pub(super) fn edit(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Edit) -> Result<Task, kartaro_core::Error>,
    ) -> bool {
        let (mut undo, batch) = (std::mem::take(&mut self.undo_stack), self.batch);
        let result = self.try_write(cx, |svc| f(&mut Edit { svc, undo: &mut undo, batch }));
        self.undo_stack = undo;
        match result {
            Ok(_) => true,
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
