//! The memory of a project (P-43): short notes that each agent reads. An agent suggests a note and
//! the human accepts it. The human can also write a note.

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
         FROM project_notes n JOIN projects p ON p.id = n.project_id WHERE {tail} ORDER BY n.id"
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

/// Checks the text of a note against the notes of its project. `id` is the note that changes.
fn check_note(notes: &[Note], id: Option<i64>, body: &str, pending: bool) -> Result<(), Error> {
    if body.is_empty() {
        return Err(Error::Invalid("the note is empty".into()));
    }
    if body.chars().count() > MAX_NOTE_CHARS {
        return Err(Error::Invalid(format!("a note has at most {MAX_NOTE_CHARS} characters")));
    }
    let others = || notes.iter().filter(|n| Some(n.id) != id);
    if others().any(|n| n.body == body) {
        return Err(Error::Invalid("the memory has this note already".into()));
    }
    if pending {
        if others().filter(|n| n.pending).count() >= MAX_PENDING_NOTES {
            return Err(Error::Invalid(format!(
                "{MAX_PENDING_NOTES} notes wait for the human; do not suggest more now"
            )));
        }
    } else if others().filter(|n| !n.pending).map(|n| n.body.len()).sum::<usize>() + body.len() > MAX_MEMORY_BYTES {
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
        check_note(&load_notes(&tx, "n.project_id = ?1", project.id)?, None, body, pending)?;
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
        check_note(&load_notes(&tx, "n.project_id = ?1", project)?, Some(id), body, false)?;
        tx.execute("UPDATE project_notes SET body = ?1, pending = 0 WHERE id = ?2", params![body, id])?;
        record(&tx, "project.memory", project, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a note or a suggestion.
    pub fn delete_note(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let project = note_project(&tx, id)?;
        tx.execute("DELETE FROM project_notes WHERE id = ?1", [id])?;
        record(&tx, "project.memory", project, None)?;
        tx.commit()?;
        Ok(())
    }
}

fn note_project(conn: &Connection, id: i64) -> Result<i64, Error> {
    conn.query_row("SELECT project_id FROM project_notes WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::NotFound("this note does not exist anymore".into()))
}
