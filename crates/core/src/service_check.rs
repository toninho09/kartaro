//! The check that Kartaro runs after an author of the workflow moved its card to `review` (P-d20261229-2).
//! Doc: docs/business-rules/code/check.md

use super::*;
use crate::check::CheckOutcome;
use crate::{RoundCheck, merge_check};

/// The failed checks in sequence that stop a card.
const MAX_FAILURES: i64 = 3;

/// The longest reason on the card.
const MAX_NOTE_BYTES: usize = 300;

/// The start of the history value of a passed check.
const PASSED: &str = "check passed";

/// A card in `review` that waits for its check.
#[derive(Clone, Debug)]
pub(crate) struct PendingCheck {
    pub task_id: i64,
    pub reference: String,
    pub project: String,
    round_id: i64,
    /// The last commit of the code round. `None`: the round has no commit.
    pub commit: Option<String>,
    pub card: CardBranch,
    /// The check commands that this check must run.
    pub checks: CheckList,
    /// The mode of the check list (P-c165).
    pub check_mode: CheckMode,
    /// The option for a failed check command (P-c166).
    pub check_on_failure: CheckOnFailure,
}

/// `true` when Kartaro runs the check of the card after the move to `review`: an author of the workflow
/// works on it, and the card has its own branch.
pub(super) fn runs_later(conn: &Connection, task_id: i64) -> Result<bool, Error> {
    let own: bool = conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND rule <> 'review' AND state IN {ACTIVE_RUNS}) \
             AND EXISTS (SELECT 1 FROM card_worktrees WHERE task_id = ?1)"
        ),
        [task_id],
        |r| r.get(0),
    )?;
    Ok(own && service_workflow::same_agent_plan(conn, task_id)?.is_none())
}

/// Ends the old checks of the card. With `pending`, the latest code round waits for a check.
pub(super) fn set_pending(tx: &Transaction, task_id: i64, pending: bool) -> Result<(), Error> {
    tx.execute(
        "UPDATE code_rounds SET check_state = '', check_note = '' WHERE task_id = ?1 AND check_state IN (?2, ?3)",
        params![task_id, RoundCheck::PENDING, RoundCheck::ERROR],
    )?;
    if pending {
        tx.execute(
            "UPDATE code_rounds SET check_state = ?2 \
             WHERE id = (SELECT id FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1)",
            params![task_id, RoundCheck::PENDING],
        )?;
    }
    Ok(())
}

/// `true` when both lists have the same commands in the same order. The time limits do not count.
pub(super) fn same_commands(a: &[CheckItem], b: &[CheckItem]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.command == b.command)
}

/// After a change of the check commands: no command ends the checks that wait. A command starts again the
/// checks that Kartaro could not run. The passed checks of the unfinished cards stop being valid.
pub(super) fn restart_checks(tx: &Transaction, project_id: i64, removed: bool) -> Result<(), Error> {
    tx.execute(
        "UPDATE code_rounds SET check_state = ?2, check_note = '' WHERE check_state IN (?3, ?4) \
         AND task_id IN (SELECT id FROM tasks WHERE project_id = ?1)",
        params![project_id, if removed { "" } else { RoundCheck::PENDING }, RoundCheck::PENDING, RoundCheck::ERROR],
    )?;
    tx.execute(
        "UPDATE code_rounds SET check_secs = NULL WHERE check_secs IS NOT NULL \
         AND round = (SELECT MAX(x.round) FROM code_rounds x WHERE x.task_id = code_rounds.task_id) \
         AND task_id IN (SELECT id FROM tasks WHERE project_id = ?1 AND status NOT IN ('done', 'archived'))",
        [project_id],
    )?;
    Ok(())
}

/// Why the check holds the card, and `true` when the card waits for the human.
pub(super) fn obstacle(conn: &Connection, task: &Task) -> Result<Option<(String, bool)>, Error> {
    Ok(match (task.status, &task.check) {
        (Status::Review, Some(RoundCheck::Pending)) => Some(("waits for the check".into(), false)),
        (Status::Review, Some(check @ RoundCheck::Error(_))) => Some((check.text(), true)),
        (Status::Todo, Some(RoundCheck::Failed(_))) if failures(conn, task.id)? >= MAX_FAILURES => {
            Some((format!("check failed {MAX_FAILURES} times; select Run check again on the card"), true))
        }
        _ => None,
    })
}

