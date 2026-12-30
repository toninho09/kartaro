//! The questions of the agents to the human, and the answers.
//! Doc: docs/business-rules/tasks/lifecycle.md

use super::*;

impl Service {
    /// The owner agent asks a question. The task moves to `awaiting_human`.
    // decisions (M-16, P-04)
    pub fn ask_human(&mut self, agent: &str, reference: &str, questions: &[Question]) -> Result<Task, Error> {
        let actor = Actor::agent(agent)?;
        let agent = actor.name();
        check_questions(questions)?;
        let body = questions.iter().map(|q| q.question.trim()).collect::<Vec<_>>().join("\n");
        check_comment(&body)?;
        let data = serde_json::to_string(questions).map_err(|e| Error::Invalid(e.to_string()))?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.owner.as_deref() != Some(agent) {
            return Err(Error::Forbidden(format!(
                "only the owner can ask about {}; claim it first (status doing)",
                task.reference
            )));
        }
        if task.status != Status::Doing {
            return Err(Error::Invalid(format!("{} is {}, not doing", task.reference, task.status)));
        }
        let ts = now();
        insert_comment(&tx, task.id, &actor, CommentKind::Question, &body, Some(data), ts)?;
        let pos = next_position(&tx, task.project_id, Status::AwaitingHuman)?;
        tx.execute(
            "UPDATE tasks SET status = 'awaiting_human', position = ?1, status_at = ?2, updated_at = ?2, lease_at = ?2
             WHERE id = ?3",
            params![pos, ts, task.id],
        )?;
        record(&tx, "comment.added", task.project_id, Some(task.id))?;
        record(&tx, "task.moved", task.project_id, Some(task.id))?;
        record_change(&tx, task.id, "status", Status::Doing.as_str(), Status::AwaitingHuman.as_str(), &actor, ts)?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    /// The human answers the last question: one answer for each question.
    /// The task goes back to `doing` with the same owner.
    pub fn answer(&mut self, reference: &str, answers: &[Answer]) -> Result<Task, Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.status != Status::AwaitingHuman {
            return Err(Error::Invalid(format!("{} does not wait for a decision", task.reference)));
        }
        let comments = load_comments(&tx, task.id)?;
        let Some(index) = comments.iter().rposition(|c| c.kind == CommentKind::Question) else {
            return Err(Error::Invalid(format!("{} has no question", task.reference)));
        };
        if answer_of(&comments, comments[index].id).is_some() {
            return Err(Error::Invalid(format!("{} already has an answer", task.reference)));
        }
        let question = &comments[index];
        let answers = check_answers(&question.questions, answers)?;
        let body = answer_text(&question.questions, &answers);
        check_comment(&body)?;
        let data = serde_json::to_string(&answers).map_err(|e| Error::Invalid(e.to_string()))?;
        let ts = now();
        insert_comment(&tx, task.id, &Actor::Human, CommentKind::Answer, &body, Some(data), ts)?;
        let pos = next_position(&tx, task.project_id, Status::Doing)?;
        tx.execute(
            "UPDATE tasks SET status = 'doing', position = ?1, status_at = ?2, updated_at = ?2,
                              lease_at = CASE WHEN owner IS NOT NULL THEN ?2 END WHERE id = ?3",
            params![pos, ts, task.id],
        )?;
        record(&tx, "comment.added", task.project_id, Some(task.id))?;
        record_human_move(&tx, &task)?;
        record_change(
            &tx,
            task.id,
            "status",
            Status::AwaitingHuman.as_str(),
            Status::Doing.as_str(),
            &Actor::Human,
            ts,
        )?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    /// Returns the last question and its human answer, if there is one.
    /// A task with no question comment gives `None`.
    // decisions (M-14)
    pub fn decision(&self, reference: &str) -> Result<Option<(Comment, Comment)>, Error> {
        let task = self.task(reference)?;
        let comments = load_comments(&self.conn, task.id)?;
        let Some(q) = comments.iter().rposition(|c| c.kind == CommentKind::Question) else {
            return Ok(None);
        };
        let answer = answer_of(&comments, comments[q].id).cloned();
        Ok(answer.map(|a| (comments[q].clone(), a)))
    }

    /// Returns `true` when the task has a `question` comment.
    pub fn has_question(&self, reference: &str) -> Result<bool, Error> {
        let task = self.task(reference)?;
        let found: i64 = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM comments WHERE task_id = ?1 AND kind = 'question' AND data IS NOT NULL AND data != '[]')",
            [task.id],
            |r| r.get(0),
        )?;
        Ok(found != 0)
    }

    /// Blocks until the human answers the last question. `Some(timeout)` ends the wait after
    /// the timeout (`WaitEnd::Timeout`). `None` waits with no limit.
    /// The wait also ends when the task is no longer in `awaiting_human`: the human moved the
    /// card without an answer (`WaitEnd::Left`).
    /// A task with no question comment gives `WaitEnd::NoQuestion` at once (M-19).
    /// It sleeps until the database changes (A-24), so it costs almost nothing.
    // decisions (M-03)
    pub fn wait_for_decision(&self, reference: &str, timeout: Option<std::time::Duration>) -> Result<WaitEnd, Error> {
        let end = timeout.map(|timeout| std::time::Instant::now() + timeout);
        let mut watch = self.watch();
        let mut version = -1;
        loop {
            let left = end.map(|end| end.saturating_duration_since(std::time::Instant::now()));
            let v = self.wait_change(&mut watch, version, left)?;
            if v != version {
                version = v;
                // Read the status before the answer. An answer that comes between the two reads
                // is then in the answer read, and the wait does not miss it.
                let waiting = self.task(reference)?.status == Status::AwaitingHuman;
                let asked = self.has_question(reference)?;
                if let Some((question, answer)) = self.decision(reference)? {
                    return Ok(WaitEnd::Answer(Box::new(question), Box::new(answer)));
                }
                if !asked {
                    return Ok(WaitEnd::NoQuestion);
                }
                if !waiting {
                    return Ok(WaitEnd::Left);
                }
            }
            if end.is_some_and(|end| std::time::Instant::now() >= end) {
                return Ok(WaitEnd::Timeout);
            }
        }
    }
}
