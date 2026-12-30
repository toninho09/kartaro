//! The code rounds of the tasks and the line notes.
//! Doc: docs/business-rules/code/review.md

use super::service_workflow::same_agent_plan;
use super::*;
use crate::{CodeSpec, RuleKind, merge, worktree};

/// Resolves or opens a line note again (P-58). The caller checks the owner.
pub(super) fn set_resolved(
    tx: &Transaction,
    actor: &Actor,
    task: &Task,
    comment_id: i64,
    resolved: bool,
) -> Result<(), Error> {
    let comment = find_comment(tx, task.id, comment_id)?;
    if comment.note.is_none() {
        return Err(Error::Invalid(format!("comment #{comment_id} is not a line note")));
    }
    // A second "resolved" keeps the first name and time.
    if comment.resolved.is_some() != resolved {
        let (by, at) = if resolved { (Some(actor.name()), Some(now())) } else { (None, None) };
        tx.execute(
            "UPDATE comments SET resolved_by = ?1, resolved_at = ?2 WHERE id = ?3",
            params![by, at, comment.id],
        )?;
    }
    Ok(())
}

/// The code rounds of the task, oldest first, without the patches.
/// `CodeFile::image` is the path of the copy in the `files/` directory.
pub(super) fn load_rounds(conn: &Connection, task_id: i64, files: &Path) -> Result<Vec<CodeRound>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, round, author, author_kind, branch, base, files, added, removed, patch IS NOT NULL, created_at,
                check_secs, since_patch IS NOT NULL,
                CASE WHEN check_state = 'failed' OR (SELECT status FROM tasks WHERE id = task_id) = 'review'
                     THEN check_state ELSE '' END, check_note
         FROM code_rounds WHERE task_id = ?1 ORDER BY round",
    )?;
    let mut rounds = stmt
        .query_map([task_id], |r| {
            let mut round_files: Vec<CodeFile> = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
            for f in &mut round_files {
                f.image = f.image.as_ref().map(|name| files.join(name).to_string_lossy().into_owned());
            }
            Ok(CodeRound {
                id: r.get(0)?,
                round: r.get(1)?,
                author: r.get(2)?,
                author_kind: r.get(3)?,
                branch: r.get(4)?,
                base: r.get(5)?,
                commits: Vec::new(),
                files: round_files,
                added: r.get(7)?,
                removed: r.get(8)?,
                combined: r.get(9)?,
                created_at: r.get(10)?,
                check_secs: r.get(11)?,
                since: r.get(12)?,
                check: RoundCheck::from_db(&r.get::<_, String>(13)?, &r.get::<_, String>(14)?),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut commits = conn.prepare_cached(
        "SELECT sha, subject, author, committed_at FROM code_commits WHERE round_id = ?1 ORDER BY ord",
    )?;
    for round in &mut rounds {
        round.commits = commits
            .query_map([round.id], |r| {
                Ok(CodeCommit { sha: r.get(0)?, subject: r.get(1)?, author: r.get(2)?, committed_at: r.get(3)? })
            })?
            .collect::<Result<_, _>>()?;
    }
    Ok(rounds)
}

/// Adds `snap` as the next code round of the task. Returns the number of the round.
pub(super) fn insert_round(
    tx: &Transaction,
    task_id: i64,
    actor: &Actor,
    snap: &CodeSnapshot,
    ts: i64,
) -> Result<i64, Error> {
    let round: i64 =
        tx.query_row("SELECT coalesce(max(round), 0) + 1 FROM code_rounds WHERE task_id = ?1", [task_id], |r| {
            r.get(0)
        })?;
    let (added, removed) = snap.stat();
    let files = serde_json::to_string(&snap.files).map_err(|e| Error::Invalid(e.to_string()))?;
    tx.execute(
        "INSERT INTO code_rounds (task_id, round, author_kind, author, branch, base, files, added, removed, patch, created_at,
             from_sha, to_sha, since_patch)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            task_id,
            round,
            actor.kind(),
            actor.name(),
            snap.branch,
            snap.base,
            files,
            added,
            removed,
            snap.patch,
            ts,
            snap.range.as_ref().map(|r| &r.0),
            snap.range.as_ref().map(|r| &r.1),
            snap.since
        ],
    )?;
    let round_id = tx.last_insert_rowid();
    for (ord, (c, patch)) in snap.commits.iter().enumerate() {
        tx.execute(
            "INSERT INTO code_commits (round_id, ord, sha, subject, author, committed_at, patch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![round_id, ord as i64, c.sha, c.subject, c.author, c.committed_at, patch],
        )?;
    }
    Ok(round)
}

/// `true` when the task has a code round from after the last time it left `review` (M-21).
pub(super) fn has_fresh_round(conn: &Connection, task_id: i64) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM code_rounds WHERE task_id = ?1 AND created_at >= coalesce(
             (SELECT max(created_at) FROM task_changes
              WHERE task_id = ?1 AND field = 'status' AND old_value = 'review'), 0))",
        [task_id],
        |r| r.get(0),
    )?)
}

