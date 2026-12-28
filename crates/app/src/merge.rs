//! The merge of a card in review (P-34, G-108) and of a plan with one agent (P-73), step by step:
//! `MergeStart` → `targets` → `preview` → `request` → `run` → `finish`. The git steps are slow and do
//! not need a `Service`, so an interface runs them in a thread.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use kartaro_core::check::CheckOutcome;
use kartaro_core::conflicts::Conflict;
use kartaro_core::journal::OrLog;
use kartaro_core::merge::{self, MergeKind, MergePrefs, Merged, Preview};
use kartaro_core::merge_check::{self, Outcome, Request};
use kartaro_core::{Actor, CardBranch, CheckCommand, Concurrency, Error, RuleKind, Service, Task};

use crate::summary::{Line, Mark, Summary, clean};
use crate::text::count;

/// The types of a merge, with their label and their text.
pub const KINDS: [(MergeKind, &str, &str); 2] = [
    (MergeKind::Merge, "Merge commit", "Keeps the commits of the branch and adds a merge commit."),
    (MergeKind::Squash, "Squash", "Puts all the changes in one commit."),
];

/// The part of the goal of a plan in the commit message.
const PLAN_TITLE_CHARS: usize = 72;

pub(crate) const NO_FOLDER: &str = "The repository folder does not exist.";

/// The title of a plan in a commit message: the start of the first line of its goal.
pub(crate) fn plan_title(goal: &str) -> String {
    goal.lines().next().unwrap_or_default().chars().take(PLAN_TITLE_CHARS).collect()
}

pub(crate) fn repo_of(svc: &Service, project: &str) -> Result<PathBuf, Error> {
    svc.repo_path(project).or_log("read.repo_path").flatten().ok_or_else(|| Error::Invalid(NO_FOLDER.into()))
}

/// What a merge is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeOf {
    /// The ID of the task.
    Card(i64),
    Plan(i64),
}

/// The branch that merges, with the start values of the form.
#[derive(Clone, Debug)]
pub struct MergeStart {
    pub of: MergeOf,
    pub project: String,
    /// The reference of the card, or the name of the worktree of the plan.
    pub reference: String,
    pub title: String,
    pub repo: PathBuf,
    pub card: CardBranch,
    /// The choices of the last merge of the project.
    pub prefs: MergePrefs,
    pub message: String,
    /// The project has a check command, which runs on the merged code (P-42).
    pub checks: bool,
    /// The workflow starts an agent for a card that goes back to Todo.
    pub changes_rule: bool,
    /// The base branch of the workflow. Empty: the current branch.
    base_branch: String,
    worktrees: bool,
}

/// What git knows about the targets of a merge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets {
    /// The branches that can be the target.
    pub all: Vec<String>,
    pub first: String,
    /// The branch that the next worktrees start at, when the project uses worktrees.
    pub base: Option<String>,
    /// The check needs a new folder, because the worktree of the card is not usable.
    pub new_folder: bool,
}

/// What the dialog of a merge knows now.
#[derive(Clone, Copy, Debug)]
pub struct MergeState<'a> {
    pub targets: &'a Targets,
    pub target: &'a str,
    /// `None` while git calculates.
    pub preview: Option<&'a Result<Preview, String>>,
    /// The check of the merged code failed.
    pub failed: Option<&'a CheckOutcome>,
    /// The seconds since the merge started. `None`: it does not work.
    pub busy: Option<u64>,
    /// The other cards that change the same files (P-59).
    pub conflicts: &'a [Conflict],
}

/// The choices of the human.
#[derive(Clone, Debug)]
pub struct MergeChoice {
    pub target: String,
    pub kind: MergeKind,
    pub message: String,
    /// Merge after a failed check.
    pub force: bool,
}

impl MergeStart {
    /// The merge of a card. `None`: the card has no branch in review.
    pub fn card(svc: &Service, reference: &str) -> Result<Option<Self>, Error> {
        let task = svc.task(reference)?;
        let Some(card) = svc.review_branches()?.remove(&task.id) else { return Ok(None) };
        Self::new(svc, MergeOf::Card(task.id), task.project, reference.to_string(), task.title, card).map(Some)
    }

