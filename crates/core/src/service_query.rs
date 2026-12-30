//! The reads of the board: the lists, the inbox and the activity.
//! Doc: docs/business-rules/tasks/details.md

use super::service_session::{SPENT_COLUMNS, spent_row};
use super::*;
use crate::schedule::local_date;
use jiff::tz::TimeZone;

impl Service {
    /// The tags in use in the project `project_id`, or in all visible projects when `None`.
    pub fn tags(&self, project_id: Option<i64>) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT g.tag FROM task_tags g
             JOIN tasks t ON t.id = g.task_id
             JOIN projects p ON p.id = t.project_id
             WHERE (?1 IS NULL OR t.project_id = ?1) AND (?1 IS NOT NULL OR p.archived = 0)
             ORDER BY g.tag",
        )?;
        let rows = stmt.query_map([project_id], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<String>, _>>()?)
    }

    /// The owners in use in the project `project_id`, or in all visible projects when `None`.
    pub fn owners(&self, project_id: Option<i64>) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT t.owner FROM tasks t
             JOIN projects p ON p.id = t.project_id
             WHERE t.owner IS NOT NULL
               AND (?1 IS NULL OR t.project_id = ?1)
               AND (?1 IS NOT NULL OR p.archived = 0)
             ORDER BY t.owner",
        )?;
        let rows = stmt.query_map([project_id], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// The agent names of the board: owners and authors with kind `agent`, without repetition
    /// and without the human.
    pub fn agents(&self) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT name FROM (
               SELECT DISTINCT owner AS name FROM tasks WHERE owner IS NOT NULL AND owner <> 'human'
               UNION
               SELECT DISTINCT author AS name FROM comments WHERE author_kind = 'agent' AND author <> 'human'
               UNION
               SELECT DISTINCT actor_name AS name FROM task_changes WHERE actor_kind = 'agent' AND actor_name <> 'human'
               UNION
               SELECT DISTINCT author AS name FROM work_log WHERE author_kind = 'agent' AND author <> 'human'
             ) ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn task(&self, reference: &str) -> Result<Task, Error> {
        find_task(&self.conn, reference)
    }

    /// Loads a task by its row ID, for example from an event.
    pub fn task_by_id(&self, id: i64) -> Result<Option<Task>, Error> {
        match load_task(&self.conn, id) {
            Ok(t) => Ok(Some(t)),
            Err(Error::Db(rusqlite::Error::QueryReturnedNoRows)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The tasks whose `waiting` or count of subtasks can change when the task `id` changes:
    /// the tasks that wait on it, its parent, and the cards of the plans that wait for its plan.
    pub fn linked_tasks(&self, id: i64) -> Result<Vec<i64>, Error> {
        let sql = "SELECT task_id FROM task_deps WHERE waits_on_id = ?1
                   UNION SELECT parent_id FROM tasks WHERE id = ?1 AND parent_id IS NOT NULL
                   UNION SELECT w.id FROM tasks t JOIN plan_deps d ON d.waits_on_id = t.plan_id
                         JOIN tasks w ON w.plan_id = d.plan_id WHERE t.id = ?1";
        column(&self.conn, sql, id)
    }

    /// Returns the results of the finished cards in `waits_on`.
    /// The author of a card is the actor of its first code round. A card without a round has the owner.
    pub fn dependency_results(&self, task_id: i64) -> Result<Vec<DependencyResult>, Error> {
        const COMMENT_BYTES: usize = 1024;
        const COMMIT_LIMIT: i64 = 10;
        let mut dependencies = self.conn.prepare_cached(
            "SELECT t.id, p.key || '#' || t.number, t.title,
                    coalesce((SELECT r.author_kind FROM code_rounds r WHERE r.task_id = t.id ORDER BY r.round LIMIT 1),
                             'agent'),
                    coalesce((SELECT r.author FROM code_rounds r WHERE r.task_id = t.id ORDER BY r.round LIMIT 1), t.owner),
                    (SELECT r.created_at FROM code_rounds r WHERE r.task_id = t.id ORDER BY r.round LIMIT 1),
                    (SELECT r.id FROM code_rounds r WHERE r.task_id = t.id ORDER BY r.round DESC LIMIT 1)
             FROM task_deps d JOIN tasks t ON t.id = d.waits_on_id JOIN projects p ON p.id = t.project_id
             WHERE d.task_id = ?1 AND t.status IN ('done', 'archived') ORDER BY p.key, t.number",
        )?;
        // The last comment of the author at or before `?4`. Review comments, line notes and questions do not count.
        let mut last_comment = self.conn.prepare_cached(
            "SELECT c.id, c.body FROM comments c
             WHERE c.task_id = ?1 AND c.author_kind = ?2 AND c.author = ?3 AND c.kind = 'note' AND c.path IS NULL
             AND c.body NOT LIKE 'Review: approve' || char(10, 10) || '%'
             AND c.body NOT LIKE 'Review: changes' || char(10, 10) || '%'
             AND c.created_at <= ?4 ORDER BY c.id DESC LIMIT 1",
        )?;
        // The last comment of the author of the card `id` at or before `time`, with its ID.
        let mut comment =
            |id: i64, kind: &str, author: Option<&str>, time: i64| -> Result<Option<(i64, DependencyComment)>, Error> {
                let row: Option<(i64, String)> = last_comment
                    .query_row(params![id, kind, author, time], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                Ok(row.map(|(id, body)| {
                    let cut = body.len() > COMMENT_BYTES;
                    let mut body = body;
                    body.truncate(body.floor_char_boundary(COMMENT_BYTES));
                    (id, DependencyComment { body, cut })
                }))
            };
        let mut round_commits = self.conn.prepare_cached(
            "SELECT substr(sha, 1, 7), subject, count(*) OVER () FROM code_commits
             WHERE round_id = ?1 ORDER BY ord LIMIT ?2",
        )?;
        let mut rows = dependencies.query([task_id])?;
        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let kind: String = row.get(3)?;
            let author: Option<String> = row.get(4)?;
            let first_round: Option<i64> = row.get(5)?;
            let round: Option<i64> = row.get(6)?;
            let author = author.as_deref();
            // The summary of the work is the last comment before the first code round.
            // A card without code gives its last comment as the work summary.
            let work_summary = comment(id, &kind, author, first_round.unwrap_or(i64::MAX))?;
            let last = comment(id, &kind, author, i64::MAX)?;
            // The last comment is in the result when it is another comment.
            // Without a work summary, the last comment is the only comment in the result.
            let last_comment = match (&work_summary, last) {
                (None, Some((_, c))) => Some(c),
                (Some((summary, _)), Some((id, c))) if summary != &id => Some(c),
                _ => None,
            };
            let mut commits = Vec::new();
            let mut commits_more = 0;
            if let Some(round) = round {
                let mut entries = round_commits.query(params![round, COMMIT_LIMIT])?;
                while let Some(entry) = entries.next()? {
                    commits.push((entry.get(0)?, entry.get(1)?));
                    commits_more = (entry.get::<_, i64>(2)? - COMMIT_LIMIT).max(0);
                }
            }
            results.push(DependencyResult {
                reference: row.get(1)?,
                title: row.get(2)?,
                work_summary: work_summary.map(|(_, c)| c),
                last_comment,
                commits,
                commits_more,
            });
        }
        Ok(results)
    }

    pub fn task_detail(&self, reference: &str) -> Result<TaskDetail, Error> {
        let task = self.task(reference)?;
        let comment_list = load_comments(&self.conn, task.id)?;
        let blocks = load_blocks(&self.conn, task.id)?;
        let changes = load_changes(&self.conn, task.id)?;
        let logs = load_logs(&self.conn, task.id)?;
        let attachments = load_attachments(&self.conn, task.id, &self.files)?;
        let rounds = load_rounds(&self.conn, task.id, &self.files)?;
        let subtasks = if task.children.1 > 0 {
            self.list_tasks(Some(task.project_id), &format!("parent:{}", task.reference), None)?
        } else {
            Vec::new()
        };
        let runs = self.runs(task.id)?;
        let plan = service_plan::load_plan_context(&self.conn, task.id)?;
        let spent = self.run_spent(task.id)?;
        let total_spent = self.card_spent(task.id)?;
        let conversation = self.last_session(crate::SessionOwner::Task(task.id))?;
        let issue = self.issue_link(task.id)?;
        let mut request = self.request(crate::RequestOf::Card(task.id))?;
        if let (None, Some(plan)) = (&request, &plan) {
            request = self.request(crate::RequestOf::Plan(plan.id))?;
        }
        Ok(TaskDetail {
            issue,
            request,
            task,
            comment_list,
            blocks,
            changes,
            logs,
            attachments,
            rounds,
            subtasks,
            runs,
            plan,
            spent,
            total_spent,
            conversation,
        })
    }

    /// The open questions of the agents, newest question first. `project_id = None` means all projects.
    /// A task is in the list only when it waits for a decision and its question has no answer.
    /// `query` is the search syntax, for example a word of the title.
    pub fn inbox(&self, project_id: Option<i64>, query: &str) -> Result<Vec<InboxItem>, Error> {
        // Alone, a query with `OR` at its start or its end is an error. With the status term, it is not.
        Filter::parse(query)?;
        let tasks = self.list_tasks(project_id, &format!("status:awaiting_human {query}"), None)?;
        let mut items = Vec::new();
        if tasks.is_empty() {
            return Ok(items);
        }
        // One query loads the questions and the answers of all the tasks.
        let marks = vec!["?"; tasks.len()].join(",");
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COMMENT_COLUMNS} WHERE c.task_id IN ({marks}) AND c.kind IN ('question', 'answer') ORDER BY c.id"
        ))?;
        let ids = tasks.iter().map(|t| t.id);
        let rows = stmt.query_map(params_from_iter(ids), |r| Ok((comment_row(r)?, r.get::<_, i64>(14)?)))?;
        let mut by_task: HashMap<i64, Vec<Comment>> = HashMap::new();
        for row in rows {
            let (comment, task_id) = row?;
            by_task.entry(task_id).or_default().push(comment);
        }
        for task in tasks {
            let comments = by_task.remove(&task.id).unwrap_or_default();
            if let Some(question) = open_question(task.status, &comments) {
                items.push(InboxItem { task, question: question.clone() });
            }
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.question.id));
        Ok(items)
    }

    /// What waits for the human in each project that is not archived, by the ID of the project
    /// A project where nothing waits is not in the map. It loads no task or comment.
    pub fn attention(&self) -> Result<HashMap<i64, Attention>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.project_id, count(*) FILTER (WHERE t.status = 'awaiting_human'),
                    count(*) FILTER (WHERE t.status = 'review')
             FROM tasks t JOIN projects p ON p.id = t.project_id
             WHERE p.archived = 0 AND (t.status = 'review' OR (t.status = 'awaiting_human'
               AND EXISTS (
                 SELECT 1 FROM comments q
                 WHERE q.task_id = t.id AND q.kind = 'question'
                   AND q.id = (SELECT MAX(id) FROM comments WHERE task_id = t.id AND kind = 'question')
                   AND q.data IS NOT NULL AND q.data != '[]'
                   AND NOT EXISTS (
                     SELECT 1 FROM comments a WHERE a.task_id = t.id AND a.kind = 'answer' AND a.id > q.id
                   )
               )))
             GROUP BY t.project_id",
        )?;
        let rows = stmt.query_map([], |r| {
            let (questions, reviews): (i64, i64) = (r.get(1)?, r.get(2)?);
            Ok((r.get(0)?, Attention { questions: questions as usize, reviews: reviews as usize }))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The state of each project that is not archived, by the ID of the project. `days` has the work from
    /// `since`, by the day in `tz`.
    // "All projects" opens the overview page with one card for each project.
    pub fn overview(&self, since: i64, tz: &TimeZone) -> Result<HashMap<i64, ProjectOverview>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT p.id, count(*) FILTER (WHERE t.status = 'todo'), count(*) FILTER (WHERE t.status = 'doing'),
                    max(max(t.created_at,
                      COALESCE((SELECT MAX(created_at) FROM task_changes WHERE task_id = t.id), 0),
                      COALESCE((SELECT MAX(created_at) FROM comments WHERE task_id = t.id), 0),
                      COALESCE((SELECT MAX(created_at) FROM work_log WHERE task_id = t.id), 0)))
             FROM projects p LEFT JOIN tasks t ON t.project_id = p.id WHERE p.archived = 0 GROUP BY p.id",
        )?;
        let rows = stmt.query_map([], |r| {
            let (todo, doing): (i64, i64) = (r.get(1)?, r.get(2)?);
            let (todo, doing) = (todo as usize, doing as usize);
            Ok((r.get(0)?, ProjectOverview { todo, doing, last_activity: r.get(3)?, ..Default::default() }))
        })?;
        let mut all: HashMap<i64, ProjectOverview> = rows.collect::<Result<_, _>>()?;

        let mut stmt = self.conn.prepare_cached(
            "SELECT l.project_id, l.id, l.goal, sum(t.status IN ('done', 'archived')), count(*)
             FROM plans l JOIN tasks t ON t.plan_id = l.id AND t.plan_review = 0
             WHERE l.state = 'approved' AND l.archived_at IS NULL GROUP BY l.id
             HAVING sum(t.status NOT IN ('done', 'archived')) > 0 ORDER BY l.id DESC",
        )?;
        let plans = stmt.query_map([], |r| {
            let (done, total): (i64, i64) = (r.get(3)?, r.get(4)?);
            let plan = PlanCount { id: r.get(1)?, goal: r.get(2)?, done: done as usize, total: total as usize };
            Ok((r.get::<_, i64>(0)?, plan))
        })?;
        for row in plans {
            let (project, plan) = row?;
            if let Some(p) = all.get_mut(&project) {
                p.plans.push(plan);
            }
        }

        let mut stmt = self.conn.prepare_cached(
            "SELECT t.project_id, max(c.created_at) FROM task_changes c JOIN tasks t ON t.id = c.task_id
             WHERE c.field = 'status' AND c.new_value = 'done' AND c.created_at >= ?1
               AND t.status IN ('done', 'archived') GROUP BY t.id",
        )?;
        for row in stmt.query_map([since], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)))? {
            let (project, at) = row?;
            if let Some(p) = all.get_mut(&project) {
                p.days.entry(local_date(at, tz)).or_default().done += 1;
            }
        }

        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SPENT_COLUMNS}, s.project_id, s.created_at FROM agent_sessions s \
             WHERE s.project_id IS NOT NULL AND s.created_at >= ?1 GROUP BY s.id"
        ))?;
        for row in stmt.query_map([since], |r| Ok((r.get::<_, i64>(9)?, r.get(10)?, spent_row(r)?)))? {
            let (project, at, spent) = row?;
            if let Some(p) = all.get_mut(&project) {
                p.days.entry(local_date(at, tz)).or_default().spent.add(&spent);
            }
        }
        Ok(all)
    }

    /// The finished cards, the approved plans and the failures of all visible projects from `since`, newest
    /// first. The cards of a plan start at its approval, thus the first one gives the time.
    // The overview page reads this activity feed.
    pub fn overview_events(&self, since: i64, limit: usize) -> Result<Vec<OverviewEvent>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.at, e.kind, p.key, e.number, e.plan, e.title, e.detail FROM (
               SELECT max(c.created_at) AS at, 'done' AS kind, t.project_id AS project, t.number AS number,
                      NULL AS plan, t.title AS title, '' AS detail
               FROM task_changes c JOIN tasks t ON t.id = c.task_id
               WHERE c.field = 'status' AND c.new_value = 'done' AND c.created_at >= ?1
                 AND t.status IN ('done', 'archived') GROUP BY t.id
               UNION ALL
               SELECT min(t.created_at), 'plan', l.project_id, NULL, l.id, l.goal, ''
               FROM plans l JOIN tasks t ON t.plan_id = l.id AND t.plan_review = 0
               WHERE l.state = 'approved' GROUP BY l.id HAVING min(t.created_at) >= ?1
               UNION ALL
               SELECT r.ended_at, 'failed', t.project_id, t.number, NULL, t.title, r.reason
               FROM runs r JOIN tasks t ON t.id = r.task_id WHERE r.state = 'failed' AND r.ended_at >= ?1
               UNION ALL
               SELECT r.ended_at, 'failed', s.project_id, t.number, NULL, s.name, r.reason
               FROM schedule_runs r JOIN schedules s ON s.id = r.schedule_id LEFT JOIN tasks t ON t.id = r.task_id
               WHERE r.state = 'failed' AND r.ended_at >= ?1
             ) e JOIN projects p ON p.id = e.project WHERE p.archived = 0 ORDER BY e.at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit as i64], |r| {
            let project: String = r.get(2)?;
            Ok(OverviewEvent {
                at: r.get(0)?,
                kind: match r.get::<_, String>(1)?.as_str() {
                    "done" => OverviewEventKind::Finished,
                    "plan" => OverviewEventKind::PlanApproved,
                    _ => OverviewEventKind::Failed,
                },
                reference: r.get::<_, Option<i64>>(3)?.map(|n| format!("{project}#{n}")),
                project,
                plan: r.get(4)?,
                title: r.get(5)?,
                detail: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Marks the task as seen by the human. The unread dot goes out.
    pub fn mark_seen(&mut self, reference: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        tx.execute("UPDATE tasks SET seen_at = ?1 WHERE id = ?2", params![now(), task.id])?;
        record(&tx, "seen", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// The IDs of the tasks with unseen agent changes, comments, or work log lines.
    pub fn unread(&self, project_id: i64) -> Result<HashSet<i64>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.id FROM tasks t
             WHERE t.project_id = ?1 AND (
               EXISTS (SELECT 1 FROM task_changes c
                       WHERE c.task_id = t.id AND c.actor_kind = 'agent'
                         AND (t.seen_at IS NULL OR c.created_at > t.seen_at))
               OR EXISTS (SELECT 1 FROM comments m
                          WHERE m.task_id = t.id AND m.author_kind = 'agent'
                            AND (t.seen_at IS NULL OR m.created_at > t.seen_at))
               OR EXISTS (SELECT 1 FROM work_log l
                          WHERE l.task_id = t.id AND l.author_kind = 'agent'
                            AND (t.seen_at IS NULL OR l.created_at > t.seen_at))
             )",
        )?;
        let rows = stmt.query_map([project_id], |r| r.get::<_, i64>(0))?;
        Ok(rows.collect::<Result<HashSet<_>, _>>()?)
    }

    /// The recent activity of the agents: changes and comments, newest first.
    /// `project_id = None` means all projects.
    pub fn activity(&self, project_id: Option<i64>, limit: usize) -> Result<Vec<ActivityItem>, Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT kind, reference, project, title, author, field, old_value, new_value, status, created_at
             FROM (
               SELECT CASE WHEN c.field = 'status' THEN 'moved' ELSE 'changed' END AS kind,
                      p.key || '#' || t.number AS reference, p.key AS project, t.title,
                      c.actor_name AS author, c.field AS field, c.old_value, c.new_value,
                      t.status AS status, c.created_at, c.id AS source_id
               FROM task_changes c JOIN tasks t ON t.id = c.task_id JOIN projects p ON p.id = t.project_id
               WHERE c.actor_kind = 'agent' AND (?2 IS NULL OR t.project_id = ?2)
               UNION ALL
               SELECT CASE m.kind WHEN 'question' THEN 'question' WHEN 'answer' THEN 'answer' ELSE 'comment' END,
                      p.key || '#' || t.number, p.key, t.title,
                      m.author, '' AS field, '' AS old_value, '' AS new_value,
                      t.status, m.created_at, m.id
               FROM comments m JOIN tasks t ON t.id = m.task_id JOIN projects p ON p.id = t.project_id
               WHERE m.author_kind = 'agent' AND (?2 IS NULL OR t.project_id = ?2)
             )
             ORDER BY created_at DESC, source_id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64, project_id], |r| {
            let status: String = r.get(8)?;
            Ok(ActivityItem {
                kind: r.get(0)?,
                reference: r.get(1)?,
                project: r.get(2)?,
                title: r.get(3)?,
                author: r.get(4)?,
                field: r.get(5)?,
                old_value: r.get(6)?,
                new_value: r.get(7)?,
                status: Status::parse(&status).unwrap_or(Status::Todo),
                created_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Lists tasks that match `query`. `project_id = None` means all projects.
    /// The order is board order (status, then position), or the `sort:` order of the query.
    /// `limit` is the maximum number of tasks.
    // With no limit, the rows sort in Rust; with a limit, SQLite sorts and cuts (A-07).
    pub fn list_tasks(&self, project_id: Option<i64>, query: &str, limit: Option<usize>) -> Result<Vec<Task>, Error> {
        if limit == Some(0) {
            return Err(Error::Invalid("limit must be 1 or more".into()));
        }
        let filter = self.task_filter(project_id, query)?;
        // SQLite sorts only when it must cut the list. Its sort buffer costs more than a sort here.
        let sql_order = if limit.is_some() {
            match &filter.order {
                Some(order) => order_sql(order),
                None => BOARD_ORDER.to_string(),
            }
        } else {
            String::new()
        };
        // SQLite takes a signed 64-bit limit.
        let limit = limit.map(|n| format!(" LIMIT {}", n.min(i64::MAX as usize))).unwrap_or_default();
        let mut stmt = self.conn.prepare(&format!("{}{limit}", select_tasks(&filter.sql, &sql_order)))?;
        let rows = stmt.query_map(params_from_iter(filter.params.iter()), task_row)?;
        let mut tasks = rows.collect::<Result<Vec<_>, _>>()?;
        if sql_order.is_empty() {
            match &filter.order {
                Some(order) => sort_tasks(&mut tasks, order),
                // The board order ends with the id, as `BOARD_ORDER`.
                None => tasks.sort_by(|a, b| {
                    a.status
                        .index()
                        .cmp(&b.status.index())
                        .then(a.position.total_cmp(&b.position))
                        .then(a.id.cmp(&b.id))
                }),
            }
        }
        Ok(tasks)
    }

    /// Returns the number of tasks that match `query`. `project_id = None` means all projects.
    pub fn count_tasks(&self, project_id: Option<i64>, query: &str) -> Result<usize, Error> {
        let filter = self.task_filter(project_id, query)?;
        let sql = format!("SELECT count(*) FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {}", filter.sql);
        let count: i64 = self.conn.query_row(&sql, params_from_iter(filter.params.iter()), |r| r.get(0))?;
        Ok(count as usize)
    }

    /// The filter of a task list: the tasks that match `query`, in one project when `project_id` is set.
    /// Without a project, the tasks of archived projects are left out.
    pub(super) fn task_filter(&self, project_id: Option<i64>, query: &str) -> Result<Filter, Error> {
        let mut filter = Filter::parse(query)?;
        // With a limit, a list needs its project. `find_project` checks the project of an ID.
        if project_id.is_none() {
            check_scope(&self.conn, None)?;
        }
        if let Some(pid) = project_id {
            filter.params.push(pid.into());
            filter.sql = format!("t.project_id = ?{} AND ({})", filter.params.len(), filter.sql);
        } else {
            filter.sql = format!("p.archived = 0 AND ({})", filter.sql);
        }
        Ok(filter)
    }

    /// The state of each open task in a project that is not archived, for the sounds of the
    /// GUI. It reads no title, description or tag, so it costs less than `list_tasks`.
    pub fn open_task_states(&self) -> Result<Vec<TaskState>, Error> {
        let filter = self.task_filter(None, "is:open")?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT p.key || '#' || t.number, t.status, t.owner, t.lease_at, \
             t.status = 'review' AND COALESCE((SELECT check_state FROM code_rounds WHERE task_id = t.id \
             ORDER BY round DESC LIMIT 1), '') = 'pending' \
             FROM tasks t JOIN projects p ON p.id = t.project_id WHERE {}",
            filter.sql
        ))?;
        let rows = stmt.query_map(params_from_iter(filter.params.iter()), state_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
