//! The changes of a task.
//! Doc: docs/business-rules/tasks/details.md

use super::*;

impl Service {
    /// Changes a task and adds an optional comment in one transaction. The owner agent can move its card out of `awaiting_human`; the question stays without an answer.
    pub fn update_task(&mut self, actor: &Actor, reference: &str, up: TaskUpdate) -> Result<Task, Error> {
        self.update_task_with_files(actor, reference, up, &[])
    }

    /// Adds the tag to the task when `on` is `true`, or removes it. The tag has the same clean-up
    /// as in `update_task`. The read of the tags and the write are in one transaction, so a
    /// change of the tags that starts at the same time is not lost. When the task has the tag
    /// already (or does not have it), the task does not change and no event is recorded.
    // The Tag action changes one card in one transaction.
    pub fn toggle_tag(&mut self, actor: &Actor, reference: &str, tag: &str, on: bool) -> Result<Task, Error> {
        let mut cleaned = clean_tags(&[tag.to_string()]);
        if cleaned.len() != 1 {
            return Err(Error::Invalid("give one tag".into()));
        }
        let tag = cleaned.swap_remove(0);
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let mut tags = task.tags.clone();
        if on {
            tags.push(tag);
        } else {
            tags.retain(|t| t != &tag);
        }
        tags.sort();
        tags.dedup();
        let task = if tags == task.tags {
            task
        } else {
            let up = TaskUpdate { tags: Some(tags), ..Default::default() };
            update_task_tx(&tx, actor, reference, up)?
        };
        tx.commit()?;
        Ok(task)
    }

    /// The current task and the ID of its last status change, in one read.
    pub fn status_checkpoint(&self, reference: &str) -> Result<(Task, i64), Error> {
        let tx = self.conn.unchecked_transaction()?;
        let task = find_task(&tx, reference)?;
        let cursor = tx.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM task_changes WHERE task_id = ?1 AND field = 'status'",
            [task.id],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok((task, cursor))
    }

    /// The target status of the first change after the checkpoint.
    pub fn status_after(&self, task_id: i64, cursor: i64) -> Result<Option<Status>, Error> {
        let status: Option<String> = self.conn.query_row(
            "SELECT new_value FROM task_changes WHERE task_id = ?1 AND id > ?2 AND field = 'status' ORDER BY id LIMIT 1",
            params![task_id, cursor], |row| row.get(0),
        ).optional()?;
        status.as_deref().map(Status::parse).transpose()
    }

