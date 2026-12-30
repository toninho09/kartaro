//! The work of the members of a team, with its cost and its quality.
//! Doc: docs/business-rules/projects/team.md

use super::service_session::{SPENT_COLUMNS, spent_row};
use super::service_team::find_member;
use super::*;
use crate::usage::{AgentQuality, CostKind, Spent};
use crate::{RuleKind, RunState};

/// What a member works on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkOwner {
    /// A run of the workflow on the card with this reference.
    Run(String, RuleKind),
    /// "Run agent" on the card with this reference.
    Task(String),
    /// The conversation of the planner of this plan.
    Plan(i64),
    /// A start of this schedule.
    Schedule(i64),
    /// A conversation of the project.
    Chat(i64),
}

/// One run or one conversation of a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberWork {
    pub owner: WorkOwner,
    /// The title of the card or of the conversation, the goal of the plan or the name of the schedule.
    pub title: String,
    pub state: RunState,
    pub started_at: i64,
    /// `None`: the work continues, or the conversation is open and waits for a message.
    pub ended_at: Option<i64>,
}

/// The work of a member.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberWorks {
    /// Newest first.
    pub current: Vec<MemberWork>,
    /// The last one that ended is first.
    pub recent: Vec<MemberWork>,
}

/// The columns: the kind, the reference of the card, the ID, the rule, the title, the state, the start, the end.
/// The runs and the starts of a schedule have their own table, so their conversations are not here. A
/// schedule that makes a card is no work: the run of the card is. The prompt of that start is empty.
const WORK: &str = "\
    SELECT 'run' AS kind, p.key || '#' || t.number AS reference, r.id AS id, r.rule AS rule, t.title AS title, \
      r.state AS state, r.started_at AS started, r.ended_at AS ended \
    FROM runs r JOIN tasks t ON t.id = r.task_id JOIN projects p ON p.id = t.project_id WHERE r.member_id = ?1 \
    UNION ALL \
    SELECT 'schedule', NULL, s.id, '', s.name, r.state, COALESCE(r.started_at, r.created_at), r.ended_at \
    FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id \
    WHERE r.member_id = ?1 AND r.prompt <> '' AND r.state <> 'skipped' \
    UNION ALL \
    SELECT s.kind, p.key || '#' || t.number, COALESCE(s.plan_id, s.id), '', COALESCE(t.title, l.goal, s.title), \
      CASE WHEN s.ended_at IS NULL AND s.turn <> 'idle' THEN 'running' ELSE 'done' END, s.started_at, s.ended_at \
    FROM agent_sessions s LEFT JOIN tasks t ON t.id = s.task_id LEFT JOIN projects p ON p.id = t.project_id \
      LEFT JOIN plans l ON l.id = s.plan_id \
    WHERE s.member_id = ?1 AND ((s.kind = 'task' AND t.id IS NOT NULL) OR (s.kind = 'plan' AND l.id IS NOT NULL) \
      OR (s.kind = 'chat' AND s.closed = 0))";

fn work_row(r: &Row) -> rusqlite::Result<MemberWork> {
    let bad = |e: Error| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e));
    let kind: String = r.get(0)?;
    let owner = if kind == CostKind::Workflow.key() {
        WorkOwner::Run(r.get(1)?, RuleKind::parse(&r.get::<_, String>(3)?).map_err(bad)?)
    } else if kind == CostKind::Task.key() {
        WorkOwner::Task(r.get(1)?)
    } else if kind == CostKind::Plan.key() {
        WorkOwner::Plan(r.get(2)?)
    } else if kind == CostKind::Schedule.key() {
        WorkOwner::Schedule(r.get(2)?)
    } else {
        WorkOwner::Chat(r.get(2)?)
    };
    Ok(MemberWork {
        owner,
        title: r.get(4)?,
        state: RunState::parse(&r.get::<_, String>(5)?).map_err(bad)?,
        started_at: r.get(6)?,
        ended_at: r.get(7)?,
    })
}

impl Service {
    /// The work that a member does now, and the last `limit` works before it.
    pub fn member_work(&self, member: i64, limit: usize) -> Result<MemberWorks, Error> {
        find_member(&self.conn, member)?;
        let read = |tail: &str, limit: i64| -> Result<Vec<MemberWork>, Error> {
            let mut stmt = self.conn.prepare_cached(&format!("SELECT * FROM ({WORK}) WHERE {tail} LIMIT ?2"))?;
            Ok(stmt.query_map([member, limit], work_row)?.collect::<Result<_, _>>()?)
        };
        Ok(MemberWorks {
            current: read(&format!("state IN {ACTIVE_RUNS} ORDER BY started DESC, id DESC"), -1)?,
            recent: read(
                &format!("state NOT IN {ACTIVE_RUNS} ORDER BY COALESCE(ended, started) DESC, id DESC"),
                limit as i64,
            )?,
        })
    }

    /// The use of each member of a project, in the conversations that started at `since` or later.
    pub fn member_costs(&self, key: &str, since: Option<i64>) -> Result<HashMap<i64, Spent>, Error> {
        let project = find_project(&self.conn, key)?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.member_id FROM agent_sessions s \
             WHERE s.project_id = ?1 AND s.created_at >= ?2 AND s.member_id IS NOT NULL GROUP BY s.member_id"
        ))?;
        let rows = stmt.query_map([project.id, since.unwrap_or(0)], |r| Ok((r.get(9)?, spent_row(r)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The quality of each member, with the rules of `project_quality`. `agent` and `model` are empty.
    pub fn member_quality(&self, key: &str, since: Option<i64>) -> Result<HashMap<i64, AgentQuality>, Error> {
        let all = self.quality_by(key, since, None, ["COALESCE({run}.member_id, '') || ''", "''"])?;
        // The work with no member has an empty key.
        Ok(all.into_iter().filter_map(|((id, _), q)| Some((id.parse().ok()?, q))).collect())
    }

    /// The number of notes of each member of a project that has notes.
    pub fn member_note_counts(&self, key: &str) -> Result<HashMap<i64, usize>, Error> {
        let project = find_project(&self.conn, key)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT n.member_id, COUNT(*) FROM member_notes n JOIN team_members m ON m.id = n.member_id \
             WHERE m.project_id = ?1 GROUP BY n.member_id",
        )?;
        let rows = stmt.query_map([project.id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
