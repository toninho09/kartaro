//! The columns of a task and the reads of its rows.
//! Doc: docs/data-model/tables-board.md

use super::*;
use crate::filter::open_plan_sql;

pub(super) const TASK_COLUMNS: &str = concat!(
    "t.id, p.key, t.project_id, t.number, t.title, t.description, t.status, t.position, \
     t.priority, t.human_only, t.owner, t.created_by, t.created_at, t.updated_at, \
     (SELECT group_concat(tag, ' ') FROM (SELECT tag FROM task_tags WHERE task_id = t.id ORDER BY tag)), \
     (SELECT group_concat(ref, ' ') FROM (SELECT wp.key || '#' || w.number AS ref FROM task_deps d \
        JOIN tasks w ON w.id = d.waits_on_id JOIN projects wp ON wp.id = w.project_id \
        WHERE d.task_id = t.id ORDER BY wp.key, w.number)), \
     (SELECT count(*) FROM comments c WHERE c.task_id = t.id), \
     t.status_at, t.steps, t.lease_at, \
     (SELECT added || ' ' || removed || ' ' || (check_secs IS NOT NULL) || ' ' || check_state || ' ' || check_note FROM code_rounds WHERE task_id = t.id ORDER BY round DESC LIMIT 1), \
     (SELECT pp.key || '#' || pt.number FROM tasks pt JOIN projects pp ON pp.id = pt.project_id WHERE pt.id = t.parent_id), \
     (SELECT count(*) FROM tasks c WHERE c.parent_id = t.id), \
     (SELECT count(*) FROM tasks c WHERE c.parent_id = t.id AND c.status IN ('done', 'archived')), \
     CASE WHEN t.status = 'doing' THEN (SELECT substr(l.body, 1, 200) FROM work_log l WHERE l.task_id = t.id ORDER BY l.id DESC LIMIT 1) END, \
     t.agent, t.model, t.effort, t.profile, \
     (SELECT group_concat(id, ' ') FROM (SELECT l.id FROM plan_deps d JOIN plans l ON l.id = d.waits_on_id \
        WHERE d.plan_id = t.plan_id AND ",
    open_plan_sql!(),
    " ORDER BY l.id)), \
     t.plan_id, t.member_id, t.reviewers, t.plan_review, \
     (SELECT 'waits for approval of a change to plan #' || c.plan_id || ': ' || pc.reason \
      FROM plan_change_cards c JOIN plan_changes pc USING (plan_id) WHERE c.task_id = t.id \
      AND c.plan_id = t.plan_id AND c.reference = p.key || '#' || t.number)"
);

/// The SQL that gives the board order: status, then position.
pub(super) const BOARD_ORDER: &str = "ORDER BY CASE t.status WHEN 'backlog' THEN 0 WHEN 'todo' THEN 1 WHEN 'doing' THEN 2 \
     WHEN 'awaiting_human' THEN 3 WHEN 'review' THEN 4 WHEN 'done' THEN 5 ELSE 6 END, t.position, t.id";

/// The SQL that gives the order of `sort:`.
pub(super) fn order_sql(order: &Order) -> String {
    let dir = if order.desc { "DESC" } else { "ASC" };
    match order.key {
        SortKey::Updated => format!("ORDER BY t.updated_at {dir}, t.id"),
        SortKey::Created => format!("ORDER BY t.created_at {dir}, t.id"),
        SortKey::Priority => format!("ORDER BY COALESCE(t.priority, 2) {dir}, t.id"),
        SortKey::Id => format!("ORDER BY t.id {dir}"),
    }
}

/// Sorts tasks in Rust with the order of `sort:`.
pub(super) fn sort_tasks(tasks: &mut [Task], order: &Order) {
    tasks.sort_by(|a, b| {
        let mut cmp = match order.key {
            SortKey::Updated => a.updated_at.cmp(&b.updated_at),
            SortKey::Created => a.created_at.cmp(&b.created_at),
            SortKey::Priority => a.effective_priority().cmp(&b.effective_priority()),
            SortKey::Id => a.id.cmp(&b.id),
        };
        if order.desc {
            cmp = cmp.reverse();
        }
        cmp.then(a.id.cmp(&b.id))
    });
}

