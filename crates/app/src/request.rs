//! The pull request or the merge request of a card or a plan (P-92, G-164), step by step:
//! `RequestDraft` → `details` → `preview` → `order` → `Order::run`, then `Service::save_request`. The
//! git steps and the server are slow and do not need a `Service`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use kartaro_core::check::CheckOutcome;
use kartaro_core::forge::{CiState, Client, ForgeKind, ForgeSettings, NewRequest, RequestState, ReviewState};
use kartaro_core::journal::OrLog;
use kartaro_core::merge::{self, MergeKind, Preview};
use kartaro_core::request::{self, OpenRequest, Opened};
use kartaro_core::{CardRequest, Error, RequestOf, RequestStart, Service, dispatch, merge_check};

use crate::merge::repo_of;
use crate::summary::{Mark, Summary, clean};

/// The request that the human writes, with its start values.
#[derive(Clone, Debug)]
pub struct RequestDraft {
    pub of: RequestOf,
    pub project: String,
    /// The reference of the card, or the name of the worktree of the plan.
    pub reference: String,
    pub start: RequestStart,
    pub repo: PathBuf,
    /// The base branch of the workflow. Empty: the default branch of the server.
    base: String,
}

/// What git knows about the request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub targets: Vec<String>,
    /// The default branch of the server. Only a merge into it closes the issues.
    pub default_branch: Option<String>,
    pub target: String,
    /// The first text: the description, the template of the repository and the issues.
    pub body: String,
}

/// The choices of the human.
#[derive(Clone, Debug)]
pub struct RequestChoice {
    pub target: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    pub squash: bool,
    /// Send after a failed check.
    pub force: bool,
}

/// A request that is ready to go to the server.
pub struct Order {
    check: merge_check::Request,
    open: OpenRequest,
}

#[derive(Debug)]
pub enum Sent {
    Opened(Opened),
    /// The check failed. Nothing went to the server.
    Failed(CheckOutcome),
    /// The human stopped the check. Nothing went to the server.
    Stopped,
}

impl RequestDraft {
    pub fn new(svc: &Service, of: RequestOf) -> Result<Self, Error> {
        let start = svc.can_request(of)?;
        let (project, reference) = match of {
            RequestOf::Card(id) => {
                let gone = || Error::Invalid("The card does not exist anymore.".into());
                let task = svc.task_by_id(id)?.ok_or_else(gone)?;
                (task.project, task.reference)
            }
            RequestOf::Plan(id) => {
                let project = svc.plan(id)?.project;
                // The name of the worktree of the plan: the lock of the check uses it.
                let name = format!("{project}-plan{id}");
                (project, name)
            }
        };
        let repo = repo_of(svc, &project)?;
        let base = svc.workflow(&project).or_log("read.workflow").unwrap_or_default().base_branch;
        Ok(Self { of, project, reference, start, repo, base })
    }

    /// Reads the branches and the template of the repository. It runs git.
    pub fn details(&self) -> Details {
        let settings = &self.start.settings;
        let targets = merge::targets(&self.repo);
        let default_branch = request::default_branch(&self.repo, &settings.remote);
        let target = match &self.start.open {
            Some(open) => open.target.clone(),
            None => {
                let default = || default_branch.clone().unwrap_or_default();
                let base = if self.base.is_empty() { default() } else { self.base.clone() };
                merge::default_target(&targets, &base, merge::current_branch(&self.repo))
            }
        };
        let template = request::template(&self.repo, settings.kind.unwrap_or(ForgeKind::GitHub), &target);
        let parts = [self.start.description.trim().to_string(), template, self.start.closes.clone()];
        let body = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
        Details { targets, default_branch, target, body }
    }

    /// What the merge brings, or why the branch cannot merge now. It runs git.
    pub fn preview(&self, target: &str) -> Result<Preview, Error> {
        merge::preview_card(&self.repo, &self.start.card, target)
    }

    /// The label of the button that sends it. `false`: the request is new.
    pub fn action(&self) -> String {
        match self.start.open {
            Some(_) => "Push changes".into(),
            None => format!("Approve and open {}", self.start.settings.short_name()),
        }
    }

    /// The title of the dialog.
    pub fn heading(&self) -> String {
        match self.start.open {
            Some(_) => format!("Push changes to the {}", self.start.settings.short_name()),
            None => self.action(),
        }
    }

    /// Who sees the request.
    pub fn note(&self) -> String {
        let (path, host) = (&self.start.settings.path, &self.start.settings.host);
        format!("Kartaro pushes to {path} on {host}. People see the title, the text and the commits there.")
    }

