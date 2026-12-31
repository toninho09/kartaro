//! The business rules of the pull requests and the merge requests (P-92, P-93). `request.rs` has the steps
//! of git and of the network.
//! Doc: docs/business-rules/code/requests.md

use super::service_forge::{load_forge, need_human};
use super::service_merge::{check_free, check_merge, check_plan_merge, insert_merge, plan_cards};
use super::service_workflow::move_by_workflow;
use super::*;
use crate::forge::{CiState, Delivery, ForgeSettings, OnOpen, OnProblem, RequestState, RequestStatus, ReviewState};
use crate::merge::{MergeCheck, MergeKind, Merged};
use crate::request::Opened;

/// The time between two looks at an open request.
const INTERVAL: i64 = 60;
/// The longest time between two looks after errors.
const MAX_INTERVAL: i64 = 900;

/// What a request brings to the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequestOf {
    /// The ID of a card.
    Card(i64),
    Plan(i64),
}

/// The last pull request or merge request of a card or a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRequest {
    pub id: i64,
    pub of: RequestOf,
    pub project: String,
    /// The card, or `plan <id>`.
    pub reference: String,
    pub host: String,
    pub path: String,
    pub number: i64,
    pub url: String,
    /// The local branch.
    pub branch: String,
    pub remote: String,
    pub remote_branch: String,
    pub target: String,
    /// The last commit that Kartaro pushed.
    pub pushed: String,
    pub squash: bool,
    pub state: RequestState,
    pub ci: CiState,
    pub review: ReviewState,
    pub conflict: bool,
    /// The open problems, for example `ci:<commit> note:<id>`. Empty = no problem.
    pub problems: String,
    handled: String,
    /// The local target has the merge.
    pub synced: bool,
    /// Why the last look failed.
    pub error: String,
}

impl CardRequest {
    /// `true` when there is a problem that no agent got yet.
    pub fn new_problem(&self) -> bool {
        let old: Vec<&str> = self.handled.split(' ').collect();
        self.state == RequestState::Open && self.problems.split(' ').any(|p| !p.is_empty() && !old.contains(&p))
    }

    /// The state in some words, for example `CI failed, changes requested`.
    pub fn text(&self) -> String {
        match self.state {
            RequestState::Merged => return "merged".into(),
            RequestState::Closed => return "closed, not merged".into(),
            RequestState::Open => {}
        }
        let ci = match self.ci {
            CiState::Unknown | CiState::None => "",
            CiState::Running => "CI running",
            CiState::Passed => "CI passed",
            CiState::Failed => "CI failed",
        };
        let review = match self.review {
            ReviewState::Unknown => "",
            ReviewState::Pending => "waits for a review",
            ReviewState::Approved => "approved",
            ReviewState::Changes => "changes requested",
        };
        let conflict = if self.conflict { "conflict" } else { "" };
        let parts: Vec<&str> = [conflict, ci, review].into_iter().filter(|p| !p.is_empty()).collect();
        if parts.is_empty() { "open".into() } else { parts.join(", ") }
    }
}

/// What the dialog needs to open a request.
#[derive(Clone, Debug)]
pub struct RequestStart {
    pub settings: ForgeSettings,
    pub card: CardBranch,
    pub title: String,
    /// The description of the card. Empty for a card from an issue: the issue has the text.
    pub description: String,
    /// `Closes #12`, one line for each issue.
    pub closes: String,
    /// The branch on the server.
    pub branch: String,
    /// The open request, for "Push changes".
    pub open: Option<CardRequest>,
}

const COLUMNS: &str = "q.id, q.task_id, q.plan_id, p.key, \
    COALESCE((SELECT p.key || '#' || t.number FROM tasks t WHERE t.id = q.task_id), 'plan ' || q.plan_id), \
    q.host, q.path, q.number, q.url, q.branch, q.remote, q.remote_branch, q.target, q.pushed, q.squash, q.state, \
    q.ci, q.review, q.conflict, q.problems, q.handled, q.synced, q.error";

