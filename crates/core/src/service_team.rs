//! The team of a project (P-130): the members are presets of an agent. Only the human changes them.

use super::*;

/// The limit of the name of a member, in characters.
pub const MAX_MEMBER_NAME_CHARS: usize = 40;
/// The limit of the text "when to use" of a member, in characters.
pub const MAX_USE_FOR_CHARS: usize = 200;
/// The limit of the guideline of a member.
pub const MAX_GUIDELINE_BYTES: usize = 8 * 1024;

/// What the human writes about a member.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberDraft {
    pub name: String,
    /// When to use the member. The planner reads it.
    pub use_for: String,
    /// The agent is mandatory.
    pub choice: AgentChoice,
    pub guideline: String,
}

/// One member of the team of a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: i64,
    /// The project key.
    pub project: String,
    pub name: String,
    pub use_for: String,
    pub choice: AgentChoice,
    pub guideline: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// `None` = the member is active.
    pub archived_at: Option<i64>,
}

fn load_members(conn: &Connection, tail: &str, id: i64) -> Result<Vec<Member>, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.id, p.key, m.name, m.use_for, m.agent, m.model, m.effort, m.profile, m.guideline, \
         m.created_at, m.updated_at, m.archived_at \
         FROM team_members m JOIN projects p ON p.id = m.project_id WHERE {tail} ORDER BY m.id"
    ))?;
    let rows = stmt.query_map([id], |r| {
        Ok(Member {
            id: r.get(0)?,
            project: r.get(1)?,
            name: r.get(2)?,
            use_for: r.get(3)?,
            choice: AgentChoice { agent: r.get(4)?, model: r.get(5)?, effort: r.get(6)?, profile: r.get(7)? },
            guideline: r.get(8)?,
            created_at: r.get(9)?,
            updated_at: r.get(10)?,
            archived_at: r.get(11)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The member `id` and the ID of its project.
pub(super) fn find_member(conn: &Connection, id: i64) -> Result<(Member, i64), Error> {
    let member = load_members(conn, "m.id = ?1", id)?
        .pop()
        .ok_or_else(|| Error::NotFound("this member does not exist anymore".into()))?;
    let project = find_project(conn, &member.project)?.id;
    Ok((member, project))
}

/// The draft with clean texts, or an error.
fn clean(draft: MemberDraft) -> Result<MemberDraft, Error> {
    let name = draft.name.trim().to_string();
    let use_for = draft.use_for.trim().to_string();
    let guideline = draft.guideline.trim().to_string();
    if name.is_empty() {
        return Err(Error::Invalid("the name is empty".into()));
    }
    if name.chars().count() > MAX_MEMBER_NAME_CHARS {
        return Err(Error::Invalid(format!("a name has at most {MAX_MEMBER_NAME_CHARS} characters")));
    }
    if use_for.chars().count() > MAX_USE_FOR_CHARS {
        return Err(Error::Invalid(format!("\"when to use\" has at most {MAX_USE_FOR_CHARS} characters")));
    }
    if guideline.len() > MAX_GUIDELINE_BYTES {
        return Err(Error::Invalid("a guideline has at most 8 KiB".into()));
    }
    Ok(MemberDraft { name, use_for, choice: draft.choice.checked()?, guideline })
}

/// Refuses a name that another active member of the project has. The case of the letters does not count.
/// The comparison is in Rust, because `NOCASE` of SQLite knows only ASCII.
fn check_name(conn: &Connection, project: i64, id: Option<i64>, name: &str) -> Result<(), Error> {
    let name_low = name.to_lowercase();
    let taken = load_members(conn, "m.project_id = ?1 AND m.archived_at IS NULL", project)?
        .iter()
        .any(|m| Some(m.id) != id && m.name.to_lowercase() == name_low);
    if taken {
        return Err(Error::Invalid(format!("the team has an active member with the name '{name}'")));
    }
    Ok(())
}

fn need_human(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("only the human can change the team".into())),
    }
}

impl Service {
    /// The active members of a project, oldest first.
    pub fn team(&self, key: &str) -> Result<Vec<Member>, Error> {
        let project = find_project(&self.conn, key)?;
        load_members(&self.conn, "m.project_id = ?1 AND m.archived_at IS NULL", project.id)
    }

    /// The archived members of a project, oldest first.
    pub fn archived_team(&self, key: &str) -> Result<Vec<Member>, Error> {
        let project = find_project(&self.conn, key)?;
        load_members(&self.conn, "m.project_id = ?1 AND m.archived_at IS NOT NULL", project.id)
    }

    /// One member, active or archived.
    pub fn member(&self, id: i64) -> Result<Member, Error> {
        Ok(find_member(&self.conn, id)?.0)
    }

    /// Adds a member to the team of a project. Returns its ID.
    pub fn create_member(&mut self, actor: &Actor, key: &str, draft: MemberDraft) -> Result<i64, Error> {
        need_human(actor)?;
        let MemberDraft { name, use_for, choice, guideline } = clean(draft)?;
        let tx = self.write()?;
        let project = find_project(&tx, key)?.id;
        check_name(&tx, project, None, &name)?;
        tx.execute(
            "INSERT INTO team_members \
             (project_id, name, use_for, agent, model, effort, profile, guideline, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            params![
                project,
                name,
                use_for,
                choice.agent,
                choice.model,
                choice.effort,
                choice.profile,
                guideline,
                now()
            ],
        )?;
        let id = tx.last_insert_rowid();
        record(&tx, "project.team", project, None)?;
        tx.commit()?;
        Ok(id)
    }

    /// Changes all the texts of a member.
    pub fn update_member(&mut self, actor: &Actor, id: i64, draft: MemberDraft) -> Result<(), Error> {
        need_human(actor)?;
        let MemberDraft { name, use_for, choice, guideline } = clean(draft)?;
        let tx = self.write()?;
        let (member, project) = find_member(&tx, id)?;
        // The name of an archived member is free for the active members.
        if member.archived_at.is_none() {
            check_name(&tx, project, Some(id), &name)?;
        }
        tx.execute(
            "UPDATE team_members SET name = ?1, use_for = ?2, agent = ?3, model = ?4, effort = ?5, profile = ?6, \
             guideline = ?7, updated_at = ?8 WHERE id = ?9",
            params![name, use_for, choice.agent, choice.model, choice.effort, choice.profile, guideline, now(), id],
        )?;
        record(&tx, "project.team", project, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a member from the active team. Kartaro keeps it.
    pub fn archive_member(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let (_, project) = find_member(&tx, id)?;
        let sql = "UPDATE team_members SET archived_at = ?1, updated_at = ?1 WHERE id = ?2 AND archived_at IS NULL";
        tx.execute(sql, params![now(), id])?;
        record(&tx, "project.team", project, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Puts an archived member back in the team.
    pub fn restore_member(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let (member, project) = find_member(&tx, id)?;
        check_name(&tx, project, Some(id), &member.name)?;
        let sql = "UPDATE team_members SET archived_at = NULL, updated_at = ?1 \
                   WHERE id = ?2 AND archived_at IS NOT NULL";
        tx.execute(sql, params![now(), id])?;
        record(&tx, "project.team", project, None)?;
        tx.commit()?;
        Ok(())
    }
}
