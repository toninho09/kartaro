//! The changes of the human on the cards. Each one can be reverted with Undo (G-24).

use kartaro_core::journal::{self, OrLog};
use kartaro_core::{Actor, Error, Service, Status, Task, TaskUpdate};

use crate::board::Board;
use crate::text::count;
use crate::undo::UndoStack;

/// A write of the human that adds an entry to the Undo stack.
pub struct Edit<'a> {
    pub svc: &'a mut Service,
    pub undo: &'a mut UndoStack,
    /// The number of a batch operation. Undo reverts its changes together.
    pub batch: Option<u64>,
}

impl Edit<'_> {
    /// Changes the fields of `up`.
    pub fn update(&mut self, reference: &str, up: TaskUpdate) -> Result<Task, Error> {
        let before = journal::found("read.task", self.svc.task(reference));
        let after = self.svc.update_task(&Actor::Human, reference, up.clone())?;
        if let Some(before) = before {
            self.undo.edited(&before, &after, &up, self.batch);
        }
        Ok(after)
    }

    /// Adds or removes one tag in one transaction. An edit of the tags of an agent that starts at the same
    /// time is not lost.
    pub fn toggle_tag(&mut self, reference: &str, tag: &str, on: bool) -> Result<Task, Error> {
        let before = journal::found("read.task", self.svc.task(reference));
        let after = self.svc.toggle_tag(&Actor::Human, reference, tag, on)?;
        if let Some(before) = before {
            let up = TaskUpdate { tags: Some(after.tags.clone()), ..Default::default() };
            self.undo.edited(&before, &after, &up, self.batch);
        }
        Ok(after)
    }

    /// Changes the status with `up`, which can also have a comment.
    pub fn change_status(&mut self, reference: &str, up: TaskUpdate) -> Result<Task, Error> {
        self.moved(reference, |svc| svc.update_task(&Actor::Human, reference, up))
    }

    /// Puts a card in the column `status`, above the card `before` or at the end.
    pub fn place(&mut self, reference: &str, status: Status, before: Option<&str>) -> Result<Task, Error> {
        self.moved(reference, |svc| svc.place_task(reference, status, before))
    }

    fn moved(
        &mut self,
        reference: &str,
        write: impl FnOnce(&mut Service) -> Result<Task, Error>,
    ) -> Result<Task, Error> {
        let before = journal::found("read.task", self.svc.task(reference));
        let after = write(self.svc)?;
        if let Some(before) = before {
            self.undo.moved(&before, &after, self.batch);
        }
        Ok(after)
    }
}

/// The text of a tag that the human typed for many cards. An error when it is not one tag.
pub fn one_tag(text: &str) -> Result<String, Error> {
    let tag = text.trim().replace('#', "").to_lowercase();
    if tag.is_empty() || tag.contains([' ', ',']) {
        return Err(Error::Invalid("Enter one tag, without spaces".into()));
    }
    Ok(tag)
}

/// An action on all the cards of the columns Done and Archived (G-58, G-92).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnAction {
    /// Move the cards of Done to Archived.
    Archive,
    /// Delete the archived cards that the column shows.
    Delete,
    /// Delete all archived cards of the project.
    DeleteAll,
}

/// The question before an action that changes many cards.
pub struct Confirm {
    pub heading: &'static str,
    pub note: String,
    /// The label of the button that runs the action.
    pub button: &'static str,
    /// The action deletes cards.
    pub danger: bool,
}

impl ColumnAction {
    /// The actions of the menu of a column. `project`: the view is the board of one project.
    pub fn of(status: Status, project: bool) -> &'static [Self] {
        match status {
            Status::Done => &[Self::Archive],
            Status::Archived if project => &[Self::Delete, Self::DeleteAll],
            Status::Archived => &[Self::Delete],
            _ => &[],
        }
    }

    /// The label in the menu for `cards` cards.
    pub fn label(self, cards: usize) -> String {
        match self {
            Self::Archive => format!("Archive {}", count(cards, "card")),
            Self::Delete => format!("Delete {}", count(cards, "card")),
            Self::DeleteAll => format!("Delete all archived cards ({cards})"),
        }
    }

    /// The cards that the action changes now. `project` is the project of the view. `DeleteAll` needs no list.
    pub fn references(self, svc: &Service, board: &Board, project: Option<i64>) -> Vec<String> {
        let tasks = match (self, project) {
            // The column can show a part of Done, when the board has a filter.
            (Self::Archive, Some(id)) => {
                svc.list_tasks(Some(id), "status:done", None).or_log("read.list_tasks").unwrap_or_default()
            }
            (Self::Archive, None) => board.columns[Status::Done.index()].clone(),
            (Self::Delete, _) => board.columns[Status::Archived.index()].clone(),
            (Self::DeleteAll, _) => Vec::new(),
        };
        tasks.into_iter().map(|t| t.reference).collect()
    }

    pub fn confirm(self, cards: usize) -> Confirm {
        let cards = count(cards, "card");
        match self {
            Self::Archive => Confirm {
                heading: "Archive the cards of Done?",
                note: format!("{cards} in Done. The cards go to Archived."),
                button: "Archive",
                danger: false,
            },
            Self::Delete => Confirm {
                heading: "Delete the archived cards that you see?",
                note: format!("{cards} in the column. This cannot be undone."),
                button: "Delete",
                danger: true,
            },
            Self::DeleteAll => Confirm {
                heading: "Delete all archived cards?",
                note: format!(
                    "{cards} in Archived, also the cards that the column does not show. This cannot be undone."
                ),
                button: "Delete all",
                danger: true,
            },
        }
    }
}

