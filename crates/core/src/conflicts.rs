//! The conflicts between the branches of the cards at work (P-59). It changes no branch and no folder.
//! Doc: docs/business-rules/workflow/runs.md

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::repo::git;
use crate::{Concurrency, Error, Service, merge, worktree};

/// The shortest time between two looks. Each look runs git for each card.
const INTERVAL: Duration = Duration::from_secs(30);

/// Another card that changes the same files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The other card, for example `api#7`.
    pub reference: String,
    pub files: Vec<String>,
    /// `true`: git cannot merge the two branches. `false`: the cards only change the same files.
    pub real: bool,
}

impl Conflict {
    /// For example `Conflicts with api#7: src/a.rs, src/b.rs and 3 more`.
    pub fn text(&self) -> String {
        const SHOWN: usize = 3;
        let mut files = self.files.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
        if self.files.len() > SHOWN {
            files += &format!(" and {} more", self.files.len() - SHOWN);
        }
        let start = if self.real { "Conflicts with" } else { "Changes the same files as" };
        format!("{start} {}: {files}", self.reference)
    }
}

/// The conflicts of each card, by task ID.
pub type Conflicts = HashMap<i64, Vec<Conflict>>;

/// Looks for the conflicts and keeps the result of each pair of commits.
#[derive(Default)]
pub struct Detector {
    last: Option<Instant>,
    found: Conflicts,
    merges: HashMap<(String, String), Vec<String>>,
}

impl Detector {
    /// The conflicts now, or the last result when it is new.
    pub fn look(&mut self, svc: &Service) -> Result<&Conflicts, Error> {
        if self.last.is_none_or(|at| at.elapsed() >= INTERVAL) {
            self.found = self.find(svc)?;
            self.last = Some(Instant::now());
        }
        Ok(&self.found)
    }

    fn find(&mut self, svc: &Service) -> Result<Conflicts, Error> {
        let mut found = Conflicts::new();
        let mut merges = HashMap::new();
        for project in svc.list_projects()? {
            let wf = svc.workflow(&project.key)?;
            if wf.concurrency != Concurrency::Worktree {
                continue;
            }
            let branches = svc.open_branches(&project.key)?;
            let Some(repo) = svc.repo_path(&project.key)?.filter(|_| branches.len() > 1) else { continue };
            // A card with no branch in git has no changes.
            let mut cards = Vec::new();
            for (task, card) in branches {
                // The cards of a plan with one branch start there, not at the base of the project (P-152).
                let plan = svc.shared_plan(task.id)?.map(|plan| worktree::branch(&plan));
                let base = svc.card_base(task.id)?;
                let base = if base.is_empty() { "HEAD" } else { &base };
                let start = plan.as_deref().filter(|plan| merge::branch_commit(&repo, plan).is_some()).unwrap_or(base);
                let Some(commit) = merge::branch_commit(&repo, &card.branch) else { continue };
                let saved = names(&repo, &["diff", "--name-only", "-z", &format!("{start}...{commit}")]);
                let open = card.folder.filter(|f| f.is_dir()).map(|f| open_changes(&f)).unwrap_or_default();
                cards.push((task, card.branch, commit, saved, open));
            }
            for (i, a) in cards.iter().enumerate() {
                // The cards of a plan with one agent have the same branch (P-73).
                for b in cards[i + 1..].iter().filter(|b| b.1 != a.1) {
                    let mut files = Vec::new();
                    if !a.3.is_disjoint(&b.3) {
                        let pair = (a.2.clone(), b.2.clone());
                        files = match self.merges.remove(&pair) {
                            Some(files) => files,
                            None => merge::preview(&repo, &a.1, &b.1).map(|p| p.conflicts).unwrap_or_default(),
                        };
                        merges.insert(pair, files.clone());
                    }
                    let real = !files.is_empty();
                    if !real {
                        let all = |c: &(_, _, _, BTreeSet<String>, BTreeSet<String>)| &c.3 | &c.4;
                        files = all(a).intersection(&all(b)).cloned().collect();
                    }
                    if files.is_empty() {
                        continue;
                    }
                    for (card, other) in [(a, b), (b, a)] {
                        let reference = other.0.reference.clone();
                        let conflict = Conflict { reference, files: files.clone(), real };
                        found.entry(card.0.id).or_default().push(conflict);
                    }
                }
            }
        }
        // Only the pairs of now stay.
        self.merges = merges;
        for list in found.values_mut() {
            list.sort_by_key(|c| !c.real);
        }
        Ok(found)
    }
}

/// The paths that a git command prints with `-z`.
pub(crate) fn names(dir: &Path, args: &[&str]) -> BTreeSet<String> {
    let out = git(dir, args).unwrap_or_default();
    out.split('\0').filter(|p| !p.is_empty()).map(String::from).collect()
}

/// The files of a folder with changes that have no commit. It does not take the lock of the index,
/// because the agent uses git in the same folder.
fn open_changes(folder: &Path) -> BTreeSet<String> {
    let mut files = names(folder, &["--no-optional-locks", "diff", "--name-only", "-z", "HEAD"]);
    files.extend(names(folder, &["ls-files", "--others", "--exclude-standard", "-z"]));
    files
}
