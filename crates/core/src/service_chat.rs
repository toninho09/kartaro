//! The conversations of a project with no card. The row in `agent_sessions` is its own owner.
//! Doc: docs/business-rules.md

use super::service_memory::memory_text;
use super::service_plan::load_plans;
use super::service_session::record_session;
use super::service_storage::chat_files;
use super::*;
use crate::config::fill_project_instructions;
use crate::usage::CostKind;
use crate::{AgentSession, SessionOwner, journal};

/// The maximum length of a title, in characters.
const TITLE_CHARS: usize = 80;

/// The title of a conversation: the first line of its first message.
fn title_of(message: &str) -> String {
    let line = message.trim().lines().next().unwrap_or_default().trim();
    if line.chars().count() <= TITLE_CHARS {
        return line.to_string();
    }
    let start: String = line.chars().take(TITLE_CHARS - 1).collect();
    format!("{}…", start.trim_end())
}

impl Service {
    /// Saves a new conversation whose process starts now.
    pub(crate) fn open_chat(
        &mut self,
        project: &str,
        choice: &AgentChoice,
        message: &str,
        folder: &Path,
    ) -> Result<i64, Error> {
        let tx = self.write()?;
        let project = find_project(&tx, project)?;
        // The memory of a member never goes into another project.
        check_member(&tx, project.id, choice)?;
        tx.execute(
            "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, title, acp, turn, created_at, started_at, member_id) \
             VALUES (?1, ?2, ?3, '', ?4, ?5, 1, 'working', ?6, ?6, ?7)",
            params![
                project.id,
                CostKind::Chat.key(),
                choice.agent,
                folder.to_string_lossy(),
                title_of(message),
                now(),
                choice.member
            ],
        )?;
        let id = tx.last_insert_rowid();
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(id)
    }

    /// The instructions and the memory of the project, for the first message of a conversation. Empty when
    /// the project has none.
    pub(crate) fn project_context(&self, key: &str) -> Result<String, Error> {
        let project = self.project(key)?;
        let mut text = fill_project_instructions("{project_instructions}", &project.instructions, str::to_string);
        let notes = self.memory(&project.key)?;
        if !notes.is_empty() {
            text = format!("{text}\n\n{}", memory_text(&project.key, &notes));
        }
        Ok(text.trim().to_string())
    }

    /// Keeps a message of the human that starts the ended conversation `id` again.
    pub(crate) fn keep_chat_message(&mut self, id: i64, text: &str) -> Result<(), Error> {
        let tx = self.write()?;
        service_coordinator_wake::keep_message(&tx, id, text)?;
        tx.commit()?;
        Ok(())
    }

    /// The agent of the ended conversation `id` starts again.
    pub(crate) fn reopen_chat(&mut self, id: i64) -> Result<(), Error> {
        let tx = self.write()?;
        let changed = tx.execute(
            "UPDATE agent_sessions SET started_at = ?1, ended_at = NULL, turn = 'working' \
             WHERE id = ?2 AND kind = 'chat' AND closed = 0 AND ended_at IS NOT NULL",
            params![now(), id],
        )?;
        if changed == 0 {
            return Err(Error::Invalid("the conversation is open already, or it does not exist".into()));
        }
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// The conversations of the project `key`. The newest one is the first. A new start does not move a conversation.
    // The conversations have the order of their creation, the newest first.
    pub fn chats(&self, key: &str) -> Result<Vec<AgentSession>, Error> {
        let project = find_project(&self.conn, key)?;
        let tail = "WHERE s.project_id = ?1 AND s.kind = 'chat' AND s.closed = 0 ORDER BY s.created_at DESC, s.id DESC";
        self.sessions(tail, [project.id])
    }

    /// The human saw the conversation `id`. A seen one writes nothing, so a reload does not make a new event.
    pub fn mark_chat_seen(&mut self, id: i64) -> Result<(), Error> {
        let unread: bool =
            self.conn.query_row("SELECT unread FROM agent_sessions WHERE id = ?1", [id], |r| r.get(0))?;
        if !unread {
            return Ok(());
        }
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET unread = 0 WHERE id = ?1", [id])?;
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Puts the conversation `id` in the pinned ones, or takes it out. Only the human can do it.
    pub fn pin_chat(&mut self, actor: &Actor, id: i64, pinned: bool) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot pin a conversation".into()));
        }
        let s = self.last_session(SessionOwner::Chat(id))?.filter(|s| s.owner == SessionOwner::Chat(id));
        s.ok_or_else(|| Error::NotFound(format!("no conversation {id}")))?;
        let tx = self.write()?;
        tx.execute("UPDATE agent_sessions SET pinned = ?1 WHERE id = ?2", rusqlite::params![pinned, id])?;
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Starts the close of the idle conversation `id`. `false`: it must stay open, because a request or
    /// a plan is open, or the agent has no ID to continue it. The caller ends the process after `true`. From
    /// then on, `send_acp` refuses a message, so no message goes away with the process.
    pub fn close_idle_chat(&mut self, id: i64) -> Result<bool, Error> {
        let tx = self.write()?;
        let quiet: bool = tx.query_row(
            "SELECT session <> '' AND NOT EXISTS (SELECT 1 FROM acp_requests r WHERE r.session_id = s.id \
             AND r.state <> 'done') FROM agent_sessions s WHERE s.id = ?1",
            [id],
            |r| r.get(0),
        )?;
        if !quiet || load_plans(&tx, "l.chat_id = ?1", id)?.iter().any(|p| p.state.open()) {
            return Ok(false);
        }
        // No turn and not `idle`: the process is on its way out.
        tx.execute("UPDATE agent_sessions SET turn = '' WHERE id = ?1", [id])?;
        record_session(&tx, id)?;
        tx.commit()?;
        Ok(true)
    }

    /// Deletes the text of the ended conversation `id`. Its cost stays in the project. Only the human can
    /// do it.
    pub fn delete_chat(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete a conversation".into()));
        }
        let s = self.last_session(SessionOwner::Chat(id))?.filter(|s| s.owner == SessionOwner::Chat(id));
        s.ok_or_else(|| Error::NotFound(format!("no conversation {id}")))?;
        // The next event wakes this conversation.
        if self.is_coordinator(id)? {
            return Err(Error::Invalid(
                "the coordinator uses this conversation; start a new context or turn the autonomous mode off first"
                    .into(),
            ));
        }
        let tx = self.write()?;
        let changed = tx
            .execute("UPDATE agent_sessions SET closed = 1, title = '' WHERE id = ?1 AND ended_at IS NOT NULL", [id])?;
        if changed == 0 {
            return Err(Error::Invalid("the conversation is open; end it first".into()));
        }
        tx.execute("DELETE FROM acp_requests WHERE session_id = ?1", [id])?;
        record_session(&tx, id)?;
        tx.commit()?;
        for file in chat_files(self.home(), id) {
            journal::remove_file(&file);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_the_first_line_and_has_a_limit() {
        assert_eq!(title_of("\n  Why?  \nmore"), "Why?");
        assert_eq!(title_of(&"é".repeat(80)), "é".repeat(80));
        assert_eq!(title_of(&"é".repeat(81)), format!("{}…", "é".repeat(79)));
    }
}
