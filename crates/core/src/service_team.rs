//! The team of a project: the members are presets of an agent. Only the human changes them.
//! Doc: docs/business-rules.md

use super::service_workflow::{load_workflow, save_workflow};
use super::*;
use crate::{RuleKind, ScheduleAction, Workflow};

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
    /// Works while `choice` is at its usage limit. An empty agent = none.
    pub reserve: AgentChoice,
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
    /// The agent during the usage limit of `choice`. An empty agent = none.
    pub reserve: AgentChoice,
    pub guideline: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// `None` = the member is active.
    pub archived_at: Option<i64>,
    /// The coordinator that made the member. Empty = the human.
    pub created_by: String,
}

fn load_members(conn: &Connection, tail: &str, id: i64) -> Result<Vec<Member>, Error> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.id, p.key, m.name, m.use_for, m.agent, m.model, m.effort, m.profile, m.guideline, \
         m.created_at, m.updated_at, m.archived_at, m.reserve, m.created_by \
         FROM team_members m JOIN projects p ON p.id = m.project_id WHERE {tail} ORDER BY m.id"
    ))?;
    let rows = stmt.query_map([id], |r| {
        Ok(Member {
            id: r.get(0)?,
            project: r.get(1)?,
            name: r.get(2)?,
            use_for: r.get(3)?,
            choice: AgentChoice {
                agent: r.get(4)?,
                model: r.get(5)?,
                effort: r.get(6)?,
                profile: r.get(7)?,
                member: None,
            },
            guideline: r.get(8)?,
            created_at: r.get(9)?,
            updated_at: r.get(10)?,
            archived_at: r.get(11)?,
            reserve: match r.get::<_, Option<String>>(12)? {
                Some(text) => serde_json::from_str(&text).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(12, rusqlite::types::Type::Text, Box::new(e))
                })?,
                None => AgentChoice::default(),
            },
            created_by: r.get(13)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The active members of the project `project`, oldest first.
pub(super) fn active_team(conn: &Connection, project: i64) -> Result<Vec<Member>, Error> {
    load_members(conn, "m.project_id = ?1 AND m.archived_at IS NULL", project)
}

/// The member `id` and the ID of its project.
pub(super) fn find_member(conn: &Connection, id: i64) -> Result<(Member, i64), Error> {
    let member = load_members(conn, "m.id = ?1", id)?
        .pop()
        .ok_or_else(|| Error::NotFound("this member does not exist anymore".into()))?;
    let project = find_project(conn, &member.project)?.id;
    Ok((member, project))
}

/// The value of the column `reserve`.
fn reserve_json(reserve: &AgentChoice) -> Result<Option<String>, Error> {
    let text = (!reserve.agent.is_empty()).then(|| serde_json::to_string(reserve)).transpose();
    text.map_err(|e| Error::Invalid(e.to_string()))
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
    // A member cannot be a preset of another member.
    let choice = AgentChoice { member: None, ..draft.choice }.checked()?;
    if draft.reserve.member.is_some() {
        return Err(Error::Invalid("the reserve agent cannot be a member of the team".into()));
    }
    let mut reserve = draft.reserve.cleaned()?;
    // A model without an agent has no use.
    if reserve.agent.is_empty() {
        reserve = AgentChoice::default();
    }
    Ok(MemberDraft { name, use_for, choice, reserve, guideline })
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

/// The choice with the preset of its member, and the ID of the member. A choice with no member, or with the
/// preset of a run, does not change. Call it before each read of `agent` of a saved choice.
pub(crate) fn expand(conn: &Connection, choice: AgentChoice) -> Result<AgentChoice, Error> {
    match choice.member {
        Some(id) if choice.agent.is_empty() => Ok(AgentChoice { member: Some(id), ..find_member(conn, id)?.0.choice }),
        _ => Ok(choice),
    }
}

/// The guidance about the memory of a member. It is a fixed text of Kartaro.
const MEMORY_GUIDANCE: &str = "About your memory: save a note when it helps future work, for example a preference of \
    the human, a trap, or an error that a review found. Do not save passwords, the state of a task, or facts that \
    the code already says. The memory and the instructions of the project come before your memory.";

/// The choice of an old run, for a new run. An archived member stays out of it: the CLI and the options stay,
/// so a conversation can continue.
pub(super) fn without_archived(conn: &Connection, choice: AgentChoice) -> Result<AgentChoice, Error> {
    match choice.member {
        Some(id) if find_member(conn, id)?.0.archived_at.is_some() => Ok(AgentChoice { member: None, ..choice }),
        _ => Ok(choice),
    }
}

/// Refuses a choice of a member that is not an active member of the project `project`.
pub(super) fn check_member(conn: &Connection, project: i64, choice: &AgentChoice) -> Result<(), Error> {
    let Some(id) = choice.member else { return Ok(()) };
    let (member, own) = find_member(conn, id)?;
    if own != project {
        return Err(Error::Invalid(format!("{} is a member of another project", member.name)));
    }
    if member.archived_at.is_some() {
        return Err(Error::Invalid("the member is archived; restore it first".into()));
    }
    Ok(())
}

/// The text of the agent of a card for its history.
pub(super) fn choice_text(conn: &Connection, choice: Option<&AgentChoice>) -> Result<String, Error> {
    Ok(match choice {
        None => "by the workflow".into(),
        Some(AgentChoice { member: Some(id), .. }) => format!("member {}", find_member(conn, *id)?.0.name),
        Some(choice) => choice.text(),
    })
}

/// Where the project uses a member.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberUses {
    /// The cards that are not `done` or `archived` and have the member as agent or reviewer, for example
    /// `api#3`.
    pub cards: Vec<String>,
    /// The cards where an agent of the member runs now.
    pub running: Vec<String>,
    /// The rules of the workflow. The rule `review` is the first reviewer.
    pub rules: Vec<RuleKind>,
    /// The places in `Workflow::routes`.
    pub routes: Vec<usize>,
    /// The names of the other reviewers.
    pub reviewers: Vec<String>,
    /// The ID and the name of each schedule.
    pub schedules: Vec<(i64, String)>,
}

fn workflow_uses(wf: &Workflow, id: i64, uses: &mut MemberUses) {
    let used = |c: &AgentChoice| c.member == Some(id);
    uses.rules = RuleKind::ALL.into_iter().filter(|k| used(&wf.rule(*k).choice)).collect();
    uses.routes = wf.routes.iter().enumerate().filter(|(_, r)| used(&r.choice)).map(|(i, _)| i).collect();
    uses.reviewers = wf.extra_reviewers.iter().filter(|r| used(&r.choice)).map(|r| r.name.clone()).collect();
}

/// The schedules of the project that use the member, with their actions.
fn member_schedules(conn: &Connection, project: i64, id: i64) -> Result<Vec<(i64, String, ScheduleAction)>, Error> {
    let mut stmt = conn.prepare_cached("SELECT id, name, action FROM schedules WHERE project_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
    let mut found = Vec::new();
    for row in rows {
        let (schedule, name, text) = row?;
        let action: ScheduleAction = serde_json::from_str(&text).map_err(|e| Error::Invalid(e.to_string()))?;
        if action.choice().member == Some(id) {
            found.push((schedule, name, action));
        }
    }
    Ok(found)
}

/// Removes all the uses of a member: each one goes back to the default choice. The reviewers of a card keep
/// the ID, and `Workflow::card_reviewers` ignores it. Also the finished cards lose
/// it, so a card that opens again never has an archived member.
fn clear_uses(tx: &Transaction, actor: &Actor, project: i64, member: &Member) -> Result<(), Error> {
    let id = member.id;
    let cards: Vec<i64> = column(tx, "SELECT id FROM tasks WHERE member_id = ?1 ORDER BY id", id)?;
    let old = format!("member {}", member.name);
    for card in cards {
        set_task_agent(tx, card, None)?;
        record_change(tx, card, "agent", &old, "by the workflow", actor, now())?;
    }
    let mut wf = load_workflow(tx, project)?;
    let mut uses = MemberUses::default();
    workflow_uses(&wf, id, &mut uses);
    if uses != MemberUses::default() {
        for kind in uses.rules {
            wf.rule_mut(kind).choice = AgentChoice::default();
        }
        // A route with no agent has no use.
        wf.routes.retain(|r| r.choice.member != Some(id));
        for reviewer in wf.extra_reviewers.iter_mut().filter(|r| r.choice.member == Some(id)) {
            reviewer.choice = AgentChoice::default();
        }
        save_workflow(tx, project, wf)?;
    }
    for (schedule, _, mut action) in member_schedules(tx, project, id)? {
        *action.choice_mut() = AgentChoice::default();
        let text = serde_json::to_string(&action).map_err(|e| Error::Invalid(e.to_string()))?;
        tx.execute("UPDATE schedules SET action = ?1, updated_at = ?2 WHERE id = ?3", params![text, now(), schedule])?;
    }
    // A run of a schedule that waits for its first start has no preset yet.
    tx.execute("UPDATE schedule_runs SET member_id = NULL WHERE member_id = ?1 AND agent = ''", [id])?;
    Ok(())
}

fn need_human(actor: &Actor) -> Result<(), Error> {
    match actor {
        Actor::Human => Ok(()),
        Actor::Agent(_) => Err(Error::Forbidden("only the human can change the team".into())),
    }
}

/// Adds a member, in the transaction `tx`. Does not commit. `created_by` is empty for the human.
pub(super) fn create_member_tx(
    tx: &Transaction,
    key: &str,
    draft: MemberDraft,
    created_by: &str,
) -> Result<i64, Error> {
    let MemberDraft { name, use_for, choice, reserve, guideline } = clean(draft)?;
    let project = find_project(tx, key)?.id;
    check_name(tx, project, None, &name)?;
    tx.execute(
            "INSERT INTO team_members \
             (project_id, name, use_for, agent, model, effort, profile, guideline, created_at, updated_at, reserve, created_by) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11)",
            params![
                project,
                name,
                use_for,
                choice.agent,
                choice.model,
                choice.effort,
                choice.profile,
                guideline,
                now(),
                reserve_json(&reserve)?,
                created_by
            ],
        )?;
    let id = tx.last_insert_rowid();
    record(tx, "project.team", project, None)?;
    Ok(id)
}

/// The body of `update_member`, in the transaction `tx`. Does not commit.
pub(super) fn update_member_tx(tx: &Transaction, id: i64, draft: MemberDraft) -> Result<(), Error> {
    let MemberDraft { name, use_for, choice, reserve, guideline } = clean(draft)?;
    let (member, project) = find_member(tx, id)?;
    // The name of an archived member is free for the active members.
    if member.archived_at.is_none() {
        check_name(tx, project, Some(id), &name)?;
    }
    tx.execute(
        "UPDATE team_members SET name = ?1, use_for = ?2, agent = ?3, model = ?4, effort = ?5, profile = ?6, \
             guideline = ?7, updated_at = ?8, reserve = ?10 WHERE id = ?9",
        params![
            name,
            use_for,
            choice.agent,
            choice.model,
            choice.effort,
            choice.profile,
            guideline,
            now(),
            id,
            reserve_json(&reserve)?
        ],
    )?;
    record(tx, "project.team", project, None)?;
    Ok(())
}

/// The body of `archive_member`, in the transaction `tx`. Does not commit.
pub(super) fn archive_member_tx(tx: &Transaction, actor: &Actor, id: i64) -> Result<(), Error> {
    let (member, project) = find_member(tx, id)?;
    if member.archived_at.is_some() {
        return Ok(());
    }
    clear_uses(tx, actor, project, &member)?;
    let sql = "UPDATE team_members SET archived_at = ?1, updated_at = ?1 WHERE id = ?2 AND archived_at IS NULL";
    tx.execute(sql, params![now(), id])?;
    record(tx, "project.team", project, None)?;
    Ok(())
}

impl Service {
    /// The active members of a project, oldest first.
    pub fn team(&self, key: &str) -> Result<Vec<Member>, Error> {
        let project = find_project(&self.conn, key)?;
        active_team(&self.conn, project.id)
    }

    /// The archived members of a project, oldest first.
    pub fn archived_team(&self, key: &str) -> Result<Vec<Member>, Error> {
        let project = find_project(&self.conn, key)?;
        load_members(&self.conn, "m.project_id = ?1 AND m.archived_at IS NOT NULL", project.id)
    }

    /// The members of all the projects, also the archived ones. The GUI shows their names.
    pub fn all_members(&self) -> Result<Vec<Member>, Error> {
        let own = scope(&self.conn)?;
        let mut members = load_members(&self.conn, "?1 = 0", 0)?;
        members.retain(|m| own.as_deref().is_none_or(|key| key == m.project));
        Ok(members)
    }

    /// One member, active or archived.
    pub fn member(&self, id: i64) -> Result<Member, Error> {
        Ok(find_member(&self.conn, id)?.0)
    }

    /// The choice with the preset of its member (`expand`).
    pub fn expand_choice(&self, choice: AgentChoice) -> Result<AgentChoice, Error> {
        expand(&self.conn, choice)
    }

    /// The text that an agent gets before its first prompt: the name, the guideline, the notes with their IDs
    /// and the guidance about the memory. Empty with no member, or with an archived member.
    pub fn member_context(&self, member: Option<i64>) -> Result<String, Error> {
        let Some(id) = member else { return Ok(String::new()) };
        let (member, _) = find_member(&self.conn, id)?;
        if member.archived_at.is_some() {
            return Ok(String::new());
        }
        let mut text = format!("You are {}, a member of the team of this project.", member.name);
        if !member.guideline.is_empty() {
            text += &format!("\n\nYour guideline:\n{}", member.guideline);
        }
        let notes = self.member_notes(id)?;
        if !notes.is_empty() {
            text += "\n\nYour memory (the number is the ID of the note):";
            for note in notes {
                text += &format!("\n- [{}] {}", note.id, note.body);
            }
        }
        Ok(format!("{text}\n\n{MEMORY_GUIDANCE}"))
    }

    /// The first prompt of a new conversation: the context of the member, then `prompt`. A command such as
    /// `/review` stays first, else the CLI does not run it.
    pub fn member_prompt(&self, member: Option<i64>, prompt: &str) -> Result<String, Error> {
        let context = self.member_context(member)?;
        Ok(match (context.is_empty(), prompt.starts_with('/')) {
            (true, _) => prompt.to_string(),
            (false, true) => format!("{prompt}\n\n{context}"),
            (false, false) => format!("{context}\n\n{prompt}"),
        })
    }

    /// The choice of "Run agent" of the task with the CLI `bin`. A card with a member runs as the member when
    /// `bin` is the CLI of the member.
    pub fn run_agent_choice(&self, task: i64, bin: &str) -> Result<AgentChoice, Error> {
        if let Some(own) = load_task(&self.conn, task)?.agent.filter(|own| own.member.is_some()) {
            let own = expand(&self.conn, own)?;
            if own.agent == bin {
                return Ok(own);
            }
        }
        Ok(AgentChoice::of(bin))
    }

    /// The cards, rules, routes, reviewers and schedules that use a member.
    pub fn member_uses(&self, id: i64) -> Result<MemberUses, Error> {
        let (_, project) = find_member(&self.conn, id)?;
        let sql = "SELECT p.key || '#' || t.number FROM tasks t JOIN projects p ON p.id = t.project_id \
                   WHERE (t.member_id = ?1 \
                   OR EXISTS (SELECT 1 FROM json_each(t.reviewers, '$.members') WHERE value = ?1)) \
                   AND t.status NOT IN ('done', 'archived') ORDER BY t.number";
        let mut uses = MemberUses { cards: column(&self.conn, sql, id)?, ..Default::default() };
        let sql = format!(
            "SELECT DISTINCT p.key || '#' || t.number FROM runs r JOIN tasks t ON t.id = r.task_id \
             JOIN projects p ON p.id = t.project_id WHERE r.member_id = ?1 AND r.state IN {ACTIVE_RUNS} \
             ORDER BY t.number"
        );
        uses.running = column(&self.conn, &sql, id)?;
        workflow_uses(&load_workflow(&self.conn, project)?, id, &mut uses);
        uses.schedules = member_schedules(&self.conn, project, id)?.into_iter().map(|(i, name, _)| (i, name)).collect();
        Ok(uses)
    }

    /// Adds a member to the team of a project. Returns its ID.
    pub fn create_member(&mut self, actor: &Actor, key: &str, draft: MemberDraft) -> Result<i64, Error> {
        need_human(actor)?;
        let tx = self.write()?;
        let id = create_member_tx(&tx, key, draft, "")?;
        tx.commit()?;
        Ok(id)
    }

    /// Changes all the texts of a member.
    pub fn update_member(&mut self, actor: &Actor, id: i64, draft: MemberDraft) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        update_member_tx(&tx, id, draft)?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a member from the active team and from all its uses (`clear_uses`). Kartaro keeps it.
    pub fn archive_member(&mut self, actor: &Actor, id: i64) -> Result<(), Error> {
        need_human(actor)?;
        let tx = self.write()?;
        archive_member_tx(&tx, actor, id)?;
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
