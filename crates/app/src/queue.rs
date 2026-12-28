//! The dialog that adds some cards in review to the merge queue (P-67): `QueueStart` → `branches` → `order`.

use std::path::PathBuf;

use kartaro_core::journal::OrLog;
use kartaro_core::merge::{self, MergeKind, MergePrefs};
use kartaro_core::{Error, MergeOrder, Service, Status, Task};

use crate::merge::repo_of;

pub const QUEUE_TEXT: &str = "The cards merge one after the other, in this order. A card with a conflict or a failed \
     check goes back to Todo, and the queue continues.";

/// A selected card that can go in the queue.
#[derive(Clone, Debug)]
pub struct QueueCard {
    pub reference: String,
    pub title: String,
    pub branch: String,
}

#[derive(Clone, Debug)]
pub struct QueueStart {
    pub cards: Vec<QueueCard>,
    /// The number of selected cards that cannot merge.
    pub left_out: usize,
    /// The choices of the last merge of the project.
    pub prefs: MergePrefs,
    repo: PathBuf,
}

/// What git knows about the cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branches {
    pub targets: Vec<String>,
    pub first: String,
    /// The commit of each card now: the human approves this code. `None`: the branch does not exist.
    pub commits: Vec<Option<String>>,
}

impl QueueStart {
    /// `selected`: the selected cards, in the order of the merges. `None`: no card can merge.
    pub fn new(svc: &Service, selected: &[Task]) -> Result<Option<Self>, Error> {
        let mut branches = svc.review_branches()?;
        let (mut cards, mut project) = (Vec::new(), None);
        for t in selected.iter().filter(|t| t.status == Status::Review) {
            let Some(card) = branches.remove(&t.id) else { continue };
            if *project.get_or_insert(&t.project) != &t.project {
                return Err(Error::Invalid("Select the cards of one project to merge them".into()));
            }
            cards.push(QueueCard { reference: t.reference.clone(), title: t.title.clone(), branch: card.branch });
        }
        let Some(project) = project else { return Ok(None) };
        Ok(Some(Self {
            left_out: selected.len() - cards.len(),
            cards,
            prefs: svc.merge_prefs(project).or_log("read.merge_prefs").unwrap_or_default(),
            repo: repo_of(svc, project)?,
        }))
    }

    /// Reads the branches of the repository. It runs git.
    pub fn branches(&self) -> Branches {
        let targets = merge::targets(&self.repo);
        let first = merge::default_target(&targets, &self.prefs.target, merge::current_branch(&self.repo));
        let commits = self.cards.iter().map(|c| merge::branch_commit(&self.repo, &c.branch)).collect();
        Branches { targets, first, commits }
    }
}

/// The merge of a card with the usual message. `commit` is from `branches`.
pub fn order(card: &QueueCard, commit: String, target: &str, kind: MergeKind, delete_branch: bool) -> MergeOrder {
    MergeOrder {
        target: target.into(),
        kind,
        message: merge::message(&card.title, &card.reference),
        delete_branch,
        branch_commit: commit,
    }
}