/// Inserts the line note `note` as a comment. The round must be a round of the task.
pub(super) fn insert_note(
    tx: &Transaction,
    task_id: i64,
    actor: &Actor,
    note: &LineNote,
    severity: Option<Severity>,
    ts: i64,
) -> Result<(), Error> {
    let at = &note.at;
    let ok: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM code_rounds WHERE id = ?1 AND task_id = ?2)",
        params![at.round_id, task_id],
        |r| r.get(0),
    )?;
    if !ok {
        return Err(Error::Invalid("a line note is for a code round of another task".into()));
    }
    let data = severity.map(|s| format!("{{\"severity\":\"{}\"}}", s.as_str()));
    tx.execute(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, data, created_at, round_id, path, line, side, code,
                               start_line, start_side)
         VALUES (?1, ?2, ?3, ?11, ?4, ?14, ?5, ?6, ?7, ?8, ?9, ?10, ?12, ?13)",
        params![
            task_id,
            actor.kind(),
            actor.name(),
            note.body,
            ts,
            at.round_id,
            at.path,
            at.line,
            at.side.as_str(),
            at.code,
            CommentKind::Note.as_str(),
            at.start,
            at.start_side.as_str(),
            data
        ],
    )?;
    Ok(())
}

impl Service {
    /// The patches of the code round `round_id`, for the diff view (M-21).
    pub fn code_patches(&self, round_id: i64) -> Result<CodePatches, Error> {
        let (combined, since) = self
            .conn
            .query_row("SELECT patch, since_patch FROM code_rounds WHERE id = ?1", [round_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("no code round {round_id}")))?;
        let mut stmt = self.conn.prepare_cached("SELECT patch FROM code_commits WHERE round_id = ?1 ORDER BY ord")?;
        let commits = stmt.query_map([round_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(CodePatches { combined, commits, since })
    }

    /// The commits before and at the end of the last code round of a task, for `repo::since`.
    pub fn last_round_range(&self, reference: &str) -> Result<Option<(String, String)>, Error> {
        let sql = "SELECT from_sha, to_sha FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1";
        let row = self.conn.query_row(sql, [find_task(&self.conn, reference)?.id], |r| {
            Ok(r.get::<_, Option<String>>(0)?.zip(r.get(1)?))
        });
        Ok(row.optional()?.flatten())
    }

    /// The changes of the code rounds after the one that the reviewer `reviewer` read last (P-c141). The base
    /// is the code round of the last verdict of the reviewer. `None`: the card has no code round, or the
    /// reviewer gave no verdict on one. The changes are `None` when Kartaro does not know the changes of a
    /// round after the base, or when they are over `MAX_CHANGES_BYTES`.
    pub fn changes_since(&self, task_id: i64, reviewer: i64) -> Result<Option<ChangesSince>, Error> {
        let last: Option<(i64, i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT id, round, to_sha FROM code_rounds WHERE task_id = ?1 ORDER BY round DESC LIMIT 1",
                [task_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((_, last_round, to)) = last else { return Ok(None) };
        let base: Option<(i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT c.round, c.to_sha FROM runs r JOIN code_rounds c ON c.id = r.code_round \
             WHERE r.task_id = ?1 AND r.reviewer = ?2 AND r.verdict IS NOT NULL ORDER BY r.id DESC LIMIT 1",
                params![task_id, reviewer],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((base_round, from)) = base else { return Ok(None) };
        let mut stmt = self
            .conn
            .prepare_cached("SELECT since_patch FROM code_rounds WHERE task_id = ?1 AND round > ?2 ORDER BY round")?;
        let patches = stmt
            .query_map(params![task_id, base_round], |r| r.get::<_, Option<String>>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut change = ChangesSince { base_round, last_round, text: None, bytes: 0, too_large: false, command: None };
        // One round with unknown changes makes all the changes unknown: the review is complete (P-c141).
        if patches.iter().any(|p| p.is_none()) {
            return Ok(Some(change));
        }
        let text: String = patches.into_iter().flatten().collect();
        change.bytes = text.len();
        if text.len() > MAX_CHANGES_BYTES {
            change.too_large = true;
            change.command = from.zip(to).map(|(from, to)| format!("git diff {from}..{to}"));
        } else {
            change.text = Some(text);
        }
        Ok(Some(change))
    }

    /// The changes since the code round that the reviewer of the run `run` read last (P-c141). The run must
    /// be a review run of the card.
    pub fn run_changes_since(&self, reference: &str, run: i64) -> Result<Option<ChangesSince>, Error> {
        let task = find_task(&self.conn, reference)?;
        let found: Option<(i64, String)> = self
            .conn
            .query_row("SELECT reviewer, rule FROM runs WHERE id = ?1 AND task_id = ?2", params![run, task.id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let wrong = |why: &str| Error::Invalid(format!("the run {run} {why}"));
        let (reviewer, rule) = found.ok_or_else(|| wrong(&format!("is not a run of {reference}")))?;
        if rule != RuleKind::Review.as_str() {
            return Err(wrong("is not a review run"));
        }
        self.changes_since(task.id, reviewer)
    }

    /// The base of `branch`, when it is the branch that Kartaro makes for the card (P-155). The first
    /// that exists: the branch of the plan, the saved base, the target of the plan or the base branch
    /// of the project, the open branch of the repository. `None`: another branch, or no base exists.
    pub fn code_base(&self, reference: &str, branch: &str) -> Result<Option<String>, Error> {
        if branch != worktree::branch(&self.card_worktree(reference)?) {
            return Ok(None);
        }
        let task = find_task(&self.conn, reference)?;
        let Some(repo) = self.repo_path(&task.project)? else { return Ok(None) };
        let bases = [
            self.shared_plan(task.id)?.map(|plan| worktree::branch(&plan)),
            worktree::saved_base(&repo, branch),
            Some(self.card_base(task.id)?),
            merge::current_branch(&repo),
        ];
        Ok(bases
            .into_iter()
            .flatten()
            .find(|base| !base.is_empty() && base != branch && merge::branch_commit(&repo, base).is_some()))
    }

    /// The code to read for `branch`. The base of Kartaro replaces the base `sent` (P-155). The second
    /// value tells the sender about a different base.
    pub fn branch_code(
        &self,
        reference: &str,
        branch: String,
        sent: Option<String>,
    ) -> Result<(CodeSpec, Option<String>), Error> {
        let branch = branch.trim().to_string();
        let sent = sent.map(|base| base.trim().to_string());
        let known = self.code_base(reference, &branch)?;
        let notice = match (&known, &sent) {
            (Some(known), Some(sent)) if known != sent => Some(format!("base: {known} (not {sent})")),
            _ => None,
        };
        let base = known
            .or(sent)
            .ok_or_else(|| Error::Invalid("code with a branch needs base: the branch where the work started".into()))?;
        Ok((CodeSpec::Branch { branch, base }, notice))
    }

    /// The branch that Kartaro made for the card, and its base (P-155). `None`: no such branch, or the
    /// branch has the work of a whole plan.
    pub fn card_branch(&self, reference: &str) -> Result<Option<(String, String)>, Error> {
        let task = find_task(&self.conn, reference)?;
        if task.plan_review || same_agent_plan(&self.conn, task.id)?.is_some() {
            return Ok(None);
        }
        let branch = worktree::branch(&self.card_worktree(reference)?);
        let Some(repo) = self.repo_path(&task.project)? else { return Ok(None) };
        if merge::branch_commit(&repo, &branch).is_none() {
            return Ok(None);
        }
        Ok(self.code_base(reference, &branch)?.map(|base| (branch, base)))
    }

    /// Marks a line note as resolved, or opens it again (P-58). An agent resolves the notes of the
    /// card that it owns. Only the human opens a note again.
    // decisions (P-25)
    pub fn resolve_note(
        &mut self,
        actor: &Actor,
        reference: &str,
        comment_id: i64,
        resolved: bool,
    ) -> Result<(), Error> {
        if resolved {
            let up = TaskUpdate { resolve_notes: vec![comment_id], ..Default::default() };
            return self.update_task(actor, reference, up).map(|_| ());
        }
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("only the human can open a note again".into()));
        }
        let tx = self.write()?;
        let task = find_task(&tx, reference)?;
        set_resolved(&tx, actor, &task, comment_id, false)?;
        record(&tx, "comment.updated", task.project_id, Some(task.id))?;
        tx.commit()?;
        Ok(())
    }

    /// Writes the images of the code round of `up` to the `files/` directory and sets their file
    /// name in `CodeFile::image` (M-22). Returns the written file names, for the clean-up on an
    /// error. An error removes the files that this call wrote.
    pub(super) fn write_code_images(&self, up: &mut TaskUpdate) -> Result<Vec<String>, Error> {
        let Some(CodeChange::Round(snap)) = up.code.as_mut() else { return Ok(Vec::new()) };
        let mut written = Vec::new();
        for image in &snap.images {
            let file = match self.write_file(&image.path, &image.bytes) {
                Ok(file) => file,
                Err(e) => {
                    remove_files(&self.files, &written);
                    return Err(e);
                }
            };
            if let Some(f) = snap.files.iter_mut().find(|f| f.path == image.path) {
                f.image = Some(file.clone());
            }
            written.push(file);
        }
        Ok(written)
    }
}
