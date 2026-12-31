//! The saved conversations of the agents.
//! Doc: docs/business-rules.md

use super::*;
use crate::schedule::{hour_start, local_date, local_zone};
use crate::session::{AgentSession, SessionOwner};
use crate::usage::{
    AgentQuality, AgentUsage, CardCost, CostKind, PlanCost, ProjectCosts, Spent, TOP_CARDS, Usage, by_cost,
};
use crate::workflow::Workflow;
use crate::worktree;
use jiff::tz::TimeZone;
use std::collections::BTreeMap;

const SESSION_COLUMNS: &str = "s.id, s.run_id, s.plan_id, s.agent, s.session, s.folder, s.created_at, s.started_at, s.task_id, s.ended_at IS NULL, s.schedule_run_id, s.acp, s.turn, \
     s.kind, s.title, (SELECT key FROM projects WHERE id = s.project_id), s.unread, s.pinned, \
     (SELECT m.id FROM team_members m WHERE m.id = s.member_id AND m.archived_at IS NULL), s.branch, s.draft_review \
     FROM agent_sessions s";

pub(super) const SPENT_COLUMNS: &str = "SUM(s.work_secs), COALESCE(SUM(s.input), 0), COALESCE(SUM(s.output), 0), \
     COALESCE(SUM(s.cache_read), 0), COALESCE(SUM(s.cache_write), 0), SUM(s.cost), \
     COUNT(*), COUNT(s.input), COUNT(s.cost)";

pub(super) fn spent_row(r: &Row) -> rusqlite::Result<Spent> {
    Ok(Spent {
        secs: r.get(0)?,
        input: r.get(1)?,
        output: r.get(2)?,
        cache_read: r.get(3)?,
        cache_write: r.get(4)?,
        cost: r.get(5)?,
        sessions: r.get(6)?,
        with_tokens: r.get(7)?,
        with_cost: r.get(8)?,
    })
}

fn session_row(r: &Row) -> rusqlite::Result<AgentSession> {
    let chat = r.get::<_, String>(13)? == CostKind::Chat.key();
    let owner = match (r.get(1)?, r.get(2)?, r.get(10)?) {
        _ if chat => SessionOwner::Chat(r.get(0)?),
        (Some(run), _, _) => SessionOwner::Run(run),
        (_, Some(plan), _) if r.get(20)? => SessionOwner::DraftReview(plan),
        (_, Some(plan), _) => SessionOwner::Plan(plan),
        (_, _, Some(run)) => SessionOwner::Schedule(run),
        _ => SessionOwner::Task(r.get(8)?),
    };
    Ok(AgentSession {
        id: r.get(0)?,
        owner,
        project: r.get(15)?,
        title: r.get(14)?,
        agent: r.get(3)?,
        session: r.get(4)?,
        folder: PathBuf::from(r.get::<_, String>(5)?),
        created_at: r.get(6)?,
        started_at: r.get(7)?,
        running: r.get(9)?,
        acp: r.get(11)?,
        turn: r.get(12)?,
        unread: r.get(16)?,
        pinned: r.get(17)?,
        member: r.get(18)?,
        branch: r.get(19)?,
    })
}

/// The column of the owner and its ID.
fn owner_key(owner: SessionOwner) -> (&'static str, i64) {
    match owner {
        SessionOwner::Run(id) => ("run_id", id),
        SessionOwner::Plan(id) | SessionOwner::DraftReview(id) => ("plan_id", id),
        SessionOwner::Task(id) => ("task_id", id),
        SessionOwner::Schedule(id) => ("schedule_run_id", id),
        SessionOwner::Chat(id) => ("id", id),
    }
}

/// The condition that separates the planner and the reviewer of a plan: both have `plan_id`.
fn owner_filter(owner: SessionOwner) -> &'static str {
    match owner {
        SessionOwner::Plan(_) => " AND draft_review = 0",
        SessionOwner::DraftReview(_) => " AND draft_review = 1",
        _ => "",
    }
}