/// The failed checks after the last passed check and the last move by the human.
fn failures(conn: &Connection, task_id: i64) -> Result<i64, Error> {
    let human = service_workflow::last_human_entry(conn, task_id)?;
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM task_changes WHERE task_id = ?1 AND field = 'check' AND id > MAX(?2, \
         (SELECT COALESCE(MAX(id), 0) FROM task_changes WHERE task_id = ?1 AND field = 'check' \
          AND new_value LIKE ?3 || '%'))",
        params![task_id, human, PASSED],
        |r| r.get(0),
    )?)
}

/// The cards of the project that wait for the human because of the check, with the reason.
pub(super) fn stopped_checks(conn: &Connection, project_id: i64) -> Result<Vec<(i64, String)>, Error> {
    let sql = "SELECT t.id FROM tasks t JOIN code_rounds r ON r.id = (SELECT id FROM code_rounds \
               WHERE task_id = t.id ORDER BY round DESC LIMIT 1) WHERE t.project_id = ?1 AND t.human_only = 0 \
               AND ((t.status = 'review' AND r.check_state = 'error') OR (t.status = 'todo' AND r.check_state = 'failed'))";
    let mut found = Vec::new();
    for id in column::<i64>(conn, sql, project_id)? {
        if let Some((reason, true)) = obstacle(conn, &load_task(conn, id)?)? {
            found.push((id, reason));
        }
    }
    Ok(found)
}

/// The report of a check or setup for the work log. The setup text does not change.
/// A check text keeps the end of a long output: the errors are usually there.
pub(super) fn failure_log(outcome: &CheckOutcome) -> String {
    if outcome.name != "setup" {
        return crate::check::log_text(outcome, MAX_TEXT_BYTES);
    }
    let text = outcome.report();
    if text.len() <= MAX_TEXT_BYTES {
        return text;
    }
    let mut cut = text.len() - MAX_TEXT_BYTES + 64;
    while !text.is_char_boundary(cut) {
        cut += 1;
    }
    format!("{}:\n…{}", outcome.summary(), &text[cut..])
}

