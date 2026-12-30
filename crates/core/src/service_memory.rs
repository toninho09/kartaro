//! The memory of a project (P-43): short notes that each agent reads. An agent suggests a note and
//! the human accepts it. The human can also write a note.
//! Doc: docs/business-rules/projects/general.md

use super::*;

/// The limit of one note, in characters.
pub const MAX_NOTE_CHARS: usize = 1000;
/// The limit of all the accepted notes of a project. The agents read all of them.
pub const MAX_MEMORY_BYTES: usize = 8 * 1024;
/// The limit of the suggestions of a project that wait for the human.
pub const MAX_PENDING_NOTES: usize = 20;

/// One note of the memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: i64,
    /// The project key.
    pub project: String,
    pub body: String,
    /// `human`, or the name of the agent.
    pub author: String,
    /// The human did not accept it yet. The agents do not see it.
    pub pending: bool,
    pub created_at: i64,
}

fn load_notes(conn: &Connection, tail: &str, id: i64) -> Result<Vec<Note>, Error> {
    let mut stmt = conn.prepare(&format!(
        "SELECT n.id, p.key, n.body, n.author, n.pending, n.created_at \
         FROM project_notes n JOIN projects p ON p.id = n.project_id WHERE n.discarded_at IS NULL AND {tail} ORDER BY n.id"
    ))?;
    let rows = stmt.query_map([id], |r| {
        Ok(Note {
            id: r.get(0)?,
            project: r.get(1)?,
            body: r.get(2)?,
            author: r.get(3)?,
            pending: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The ID, the text and `pending` of each note.
fn texts(notes: &[Note]) -> Vec<(i64, &str, bool)> {
    notes.iter().map(|n| (n.id, n.body.as_str(), n.pending)).collect()
}

/// Checks the text of a note against the other notes of its memory: the memory of a project, or the one of
/// a member of a team (P-131). `id` is the note that changes.
pub(super) fn check_note(notes: &[(i64, &str, bool)], id: Option<i64>, body: &str, pending: bool) -> Result<(), Error> {
    if body.is_empty() {
        return Err(Error::Invalid("the note is empty".into()));
    }
    if body.chars().count() > MAX_NOTE_CHARS {
        return Err(Error::Invalid(format!("a note has at most {MAX_NOTE_CHARS} characters")));
    }
    let others = || notes.iter().filter(|n| Some(n.0) != id);
    if others().any(|n| n.1 == body) {
        return Err(Error::Invalid("the memory has this note already".into()));
    }
    if pending {
        if others().filter(|n| n.2).count() >= MAX_PENDING_NOTES {
            return Err(Error::Invalid(format!(
                "{MAX_PENDING_NOTES} notes wait for the human; do not suggest more now"
            )));
        }
    } else if others().filter(|n| !n.2).map(|n| n.1.len()).sum::<usize>() + body.len() > MAX_MEMORY_BYTES {
        return Err(Error::Invalid("the memory is full (8 KiB); delete or shorten a note".into()));
    }
    Ok(())
}

fn need_human(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("only the human can change the memory; suggest a note".into())),
    }
}

/// The note of an answer to a question of an agent. A long question loses its end, not the answer.
pub fn answer_note(question: &Question, answer: &Answer) -> String {
    let mut parts = answer.selected.clone();
    parts.extend(answer.other.clone());
    let answer: String = parts.join(", ").chars().take(MAX_NOTE_CHARS).collect();
    let question = question.question.trim();
    let room = MAX_NOTE_CHARS.saturating_sub(answer.chars().count() + 1);
    if question.chars().count() <= room {
        return format!("{question}\n{answer}");
    }
    let short: String = question.chars().take(room.saturating_sub(1)).collect();
    if short.is_empty() { answer } else { format!("{short}…\n{answer}") }
}

/// What an agent does with the memory.
pub const MEMORY_RULE: &str = "decisions of the human; follow them";

/// The memory of a project, for an agent (P-43).
pub fn memory_text(key: &str, notes: &[Note]) -> String {
    let notes: String = notes.iter().map(|n| format!("\n- {}", n.body.replace('\n', "\n  "))).collect();
    format!("memory of {key} ({MEMORY_RULE}):{notes}")
}

impl Service {
    /// The accepted notes of a project, oldest first.
    pub fn memory(&self, key: &str) -> Result<Vec<Note>, Error> {
        let project = find_project(&self.conn, key)?;
        load_notes(&self.conn, "n.project_id = ?1 AND n.pending = 0", project.id)
    }

    /// The suggestions that wait for the human, in all the projects that are not archived.
    pub fn pending_notes(&self) -> Result<Vec<Note>, Error> {
        load_notes(&self.conn, "n.id > ?1 AND n.pending = 1 AND p.archived = 0", 0)
    }

    /// Adds a note. A note of an agent waits for the human.
    pub fn add_note(&mut self, actor: &Actor, key: &str, body: &str) -> Result<(), Error> {
        actor.check()?;
        let (author, pending) = match actor {
            Actor::Human => (HUMAN, false),
            Actor::Agent(name) => (name.as_str(), true),
        };
        let body = body.trim();
        let tx = self.write()?;
        let project = find_project(&tx, key)?;
        check_note(&texts(&load_notes(&tx, "n.project_id = ?1", project.id)?), None, body, pending)?;
        if pending && discarded(&tx, project.id)?.iter().any(|old| old == body) {
            return Err(Error::Invalid("the human discarded this note; do not suggest it again".into()));
        }
        tx.execute(
            "INSERT INTO project_notes (project_id, body, author, pending, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![project.id, body, author, pending, now()],
        )?;
        record(&tx, "project.memory", project.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the text of a note. A suggestion becomes a part of the memory.
    pub fn accept_note(&mut self, actor: &Actor, id: i64, body: &str) -> Result<(), Error> {
        need_human(actor)?;
        let body = body.trim();
        let tx = self.write()?;
        let project = note_project(&tx, id)?;
        check_note(&texts(&load_notes(&tx, "n.project_id = ?1", project)?), Some(id), body, false)?;
        tx.execute("UPDATE project_notes SET body = ?1, pending = 0 WHERE id = ?2", params![body, id])?;
        record(&tx, "project.memory", project, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a note, or discards a suggestion. Kartaro keeps the text of a discarded suggestion, so that
    /// the agents do not suggest it again (P-65).
    pub fn delete_note(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let project = note_project(&tx, id)?;
        tx.execute("UPDATE project_notes SET discarded_at = ?1 WHERE id = ?2 AND pending = 1", params![now(), id])?;
        tx.execute("DELETE FROM project_notes WHERE id = ?1 AND pending = 0", [id])?;
        record(&tx, "project.memory", project, None)?;
        tx.commit()?;
        Ok(())
    }

    /// What the reviewer needs to see that a problem comes again (P-65). `None` when no review run works on
    /// the card, or when the other cards of the project have no notes.
    pub fn review_history(&self, reference: &str) -> Result<Option<ReviewHistory>, Error> {
        let task = find_task(&self.conn, reference)?;
        let reviews: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ?1 AND rule = 'review' AND state IN ('starting', 'running'))",
            [task.id],
            |r| r.get(0),
        )?;
        if !reviews {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT t.number, c.path, c.body FROM comments c JOIN tasks t ON t.id = c.task_id \
             WHERE t.project_id = ?1 AND t.id <> ?2 AND c.created_at >= ?3 AND c.kind = 'note' \
             AND (c.path IS NOT NULL OR c.body LIKE ?4 || '%') ORDER BY c.id DESC LIMIT ?5",
        )?;
        let since = now() - HISTORY_DAYS * 86_400;
        let rows = stmt.query_map(params![task.project_id, task.id, since, REVIEW_CHANGES, HISTORY_NOTES], |r| {
            let body: String = r.get(2)?;
            Ok(ReviewNote {
                reference: format!("{}#{}", task.project, r.get::<_, i64>(0)?),
                path: r.get(1)?,
                body: short_line(body.strip_prefix(REVIEW_CHANGES).unwrap_or(&body)),
            })
        })?;
        let mut notes: Vec<ReviewNote> = rows.collect::<Result<_, _>>()?;
        keep_bytes(&mut notes, HISTORY_BYTES * 3 / 4, |n| {
            n.reference.len() + n.path.as_ref().map_or(0, String::len) + n.body.len()
        });
        if notes.is_empty() {
            return Ok(None);
        }
        let waiting = load_notes(&self.conn, "n.pending = 1 AND n.project_id = ?1", task.project_id)?;
        let mut suggestions: Vec<String> = waiting.into_iter().rev().map(|n| n.body).collect();
        suggestions.extend(discarded(&self.conn, task.project_id)?);
        let mut suggestions = suggestions.iter().map(|s| short_line(s)).collect();
        keep_bytes(&mut suggestions, HISTORY_BYTES / 4, String::len);
        Ok(Some(ReviewHistory { notes, suggestions }))
    }
}

/// The first line of the comment of a reviewer that asks for changes.
const REVIEW_CHANGES: &str = "Review: changes";
/// The limits of `ReviewHistory`: the age and the number of the notes, the characters of one text, and all the bytes.
const HISTORY_DAYS: i64 = 30;
const HISTORY_NOTES: i64 = 20;
const HISTORY_CHARS: usize = 200;
const HISTORY_BYTES: usize = 4 * 1024;

/// One point of a review of another card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewNote {
    pub reference: String,
    /// The file of a line note.
    pub path: Option<String>,
    pub body: String,
}

/// The last review notes of the other cards of a project, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewHistory {
    pub notes: Vec<ReviewNote>,
    /// The suggestions for the memory that wait for the human or that the human discarded.
    pub suggestions: Vec<String>,
}

/// The discarded suggestions of a project, newest first.
fn discarded(conn: &Connection, project: i64) -> Result<Vec<String>, Error> {
    let sql = "SELECT body FROM project_notes WHERE project_id = ?1 AND discarded_at IS NOT NULL \
               ORDER BY discarded_at DESC, id DESC";
    column(conn, sql, project)
}

/// The text in one line of at most `HISTORY_CHARS` characters.
fn short_line(text: &str) -> String {
    clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), HISTORY_CHARS)
}

/// Keeps the first `max` characters. A longer text ends with `…`.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.into();
    }
    text.chars().take(max.saturating_sub(1)).chain(['…']).collect()
}

/// Keeps the first items that have `max` bytes together.
fn keep_bytes<T>(list: &mut Vec<T>, max: usize, size: impl Fn(&T) -> usize) {
    let mut sum = 0;
    let keep = list.iter().take_while(|item| {
        sum += size(item);
        sum <= max
    });
    list.truncate(keep.count());
}

/// The memory note of a line note of a review.
pub fn review_note(body: &str) -> String {
    clip(body.trim(), MAX_NOTE_CHARS)
}

fn note_project(conn: &Connection, id: i64) -> Result<i64, Error> {
    conn.query_row("SELECT project_id FROM project_notes WHERE id = ?1 AND discarded_at IS NULL", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::NotFound("this note does not exist anymore".into()))
}