pub(super) fn record_session(tx: &Transaction, id: i64) -> Result<(), Error> {
    let (project, task): (i64, Option<i64>) = tx.query_row(
        "SELECT s.project_id, COALESCE(r.task_id, s.task_id) FROM agent_sessions s \
         LEFT JOIN runs r ON r.id = s.run_id WHERE s.id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    record(tx, "session.changed", project, task)
}

/// The next start of `owner` makes a new conversation.
pub(super) fn close_sessions(tx: &Transaction, owner: SessionOwner) -> Result<(), Error> {
    let (column, id) = owner_key(owner);
    let filter = owner_filter(owner);
    tx.execute(&format!("UPDATE agent_sessions SET closed = 1 WHERE {column} = ?1{filter}"), [id])?;
    Ok(())
}

pub(super) fn save_limit(tx: &Transaction, agent: &str, until: i64) -> Result<(), Error> {
    tx.execute("INSERT OR REPLACE INTO agent_limits (agent, until) VALUES (?1, ?2)", params![agent, until])?;
    Ok(())
}

pub(super) fn load_limit(conn: &Connection, agent: &str) -> Result<Option<i64>, Error> {
    let sql = "SELECT until FROM agent_limits WHERE agent = ?1 AND until > ?2";
    Ok(conn.query_row(sql, params![agent, now()], |r| r.get(0)).optional()?)
}

/// The last conversation of an author of the card: a run that is not a review, or "Run agent".
pub(super) fn author_session(conn: &Connection, task_id: i64) -> Result<Option<AgentSession>, Error> {
    let sql = format!(
        "SELECT {SESSION_COLUMNS} LEFT JOIN runs r ON r.id = s.run_id \
         WHERE (s.task_id = ?1 OR (r.task_id = ?1 AND r.rule <> 'review')) AND s.closed = 0 \
         ORDER BY s.started_at DESC, s.id DESC LIMIT 1"
    );
    Ok(conn.query_row(&sql, [task_id], session_row).optional()?)
}

/// The last conversation of the authors of a plan with the CLI `agent` and the member `member`,
/// No member: a conversation with no member. The runs of the escalation agent do not count.
pub(super) fn plan_session(
    conn: &Connection,
    plan_id: i64,
    agent: &str,
    member: Option<i64>,
) -> Result<Option<AgentSession>, Error> {
    let sql = format!(
        "SELECT {SESSION_COLUMNS} JOIN runs r ON r.id = s.run_id JOIN tasks t ON t.id = r.task_id \
         WHERE t.plan_id = ?1 AND r.rule <> 'review' AND r.escalation = 0 AND s.agent = ?2 AND s.closed = 0 \
         AND (SELECT m.id FROM team_members m WHERE m.id = s.member_id AND m.archived_at IS NULL) IS ?3 \
         ORDER BY s.started_at DESC, s.id DESC LIMIT 1"
    );
    Ok(conn.query_row(&sql, params![plan_id, agent, member], session_row).optional()?)
}

/// Why a card is over its budget. The count starts again at the last move by the human
/// (`human` = the ID of this change).
pub(super) fn card_budget(conn: &Connection, task_id: i64, human: i64, wf: &Workflow) -> Result<Option<String>, Error> {
    if wf.card_cost_cents == 0 && wf.card_tokens == 0 {
        return Ok(None);
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {SPENT_COLUMNS} FROM agent_sessions s LEFT JOIN runs r ON r.id = s.run_id \
         WHERE (r.task_id = ?1 AND r.entry >= ?2) OR (s.task_id = ?1 AND s.created_at >= \
         COALESCE((SELECT created_at FROM task_changes WHERE id = ?2), 0))"
    ))?;
    let spent = stmt.query_row([task_id, human], spent_row)?;
    let over = spent.over(wf.card_cost_cents, wf.card_tokens);
    Ok(over.map(|over| format!("card budget ({over}); move the card to start again")))
}

/// Why a project is over its budget of today. All its conversations count, on the day of their start.
pub(super) fn day_budget(conn: &Connection, project_id: i64, wf: &Workflow) -> Result<Option<String>, Error> {
    if wf.day_cost_cents == 0 && wf.day_tokens == 0 {
        return Ok(None);
    }
    let tz = local_zone();
    let midnight = hour_start(local_date(now(), &tz), 0, &tz);
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {SPENT_COLUMNS} FROM agent_sessions s WHERE s.project_id = ?1 AND s.created_at >= ?2 \
         AND NOT EXISTS (SELECT 1 FROM talk_spend t WHERE t.session_id = s.id)"
    ))?;
    let mut spent = stmt.query_row([project_id, midnight], spent_row)?;
    // The conversation of a coordinator can go on for days, so each of its turns counts on its own day.
    spent.add(&service_coordinator_wake::turns_spent(conn, project_id, midnight)?);
    Ok(spent.over(wf.day_cost_cents, wf.day_tokens).map(|over| format!("day budget ({over})")))
}