    /// The state of the request, for the human. `default_branch` is from `details`. `preview` is `None` while git
    /// calculates.
    pub fn summary(
        &self,
        target: &str,
        default_branch: Option<&str>,
        preview: Option<&Result<Preview, String>>,
        failed: Option<&CheckOutcome>,
    ) -> Summary {
        let mut s = Summary::default();
        let name = self.start.settings.short_name();
        match preview {
            None => s.state(Mark::Wait, "Calculating the changes…"),
            Some(Err(e)) => s.state(Mark::Bad, e),
            Some(Ok(p)) if self.pushed(p) => s.state(
                Mark::Good,
                format!("The server has this code already. The card goes to Done after the merge of the {name}."),
            ),
            Some(Ok(p)) if p.merged => {
                s.state(Mark::Good, format!("{target} already has all the code of this branch."));
            }
            // The server shows a conflict too, but the check needs the merged code.
            Some(Ok(p)) if !p.conflicts.is_empty() => {
                s.conflict = true;
                let files = p.conflicts.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
                s.state(Mark::Bad, format!("Conflict with {target}: {files}"));
            }
            Some(Ok(p)) => {
                s.ready = true;
                s.state(Mark::Good, clean(p.commits, p.files, p.added, p.removed));
            }
        }
        if let Some(outcome) = failed {
            s.failed(format!("The merged code fails: {}. Kartaro pushed nothing.", outcome.summary()), outcome);
        }
        if !self.start.closes.is_empty() && default_branch.is_some_and(|b| b != target) {
            let text = format!("{target} is not the default branch, so the merge can leave the issue open.");
            s.state(Mark::Warning, text);
        }
        s
    }

    /// The server already has the last commit.
    pub fn pushed(&self, preview: &Preview) -> bool {
        self.start.open.as_ref().is_some_and(|q| q.pushed == preview.branch_commit)
    }

    /// The request with the settings of now. An error when the card cannot have one now.
    pub fn order(&self, svc: &Service, home: &Path, choice: RequestChoice) -> Result<Order, Error> {
        let start = svc.can_request(self.of)?;
        let (check, passed) = svc.check_for_request(self.of)?;
        let title = choice.title.trim().to_string();
        if title.is_empty() {
            return Err(Error::Invalid("Write a title.".into()));
        }
        let check = merge_check::Request {
            home: home.to_path_buf(),
            repo: self.repo.clone(),
            reference: self.reference.clone(),
            card: start.card.clone(),
            target: choice.target.clone(),
            kind: if choice.squash { MergeKind::Squash } else { MergeKind::Merge },
            message: title.clone(),
            check,
            setup: svc.setup_for(&self.project)?,
            sandbox: svc.project_sandbox(&self.project)?,
            passed,
            force: choice.force,
        };
        let new = NewRequest {
            branch: start.branch,
            target: choice.target,
            title,
            body: choice.body,
            draft: choice.draft,
            squash: choice.squash,
            delete_branch: start.settings.delete_branch,
        };
        let open = OpenRequest { repo: self.repo.clone(), branch: start.card.branch, settings: start.settings, new };
        Ok(Order { check, open })
    }
}

impl Order {
    /// Runs the check, pushes and opens the request. The board does not change: `Service::save_request`
    /// saves it. `client` is `Client::new`; a test gives a false server.
    pub fn run(
        &self,
        client: impl FnOnce(&ForgeSettings) -> Result<Client, Error>,
        stop: &AtomicBool,
    ) -> Result<Sent, Error> {
        match merge_check::only_check(&self.check, &|| stop.load(Ordering::Relaxed))? {
            None => return Ok(Sent::Stopped),
            Some(outcome) if !outcome.passed => return Ok(Sent::Failed(outcome)),
            Some(_) => {}
        }
        request::open(&client(&self.open.settings)?, &self.open).map(Sent::Opened)
    }
}

/// `true` when the agent can repair a problem of the request.
pub fn has_problem(q: &CardRequest) -> bool {
    let problem = q.conflict || q.ci == CiState::Failed || q.review == ReviewState::Changes;
    problem && q.state != RequestState::Merged
}

/// The problems of a request on its server, for the agent of the card.
pub struct Problems {
    settings: ForgeSettings,
    repo: Option<PathBuf>,
    request: CardRequest,
}

impl Problems {
    pub fn new(svc: &Service, request: CardRequest) -> Result<Self, Error> {
        let (settings, repo) = (svc.forge(&request.project)?, svc.repo_path(&request.project)?);
        // The project can have another server now.
        let settings = ForgeSettings { host: request.host.clone(), path: request.path.clone(), ..settings };
        Ok(Self { settings, repo, request })
    }

    /// Gets the comments and the logs. `None`: the server has no open problem now. `Service::return_request`
    /// sends the text to the agent. `client` is `Client::new`; a test gives a false server.
    pub fn read(&self, client: impl FnOnce(&ForgeSettings) -> Result<Client, Error>) -> Result<Option<String>, Error> {
        let client = client(&self.settings)?;
        let text = request::feedback(&client, &client.request(self.request.number)?, &self.request.target, false);
        if let (Some(_), Some(repo)) = (&text, &self.repo) {
            dispatch::update_from_server(repo, &self.request);
        }
        Ok(text)
    }
}