fn load(conn: &Connection, tail: &str, id: i64) -> Result<Vec<CardRequest>, Error> {
    let sql = format!("SELECT {COLUMNS} FROM requests q JOIN projects p ON p.id = q.project_id WHERE {tail}");
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([id], |r| {
        let of = match r.get::<_, Option<i64>>(1)? {
            Some(task) => RequestOf::Card(task),
            None => RequestOf::Plan(r.get(2)?),
        };
        Ok(CardRequest {
            id: r.get(0)?,
            of,
            project: r.get(3)?,
            reference: r.get(4)?,
            host: r.get(5)?,
            path: r.get(6)?,
            number: r.get(7)?,
            url: r.get(8)?,
            branch: r.get(9)?,
            remote: r.get(10)?,
            remote_branch: r.get(11)?,
            target: r.get(12)?,
            pushed: r.get(13)?,
            squash: r.get(14)?,
            state: RequestState::parse(&r.get::<_, String>(15)?),
            ci: CiState::parse(&r.get::<_, String>(16)?),
            review: ReviewState::parse(&r.get::<_, String>(17)?),
            conflict: r.get(18)?,
            problems: r.get(19)?,
            handled: r.get(20)?,
            synced: r.get(21)?,
            error: r.get(22)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The last request of a card or a plan.
fn last(conn: &Connection, of: RequestOf) -> Result<Option<CardRequest>, Error> {
    let (column, id) = match of {
        RequestOf::Card(id) => ("q.task_id", id),
        RequestOf::Plan(id) => ("q.plan_id", id),
    };
    Ok(load(conn, &format!("{column} = ?1 ORDER BY q.id DESC LIMIT 1"), id)?.pop())
}

fn find(conn: &Connection, id: i64) -> Result<CardRequest, Error> {
    load(conn, "q.id = ?1", id)?.pop().ok_or_else(|| Error::NotFound("the request does not exist anymore".into()))
}

/// The URL of the request, when the server made this merge.
pub(super) fn server_merge(conn: &Connection, merge_id: i64) -> Result<Option<String>, Error> {
    let sql = "SELECT COALESCE((SELECT q.url FROM requests q JOIN tasks t ON t.id = m.task_id \
               WHERE q.task_id = t.id OR q.plan_id = t.plan_id ORDER BY q.id DESC LIMIT 1), 'the git server') \
               FROM merges m WHERE m.id = ?1 AND m.on_server = 1";
    Ok(conn.query_row(sql, [merge_id], |r| r.get(0)).optional()?)
}

/// The name of the server in the history. It is not the human, so the limits of the card do not start
/// again after a return (P-84).
fn server(settings: &ForgeSettings) -> Actor {
    Actor::Agent(settings.kind.map_or("git server", |k| k.name()).to_lowercase())
}

/// The keys of the open problems. A new commit with a failed CI and a new note each make a new key.
fn problems(s: &RequestStatus) -> String {
    let mut keys = Vec::new();
    if s.state == RequestState::Open {
        if s.conflict {
            keys.push(format!("conflict:{}", s.head));
        }
        if s.ci == CiState::Failed {
            keys.push(format!("ci:{}", s.head));
        }
        keys.extend(s.notes.iter().filter(|n| n.trusted).map(|n| format!("note:{}", n.id)));
    }
    keys.join(" ")
}

impl Service {
    /// The branch, the settings and the texts of a new request, or why the card cannot have one now.
    pub fn can_request(&self, of: RequestOf) -> Result<RequestStart, Error> {
        let (project, card, number, title, description, filter, id, shared) = match of {
            RequestOf::Card(id) => {
                let task = load_task(&self.conn, id)?;
                let shared = service_merge::shared_plan_branch(&self.conn, task.id)?.is_some();
                check_merge(&self.conn, &task)?;
                let card = self.review_branches()?.remove(&id);
                let card = card.ok_or_else(|| Error::Invalid(format!("{} has no branch", task.reference)))?;
                let title = crate::merge::message(&task.title, &task.reference);
                (task.project, card, task.number.to_string(), title, task.description, "t.id = ?1", id, shared)
            }
            RequestOf::Plan(id) => {
                let plan = self.plan(id)?;
                let card = check_plan_merge(&self.conn, id)?;
                let goal: String = plan.goal.lines().next().unwrap_or_default().chars().take(72).collect();
                let title = crate::merge::message(&goal, &format!("plan {id}"));
                (plan.project, card, format!("plan{id}"), title, plan.summary, "t.plan_id = ?1", id, false)
            }
        };
        let settings = self.forge(&project)?;
        if settings.delivery != Delivery::Request {
            return Err(Error::Invalid(format!("project {project} merges in the local repository")));
        }
        if shared {
            return Err(Error::Invalid("the plan has the pull request".into()));
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT i.host, i.path, i.number, i.url FROM issue_links i JOIN tasks t ON t.id = i.task_id \
             WHERE {filter} ORDER BY i.number"
        ))?;
        let rows = stmt.query_map([id], |r| {
            Ok(IssueLink { host: r.get(0)?, path: r.get(1)?, number: r.get(2)?, url: r.get(3)? })
        })?;
        let issues = rows.collect::<Result<Vec<_>, _>>()?;
        let closes = issues.iter().filter(|i| i.host == settings.host).map(|i| {
            let path = if i.path.eq_ignore_ascii_case(&settings.path) { "" } else { &i.path };
            format!("Closes {path}#{}", i.number)
        });
        let closes = closes.collect::<Vec<_>>().join("\n");
        let from_issue = matches!(of, RequestOf::Card(_)) && !issues.is_empty();
        let open = last(&self.conn, of)?.filter(|q| q.state == RequestState::Open);
        // The template can change after the first push. The open request keeps its branch.
        let branch = match &open {
            Some(q) => q.remote_branch.clone(),
            None => settings.branch(&project, &number),
        };
        let description = if from_issue { String::new() } else { description };
        Ok(RequestStart { settings, card, title, description, closes, branch, open })
    }

    /// The check command, and the commit that passed it.
    pub fn check_for_request(&self, of: RequestOf) -> Result<(Option<CheckList>, Option<String>), Error> {
        match of {
            RequestOf::Card(id) => self.check_for_merge(&load_task(&self.conn, id)?.reference),
            RequestOf::Plan(id) => self.check_for_plan_merge(id),
        }
    }

    /// Saves a request that is on the server, or the new commits of an open one. Only a human can do it.
    pub fn save_request(
        &mut self,
        actor: &Actor,
        of: RequestOf,
        target: &str,
        squash: bool,
        opened: &Opened,
    ) -> Result<CardRequest, Error> {
        need_human(actor, "open a pull request")?;
        let start = self.can_request(of)?;
        let s = &start.settings;
        let tx = self.write()?;
        let (task, plan, project_id) = match of {
            RequestOf::Card(id) => (Some(id), None, load_task(&tx, id)?.project_id),
            RequestOf::Plan(id) => (None, Some(id), find_project(&tx, &service_plan::load_plan(&tx, id)?.project)?.id),
        };
        let ts = now();
        let old = start.open.as_ref().filter(|q| q.number == opened.number);
        let id = match old {
            Some(q) => {
                // The CI starts again for the new commit.
                tx.execute(
                    "UPDATE requests SET pushed = ?1, ci = 'unknown', next_check_at = 0 WHERE id = ?2",
                    params![opened.pushed, q.id],
                )?;
                q.id
            }
            None => {
                tx.execute(
                    "INSERT INTO requests (project_id, task_id, plan_id, host, path, number, url, branch, remote, \
                     remote_branch, target, pushed, squash, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    params![
                        project_id,
                        task,
                        plan,
                        s.host,
                        s.path,
                        opened.number,
                        opened.url,
                        start.card.branch,
                        s.remote,
                        start.branch,
                        target,
                        opened.pushed,
                        squash,
                        ts
                    ],
                )?;
                tx.last_insert_rowid()
            }
        };
        if let RequestOf::Card(task_id) = of {
            let short = opened.pushed.get(..7).unwrap_or(&opened.pushed);
            record_change(&tx, task_id, "request", "", &format!("{} ({short})", opened.url), actor, ts)?;
            if s.on_open == OnOpen::Done {
                move_by_workflow(&tx, &load_task(&tx, task_id)?, Status::Done, actor)?;
            }
        }
        record(&tx, "request.opened", project_id, task)?;
        let saved = find(&tx, id)?;
        tx.commit()?;
        Ok(saved)
    }

    /// The projects that merge on the git server, with "PR" or "MR".
    pub fn request_projects(&self) -> Result<HashMap<String, &'static str>, Error> {
        let mut stmt = self.conn.prepare_cached("SELECT key, forge FROM projects WHERE archived = 0")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut found = HashMap::new();
        for row in rows {
            let (key, text) = row?;
            let forge: ForgeSettings = serde_json::from_str(&text).unwrap_or_default();
            if forge.delivery == Delivery::Request {
                found.insert(key, forge.short_name());
            }
        }
        Ok(found)
    }

    /// The last request of a card or a plan.
    pub fn request(&self, of: RequestOf) -> Result<Option<CardRequest>, Error> {
        last(&self.conn, of)
    }

    /// The last request of each card and each plan that is not archived. The board shows them.
    pub fn requests(&self) -> Result<HashMap<RequestOf, CardRequest>, Error> {
        let tail = "q.id > ?1 AND q.id = (SELECT MAX(x.id) FROM requests x WHERE x.task_id IS q.task_id AND \
                    x.plan_id IS q.plan_id) AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.id = q.task_id AND \
                    t.status = 'archived')";
        Ok(load(&self.conn, tail, 0)?.into_iter().map(|q| (q.of, q)).collect())
    }

    /// The requests of a project that Kartaro must look at now: open, or merged with an old local target.
    pub(crate) fn due_requests(&self, key: &str) -> Result<Vec<CardRequest>, Error> {
        let project = find_project(&self.conn, key)?.id;
        let tail = format!(
            "q.project_id = ?1 AND q.next_check_at <= {} AND (q.state = 'open' OR (q.state = 'merged' AND \
             q.synced = 0)) ORDER BY q.id",
            now()
        );
        load(&self.conn, &tail, project)
    }

    /// "Refresh": the next step of the dispatcher looks at the open requests of the project.
    pub fn refresh_requests(&mut self, key: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let id = find_project(&tx, key)?.id;
        tx.execute("UPDATE requests SET next_check_at = 0 WHERE project_id = ?1", [id])?;
        record(&tx, "request.updated", id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves what the server told. An unchanged request makes no event. A merged request keeps its error and
    /// its count of errors until the local target has the merge (`request_synced`).
    pub(crate) fn save_request_status(&mut self, id: i64, s: &RequestStatus) -> Result<CardRequest, Error> {
        let tx = self.write()?;
        let old = find(&tx, id)?;
        tx.execute(
            "UPDATE requests SET state = ?1, ci = ?2, review = ?3, conflict = ?4, problems = ?5, \
             error = CASE ?1 WHEN 'merged' THEN error ELSE '' END, fails = CASE ?1 WHEN 'merged' THEN fails ELSE 0 END, \
             next_check_at = ?6 WHERE id = ?7",
            params![s.state.as_str(), s.ci.as_str(), s.review.as_str(), s.conflict, problems(s), now() + INTERVAL, id],
        )?;
        let new = find(&tx, id)?;
        if new != old {
            let kind = match new.state {
                RequestState::Closed => "request.closed",
                RequestState::Open if new.new_problem() && new.problems != old.problems => "request.problem",
                _ => "request.updated",
            };
            let (project, task) = owner(&tx, &new)?;
            record(&tx, kind, project, task)?;
        }
        tx.commit()?;
        Ok(new)
    }

    /// Saves why a look at the server failed. The next look waits longer after each error.
    pub(crate) fn fail_request(&mut self, id: i64, error: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let old = find(&tx, id)?;
        tx.execute(
            "UPDATE requests SET error = ?1, fails = fails + 1, \
             next_check_at = ?2 + MIN(?3 * (1 << MIN(fails, 10)), ?4) WHERE id = ?5",
            params![error, now(), INTERVAL, MAX_INTERVAL, id],
        )?;
        if old.error != error {
            let (project, task) = owner(&tx, &old)?;
            record(&tx, "request.updated", project, task)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The server merged the request: saves the merge for each card, and moves a card in review or in `todo` to
    /// `done`.
    /// `branch_commit` is the commit of the local branch that the merge has. With `unpushed`, the branch has more
    /// commits, and a comment tells it (P-102).
    pub(crate) fn finish_request(
        &mut self,
        id: i64,
        merge_commit: &str,
        branch_commit: &str,
        unpushed: bool,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let q = find(&tx, id)?;
        let (project, _) = owner(&tx, &q)?;
        let settings = load_forge(&tx, project)?;
        let cards: Vec<i64> = match q.of {
            RequestOf::Card(id) => vec![id],
            RequestOf::Plan(plan) => {
                plan_cards(&tx, plan, &q.branch)?.into_iter().map(|(task_id, _)| task_id).collect()
            }
        };
        let merged = Merged {
            branch: q.branch.clone(),
            branch_commit: branch_commit.into(),
            target: q.target.clone(),
            commit: merge_commit.into(),
            new_commit: false,
            kind: if q.squash { MergeKind::Squash } else { MergeKind::Merge },
            check: MergeCheck::None,
        };
        let (actor, ts) = (server(&settings), now());
        let returned = |task: &Task| {
            tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM events WHERE task_id = ?1 AND kind = 'request.returned' \
                 AND created_at >= ?2)",
                params![task.id, task.status_at],
                |r| r.get::<_, bool>(0),
            )
        };
        let mut last = None;
        let mut reverted = Vec::new();
        for card in cards {
            // A second look after a crash saves nothing again.
            let saved: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM merges WHERE task_id = ?1 AND merge_commit = ?2)",
                params![card, merge_commit],
                |r| r.get(0),
            )?;
            if saved {
                continue;
            }
            insert_merge(&tx, card, &actor, &merged, settings.delete_branch, ts)?;
            tx.execute(
                "UPDATE merges SET on_server = 1 WHERE task_id = ?1 AND merge_commit = ?2",
                params![card, merge_commit],
            )?;
            let task = load_task(&tx, card)?;
            // An agent can work on the card again. Then the human decides. A card that came back to `todo` with a
            // problem of the request has its code merged now, so no agent must start. A card that the human
            // moved to `todo` for more work stays there.
            let ready = task.status == Status::Review || (task.status == Status::Todo && returned(&task)?);
            if ready && check_free(&tx, &task).is_ok() {
                move_by_workflow(&tx, &task, Status::Done, &actor)?;
            }
            record(&tx, "request.merged", project, Some(card))?;
            // The server merge is not a new commit of Kartaro, so the revert uses its commit.
            if let Some(aside) = service_revert::apply_revert_card(&tx, &task, &merged)? {
                reverted.push((task, aside));
            }
            last = Some(card);
        }
        if let Some(card) = last.filter(|_| unpushed) {
            let text = format!(
                "{} is merged, but `{}` has commits that you did not push. `{}` does not have them.",
                q.url, q.branch, q.target
            );
            insert_comment(&tx, card, &actor, CommentKind::Note, &text, None, ts)?;
        }
        // The cards that fix the request of a plan have no work after its merge, when no agent started (P-103).
        if let (RequestOf::Plan(plan), Some(_)) = (q.of, last) {
            let fixes: Vec<i64> = tx
                .prepare(
                    "SELECT t.id FROM tasks t WHERE t.plan_id = ?1 AND t.status = 'todo' AND t.owner IS NULL \
                     AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id) ORDER BY t.id",
                )?
                .query_map([plan], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for card in fixes {
                let task = load_task(&tx, card)?;
                if returned(&task)? {
                    let text = format!("{} is merged, so this card has no work.", q.url);
                    insert_comment(&tx, card, &actor, CommentKind::Note, &text, None, ts)?;
                    move_by_workflow(&tx, &task, Status::Done, &actor)?;
                }
            }
        }
        tx.commit()?;
        for (task, aside) in reverted {
            self.set_aside_reverted(&task, Some(aside))?;
        }
        Ok(())
    }

    /// The local target has the merge, so the cards that wait on this one can start.
    pub(crate) fn request_synced(&mut self, id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE requests SET synced = 1, error = '' WHERE id = ?1", [id])?;
        let (project, task) = owner(&tx, &find(&tx, id)?)?;
        record(&tx, "request.updated", project, task)?;
        tx.commit()?;
        if let Some(task) = task {
            self.delete_merged_source(task)?;
        }
        Ok(())
    }

    /// `true` when Kartaro sends the new problems of the request to an agent with no human.
    pub(crate) fn sends_problems(&self, q: &CardRequest) -> Result<bool, Error> {
        let project = find_project(&self.conn, &q.project)?.id;
        Ok(q.new_problem()
            && load_forge(&self.conn, project)?.on_problem == OnProblem::Agent
            && can_return(&self.conn, q).is_ok())
    }

    /// Sends the card back to `todo` with the comments and the failed jobs in `text`. A plan gets a new card.
    /// `actor` is the human, or `None` for the automatic return.
    pub fn return_request(&mut self, actor: Option<&Actor>, id: i64, text: &str) -> Result<Task, Error> {
        if let Some(actor) = actor {
            need_human(actor, "send a pull request back")?;
        }
        let tx = self.write()?;
        let q = find(&tx, id)?;
        can_return(&tx, &q)?;
        let (project, _) = owner(&tx, &q)?;
        let by = actor.cloned().unwrap_or(server(&load_forge(&tx, project)?));
        let task = match q.of {
            RequestOf::Card(card) => {
                let task = load_task(&tx, card)?;
                insert_comment(&tx, card, &by, CommentKind::Note, text, None, now())?;
                if actor.is_some() {
                    let up = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
                    update_task_tx(&tx, &by, &task.reference, up)?
                } else {
                    move_by_workflow(&tx, &task, Status::Todo, &by)?
                }
            }
            RequestOf::Plan(plan) => {
                service_plan::add_card(&tx, &by, plan, &format!("Fix {} of the plan", q.url), text)?
            }
        };
        tx.execute("UPDATE requests SET handled = problems WHERE id = ?1", [id])?;
        record(&tx, "request.returned", project, Some(task.id))?;
        tx.commit()?;
        Ok(task)
    }
}

/// The project and the card of a request, for an event.
fn owner(conn: &Connection, q: &CardRequest) -> Result<(i64, Option<i64>), Error> {
    let task = match q.of {
        RequestOf::Card(id) => Some(id),
        RequestOf::Plan(_) => None,
    };
    Ok((find_project(conn, &q.project)?.id, task))
}

/// An error when an agent cannot get the problems of the request now.
fn can_return(conn: &Connection, q: &CardRequest) -> Result<(), Error> {
    if q.state == RequestState::Merged {
        return Err(Error::Invalid(format!("{} is already merged", q.url)));
    }
    match q.of {
        RequestOf::Plan(id) => check_plan_merge(conn, id).map(|_| ()),
        RequestOf::Card(id) => {
            let mut task = load_task(conn, id)?;
            // With `on_open = done`, the card is in Done while its request is open.
            if task.status == Status::Done {
                task.status = Status::Review;
            }
            check_merge(conn, &task)
        }
    }
}