    /// The merge of the branch of a plan whose cards are all finished (P-73).
    pub fn plan(svc: &Service, id: i64) -> Result<Self, Error> {
        let (plan, card) = (svc.plan(id)?, svc.can_merge_plan(id)?);
        let reference = card.branch.trim_start_matches("kartaro/").to_string();
        Self::new(svc, MergeOf::Plan(id), plan.project, reference, plan_title(&plan.goal), card)
    }

    fn new(
        svc: &Service,
        of: MergeOf,
        project: String,
        reference: String,
        title: String,
        card: CardBranch,
    ) -> Result<Self, Error> {
        let repo = repo_of(svc, &project)?;
        let prefs = svc.merge_prefs(&project).or_log("read.merge_prefs").unwrap_or_default();
        let wf = svc.workflow(&project).or_log("read.workflow").unwrap_or_default();
        let checks = checks_of(svc, of, &reference).or_log("read.check_for_merge").is_some_and(|(c, _)| c.is_some());
        // The fix of a plan is a new card.
        let rule = if matches!(of, MergeOf::Card(_)) { RuleKind::Changes } else { RuleKind::Work };
        Ok(Self {
            message: merge::message(&title, &reference),
            changes_rule: wf.rule(rule).enabled,
            worktrees: wf.concurrency == Concurrency::Worktree,
            base_branch: wf.base_branch,
            of,
            project,
            reference,
            title,
            repo,
            card,
            prefs,
            checks,
        })
    }

    /// An error when the branch cannot merge now.
    pub fn allowed(&self, svc: &Service) -> Result<(), Error> {
        match self.of {
            MergeOf::Card(_) => svc.can_merge(&self.reference),
            MergeOf::Plan(id) => svc.can_merge_plan(id).map(|_| ()),
        }
    }

    /// Reads the branches of the repository. It runs git.
    pub fn targets(&self) -> Targets {
        let (all, current) = (merge::targets(&self.repo), merge::current_branch(&self.repo));
        let first = merge::default_target(&all, &self.prefs.target, current.clone());
        let base = if self.base_branch.is_empty() { current } else { Some(self.base_branch.clone()) };
        Targets {
            all,
            first,
            base: base.filter(|_| self.worktrees),
            new_folder: self.checks && merge_check::usable(&self.card).is_none(),
        }
    }

    /// What the merge brings, or why the branch cannot merge now. It runs git.
    pub fn preview(&self, target: &str) -> Result<Preview, Error> {
        merge::preview_card(&self.repo, &self.card, target)
    }

    /// The state of the merge, for the human.
    pub fn summary(&self, state: &MergeState) -> Summary {
        let mut s = Summary::default();
        let target = state.target;
        let is_plan = matches!(self.of, MergeOf::Plan(_));
        let next = match (is_plan, self.changes_rule) {
            (false, true) => "The card can go back to Todo, and the workflow starts the agent.",
            (false, false) => "The card can go back to Todo, but the stage \"Changes\" is off: no agent starts.",
            (true, true) => "A new card in the plan can fix it, and the workflow starts the agent.",
            (true, false) => "A new card in the plan can fix it, but the stage \"Author\" is off: no agent starts.",
        };
        let mut merged = false;
        match state.preview {
            None => s.state(Mark::Wait, "Calculating the merge…"),
            Some(Err(e)) => s.state(Mark::Bad, e),
            Some(Ok(p)) if !p.conflicts.is_empty() => {
                s.conflict(format!("Conflict with {target} in {}", count(p.conflicts.len(), "file")), &p.conflicts);
                s.lines.push(Line::Next(format!("Nothing changed. {next}")));
            }
            Some(Ok(p)) => {
                (s.ready, merged) = (true, p.merged);
                let already = || format!("{target} already has all the code of this branch.");
                s.state(Mark::Good, if merged { already() } else { clean(p.commits, p.files, p.added, p.removed) });
            }
        }
        if let Some(outcome) = state.failed {
            s.failed(format!("The merged code fails: {}. {target} did not change.", outcome.summary()), outcome);
            s.lines.push(Line::Next(next.into()));
        } else if let Some(secs) = state.busy.filter(|_| self.checks) {
            s.lines.push(Line::Working("Checking the merged code…".into(), secs));
            s.lines.push(Line::Detail("You can close this dialog. The check and the merge continue.".into()));
        } else if self.checks && s.ready && !merged {
            let text = if state.targets.new_folder {
                "The check runs before the merge, in a new folder: the worktree is not usable. The build starts from zero."
            } else {
                "The check of the project runs on the merged code before the merge."
            };
            s.lines.push(Line::Detail(text.into()));
        }
        // The other card gets the conflict after this merge.
        for c in state.conflicts {
            s.state(Mark::OtherCard { real: c.real }, c.text());
        }
        s
    }

