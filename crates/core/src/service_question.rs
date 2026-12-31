//! The questions of the agents to the human, and the answers.
//! Doc: docs/business-rules.md

use super::*;

/// The history field of the moves of a question of a reviewer. It is not `status`: the stay of the card in
/// `review` does not change, so the review runs and the rounds stay.
const QUESTION_FIELD: &str = "question";

/// The longest sleep of `wait_for_decision` between two renewals of its mark.
const WAIT_SLICE: std::time::Duration = std::time::Duration::from_secs(60);

/// The time after the last renewal in which the agent can call `wait_for_decision` again.
const WAIT_GRACE_SECS: i64 = 5 * 60;

/// The body of `answer`, in the transaction `tx`. Does not commit.
pub(super) fn answer_tx(tx: &Transaction, actor: &Actor, reference: &str, answers: &[Answer]) -> Result<Task, Error> {
    let task = find_task(tx, reference)?;
    if task.status != Status::AwaitingHuman {
        return Err(Error::Invalid(format!("{} does not wait for a decision", task.reference)));
    }
    let comments = load_comments(tx, task.id)?;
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
    insert_comment(tx, task.id, actor, CommentKind::Answer, &body, Some(data), ts)?;
    let review = asked_in_review(tx, task.id)?;
    let to = if review {
        Status::Review
    } else if has_worker(tx, task.id, ts)? {
        Status::Doing
    } else {
        Status::Todo
    };
    let pos = next_position(tx, task.project_id, to)?;
    tx.execute(
        "UPDATE tasks SET status = ?1, position = ?2, updated_at = ?3, waiting_until = 0,
                              status_at = CASE WHEN ?4 THEN status_at ELSE ?3 END,
                              owner = CASE WHEN ?1 = 'todo' THEN NULL ELSE owner END,
                              lease_at = CASE WHEN ?4 THEN lease_at WHEN ?1 = 'todo' OR owner IS NULL THEN NULL
                                              ELSE ?3 END WHERE id = ?5",
        params![to.as_str(), pos, ts, review, task.id],
    )?;
    record(tx, "comment.added", task.project_id, Some(task.id))?;
    record_human_move(tx, &task)?;
    let field = if review { QUESTION_FIELD } else { "status" };
    record_change(tx, task.id, field, Status::AwaitingHuman.as_str(), to.as_str(), actor, ts)?;
    if to == Status::Todo && task.owner.is_some() {
        let old = owner_text(task.owner.as_deref());
        record_change(tx, task.id, "owner", &old, &owner_text(None), actor, ts)?;
    }
    if review {
        // The verdicts that came during the question apply now.
        service_workflow::settle_review(tx, task.id)?;
    }
    let task = load_task(tx, task.id)?;
    Ok(task)
}

impl Service {
    /// The owner agent asks a question. The task moves to `awaiting_human`. The answer returns the card to `doing` with the same owner.
    pub fn ask_human(&mut self, agent: &str, reference: &str, questions: &[Question]) -> Result<Task, Error> {
        self.ask(agent, reference, questions, None)
    }

    /// The reviewer of the review run `run` asks a question. The card goes from `review` to
    /// `awaiting_human` and keeps its owner. The answer sends it back to `review`.
    pub fn ask_reviewer(
        &mut self,
        agent: &str,
        reference: &str,
        run: i64,
        questions: &[Question],
    ) -> Result<Task, Error> {
        self.ask(agent, reference, questions, Some(run))
    }