fn task_from_row(r: &Row) -> rusqlite::Result<Task> {
    let key: String = r.get(1)?;
    let number: i64 = r.get(3)?;
    // The latest code round: `added removed checked state note`, for example `12 3 0 failed check failed (exit 1, 2 s)`.
    let code: Option<String> = r.get(20)?;
    let code: Vec<&str> = code.as_deref().map(|s| s.splitn(5, ' ').collect()).unwrap_or_default();
    let status = r.get_ref(6)?.as_str()?;
    let in_review = status == Status::Review.as_str();
    let split = |v: Option<String>| -> Vec<String> {
        v.map(|s| s.split(' ').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default()
    };
    Ok(Task {
        id: r.get(0)?,
        reference: format!("{key}#{number}"),
        project: key,
        project_id: r.get(2)?,
        number,
        title: r.get(4)?,
        description: r.get(5)?,
        status: Status::parse(status).unwrap_or(Status::Todo),
        position: r.get(7)?,
        priority: r.get::<_, Option<i64>>(8)?.map(|p| p as u8),
        human: r.get(9)?,
        owner: r.get(10)?,
        created_by: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
        tags: split(r.get(14)?),
        waits_on: split(r.get(15)?),
        waits_on_plans: split(r.get(29)?).iter().filter_map(|id| id.parse().ok()).collect(),
        steps: r.get::<_, String>(18).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
        plan: r.get(30)?,
        waiting: false,
        comments: r.get(16)?,
        status_at: r.get(17)?,
        lease_at: r.get(19)?,
        code_stat: match code[..] {
            [added, removed, ..] => added.parse().ok().zip(removed.parse().ok()),
            _ => None,
        },
        checked: code.get(2) == Some(&"1"),
        check: match code[..] {
            [_, _, _, state, note] => RoundCheck::from_db(state, note),
            _ => None,
        }
        .filter(|c| in_review || matches!(c, RoundCheck::Failed(_))),
        parent: r.get(21)?,
        children: (r.get(23)?, r.get(22)?),
        last_log: r.get(24)?,
        agent: match r.get(25)? {
            Some(agent) => Some(AgentChoice {
                agent,
                model: r.get(26)?,
                effort: r.get(27)?,
                profile: r.get(28)?,
                member: r.get(31)?,
            }),
            None => None,
        },
        reviewers: match r.get::<_, Option<String>>(32)? {
            Some(text) => Some(serde_json::from_str(&text).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(32, rusqlite::types::Type::Text, Box::new(e))
            })?),
            None => None,
        },
        plan_review: r.get(33)?,
        plan_change_hold: r.get(34)?,
    })
}

/// The waiting flag uses one extra column so the main column list stays simple.
pub(super) fn select_tasks(where_sql: &str, order: &str) -> String {
    format!(
        "SELECT {TASK_COLUMNS}, {WAITING_SQL} FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE {where_sql} {order}"
    )
}

pub(super) fn state_row(r: &Row) -> rusqlite::Result<TaskState> {
    let status = r.get_ref(1)?.as_str()?;
    Ok(TaskState {
        reference: r.get(0)?,
        status: Status::parse(status)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e)))?,
        owner: r.get(2)?,
        lease_at: r.get(3)?,
        checking: r.get(4)?,
    })
}

pub(super) fn task_row(r: &Row) -> rusqlite::Result<Task> {
    let mut t = task_from_row(r)?;
    t.waiting = r.get(35)?;
    Ok(t)
}

/// The values of the first column that `sql` selects. `sql` has one `i64` parameter.
pub(super) fn column<T: rusqlite::types::FromSql>(conn: &Connection, sql: &str, id: i64) -> Result<Vec<T>, Error> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([id], |r| r.get::<_, T>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub(super) fn priority_text(priority: Option<u8>) -> String {
    priority.map_or_else(|| "none".to_string(), |p| format!("P{p}"))
}

pub(super) fn owner_text(owner: Option<&str>) -> String {
    owner.unwrap_or("none").to_string()
}

pub(super) fn tags_text(tags: &[String]) -> String {
    if tags.is_empty() { "none".to_string() } else { tags.join(", ") }
}