    /// The merge with the settings of now. An error when the branch cannot merge now.
    pub fn request(&self, svc: &Service, home: &Path, choice: MergeChoice) -> Result<Request, Error> {
        self.allowed(svc)?;
        let (check, passed) = checks_of(svc, self.of, &self.reference)?;
        Ok(Request {
            home: home.to_path_buf(),
            repo: self.repo.clone(),
            reference: self.reference.clone(),
            card: self.card.clone(),
            target: choice.target,
            kind: choice.kind,
            message: choice.message,
            check,
            setup: svc.setup_for(&self.project)?,
            sandbox: svc.project_sandbox(&self.project)?,
            passed,
            force: choice.force,
        })
    }

    /// Checks and merges. The card does not move: `finish` does it. `db` is the database: the card can
    /// move while the check works, so this reads it again.
    pub fn run(&self, request: &Request, db: &Path, stop: &AtomicBool) -> Result<Outcome, Error> {
        self.preview(&request.target)?;
        merge_check::run(request, &|| stop.load(Ordering::Relaxed), || self.allowed(&Service::open(db)?))
    }

    /// Saves the merge: the card goes to Done, or the plan is merged.
    pub fn finish(&self, svc: &mut Service, merged: &Merged, delete_branch: bool) -> Result<(), Error> {
        match self.of {
            MergeOf::Card(_) => svc.finish_merge(&Actor::Human, &self.reference, merged, delete_branch).map(|_| ()),
            MergeOf::Plan(id) => svc.finish_plan_merge(&Actor::Human, id, merged, delete_branch),
        }
    }

    /// The text for the agent about the failed check, else about the conflict files.
    pub fn problem(&self, target: &str, failed: Option<&CheckOutcome>, conflicts: &[String]) -> String {
        let owner = if matches!(self.of, MergeOf::Card(_)) { "this card" } else { "the plan" };
        match failed {
            Some(outcome) => merge_check::comment(owner, target, outcome),
            None => merge::conflict_comment(owner, target, conflicts),
        }
    }
}

impl Targets {
    /// The warning about a target that is not the start of the new worktrees.
    pub fn other_base(&self, target: &str) -> Option<String> {
        let base = self.base.as_ref().filter(|base| *base != target)?;
        Some(format!("New worktrees start at {base}. The cards that wait for this one do not start yet."))
    }
}

/// Makes a card for the agent of the plan `id`, which fixes the merge (P-73). `problem` is from
/// `MergeStart::problem`.
pub fn fix_plan(svc: &mut Service, id: i64, target: &str, problem: &str) -> Result<Task, Error> {
    svc.add_plan_card(&Actor::Human, id, &format!("Fix the merge of the plan with {target}"), problem)
}

/// The check command, and the commit that passed it already.
fn checks_of(svc: &Service, of: MergeOf, reference: &str) -> Result<(Option<CheckCommand>, Option<String>), Error> {
    match of {
        MergeOf::Card(_) => svc.check_for_merge(reference),
        MergeOf::Plan(id) => svc.check_for_plan_merge(id),
    }
}