    fn ask(&mut self, agent: &str, reference: &str, questions: &[Question], run: Option<i64>) -> Result<Task, Error> {
        let actor = Actor::agent(agent)?;
        let agent = actor.name();
        check_questions(questions)?;
        let body = questions.iter().map(|q| q.question.trim()).collect::<Vec<_>>().join("\n");
        check_comment(&body)?;
        let data = serde_json::to_string(questions).map_err(|e| Error::Invalid(e.to_string()))?;
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.status == Status::AwaitingHuman {
            return Err(Error::Invalid(format!(
                "{} already waits for an answer; call wait_for_decision",
                task.reference
            )));
        }
        let (from, field) = match run {
            Some(run) => {
                service_workflow::check_review_run(&tx, &task, run)?;
                (Status::Review, QUESTION_FIELD)
            }
            None => {
                if task.owner.as_deref() != Some(agent) {
                    let next = match &task.owner {
                        Some(owner) => format!("{owner} owns it; end your work on it"),
                        None => "claim it first (status doing)".into(),
                    };
                    return Err(Error::Forbidden(format!("only the owner can ask about {}: {next}", task.reference)));
                }
                if task.status != Status::Doing {
                    return Err(Error::Invalid(format!(
                        "{} is {}, not doing; a reviewer gives `run`",
                        task.reference, task.status
                    )));
                }
                (Status::Doing, "status")
            }
        };
        let ts = now();
        insert_comment(&tx, task.id, &actor, CommentKind::Question, &body, Some(data), ts)?;
        let pos = next_position(&tx, task.project_id, Status::AwaitingHuman)?;
        // A question of a reviewer does not start a new stay in `review`: `status_at` does not change.
        tx.execute(
            "UPDATE tasks SET status = 'awaiting_human', position = ?1, updated_at = ?2,
                              status_at = CASE WHEN ?3 THEN status_at ELSE ?2 END,
                              lease_at = CASE WHEN ?3 THEN lease_at ELSE ?2 END WHERE id = ?4",
            params![pos, ts, run.is_some(), task.id],
        )?;
        record(&tx, "comment.added", task.project_id, Some(task.id))?;
        record(&tx, "task.moved", task.project_id, Some(task.id))?;
        record_change(&tx, task.id, field, from.as_str(), Status::AwaitingHuman.as_str(), &actor, ts)?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    /// The human answers the last question: one answer for each question.
    /// The task goes back to `doing` with the same owner. A question of a reviewer sends it back to
    /// `review`. With no agent that waits and no run, the card goes to `todo` with no owner.
    pub fn answer(&mut self, reference: &str, answers: &[Answer]) -> Result<Task, Error> {
        let tx = self.write()?;
        let task = answer_tx(&tx, &Actor::Human, reference, answers)?;
        tx.commit()?;
        Ok(task)
    }

    /// Returns the last question and its human answer, if there is one.
    /// A task with no question comment gives `None`.
    // `get_task` lists each answer in an `ANSWER` comment.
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
    /// A task with no question comment gives `WaitEnd::NoQuestion` at once.
    /// It sleeps until the database changes (A-24), so it costs almost nothing.
    // `wait_for_decision` blocks until the answer or the timeout.
    pub fn wait_for_decision(
        &mut self,
        reference: &str,
        timeout: Option<std::time::Duration>,
    ) -> Result<WaitEnd, Error> {
        let end = timeout.map(|timeout| std::time::Instant::now() + timeout);
        let mut watch = self.watch();
        let mut version = -1;
        let mut renewed: Option<std::time::Instant> = None;
        loop {
            // The card shows that an agent waits: `answer` then keeps the card with its owner.
            if renewed.is_none_or(|at| at.elapsed() >= WAIT_SLICE) {
                self.keep_waiting(reference)?;
                renewed = Some(std::time::Instant::now());
            }
            let left = end.map(|end| end.saturating_duration_since(std::time::Instant::now()));
            let v =
                self.wait_change(&mut watch, version, Some(left.map_or(WAIT_SLICE, |left| left.min(WAIT_SLICE))))?;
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

    fn keep_waiting(&mut self, reference: &str) -> Result<(), Error> {
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        if task.status == Status::AwaitingHuman {
            tx.execute("UPDATE tasks SET waiting_until = ?1 WHERE id = ?2", params![now() + WAIT_GRACE_SECS, task.id])?;
            record(&tx, "task.heartbeat", task.project_id, Some(task.id))?;
            tx.commit()?;
        }
        Ok(())
    }
}

/// `true` when the present question of the card is from a reviewer.
pub(super) fn asked_in_review(conn: &Connection, task_id: i64) -> Result<bool, Error> {
    let field: Option<String> = conn
        .query_row(
            "SELECT field FROM task_changes WHERE task_id = ?1 AND field IN ('status', ?2) ORDER BY id DESC LIMIT 1",
            params![task_id, QUESTION_FIELD],
            |r| r.get(0),
        )
        .optional()?;
    Ok(field.as_deref() == Some(QUESTION_FIELD))
}

/// `true` when an agent gets the answer: a run of the workflow, an open conversation, or an agent that waits
/// or waited a short time ago.
fn has_worker(conn: &Connection, task_id: i64, now: i64) -> Result<bool, Error> {
    let waits: bool = conn.query_row(
        &format!(
            "SELECT waiting_until > ?2 OR EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND rule <> 'review' \
             AND state IN {ACTIVE_RUNS}) FROM tasks WHERE id = ?1"
        ),
        params![task_id, now],
        |r| r.get(0),
    )?;
    Ok(waits || service_session::author_session(conn, task_id)?.is_some_and(|s| s.running))
}