pub(super) struct PlanBudgetHold {
    pub plan: i64,
    pub unit: &'static str,
    pub limit: i64,
    pub reason: String,
}

/// The limits in use for a project. Each limit can give a separate alert.
pub(super) fn plan_budget_holds(conn: &Connection, project: i64) -> Result<Vec<PlanBudgetHold>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, cost_limit_cents, token_limit FROM plans WHERE project_id = ?1 AND archived_at IS NULL
         AND state IN ('planning', 'ready', 'approved') AND (cost_limit_cents IS NOT NULL OR token_limit IS NOT NULL)",
    )?;
    let rows = stmt.query_map([project], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?))
    })?;
    let mut holds = Vec::new();
    for row in rows {
        let (plan, cents, tokens) = row?;
        let spent = plan_spent(conn, plan)?;
        for (unit, limit, over) in [
            ("cost", cents, cents.and_then(|limit| spent.over(limit, 0))),
            ("tokens", tokens, tokens.and_then(|limit| spent.over(0, limit))),
        ] {
            if let (Some(limit), Some(over)) = (limit, over) {
                holds.push(PlanBudgetHold { plan, unit, limit, reason: format!("plan budget ({over})") });
            }
        }
    }
    Ok(holds)
}

/// The use of a plan: its planner and the agents of its cards.
fn plan_spent(conn: &Connection, plan_id: i64) -> Result<Spent, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {SPENT_COLUMNS} FROM agent_sessions s WHERE s.plan_id = ?1 OR s.run_id IN \
         (SELECT r.id FROM runs r JOIN tasks t ON t.id = r.task_id WHERE t.plan_id = ?1 AND t.plan_review = 0) \
         OR s.task_id IN (SELECT id FROM tasks WHERE plan_id = ?1 AND plan_review = 0)"
    ))?;
    let mut spent = stmt.query_row([plan_id], spent_row)?;
    let chat = conn.query_row(
        &format!("SELECT {SPENT_COLUMNS} FROM plan_change_requests s WHERE plan_id = ?1 AND work_secs IS NOT NULL"),
        [plan_id],
        spent_row,
    )?;
    spent.add(&chat);
    Ok(spent)
}

