//! The memory of a member of a team (P-131): short notes that the member writes with no approval, and the
//! history of each change.
//! Doc: docs/business-rules/projects/team.md

use super::service_memory::check_note;
use super::service_team::find_member;
use super::*;

/// One note of the memory of a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberNote {
    pub id: i64,
    /// The ID of the member.
    pub member: i64,
    pub body: String,
    /// `human`, or the name of the agent that added the note.
    pub author: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAction {
    Add,
    Change,
    Delete,
}

impl NoteAction {
    fn as_str(self) -> &'static str {
        match self {
            NoteAction::Add => "add",
            NoteAction::Change => "change",
            NoteAction::Delete => "delete",
        }
    }
}

/// One line of the history of the memory of a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteChange {
    pub note: i64,
    /// `human`, or the name of the agent.
    pub actor: String,
    pub action: NoteAction,
    /// `None` for a new note.
    pub old_body: Option<String>,
    /// `None` for a deleted note.
    pub new_body: Option<String>,
    pub created_at: i64,
}

fn load_notes(conn: &Connection, member: i64) -> Result<Vec<MemberNote>, Error> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, member_id, body, author, created_at, updated_at FROM member_notes WHERE member_id = ?1 ORDER BY id",
    )?;
    let rows = stmt.query_map([member], |r| {
        Ok(MemberNote {
            id: r.get(0)?,
            member: r.get(1)?,
            body: r.get(2)?,
            author: r.get(3)?,
            created_at: r.get(4)?,
            updated_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The ID of the project of a member that is not archived.
fn writable(conn: &Connection, member: i64) -> Result<i64, Error> {
    let (member, project) = find_member(conn, member)?;
    if member.archived_at.is_some() {
        return Err(Error::Invalid("the member is archived; restore it first".into()));
    }
    Ok(project)
}

/// The text of the note `id` of the member `member`.
fn own_note(conn: &Connection, member: i64, id: i64) -> Result<String, Error> {
    let (owner, body): (i64, String) = conn
        .query_row("SELECT member_id, body FROM member_notes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or_else(|| Error::NotFound("this note does not exist anymore".into()))?;
    if owner != member {
        return Err(Error::Forbidden("this note is of another member".into()));
    }
    Ok(body)
}

fn check_text(conn: &Connection, member: i64, id: Option<i64>, body: &str) -> Result<(), Error> {
    let notes = load_notes(conn, member)?;
    let texts: Vec<_> = notes.iter().map(|n| (n.id, n.body.as_str(), false)).collect();
    check_note(&texts, id, body, false)
}

/// Writes the line of the history and the event of one change.
fn record_note(
    tx: &Transaction,
    project: i64,
    member: i64,
    note: i64,
    actor: &Actor,
    action: NoteAction,
    (old, new): (Option<&str>, Option<&str>),
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO member_note_changes (member_id, note_id, actor, action, old_body, new_body, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![member, note, actor.name(), action.as_str(), old, new, now()],
    )?;
    record(tx, "project.team", project, None)
}

// An agent writes only as one member: the caller gives the ID of that member in `member`.
impl Service {
    /// The notes of a member, oldest first.
    pub fn member_notes(&self, member: i64) -> Result<Vec<MemberNote>, Error> {
        find_member(&self.conn, member)?;
        load_notes(&self.conn, member)
    }

    /// The notes that a member reads. An archived member has no access to its memory.
    pub fn active_member_notes(&self, member: i64) -> Result<Vec<MemberNote>, Error> {
        writable(&self.conn, member)?;
        load_notes(&self.conn, member)
    }

    /// The history of the memory of a member, newest first.
    pub fn member_note_history(&self, member: i64) -> Result<Vec<NoteChange>, Error> {
        find_member(&self.conn, member)?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT note_id, actor, action, old_body, new_body, created_at FROM member_note_changes \
             WHERE member_id = ?1 ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([member], |r| {
            Ok(NoteChange {
                note: r.get(0)?,
                actor: r.get(1)?,
                action: match r.get::<_, String>(2)?.as_str() {
                    "add" => NoteAction::Add,
                    "change" => NoteAction::Change,
                    _ => NoteAction::Delete,
                },
                old_body: r.get(3)?,
                new_body: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Adds a note to the memory of a member. Returns its ID.
    pub fn add_member_note(&mut self, actor: &Actor, member: i64, body: &str) -> Result<i64, Error> {
        actor.check()?;
        let body = body.trim();
        let tx = self.write()?;
        let project = writable(&tx, member)?;
        check_text(&tx, member, None, body)?;
        tx.execute(
            "INSERT INTO member_notes (member_id, body, author, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
            params![member, body, actor.name(), now()],
        )?;
        let id = tx.last_insert_rowid();
        record_note(&tx, project, member, id, actor, NoteAction::Add, (None, Some(body)))?;
        tx.commit()?;
        Ok(id)
    }

    /// Changes the text of a note of a member.
    pub fn update_member_note(&mut self, actor: &Actor, member: i64, id: i64, body: &str) -> Result<(), Error> {
        actor.check()?;
        let body = body.trim();
        let tx = self.write()?;
        let project = writable(&tx, member)?;
        let old = own_note(&tx, member, id)?;
        check_text(&tx, member, Some(id), body)?;
        tx.execute("UPDATE member_notes SET body = ?1, updated_at = ?2 WHERE id = ?3", params![body, now(), id])?;
        record_note(&tx, project, member, id, actor, NoteAction::Change, (Some(&old), Some(body)))?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a note of a member. The history keeps its text.
    pub fn delete_member_note(&mut self, actor: &Actor, member: i64, id: i64) -> Result<(), Error> {
        actor.check()?;
        let tx = self.write()?;
        let project = writable(&tx, member)?;
        let old = own_note(&tx, member, id)?;
        tx.execute("DELETE FROM member_notes WHERE id = ?1", [id])?;
        record_note(&tx, project, member, id, actor, NoteAction::Delete, (Some(&old), None))?;
        tx.commit()?;
        Ok(())
    }
}