    /// Places a card before another card, or at the end of its project column.
    pub fn place_task(&mut self, reference: &str, status: Status, before: Option<&str>) -> Result<Task, Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        let anchor = before.map(|reference| find_task(&tx, reference)).transpose()?;
        if anchor.as_ref().is_some_and(|anchor| {
            task.id == anchor.id || anchor.project_id != task.project_id || anchor.status != status
        }) {
            return Err(Error::Invalid("the target card is not in the destination column".into()));
        }
        let mut rows = {
            let mut stmt = tx.prepare(
                "SELECT id, position FROM tasks WHERE project_id = ?1 AND status = ?2 AND id != ?3
                 ORDER BY position, id",
            )?;
            stmt.query_map(params![task.project_id, status.as_str(), task.id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let index = anchor.and_then(|anchor| rows.iter().position(|(id, _)| *id == anchor.id)).unwrap_or(rows.len());
        let upper = rows.get(index).map(|(_, rank)| *rank);
        let lower = index.checked_sub(1).map(|i| rows[i].1);
        let mut position = match (lower, upper) {
            (Some(low), Some(high)) => low / 2. + high / 2.,
            (Some(low), None) => low + 1.,
            (None, Some(high)) => high - 1.,
            (None, None) => 0.,
        };
        if !position.is_finite()
            || upper.is_some_and(|high| position >= high)
            || lower.is_some_and(|low| position <= low)
        {
            for (i, (id, rank)) in rows.iter_mut().enumerate() {
                *rank = i as f64;
                tx.execute("UPDATE tasks SET position = ?1 WHERE id = ?2", params![*rank, *id])?;
            }
            position = index as f64 - 0.5;
        }
        let up = TaskUpdate { status: Some(status), position: Some(position), ..Default::default() };
        let task = update_task_tx(&tx, &Actor::Human, reference, up)?;
        tx.commit()?;
        Ok(task)
    }

    /// Changes a task and attaches the `files` (display name, bytes) in one transaction.
    /// The caller reads each file with [`Service::read_attachment`] before it takes a lock, so
    /// the lock does not wait for the disk. A bad change leaves the task and the files as they
    /// are.
    pub fn update_task_with_files(
        &mut self,
        actor: &Actor,
        reference: &str,
        mut up: TaskUpdate,
        files: &[(String, Vec<u8>)],
    ) -> Result<Task, Error> {
        actor.check()?;
        if !up.is_empty() {
            check_update(&up)?;
        } else if files.is_empty() {
            return Err(Error::Invalid("nothing to change".into()));
        }
        for (name, bytes) in files {
            check_attachment(name, bytes)?;
        }
        let code_files = self.write_code_images(&mut up)?;
        let mut written = Vec::with_capacity(files.len());
        // The files go to disk before the transaction. The write lock does not wait for the disk.
        let result = (|| -> Result<Task, Error> {
            for (name, bytes) in files {
                let name = name.trim();
                let mime = guess_mime(name);
                let size = bytes.len() as i64;
                let file = self.write_file(name, bytes)?;
                written.push((file, name.to_string(), mime, size));
            }
            let tx = self.write()?;
            // Files without a change need no update.
            let task =
                if up.is_empty() { find_task(&tx, reference)? } else { update_task_tx(&tx, actor, reference, up)? };
            for (file, name, mime, size) in &written {
                insert_attachment_row(&tx, actor, &task, file, name, mime, *size)?;
            }
            tx.commit()?;
            Ok(task)
        })();
        if result.is_err() {
            remove_files(&self.files, written.iter().map(|(file, ..)| file).chain(&code_files));
        }
        result
    }
}

/// Checks the changes before a write.
// A `waits_on` change must not make a cycle. The text fields and the tags have size limits.
fn check_update(up: &TaskUpdate) -> Result<(), Error> {
    if up.is_empty() {
        return Err(Error::Invalid("nothing to change".into()));
    }
    if let Some(c) = &up.comment {
        check_comment(c)?;
    }
    if up.notes.len() > MAX_NOTES {
        return Err(Error::Invalid(format!("too many line notes; the limit is {MAX_NOTES}")));
    }
    for note in &up.notes {
        check_comment(&note.body)?;
        if note.at.path.trim().is_empty() || note.at.code.len() > MAX_TEXT_BYTES {
            return Err(Error::Invalid("a line note needs a file and a short code line".into()));
        }
        if note.at.code.lines().count() > MAX_NOTE_LINES {
            return Err(Error::Invalid(format!("a line note quotes at most {MAX_NOTE_LINES} lines")));
        }
    }
    check_priority(up.priority.flatten())?;
    if let Some(title) = &up.title
        && title.trim().is_empty()
    {
        return Err(Error::Invalid("title cannot be empty".into()));
    }
    Ok(())
}

/// The check of an agent move to `review`.
pub(super) enum NeededCheck {
    No,
    /// The update needs a passed check before it writes: the ordered commands.
    Now(CheckList),
    /// Kartaro runs the check after the move.
    Later,
}

/// The check that an update needs. See `Service::check_for`.
pub(super) fn needed_check(
    conn: &Connection,
    actor: &Actor,
    task: &Task,
    up: &TaskUpdate,
) -> Result<NeededCheck, Error> {
    let Actor::Agent(me) = actor else { return Ok(NeededCheck::No) };
    if up.status != Some(Status::Review) || task.status == Status::Review || matches!(up.code, Some(CodeChange::None)) {
        return Ok(NeededCheck::No);
    }
    // A move that the agent cannot make does not run the check or write in the work log.
    check_agent_move(conn, task, me, Status::Review)?;
    // An agent move to `review` in a linked project needs new code. This error comes before
    // the check runs, because a check can take minutes.
    if up.code.is_none() && is_linked(conn, task.project_id)? && !has_fresh_round(conn, task.id)? {
        return Err(Error::Invalid(format!(
            "{} needs code: send code with commits, or branch and base, or none: true",
            task.reference
        )));
    }
    let commands = project_checks(conn, task.project_id)?;
    if commands.is_empty() {
        return Ok(NeededCheck::No);
    }
    if service_check::runs_later(conn, task.id)? {
        return Ok(NeededCheck::Later);
    }
    Ok(NeededCheck::Now(commands))
}

/// The body of `update_task`, in the transaction `tx`. Does not commit.
// Each changed field writes one row in the history (A-14).
pub(super) fn update_task_tx(tx: &Transaction, actor: &Actor, reference: &str, up: TaskUpdate) -> Result<Task, Error> {
    actor.check()?;
    let task = find_task(tx, reference)?;
    // An agent cannot remove the human-only flag.
    if let Actor::Agent(_) = actor
        && up.human == Some(false)
        && task.human
    {
        return Err(Error::Forbidden(format!("{} is for humans only", task.reference)));
    }
    // The agent selects the command that runs on the computer of the human.
    if matches!(actor, Actor::Agent(_)) && up.agent.is_some() {
        return Err(Error::Forbidden("agents cannot change the agent of a card".into()));
    }
    let agent = up.agent.clone().map(|a| a.map(AgentChoice::checked).transpose()).transpose()?;
    if let Some(Some(choice)) = &agent {
        check_member(tx, task.project_id, choice)?;
    }
    if let Some(choice) = &up.reviewers {
        check_reviewers_actor(actor)?;
        if let Some(choice) = choice {
            check_card_reviewers(tx, task.project_id, choice)?;
        }
    }
    let dep_ids = match &up.waits_on {
        Some(refs) => {
            let ids = refs.iter().map(|r| find_task_id(tx, r)).collect::<Result<Vec<_>, _>>()?;
            if ids.contains(&task.id) {
                return Err(Error::Invalid("a task cannot wait on itself".into()));
            }
            Some(ids)
        }
        None => None,
    };
    // `Some(None)` removes the parent. An empty reference also removes it.
    let parent_id = match up.parent.as_ref().map(|p| p.as_deref().map(str::trim).filter(|r| !r.is_empty())) {
        Some(Some(r)) => Some(Some(check_parent(tx, Some(task.id), task.project_id, r)?)),
        Some(None) => Some(None),
        None => None,
    };
    if let Some(Some(id)) = parent_id
        && tx.query_row("SELECT parent_id IS NOT ?1 FROM tasks WHERE id = ?2", [id, task.id], |r| r.get(0))?
    {
        check_subtask_actor(tx, actor, id)?;
    }
    let status = up.status.unwrap_or(task.status);
    // A write that only removes dependencies or the parent cannot make a cycle. A status change can
    // make a shared-branch plan not in the base branch, so it checks the cycle too.
    if dep_ids.as_ref().is_some_and(|ids| !ids.is_empty())
        || matches!(parent_id, Some(Some(_)))
        || status != task.status
    {
        let parent = match parent_id {
            Some(id) => id,
            None => tx.query_row("SELECT parent_id FROM tasks WHERE id = ?1", [task.id], |r| r.get(0))?,
        };
        let ids = match &dep_ids {
            Some(ids) => ids.clone(),
            None => column(tx, "SELECT waits_on_id FROM task_deps WHERE task_id = ?1", task.id)?,
        };
        if let Some(message) = cycle(
            tx,
            &task.reference,
            task.id,
            parent,
            &ids,
            !matches!(status, Status::Done | Status::Archived),
            (status == Status::Archived).then_some(task.id),
        )? {
            return Err(Error::Invalid(message));
        }
    }

    // Status rules and the new owner.
    let mut owner = task.owner.clone();
    if status != task.status {
        if let Actor::Agent(me) = actor {
            // Rule 6 uses the new dependencies when the write changes them.
            #[allow(clippy::redundant_clone, reason = "false alarm: the function uses `task` later")]
            let mut moved = task.clone();
            if let Some(ids) = &dep_ids {
                moved.waits_on = open_refs(tx, ids)?;
                moved.waiting = !moved.waits_on.is_empty()
                    || !moved.waits_on_plans.is_empty()
                    || moved.children.0 < moved.children.1
                    || moved.plan_change_hold.is_some();
            }
            check_agent_move(tx, &moved, me, status)?;
        }
        match status {
            Status::Todo | Status::Backlog => owner = None,
            Status::Doing => {
                if let Actor::Agent(me) = actor {
                    owner = Some(me.clone());
                }
            }
            _ => {}
        }
    } else if let (Actor::Agent(me), Some(o)) = (actor, &task.owner)
        && o != me
        && !up.only_comment()
    {
        // Other agents may comment, but not edit a claimed task.
        return Err(Error::Forbidden(format!("{} belongs to {o}", task.reference)));
    } else if let Actor::Agent(me) = actor
        && task.owner.is_none()
        && task.status == Status::Doing
        && !task.human
        && up.status == Some(Status::Doing)
    {
        // An agent takes an unowned task in `doing` with an explicit write of `doing`. The task
        // does not move: no change of status, `status_at` or position.
        owner = Some(me.clone());
    }

    // An agent move to `review` needs new code and, in a project with a check command, a
    // passed check.
    let check = needed_check(tx, actor, &task, &up)?;
    if matches!(check, NeededCheck::Now(..)) && up.check.is_none() {
        return Err(Error::Invalid(format!("{} needs a passed check", task.reference)));
    }

    let ts = now();
    let new_title = up.title.as_deref().map(str::trim).unwrap_or(&task.title).to_string();
    let new_tags = up.tags.as_deref().map(clean_tags);
    let position = match up.position {
        Some(p) => p,
        None if status != task.status => next_position(tx, task.project_id, status)?,
        None => task.position,
    };
    let status_at = if status != task.status { ts } else { task.status_at };
    // A write of the owner agent renews the lease. A task without an owner has no lease.
    let lease_at = match (&owner, actor) {
        (None, _) => None,
        (Some(o), Actor::Agent(me)) if o == me => Some(ts),
        (Some(_), _) => task.lease_at,
    };
    let steps = up.steps.as_ref().unwrap_or(&task.steps);
    let description = up.description.as_deref().unwrap_or(&task.description);
    check_task_text(&new_title, description, new_tags.as_deref().unwrap_or(&task.tags), steps)?;
    let steps = serde_json::to_string(steps).map_err(|e| Error::Invalid(e.to_string()))?;
    // Before the status: a card that goes to `review` now uses the new choice.
    if let Some(choice) = &up.reviewers {
        set_task_reviewers(tx, task.id, choice.as_ref())?;
    }
    tx.execute(
        "UPDATE tasks SET title = ?1, description = ?2, status = ?3, position = ?4, priority = ?5,
                          human_only = ?6, owner = ?7, status_at = ?8, updated_at = ?9, steps = ?10,
                          lease_at = ?11
         WHERE id = ?12",
        params![
            new_title,
            description,
            status.as_str(),
            position,
            up.priority.unwrap_or(task.priority),
            up.human.unwrap_or(task.human),
            owner,
            status_at,
            ts,
            steps,
            lease_at,
            task.id
        ],
    )?;
    if let Some(parent_id) = parent_id {
        tx.execute("UPDATE tasks SET parent_id = ?1 WHERE id = ?2", params![parent_id, task.id])?;
    }
    if let Some(choice) = &agent {
        set_task_agent(tx, task.id, choice.as_ref())?;
    }
    if let Some(tags) = &new_tags {
        tx.execute("DELETE FROM task_tags WHERE task_id = ?1", [task.id])?;
        for tag in tags {
            tx.execute("INSERT INTO task_tags (task_id, tag) VALUES (?1, ?2)", params![task.id, tag])?;
        }
    }
    if let Some(ids) = dep_ids {
        tx.execute("DELETE FROM task_deps WHERE task_id = ?1", [task.id])?;
        for dep in ids {
            tx.execute(
                "INSERT OR IGNORE INTO task_deps (task_id, waits_on_id) VALUES (?1, ?2)",
                params![task.id, dep],
            )?;
        }
    }
    if let Some(body) = &up.comment {
        insert_comment(tx, task.id, actor, CommentKind::Note, body, None, ts)?;
        record(tx, "comment.added", task.project_id, Some(task.id))?;
    }
    if !up.resolve_notes.is_empty() {
        // The owner before the write or after it: an agent can resolve notes in the call that takes the card.
        if let Actor::Agent(me) = actor
            && ![&task.owner, &owner].into_iter().any(|o| o.as_ref() == Some(me))
        {
            return Err(Error::Forbidden(format!("only the owner of {} can resolve its notes", task.reference)));
        }
        for id in &up.resolve_notes {
            set_resolved(tx, actor, &task, *id, true)?;
        }
    }
    for note in &up.notes {
        insert_note(tx, task.id, actor, note, None, ts)?;
    }
    if !up.notes.is_empty() {
        record(tx, "comment.added", task.project_id, Some(task.id))?;
    }
    let mut changes: Vec<(&str, String, String)> = Vec::new();
    let mut again = false;
    if let Some(CodeChange::Round(snap)) = &up.code {
        if snap.branch.is_some()
            && let Some(id) = service_workflow::same_agent_plan(tx, task.id)?
            && service_merge::plan_branch(tx, id)?.is_some()
        {
            return Err(Error::Invalid("send code with commits: the branch has all the cards of the plan".into()));
        }
        // New code for a card that waits for its check: the check starts again.
        again = status == Status::Review && matches!(task.check, Some(RoundCheck::Pending | RoundCheck::Error(_)));
        let round = insert_round(tx, task.id, actor, snap, ts)?;
        changes.push(("code", String::new(), format!("round {round}")));
    }
    // A passed check goes on the latest round: the round of this update, or the round before it.
    let later = matches!(check, NeededCheck::Later) && up.check.is_none();
    if status != task.status || again {
        service_check::set_pending(tx, task.id, later || again)?;
    }
    if let Some(secs) = up.check {
        let current = match &check {
            NeededCheck::Now(commands) => Some(commands.clone()),
            NeededCheck::Later => Some(project_checks(tx, task.project_id)?),
            NeededCheck::No => None,
        };
        if let Some(current) = current {
            let valid = up.check_commands.as_ref().is_none_or(|used| service_check::same_commands(&current, used));
            let secs = valid.then_some(secs);
            tx.execute(
                "UPDATE code_rounds SET check_secs = ?1
                 WHERE id = (SELECT id FROM code_rounds WHERE task_id = ?2 ORDER BY round DESC LIMIT 1)",
                params![secs, task.id],
            )?;
        }
    }
    if status != task.status {
        changes.push(("status", task.status.as_str().to_string(), status.as_str().to_string()));
    }
    if let Some(p) = up.priority
        && p != task.priority
    {
        changes.push(("priority", priority_text(task.priority), priority_text(p)));
    }
    if let Some(tags) = &new_tags
        && tags.as_slice() != task.tags.as_slice()
    {
        changes.push(("tags", tags_text(&task.tags), tags_text(tags)));
    }
    if owner != task.owner {
        changes.push(("owner", owner_text(task.owner.as_deref()), owner_text(owner.as_deref())));
    }
    if let Some(choice) = agent
        && choice != task.agent
    {
        changes.push(("agent", choice_text(tx, task.agent.as_ref())?, choice_text(tx, choice.as_ref())?));
    }
    if let Some(choice) = &up.reviewers
        && *choice != task.reviewers
    {
        let text = |c: Option<&crate::CardReviewers>| reviewers_text(tx, task.project_id, c);
        changes.push(("reviewers", text(task.reviewers.as_ref())?, text(choice.as_ref())?));
    }
    if new_title != task.title {
        changes.push(("title", task.title.clone(), new_title));
    }
    if parent_id.is_some() {
        let new_parent = load_task(tx, task.id)?.parent;
        if new_parent != task.parent {
            changes.push(("parent", parent_text(task.parent.as_deref()), parent_text(new_parent.as_deref())));
        }
    }
    for (field, old_value, new_value) in &changes {
        record_change(tx, task.id, field, old_value, new_value, actor, ts)?;
    }
    match actor {
        Actor::Human => {
            tx.execute("UPDATE tasks SET returned_by = '' WHERE id = ?1", [task.id])?;
        }
        Actor::Agent(me) if status != task.status && status == Status::Todo => {
            tx.execute("UPDATE tasks SET returned_by = ?1 WHERE id = ?2", params![me, task.id])?;
        }
        Actor::Agent(_) => {}
    }
    if status != task.status && matches!(actor, Actor::Human) {
        record_human_move(tx, &task)?;
    } else {
        let kind = if status != task.status { "task.moved" } else { "task.updated" };
        record(tx, kind, task.project_id, Some(task.id))?;
    }
    let was_finished = task.status.finished();
    let plan_id = task.plan;
    let was_review_card = task.plan_review;
    let task = load_task(tx, task.id)?;
    if !was_review_card
        && was_finished != status.finished()
        && let Some(plan_id) = plan_id
    {
        service_plan_review::plan_changed(tx, plan_id)?;
    }
    Ok(task)
}