impl Service {
    pub(super) fn sessions(&self, tail: &str, params: impl rusqlite::Params) -> Result<Vec<AgentSession>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!("SELECT {SESSION_COLUMNS} {tail}"))?;
        Ok(stmt.query_map(params, session_row)?.collect::<Result<_, _>>()?)
    }

    /// The conversation that `owner` can continue. `session` can be empty.
    pub fn last_session(&self, owner: SessionOwner) -> Result<Option<AgentSession>, Error> {
        let (column, id) = owner_key(owner);
        let filter = owner_filter(owner);
        let sql = format!(
            "SELECT {SESSION_COLUMNS} WHERE s.{column} = ?1{filter} AND s.closed = 0 ORDER BY s.id DESC LIMIT 1"
        );
        Ok(self.conn.query_row(&sql, [id], session_row).optional()?)
    }

    /// The ended conversation of "Run agent" that the human can continue on the task.
    pub fn task_conversation(&self, task_id: i64) -> Result<Option<AgentSession>, Error> {
        let sql = format!(
            "SELECT {SESSION_COLUMNS} WHERE s.task_id = ?1 AND s.closed = 0 AND s.session <> '' \
             AND s.ended_at IS NOT NULL ORDER BY s.id DESC LIMIT 1"
        );
        Ok(self.conn.query_row(&sql, [task_id], session_row).optional()?)
    }

    /// Saves a new conversation. The older ones of `owner` do not continue anymore.
    pub(crate) fn open_session(
        &mut self,
        owner: SessionOwner,
        agent: &str,
        member: Option<i64>,
        session: &str,
        folder: &Path,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        close_sessions(&tx, owner)?;
        let (column, id) = owner_key(owner);
        let branch = match owner {
            SessionOwner::Task(id) => {
                let task = load_task(&tx, id)?;
                let plan = service_workflow::same_agent_plan(&tx, id)?;
                let name = service_workflow::worktree_name(&task.project, task.number, plan);
                folder.ends_with(Path::new("worktrees").join(&name)).then(|| worktree::branch(&name))
            }
            _ => None,
        };
        let (kind, project) = match owner {
            SessionOwner::Run(_) => {
                (CostKind::Workflow, "SELECT t.project_id FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.id = ?1")
            }
            SessionOwner::Plan(_) | SessionOwner::DraftReview(_) => {
                (CostKind::Plan, "SELECT project_id FROM plans WHERE id = ?1")
            }
            SessionOwner::Task(_) => (CostKind::Task, "SELECT project_id FROM tasks WHERE id = ?1"),
            SessionOwner::Schedule(_) => (
                CostKind::Schedule,
                "SELECT s.project_id FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id WHERE r.id = ?1",
            ),
            // `open_chat` makes it.
            SessionOwner::Chat(_) => {
                return Err(Error::Invalid("a conversation of a project starts with a message".into()));
            }
        };
        tx.execute(
            &format!(
                "INSERT INTO agent_sessions (project_id, kind, {column}, agent, session, folder, created_at, started_at, member_id, \
                 branch) VALUES (({project}), ?2, ?1, ?3, ?4, ?5, ?6, ?6, ?7, ?8)"
            ),
            params![id, kind.key(), agent, session, folder.to_string_lossy(), now(), member, branch],
        )?;
        let session = tx.last_insert_rowid();
        if matches!(owner, SessionOwner::DraftReview(_)) {
            tx.execute("UPDATE agent_sessions SET draft_review = 1 WHERE id = ?1", [session])?;
        }
        record_session(&tx, session)?;
        tx.commit()?;
        Ok(())
    }

    /// The agent starts again in the same conversation.
    pub(crate) fn resume_session(&mut self, id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET started_at = ?1, ended_at = NULL, acp = 0 WHERE id = ?2", [now(), id])?;
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// The run `run` continues the conversation `old` of another owner. `old` keeps its use and
    /// does not continue anymore.
    pub(crate) fn adopt_session(&mut self, old: i64, run: i64) -> Result<(), Error> {
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET closed = 1 WHERE id = ?1", [old])?;
        tx.execute(
            "INSERT INTO agent_sessions (project_id, kind, run_id, agent, session, folder, created_at, started_at, member_id) \
             SELECT project_id, ?1, ?2, agent, session, folder, ?3, ?3, member_id FROM agent_sessions WHERE id = ?4",
            params![CostKind::Workflow.key(), run, now(), old],
        )?;
        record_session(&tx, tx.last_insert_rowid())?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the ID and the use of a conversation. The use replaces the old one, because it counts
    /// from the start of the conversation. The use of the runs before in the same conversation is not
    /// a part of it. The time from the last start to `end` adds to the work
    /// time. A second save with the same `end` adds nothing.
    pub(crate) fn save_session(
        &mut self,
        id: i64,
        session: &str,
        usage: Option<Usage>,
        end: Option<i64>,
        ended: bool,
    ) -> Result<(), Error> {
        let tx = self.write()?;
        let changed = tx.execute(
            "UPDATE agent_sessions SET session = ?1, ended_at = ?2 WHERE id = ?3 AND ended_at IS NULL",
            params![session, ended.then(now), id],
        )?;
        if changed == 0 {
            return Ok(());
        }
        if let Some(u) = usage {
            tx.execute(
                "UPDATE agent_sessions SET input = MAX(0, ?1 - o.input), output = MAX(0, ?2 - o.output), \
                 cache_read = MAX(0, ?3 - o.cache_read), cache_write = MAX(0, ?4 - o.cache_write), \
                 cost = MAX(0, ?5 - o.cost) FROM (SELECT COALESCE(SUM(input), 0) AS input, \
                 COALESCE(SUM(output), 0) AS output, COALESCE(SUM(cache_read), 0) AS cache_read, \
                 COALESCE(SUM(cache_write), 0) AS cache_write, COALESCE(SUM(cost), 0) AS cost \
                 FROM agent_sessions WHERE session = ?7 AND session <> '' AND id < ?6 \
                 AND agent = (SELECT agent FROM agent_sessions WHERE id = ?6)) AS o \
                 WHERE agent_sessions.id = ?6",
                params![u.input, u.output, u.cache_read, u.cache_write, u.cost, id, session],
            )?;
        }
        if let Some(end) = end {
            tx.execute(
                "UPDATE agent_sessions SET work_secs = COALESCE(work_secs, 0) + MAX(0, ?1 - started_at), \
                 started_at = MAX(started_at, ?1) WHERE id = ?2",
                params![end, id],
            )?;
        }
        if ended {
            super::service_plan_change_request::end_session(&tx, id, false)?;
        }
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// The usage limit with this name (`AgentChoice::limit_key`): the time when the agent can start
    /// again. `None`: no limit now.
    pub fn agent_limit(&self, agent: &str) -> Result<Option<i64>, Error> {
        load_limit(&self.conn, agent)
    }

    /// Saves a usage limit. No agent with this name of the limit starts before `until`.
    #[cfg(test)]
    pub(crate) fn set_agent_limit(&mut self, agent: &str, until: i64) -> Result<(), Error> {
        let tx = self.write()?;
        save_limit(&tx, agent, until)?;
        tx.commit()?;
        Ok(())
    }

    /// The use of each run of a card, by the ID of the run.
    pub(super) fn run_spent(&self, task_id: i64) -> Result<HashMap<i64, Spent>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.run_id FROM agent_sessions s JOIN runs r ON r.id = s.run_id \
             WHERE r.task_id = ?1 GROUP BY s.run_id"
        ))?;
        Ok(stmt.query_map([task_id], |r| Ok((r.get(9)?, spent_row(r)?)))?.collect::<Result<_, _>>()?)
    }

    /// The use of each card: its runs and "Run agent". A card with no conversation is not in the map.
    pub fn card_costs(&self) -> Result<HashMap<i64, Spent>, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, COALESCE(r.task_id, s.task_id) AS card FROM agent_sessions s \
             LEFT JOIN runs r ON r.id = s.run_id WHERE card IS NOT NULL GROUP BY card"
        ))?;
        Ok(stmt.query_map([], |r| Ok((r.get(9)?, spent_row(r)?)))?.collect::<Result<_, _>>()?)
    }

    /// The use of one card: its runs and "Run agent".
    pub(super) fn card_spent(&self, task_id: i64) -> Result<Spent, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS} FROM agent_sessions s \
             WHERE s.task_id = ?1 OR s.run_id IN (SELECT id FROM runs WHERE task_id = ?1)"
        ))?;
        Ok(stmt.query_row([task_id], spent_row)?)
    }

    /// The use of all the agents of a project, in the conversations that started at `since` or
    /// later. `None`: all the conversations. `tz` gives the days.
    pub fn project_costs(&self, key: &str, since: Option<i64>, tz: &TimeZone) -> Result<ProjectCosts, Error> {
        let project = find_project(&self.conn, key)?;
        let since = since.unwrap_or(0);
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.kind, s.created_at, t.number, t.title, l.id, l.goal FROM agent_sessions s \
             LEFT JOIN runs r ON r.id = s.run_id LEFT JOIN tasks t ON t.id = COALESCE(r.task_id, s.task_id) \
             LEFT JOIN plans l ON l.id = COALESCE(s.plan_id, t.plan_id) \
             WHERE s.project_id = ?1 AND s.created_at >= ?2 GROUP BY s.id"
        ))?;
        let mut rows = stmt.query(params![project.id, since])?;
        let mut costs = ProjectCosts { agents: self.agent_usage(Some(project.id), since)?, ..Default::default() };
        let mut kinds: HashMap<String, Spent> = HashMap::new();
        let mut days = BTreeMap::new();
        let mut cards: BTreeMap<i64, CardCost> = BTreeMap::new();
        let mut plans: BTreeMap<i64, PlanCost> = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let spent = spent_row(r)?;
            costs.total.add(&spent);
            kinds.entry(r.get(9)?).or_default().add(&spent);
            days.entry(local_date(r.get(10)?, tz)).or_insert_with(Spent::default).add(&spent);
            if let Some(number) = r.get::<_, Option<i64>>(11)? {
                let title = r.get(12)?;
                let new = || CardCost { reference: format!("{key}#{number}"), title, spent: Spent::default() };
                cards.entry(number).or_insert_with(new).spent.add(&spent);
            }
            if let Some(id) = r.get::<_, Option<i64>>(13)? {
                let goal = r.get(14)?;
                plans.entry(id).or_insert_with(|| PlanCost { id, goal, spent: Spent::default() }).spent.add(&spent);
            }
        }
        costs.kinds = CostKind::ALL.into_iter().filter_map(|k| Some((k, *kinds.get(k.key())?))).collect();
        costs.days = days.into_iter().collect();
        costs.cards = cards.into_values().collect();
        costs.cards.sort_by(|a, b| by_cost(&a.spent, &b.spent));
        costs.cards.truncate(TOP_CARDS);
        costs.plans = plans.into_values().collect();
        costs.plans.sort_by(|a, b| by_cost(&a.spent, &b.spent));
        Ok(costs)
    }

    /// The use of a plan: its planner and the agents of its cards.
    pub(super) fn plan_spent(&self, plan_id: i64) -> Result<Spent, Error> {
        plan_spent(&self.conn, plan_id)
    }

    /// The use of each agent CLI in the conversations that started at `since` or later.
    /// No `project`: all the projects.
    pub fn agent_usage(&self, project: Option<i64>, since: i64) -> Result<Vec<AgentUsage>, Error> {
        // A card that comes back belongs to the agent of its last run that is not a review.
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.agent, COUNT(DISTINCT COALESCE(r.task_id, s.task_id)), \
               (SELECT COUNT(*) FROM task_changes c WHERE c.field = 'status' AND c.old_value = 'review' \
                AND c.new_value = 'todo' AND c.created_at >= ?1 \
                AND (?2 IS NULL OR c.task_id IN (SELECT id FROM tasks WHERE project_id = ?2)) AND s.agent = \
                  (SELECT w.agent FROM runs w WHERE w.task_id = c.task_id AND w.rule <> 'review' \
                   AND w.created_at <= c.created_at ORDER BY w.id DESC LIMIT 1)) \
             FROM agent_sessions s LEFT JOIN runs r ON r.id = s.run_id WHERE s.created_at >= ?1 \
               AND (?2 IS NULL OR s.project_id = ?2) \
             GROUP BY s.agent ORDER BY COUNT(*) DESC, s.agent"
        ))?;
        let rows = stmt.query_map(params![since, project], |r| {
            Ok(AgentUsage { agent: r.get(9)?, cards: r.get(10)?, returned: r.get(11)?, spent: spent_row(r)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The conversations that started from `since` to `until`, in the projects that are not archived.
    pub(super) fn spent_between(&self, since: i64, until: i64) -> Result<Spent, Error> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS} FROM agent_sessions s JOIN projects p ON p.id = s.project_id \
             WHERE p.archived = 0 AND s.created_at >= ?1 AND s.created_at < ?2"
        ))?;
        Ok(stmt.query_row([since, until], spent_row)?)
    }

    /// The quality of each agent and model in the cards that were approved at `since` or later. A card
    /// belongs to the agent of its last run that is not a review. The use of each run goes to its own agent
    /// and model. `tag`: only the cards with this tag.
    pub fn project_quality(
        &self,
        key: &str,
        since: Option<i64>,
        tag: Option<&str>,
    ) -> Result<Vec<AgentQuality>, Error> {
        let all = self.quality_by(key, since, tag, ["{run}.agent", "{run}.model"])?;
        let named = |((agent, model), q)| AgentQuality { agent, model, ..q };
        let mut list: Vec<_> = all.into_iter().map(named).collect();
        list.sort_by_key(|q| std::cmp::Reverse((q.approved, q.cards)));
        Ok(list)
    }

    /// The quality of each worker. `worker` has the two SQL texts that identify the worker of the run `{run}`.
    pub(super) fn quality_by(
        &self,
        key: &str,
        since: Option<i64>,
        tag: Option<&str>,
        worker: [&str; 2],
    ) -> Result<BTreeMap<(String, String), AgentQuality>, Error> {
        let project = find_project(&self.conn, key)?;
        let columns = |run: &str| worker.join(", ").replace("{run}", run);
        let (user, author) = (columns("r"), columns("w"));
        let mut used = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, {user}, MAX(r.rule = 'review'), \
               COALESCE(SUM(s.work_secs) FILTER (WHERE s.work_secs > 0 AND s.cost IS NOT NULL), 0), \
               COALESCE(SUM(s.cost) FILTER (WHERE s.work_secs > 0), 0.0) \
             FROM agent_sessions s JOIN runs r ON r.id = s.run_id WHERE r.task_id = ?1 GROUP BY 10, 11"
        ))?;
        // `a.id` is the last approval of the card. A return for a failed check is a failed check, not a return.
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT t.id, {author}, \
               (SELECT COUNT(*) FROM task_changes c WHERE c.task_id = t.id AND c.field = 'status' \
                AND c.old_value = 'review' AND c.new_value = 'todo' AND c.id < a.id \
                AND NOT EXISTS (SELECT 1 FROM task_changes k WHERE k.id = (SELECT MAX(id) FROM task_changes \
                WHERE task_id = t.id AND id < c.id) AND k.field = 'check' AND k.new_value NOT LIKE 'check passed%')), \
               (SELECT COUNT(*) FROM work_log l WHERE l.task_id = t.id AND l.created_at <= a.created_at \
                AND (l.body LIKE 'check failed%' OR l.body LIKE 'check timed out after %')) \
             FROM tasks t JOIN task_changes a ON a.id = (SELECT MAX(id) FROM task_changes WHERE task_id = t.id \
               AND field = 'status' AND old_value = 'review' AND new_value = 'done') \
             JOIN runs w ON w.id = (SELECT MAX(id) FROM runs WHERE task_id = t.id AND rule <> 'review' \
               AND created_at <= a.created_at) \
             WHERE t.project_id = ?1 AND a.created_at >= ?2 AND t.status IN ('done', 'archived') \
               AND (?3 IS NULL OR EXISTS (SELECT 1 FROM task_tags g WHERE g.task_id = t.id AND g.tag = ?3))",
        ))?;
        let mut rows = stmt.query(params![project.id, since.unwrap_or(0), tag])?;
        let mut all: BTreeMap<(String, String), AgentQuality> = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let author: (String, String) = (r.get(1)?, r.get(2)?);
            let mut author_ran = false;
            let mut uses = used.query([r.get::<_, i64>(0)?])?;
            while let Some(u) = uses.next()? {
                let worker = (u.get(9)?, u.get(10)?);
                author_ran |= worker == author;
                let q = all.entry(worker).or_default();
                q.cards += 1;
                q.reviewed += u.get::<_, i64>(11)?;
                q.spent.add(&spent_row(u)?);
                q.timed_secs += u.get::<_, i64>(12)?;
                q.timed_cost += u.get::<_, f64>(13)?;
            }
            let q = all.entry(author).or_default();
            // The author has the card also when no conversation of its runs is saved.
            q.cards += i64::from(!author_ran);
            let returned: i64 = r.get(3)?;
            q.approved += 1;
            q.first_try += i64::from(returned == 0);
            q.returned += returned;
            q.failed_checks += r.get::<_, i64>(4)?;
        }
        Ok(all)
    }

    /// The IDs of the conversations of `agent` that have an owner already.
    pub(crate) fn known_sessions(&self, agent: &str) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare("SELECT session FROM agent_sessions WHERE agent = ?1 AND session <> ''")?;
        Ok(stmt.query_map([agent], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    /// The conversations with no saved end. A run that starts or runs is not in the list, and also not
    /// a conversation whose card, plan or schedule is deleted. The caller checks that the process ended.
    pub fn unfinished_sessions(&self) -> Result<Vec<AgentSession>, Error> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SESSION_COLUMNS} LEFT JOIN runs r ON r.id = s.run_id LEFT JOIN schedule_runs c ON c.id = s.schedule_run_id \
             WHERE s.ended_at IS NULL AND COALESCE(r.state, c.state, '') NOT IN ('starting', 'running') \
             AND (s.kind = 'chat' OR COALESCE(s.run_id, s.plan_id, s.task_id, s.schedule_run_id) IS NOT NULL)"
        ))?;
        Ok(stmt.query_map([], session_row)?.collect::<Result<_, _>>()?)
    }
}