impl Service {
    /// The human starts the check again with no agent (P-d20261230-7): on a card in `review` whose check
    /// could not run, and on a card in `todo` after a failed check.
    pub fn rerun_check(&mut self, actor: &Actor, reference: &str) -> Result<Task, Error> {
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot start the check again".into()));
        }
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        match (task.status, &task.check) {
            (Status::Review, Some(RoundCheck::Error(_))) => {
                record(&tx, "task.updated", task.project_id, Some(task.id))?;
            }
            (Status::Todo, Some(RoundCheck::Failed(_))) => {
                let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
                update_task_tx(&tx, actor, &task.reference, up)?;
            }
            _ => return Err(Error::Invalid(format!("{} has no check to start again", task.reference))),
        }
        set_pending(&tx, task.id, true)?;
        let task = load_task(&tx, task.id)?;
        tx.commit()?;
        Ok(task)
    }

    /// The cards of the project that wait for a check, oldest first. A card in the merge queue is not in the
    /// list: the merge runs its own check. A card with an author process that still works waits.
    pub(crate) fn pending_checks(&self, key: &str) -> Result<Vec<PendingCheck>, Error> {
        let project = find_project(&self.conn, key)?;
        let checks = project.checks.clone();
        let queued: HashSet<i64> =
            service_queue::load_queue(&self.conn, "t.project_id = ?1 AND q.reason = ''", project.id)?
                .into_iter()
                .map(|q| q.task_id)
                .collect();
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT t.id, t.number, r.id, \
               (SELECT c.sha FROM code_commits c WHERE c.round_id = r.id ORDER BY c.ord DESC LIMIT 1) \
             FROM tasks t JOIN code_rounds r ON r.id = (SELECT id FROM code_rounds WHERE task_id = t.id \
               ORDER BY round DESC LIMIT 1) \
             WHERE t.project_id = ?1 AND t.status = 'review' AND r.check_state = ?2 \
               AND NOT EXISTS (SELECT 1 FROM runs x WHERE x.task_id = t.id AND x.rule <> 'review' \
                 AND x.state IN {ACTIVE_RUNS}) \
             ORDER BY t.status_at, t.id"
        ))?;
        let rows = stmt.query_map(params![project.id, RoundCheck::PENDING], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<String>>(3)?))
        })?;
        let mut found = Vec::new();
        for row in rows {
            let (task_id, number, round_id, commit) = row?;
            if queued.contains(&task_id) || service_workflow::still_stops(&self.conn, task_id, None)? {
                continue;
            }
            let mut branches = service_merge::card_branches(&self.conn, &format!("t.id = {task_id}"))?;
            let mut card = branches.remove(&task_id).unwrap_or(CardBranch { branch: String::new(), folder: None });
            // An open conversation can change the worktree, so the check uses its own folder.
            if service_session::author_session(&self.conn, task_id)?.is_some_and(|s| s.running) {
                card.folder = None;
            }
            let reference = format!("{}#{number}", project.key);
            found.push(PendingCheck {
                task_id,
                reference,
                project: project.key.clone(),
                round_id,
                commit,
                card,
                checks: checks.clone(),
                check_mode: project.check_mode,
                check_on_failure: project.check_on_failure,
            });
        }
        Ok(found)
    }

    /// `false` when the result of the check has no use: the card left `review`, has new code or merges.
    pub(crate) fn check_is_current(&self, check: &PendingCheck) -> Result<bool, Error> {
        is_current(&self.conn, check)
    }

    /// Saves the end of a check. A failed check sends the card back to `todo`. `Err` is the reason why Kartaro
    /// cannot run the check: the card stays in `review` and waits for the human. Returns `false` when the check
    /// is old.
    pub(crate) fn finish_check(
        &mut self,
        actor: &Actor,
        check: &PendingCheck,
        result: Result<CheckOutcome, String>,
    ) -> Result<bool, Error> {
        let tx = self.write()?;
        if !is_current(&tx, check)? {
            return Ok(false);
        }
        let project_id = load_task(&tx, check.task_id)?.project_id;
        let set = |state: &str, note: &str, secs: Option<u32>| {
            tx.execute(
                "UPDATE code_rounds SET check_state = ?1, check_note = ?2, check_secs = ?3 WHERE id = ?4",
                params![state, note, secs, check.round_id],
            )
        };
        // The card shows the first line. The work log has the full text.
        let error = |reason: &str| -> Result<(), Error> {
            let first = reason.lines().next().unwrap_or_default();
            set(RoundCheck::ERROR, service_forge::start(first, MAX_NOTE_BYTES), None)?;
            let text = RoundCheck::Error(reason.into()).text();
            let text = service_forge::start(&text, MAX_TEXT_BYTES);
            insert_log(&tx, check.task_id, (actor.kind(), actor.name()), text, now())?;
            Ok(())
        };
        let event = match result {
            Ok(outcome) if outcome.passed => {
                set("", "", Some(outcome.secs))?;
                record_change(&tx, check.task_id, "check", "", &outcome.summary(), actor, now())?;
                insert_log(&tx, check.task_id, (actor.kind(), actor.name()), &failure_log(&outcome), now())?;
                "check.passed"
            }
            // No exit code and no time limit: the command did not start, or a signal stopped it.
            Ok(outcome) if outcome.exit.is_none() && !outcome.timed_out => {
                let summary = outcome.summary();
                set(RoundCheck::ERROR, service_forge::start(&summary, MAX_NOTE_BYTES), None)?;
                insert_log(&tx, check.task_id, (actor.kind(), actor.name()), &failure_log(&outcome), now())?;
                "check.error"
            }
            Ok(outcome) => {
                let summary = outcome.summary();
                set(RoundCheck::FAILED, &summary, None)?;
                insert_log(&tx, check.task_id, (actor.kind(), actor.name()), &failure_log(&outcome), now())?;
                let history = ("check", String::new(), summary);
                let comment = merge_check::check_comment(&outcome);
                service_queue::return_card_tx(&tx, actor, &check.reference, check.task_id, history, &comment)?;
                "check.failed"
            }
            Err(reason) => {
                error(&reason)?;
                "check.error"
            }
        };
        record(&tx, event, project_id, Some(check.task_id))?;
        tx.commit()?;
        Ok(true)
    }
}

fn is_current(conn: &Connection, check: &PendingCheck) -> Result<bool, Error> {
    let waits: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks t JOIN code_rounds r ON r.task_id = t.id WHERE r.id = ?1 \
         AND t.status = 'review' AND r.check_state = ?2 \
         AND r.round = (SELECT MAX(round) FROM code_rounds WHERE task_id = t.id))",
        params![check.round_id, RoundCheck::PENDING],
        |r| r.get(0),
    )?;
    if !waits {
        return Ok(false);
    }
    let project_id: i64 =
        conn.query_row("SELECT project_id FROM tasks WHERE id = ?1", [check.task_id], |r| r.get(0))?;
    let current = service_project::project_checks(conn, project_id)?;
    Ok(same_commands(&current, &check.checks)
        && service_queue::load_queue(conn, "t.id = ?1 AND q.reason = ''", check.task_id)?.is_empty())
}