/// The cards of `references` that still have `status`. An action changes only the cards that the human
/// confirmed, and not a card that moved since.
pub fn still_in(svc: &Service, references: Vec<String>, status: Status) -> Vec<String> {
    let same = |r: &String| journal::found("read.task", svc.task(r)).is_some_and(|t| t.status == status);
    references.into_iter().filter(same).collect()
}

#[cfg(test)]
mod tests {
    use kartaro_core::NewTask;

    use super::*;

    fn board(cards: usize) -> Service {
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        for i in 1..=cards {
            let card = NewTask { title: format!("Card {i}"), tags: vec!["a".into()], ..Default::default() };
            svc.create_task(&Actor::Human, "api", card).unwrap();
        }
        svc
    }

    #[test]
    fn undo_reverts_each_change() {
        let (mut svc, mut undo) = (board(2), UndoStack::default());
        let mut e = Edit { svc: &mut svc, undo: &mut undo, batch: None };
        e.update("api#1", TaskUpdate { priority: Some(Some(0)), ..Default::default() }).unwrap();
        e.toggle_tag("api#1", "b", true).unwrap();
        e.place("api#2", Status::Todo, Some("api#1")).unwrap();
        e.change_status("api#1", TaskUpdate { status: Some(Status::Done), ..Default::default() }).unwrap();
        assert!(e.update("api#9", TaskUpdate::default()).is_err());
        assert!(e.place("api#1", Status::Done, Some("api#2")).is_err());
        let t = svc.task("api#1").unwrap();
        assert_eq!((t.priority, t.tags.len(), t.status), (Some(0), 2, Status::Done));
        for _ in 0..4 {
            undo.undo(&mut svc).unwrap();
        }
        let t = svc.task("api#1").unwrap();
        assert_eq!((t.priority, t.tags, t.status), (None, vec!["a".to_string()], Status::Todo));
        assert!(svc.task("api#2").unwrap().position > t.position);
        assert_eq!(undo.undo(&mut svc), Err("Nothing to undo".into()));
    }

    #[test]
    fn the_changes_of_a_batch_come_back_together() {
        let (mut svc, mut undo) = (board(3), UndoStack::default());
        for i in 1..=3 {
            Edit { svc: &mut svc, undo: &mut undo, batch: Some(1) }
                .place(&format!("api#{i}"), Status::Doing, None)
                .unwrap();
        }
        undo.undo(&mut svc).unwrap();
        assert_eq!(svc.count_tasks(None, "status:todo").unwrap(), 3);
    }

    #[test]
    fn an_action_changes_only_the_confirmed_cards() {
        let mut svc = board(3);
        for i in 1..=2 {
            svc.place_task(&format!("api#{i}"), Status::Done, None).unwrap();
        }
        let project = svc.project("api").unwrap().id;
        let list = ColumnAction::Archive.references(&svc, &Board::default(), Some(project));
        assert_eq!(list.len(), 2);
        assert!(ColumnAction::Archive.references(&svc, &Board::default(), None).is_empty());
        assert!(ColumnAction::Delete.references(&svc, &Board::default(), Some(project)).is_empty());
        svc.place_task("api#1", Status::Todo, None).unwrap();
        assert_eq!(still_in(&svc, list, Status::Done), ["api#2"]);
        assert_eq!(ColumnAction::of(Status::Archived, true).len(), 2);
        assert_eq!(ColumnAction::of(Status::Archived, false), [ColumnAction::Delete]);
        assert!(ColumnAction::of(Status::Todo, true).is_empty());
        for action in [ColumnAction::Archive, ColumnAction::Delete, ColumnAction::DeleteAll] {
            assert!(action.label(1).contains('1') && action.confirm(1).note.starts_with("1 card in "));
            assert_eq!(action.confirm(2).danger, action != ColumnAction::Archive);
        }
    }

    #[test]
    fn a_tag_is_one_word() {
        assert_eq!(one_tag(" #UX ").unwrap(), "ux");
        for text in ["", "#", "a b", "a,b"] {
            assert!(one_tag(text).is_err(), "{text}");
        }
    }
}
