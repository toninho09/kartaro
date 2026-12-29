//! The writes of the board: create, change, move, approve and delete cards.
//! Doc: docs/gui/input.md

use std::path::{Path, PathBuf};

use gpui::{Context, PathPromptOptions, Window};
use gpui_component::WindowExt;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Actor, HUMAN, NewTask, Service, Status, Task, TaskUpdate, repo};

use super::undo::UndoEntry;
use super::widgets::one_line;
use super::{KartaroApp, Scope, list_value, split_list};

impl KartaroApp {
    /// Runs a human write, then skips its own events in the notification feed.
    pub(super) fn try_write<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Service) -> Result<T, kartaro_core::Error>,
    ) -> Result<T, kartaro_core::Error> {
        // Handle the changes of other processes first. Else the sound reset after the write
        // hides them, and their sounds are lost.
        if self.batch.is_none() {
            self.poll(cx);
        }
        let res = f(&mut self.svc);
        // A batch operation reloads one time at its end.
        if self.batch.is_none() {
            self.reload_changed(cx);
            self.reset_sound_state();
        }
        res
    }

    /// Runs many writes as one batch operation: one reload at the end, and one Undo for all.
    pub(super) fn batch<F>(&mut self, cx: &mut Context<Self>, f: F)
    where
        F: FnOnce(&mut Self, &mut Context<Self>),
    {
        let id = self.next_batch;
        self.next_batch += 1;
        self.batch = Some(id);
        f(self, cx);
        self.batch = None;
        self.reload_changed(cx);
        self.reset_sound_state();
    }

    /// Like `try_write`, but shows an error toast. Returns `true` when the write succeeds.
    pub(super) fn write<T>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Service) -> Result<T, kartaro_core::Error>,
    ) -> bool {
        match self.try_write(cx, f) {
            Ok(_) => true,
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        }
    }

    /// `Enter` in a field of a card: creates the new card, or saves the open card.
    pub(super) fn submit_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_card.is_some() {
            self.create_card(window, cx);
        } else {
            self.save_detail(cx);
        }
    }

    /// Creates the card of the "New card" dialog, selects it and closes the dialog.
    pub(super) fn create_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.new_card_project() else {
            return self.error("select a project first", cx);
        };
        let Some(n) = &mut self.new_card else { return };
        n.set_project(&key);
        // A reviewer can go away while the dialog is open. The warning of the field says it.
        let team: Vec<_> =
            self.members.iter().filter(|m| m.project == key && m.archived_at.is_none()).cloned().collect();
        let reviewers = match (&n.workflow, &n.reviewers) {
            (Some(wf), Some(choice)) => wf.existing_reviewers(choice, &team),
            _ => n.reviewers.clone(),
        };
        let title = one_line(&self.title_input.read(cx).value());
        let new = NewTask {
            title,
            description: self.description.read(cx).value().to_string(),
            tags: list_value(&self.tags_input, cx),
            priority: n.priority,
            status: Some(n.status),
            waits_on: list_value(&self.waits_input, cx),
            human: n.human,
            steps: Vec::new(),
            parent: n.parent.clone(),
            reviewers,
        };
        let error = if new.title.is_empty() {
            Some("Enter a title.".to_string())
        } else {
            match self.try_write(cx, |svc| svc.create_task(&Actor::Human, &key, new)) {
                Ok(t) => {
                    let col = t.status.index();
                    if let Some(row) = self.columns[col].iter().position(|c| c.id == t.id) {
                        self.select(col, row, window, cx);
                    }
                    window.close_dialog(cx);
                    None
                }
                Err(e) => Some(e.to_string()),
            }
        };
        if let Some(n) = &mut self.new_card {
            n.error = error.map(Into::into);
        }
        cx.notify();
    }

    pub(super) fn update_selected(&mut self, up: TaskUpdate, cx: &mut Context<Self>) -> bool {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return false };
        self.update_human(&reference, up, cx)
    }

    /// Applies a human field change to a task and records it for Undo.
    pub(super) fn update_human(&mut self, reference: &str, up: TaskUpdate, cx: &mut Context<Self>) -> bool {
        let before = journal::found("read.task", self.svc.task(reference));
        let retry = up.clone();
        let result = self.try_write(cx, |svc| svc.update_task(&Actor::Human, reference, retry));
        self.record_human(before, result, up, cx)
    }

    /// Adds or removes one tag on a card in one transaction. An edit of the tags of an agent that
    /// starts at the same time is not lost. Undo reverts the tags.
    pub(super) fn toggle_tag_human(&mut self, reference: &str, tag: &str, on: bool, cx: &mut Context<Self>) -> bool {
        let before = journal::found("read.task", self.svc.task(reference));
        let result = self.try_write(cx, |svc| svc.toggle_tag(&Actor::Human, reference, tag, on));
        let up = result
            .as_ref()
            .map_or(TaskUpdate::default(), |after| TaskUpdate { tags: Some(after.tags.clone()), ..Default::default() });
        self.record_human(before, result, up, cx)
    }

    /// Saves the fields of the open task that changed. A field that did not change is not sent,
    /// so a change of an agent in that field stays.
    pub(super) fn save_detail(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(base) = self.detail_baseline.clone() else { return false };
        let title = self.title_input.read(cx).value().to_string();
        let tags = list_value(&self.tags_input, cx);
        let waits = list_value(&self.waits_input, cx);
        let parent = self.parent_input.read(cx).value().trim().to_string();
        let description = self.description.read(cx).value().to_string();
        let up = TaskUpdate {
            parent: (base.parent != parent).then(|| Some(parent).filter(|p| !p.is_empty())),
            title: (base.title != title).then(|| one_line(&title)),
            description: (base.description != description).then_some(description),
            tags: (split_list(&base.tags) != tags).then_some(tags),
            waits_on: (split_list(&base.waits) != waits).then_some(waits),
            steps: (base.steps != self.steps).then_some(self.steps.clone()),
            ..Default::default()
        };
        if up.is_empty() {
            return true;
        }
        if !self.update_selected(up, cx) {
            return false;
        }
        self.detail_baseline = Some(self.baseline_from_fields(cx));
        true
    }

    /// Asks, then deletes the open task. A delete of a parent also deletes its subtasks (P-30).
    pub(super) fn ask_delete_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.detail.as_ref().map(|d| &d.task) else { return };
        let reference = t.reference.clone();
        let heading = match t.children.1 {
            0 => format!("Delete {reference}?"),
            1 => format!("Delete {reference} and its subtask?"),
            n => format!("Delete {reference} and its {n} subtasks?"),
        };
        let run = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if this.write(cx, |svc| svc.delete_task(&Actor::Human, &reference)) {
                window.close_dialog(cx);
            }
        };
        self.ask_delete(
            heading,
            "The comments and the files go away too. You cannot undo this.",
            "Delete",
            run,
            window,
            cx,
        );
    }

    /// The cards that "Archive N cards" moves (G-92): in a project view all Done tasks of the
    /// project, in other views the cards of the Done column.
    pub(super) fn done_references(&self) -> Vec<String> {
        match self.scope {
            Some(Scope::Project(id)) => {
                self.svc.list_tasks(Some(id), "status:done", None).or_log("read.list_tasks").unwrap_or_default()
            }
            _ => self.columns[Status::Done.index()].clone(),
        }
        .into_iter()
        .map(|t| t.reference)
        .collect()
    }

    /// The cards of `references` that still have `status`.
    fn still_in(&self, references: Vec<String>, status: Status) -> Vec<String> {
        references
            .into_iter()
            .filter(|r| journal::found("read.task", self.svc.task(r)).is_some_and(|t| t.status == status))
            .collect()
    }

    /// Moves the confirmed cards of Done to Archived (G-58, G-92).
    pub(super) fn archive_done(&mut self, references: Vec<String>, cx: &mut Context<Self>) {
        let references = self.still_in(references, Status::Done);
        if references.is_empty() {
            return;
        }
        self.batch(cx, |this, cx| {
            for reference in references {
                this.move_task_record(&reference, Status::Archived, cx, |svc| {
                    svc.place_task(&reference, Status::Archived, None)
                });
            }
        });
    }

    /// Deletes the confirmed cards of Archived (G-58).
    pub(super) fn delete_archived_cards(&mut self, references: Vec<String>, cx: &mut Context<Self>) {
        let references = self.still_in(references, Status::Archived);
        if references.is_empty() {
            return;
        }
        self.batch(cx, |this, cx| {
            for reference in references {
                this.write(cx, |svc| svc.delete_task(&Actor::Human, &reference));
            }
        });
    }

    /// Deletes all archived cards of the project of the view (G-92).
    pub(super) fn delete_all_archived(&mut self, cx: &mut Context<Self>) {
        if let Some(Scope::Project(id)) = self.scope {
            self.write(cx, |svc| svc.delete_archived(&Actor::Human, id));
        }
    }

    /// Opens the folder dialog and links the git remote of that folder to the project.
    pub(super) fn pick_repo_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.edited_project().map(|p| p.key.clone()) else { return };
        self.pick_folder(window, cx, move |this, dir, _, cx| this.link_repo_folder(&key, &dir, cx));
    }

    /// Opens the folder dialog of the system and calls `done` with the folder.
    pub(super) fn pick_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let options = PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Link repository".into()),
        };
        let rx = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(picked) = rx.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(paths) => {
                    if let Some(dir) = paths.and_then(|p| p.into_iter().next()) {
                        done(this, dir, window, cx);
                    }
                }
                Err(e) => this.error(format!("cannot open the folder dialog: {e}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn link_repo_folder(&mut self, key: &str, dir: &Path, cx: &mut Context<Self>) {
        match repo::identities(dir).into_iter().next() {
            Some(id) => {
                self.write(cx, |svc| svc.link_repo(key, &id, Some(dir)));
            }
            None => self.error(format!("cannot read the folder {}", dir.display()), cx),
        }
    }

    /// Moves project `key` before `before`, or to the end (`None`). A drop of a project that is above
    /// its target puts the project after the target, so the drop moves it down one row.
    pub(super) fn reorder_project(&mut self, key: &str, before: Option<&str>, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.projects.iter().map(|p| p.key.clone()).collect();
        let from = keys.iter().position(|k| *k == key);
        let to = before.and_then(|target| keys.iter().position(|k| *k == target));
        let before = match (from, to) {
            (Some(from), Some(to)) if from < to => keys.get(to + 1).cloned(),
            _ => before.map(str::to_string),
        };
        self.write(cx, |svc| svc.reorder_project(key, before.as_deref()));
    }

    /// Moves a task to `status`. With `before`, the task goes above that row of the column.
    pub(super) fn move_task(&mut self, reference: &str, status: Status, before: Option<usize>, cx: &mut Context<Self>) {
        if status == Status::Done && self.queue_plan_card(reference, cx) {
            return;
        }
        let anchor = match before {
            Some(row) => match journal::found("read.task", self.svc.task(reference)).map(|t| t.project_id) {
                Some(project) => match anchor_before(&self.columns[status.index()], reference, project, row) {
                    Ok(anchor) => anchor,
                    Err(()) => return,
                },
                None => None,
            },
            None => None,
        };
        let moved = if before.is_some() {
            self.move_task_record(reference, status, cx, |svc| svc.place_task(reference, status, anchor.as_deref()))
        } else {
            self.move_task_to(reference, status, None, cx)
        };
        if moved && let Some(row) = self.columns[status.index()].iter().position(|t| t.reference == reference) {
            self.cursor = (status.index(), row);
            self.show_cursor();
        }
    }

    /// Approves a review task: moves it to Done and closes the task dialog (G-31).
    /// The dialog stays open when the move fails.
    pub(super) fn approve_task(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_task_to(reference, Status::Done, None, cx) {
            window.close_dialog(cx);
        }
    }

    /// Adds the review comment and moves the task to Todo in one write (G-31). It needs a comment,
    /// or a line note of the human since the task entered review (G-81).
    pub(super) fn request_changes(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let comment = self.reply.read(cx).value().trim().to_string();
        if comment.is_empty() && !self.has_review_note() {
            self.error("Enter a comment or add a line note, then select Request changes.", cx);
            self.reply.update(cx, |s, cx| s.focus(window, cx));
            return;
        }
        let comment = (!comment.is_empty()).then_some(comment);
        let up = TaskUpdate { status: Some(Status::Todo), comment, ..Default::default() };
        if self.move_task_with(reference, up, cx) {
            self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.reply.update(cx, |s, cx| s.focus(window, cx));
    }

    /// `true` when the open task has a line note of the human since it entered its status.
    pub(super) fn has_review_note(&self) -> bool {
        self.detail.as_ref().is_some_and(|d| {
            d.comment_list
                .iter()
                .any(|c| c.note.is_some() && c.author_kind == HUMAN && c.created_at >= d.task.status_at)
        })
    }

    /// Opens the review dialog and puts the focus in the comment box.
    pub(super) fn request_changes_from_card(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.open_reference(reference, window, cx).is_ok() && self.discard.is_none() {
            self.reply.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// Moves a task to `status` at `position` (the end of the column when `None`) and records Undo.
    pub(super) fn move_task_to(
        &mut self,
        reference: &str,
        status: Status,
        position: Option<f64>,
        cx: &mut Context<Self>,
    ) -> bool {
        let up = TaskUpdate { status: Some(status), position, ..Default::default() };
        self.move_task_with(reference, up, cx)
    }

    /// Moves a task with `up` and records Undo for the change of status or position.
    pub(super) fn move_task_with(&mut self, reference: &str, up: TaskUpdate, cx: &mut Context<Self>) -> bool {
        let status = up.status.unwrap_or(Status::Todo);
        self.move_task_record(reference, status, cx, |svc| svc.update_task(&Actor::Human, reference, up))
    }

    pub(super) fn move_task_record(
        &mut self,
        reference: &str,
        status: Status,
        cx: &mut Context<Self>,
        write: impl FnOnce(&mut Service) -> Result<Task, kartaro_core::Error>,
    ) -> bool {
        let r = reference.to_string();
        let previous = journal::found("read.task", self.svc.task(reference));
        let from_review = previous.as_ref().is_some_and(|b| b.status == Status::Review);
        let ok = self.write(cx, write);
        if ok
            && let (Some(before), Ok(after)) = (previous, self.svc.task(reference))
            && (before.status != after.status || before.position != after.position)
        {
            self.undo_stack.push_back(UndoEntry {
                reference: r,
                revert: TaskUpdate {
                    status: Some(before.status),
                    position: Some(before.position),
                    ..Default::default()
                },
                after: TaskUpdate { status: Some(after.status), position: Some(after.position), ..Default::default() },
                verb: "moved",
                status: Some(before.status.label()),
                batch: self.batch,
            });
        }
        if ok && from_review && status != Status::Review && self.review_count() == Some(0) {
            self.celebrate(cx);
        }
        ok
    }

    /// Adds the text of the reply box as a comment.
    pub(super) fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.detail else { return };
        let reference = d.task.reference.clone();
        let body = self.reply.read(cx).value().trim().to_string();
        if body.is_empty() {
            return;
        }
        let up = TaskUpdate { comment: Some(body), ..Default::default() };
        if self.write(cx, |svc| svc.update_task(&Actor::Human, &reference, up)) {
            self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }
}

/// The reference of the card before which `reference` goes in `column`. `Err(())` when the
/// drop target is the card itself.
pub(super) fn anchor_before(
    column: &[Task],
    reference: &str,
    project_id: i64,
    row: usize,
) -> Result<Option<String>, ()> {
    if column.get(row).is_some_and(|t| t.reference == reference) {
        return Err(());
    }
    Ok(column
        .iter()
        .skip(row)
        .find(|t| t.reference != reference && t.project_id == project_id)
        .map(|t| t.reference.clone()))
}

#[cfg(test)]
mod tests {
    use super::super::undo::tests::task;
    use super::*;

    #[test]
    fn drop_anchor_in_same_column_keeps_the_target_before() {
        let mut a = task();
        a.reference = "api#1".into();
        let mut b = task();
        b.reference = "api#2".into();
        let mut c = task();
        c.reference = "api#3".into();
        let column = vec![a, b, c];
        assert_eq!(anchor_before(&column, "api#1", 1, 2), Ok(Some("api#3".into())));
        assert_eq!(anchor_before(&column, "api#1", 1, 1), Ok(Some("api#2".into())));
        assert_eq!(anchor_before(&column, "api#3", 1, 0), Ok(Some("api#1".into())));
        assert_eq!(anchor_before(&column, "api#1", 1, 0), Err(()));
    }
}
