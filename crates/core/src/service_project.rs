//! The projects: the list, the settings, the order and the repositories.
//! Doc: docs/business-rules.md

use super::*;
use crate::platform::{self, real_path, user_home};
use crate::sandbox::{self, Policy, SECRETS};
use crate::workflow::{Autonomy, AutonomySetup};
use std::path::Component;

// The GUI suggests the key as a slug of the name: lowercase words with `-`, no accents.
pub(super) fn clean_project_key(key: &str) -> Result<String, Error> {
    let key = key.trim().to_lowercase();
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(Error::Invalid("project key must use only a-z, 0-9, '-' and '_'".into()));
    }
    Ok(key)
}

pub(super) fn insert_project(tx: &Transaction, key: &str, name: &str) -> Result<i64, Error> {
    let pos: f64 = tx.query_row("SELECT COALESCE(MAX(position), 0) + 1 FROM projects", [], |r| r.get(0))?;
    tx.execute("INSERT INTO projects (key, name, position) VALUES (?1, ?2, ?3)", params![key, name, pos]).map_err(
        |e| match e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                Error::Invalid(format!("project '{key}' exists"))
            }
            e => e.into(),
        },
    )?;
    Ok(tx.last_insert_rowid())
}

/// Saves the pause of a project, with its event.
pub(super) fn write_paused(tx: &Transaction, project: i64, paused: bool) -> Result<(), Error> {
    tx.execute("UPDATE projects SET paused = ?1 WHERE id = ?2", params![paused, project])?;
    record(tx, "project.paused", project, None)
}

/// `true` when the project can have worktrees. A project with no folder gets its repository later.
pub(super) fn has_git(folder: Option<&Path>) -> bool {
    folder.is_none_or(|dir| !crate::merge::targets(dir).is_empty())
}

pub(super) const PROJECT_COLUMNS: &str = "p.id, p.key, p.name, p.agents_can_finish, \
     (SELECT json_group_array(remote) FROM (SELECT remote FROM project_repos WHERE project_id = p.id ORDER BY remote)), \
     (SELECT count(*) FROM tasks t WHERE t.project_id = p.id AND t.status NOT IN ('done','archived')), \
     p.archived, p.paused, p.wip_limit, p.icon, p.color, \
     (SELECT json_group_array(json_object('command', command, 'timeout_s', timeout_s)) \
      FROM (SELECT command, timeout_s FROM project_checks WHERE project_id = p.id ORDER BY position)), \
     p.setup_command, p.setup_timeout_s, p.instructions, p.sandbox, p.check_mode, p.check_on_failure, \
     p.coordinator";

pub(super) fn project_row(r: &Row) -> rusqlite::Result<Project> {
    Ok(Project {
        id: r.get(0)?,
        key: r.get(1)?,
        name: r.get(2)?,
        agents_can_finish: r.get(3)?,
        repos: r
            .get::<_, Option<String>>(4)?
            .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
            .unwrap_or_default(),
        open_tasks: r.get(5)?,
        archived: r.get(6)?,
        paused: r.get(7)?,
        wip_limit: r.get(8)?,
        icon: r.get(9)?,
        color: r.get(10)?,
        checks: serde_json::from_str(&r.get::<_, String>(11)?).unwrap_or_default(),
        setup_command: r.get(12)?,
        setup_timeout_s: r.get(13)?,
        instructions: r.get(14)?,
        // A text that is not valid must not turn the sandbox off with no error.
        sandbox: serde_json::from_str(&r.get::<_, String>(15)?)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(15, rusqlite::types::Type::Text, Box::new(e)))?,
        check_mode: match r.get::<_, String>(16)?.as_str() {
            "parallel" => CheckMode::Parallel,
            _ => CheckMode::Sequential,
        },
        check_on_failure: match r.get::<_, String>(17)?.as_str() {
            "run-all" => CheckOnFailure::RunAll,
            _ => CheckOnFailure::Stop,
        },
        // A text that is not valid turns the mode off: the human keeps the control.
        coordinator: serde_json::from_str(&r.get::<_, String>(18)?).unwrap_or_default(),
    })
}

/// The project with the key `key`, with or without the archive.
pub(super) fn find_project(conn: &Connection, key: &str) -> Result<Project, Error> {
    // The keys are in lower case (create_project).
    let key = key.trim().to_lowercase();
    check_scope(conn, Some(&key))?;
    conn.query_row(&format!("SELECT {PROJECT_COLUMNS} FROM projects p WHERE p.key = ?1"), [&key], project_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("no project '{key}'")))
}

pub(super) fn list_projects(conn: &Connection, include_archived: bool) -> Result<Vec<Project>, Error> {
    let where_sql = if include_archived { "" } else { "WHERE p.archived = 0" };
    let sql = format!("SELECT {PROJECT_COLUMNS} FROM projects p {where_sql} ORDER BY p.position, p.id");
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], project_row)?;
    let mut projects = rows.collect::<Result<Vec<_>, _>>()?;
    if let Some(own) = scope(conn)? {
        projects.retain(|p| p.key == own);
    }
    Ok(projects)
}

/// The ordered check commands of a project.
pub(super) fn project_checks(conn: &Connection, project_id: i64) -> Result<CheckList, Error> {
    let mut stmt =
        conn.prepare_cached("SELECT command, timeout_s FROM project_checks WHERE project_id = ?1 ORDER BY position")?;
    let rows = stmt.query_map([project_id], |r| Ok(CheckItem { command: r.get(0)?, timeout_s: r.get(1)? }))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// `true` when the project links to at least one repository.
pub(super) fn is_linked(conn: &Connection, project_id: i64) -> Result<bool, Error> {
    Ok(conn
        .query_row("SELECT EXISTS (SELECT 1 FROM project_repos WHERE project_id = ?1)", [project_id], |r| r.get(0))?)
}

/// The sandbox of a project with the option on.
#[derive(Debug, Clone)]
pub struct ProjectSandbox {
    project: String,
    settings: SandboxSettings,
}

impl ProjectSandbox {
    /// The policy of a process of the CLI `agent` in `run_dir`, with the data folder `data`. `agent` is
    /// empty for a command of the project (A-41). The process cannot write in `keep`: no extra folder of
    /// the human opens it.
    pub fn policy(&self, run_dir: &Path, agent: &str, data: &Path, keep: Option<&Path>) -> Result<Policy, Error> {
        let key = &self.project;
        let cannot = |why: String| Error::Invalid(format!("the sandbox of {key} is on, but it cannot start: {why}"));
        platform::sandbox_ready().map_err(cannot)?;
        let home = user_home().ok_or_else(|| cannot("HOME is not set".into()))?;
        let full = |list: &[String]| list.iter().map(|p| full_path(p, &home)).collect::<Vec<_>>();
        let real = |path: &Path| platform::real_path(path).unwrap_or_else(|_| path.to_path_buf());
        // An extra folder cannot open the data folder again.
        let (hidden_data, keep) = (real(data), keep.map(real));
        let mut writable = full(&self.settings.writable);
        writable.retain(|p| {
            let p = real(p);
            !p.starts_with(&hidden_data) && !keep.as_ref().is_some_and(|k| p.starts_with(k) || k.starts_with(&p))
        });
        // The sandbox does not let the agent run a file that it cannot read.
        let mut hidden = full(&self.settings.hidden);
        hidden.extend(blocked_files(&self.settings.blocked, platform::login_shell_path(), &home));
        let own = platform::OWN_SANDBOX.contains(&agent);
        // The CLI itself is not in its own sandbox, so its commands do not need its state folders.
        let state = if own { "" } else { agent };
        sandbox::policy(run_dir, state, &writable, &hidden, &self.settings.allowed)
            .and_then(|mut policy| {
                policy.hide_data(data)?;
                Ok(Policy { project: key.clone(), own, ..policy })
            })
            .map_err(|e| cannot(e.to_string()))
    }
}

impl Service {
    pub fn list_projects(&self) -> Result<Vec<Project>, Error> {
        list_projects(&self.conn, false)
    }

    /// The archived projects, in board order. The Settings dialog shows them.
    pub fn list_archived_projects(&self) -> Result<Vec<Project>, Error> {
        Ok(list_projects(&self.conn, true)?.into_iter().filter(|p| p.archived).collect())
    }

    pub fn project(&self, key: &str) -> Result<Project, Error> {
        find_project(&self.conn, key)
    }

    /// Creates a project. The key is short and used in task IDs (`api#12`).
    pub fn create_project(&mut self, key: &str, name: &str) -> Result<Project, Error> {
        self.create_project_with(key, name, None, &AutonomySetup::default()).map(|(p, _)| p)
    }

    /// Creates a project and links a repository identity in one transaction. `path` is the local
    /// folder of the repo (A-21).
    pub fn create_linked_project(
        &mut self,
        key: &str,
        name: &str,
        remote: &str,
        path: Option<&Path>,
    ) -> Result<(Project, String), Error> {
        self.create_project_with(key, name, Some((remote, path)), &AutonomySetup::default())
    }

    /// Creates a project with its link and its autonomy in one transaction. Gives the project
    /// and the identity of the link, which is empty with no link.
    pub fn create_project_with(
        &mut self,
        key: &str,
        name: &str,
        link: Option<(&str, Option<&Path>)>,
        setup: &AutonomySetup,
    ) -> Result<(Project, String), Error> {
        let key = clean_project_key(key)?;
        let name = name.trim();
        let name = if name.is_empty() { key.as_str() } else { name };
        let id = link.map(|(remote, _)| repo::normalize_remote(remote)).unwrap_or_default();
        if link.is_some() && id.is_empty() {
            return Err(Error::Invalid("the remote cannot be empty".into()));
        }
        let git = has_git(link.and_then(|(_, path)| path));
        let tx = self.write()?;
        let linked: bool =
            tx.query_row("SELECT EXISTS (SELECT 1 FROM project_repos WHERE remote = ?1)", [&id], |row| row.get(0))?;
        if linked {
            return Err(Error::Forbidden(format!("{id} is already linked to another project")));
        }
        let project_id = insert_project(&tx, &key, name)?;
        record(&tx, "project.created", project_id, None)?;
        if let Some((_, path)) = link {
            tx.execute(
                "INSERT INTO project_repos (project_id, remote, path) VALUES (?1, ?2, ?3)",
                params![project_id, id, path.map(|p| p.to_string_lossy().into_owned())],
            )?;
            record(&tx, "project.updated", project_id, None)?;
        }
        if setup.mode != Autonomy::Off {
            service_workflow::apply_autonomy(&tx, project_id, setup, git)?;
        }
        let project = find_project(&tx, &key)?;
        tx.commit()?;
        Ok((project, id))
    }

    pub fn set_agents_can_finish(&mut self, key: &str, value: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET agents_can_finish = ?1 WHERE id = ?2", params![value, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Changes the name of a project. The key does not change, so task IDs stay.
    pub fn rename_project(&mut self, key: &str, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("project name cannot be empty".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET name = ?1 WHERE id = ?2", params![name, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// What waits on the project: the open questions, the reviews and the active runs. The human confirms
    /// this list before the archive.
    pub fn archive_pending(&self, key: &str) -> Result<Vec<String>, Error> {
        let p = find_project(&self.conn, key)?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT number, 'waits for your answer' FROM tasks WHERE project_id = ?1 AND status = 'awaiting_human' \
             UNION ALL SELECT number, 'waits for your review' FROM tasks WHERE project_id = ?1 AND status = 'review' \
             UNION ALL SELECT t.number, 'has an active run' FROM runs r JOIN tasks t ON t.id = r.task_id \
             WHERE t.project_id = ?1 AND r.state IN {ACTIVE_RUNS}"
        ))?;
        let rows = stmt.query_map([p.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| row.map(|(number, what)| format!("{}#{number} {what}", p.key)).map_err(Error::from)).collect()
    }

    /// Removes the link of a repository from a project. When the project works in that
    /// repository, an active run, a worktree or a card in the merge queue blocks it.
    pub fn unlink_repo(&mut self, key: &str, remote: &str) -> Result<String, Error> {
        let id = repo::normalize_remote(remote);
        let used = self.repo_path(key)?;
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let path: Option<Option<String>> = tx
            .query_row("SELECT path FROM project_repos WHERE project_id = ?1 AND remote = ?2", params![p.id, id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(path) = path else {
            return Err(Error::NotFound(format!("{id} is not linked to {key}")));
        };
        if used.is_some() && path.map(PathBuf::from) == used {
            let mut blocks = Vec::new();
            let mut stmt = tx.prepare(&format!(
                "SELECT t.number, 'has an active run', NULL FROM runs r JOIN tasks t ON t.id = r.task_id \
                 WHERE t.project_id = ?1 AND r.state IN {ACTIVE_RUNS} \
                 UNION SELECT t.number, 'waits in the merge queue', NULL FROM merge_queue q \
                 JOIN tasks t ON t.id = q.task_id WHERE t.project_id = ?1 \
                 UNION SELECT t.number, 'has a worktree', w.folder FROM card_worktrees w \
                 JOIN tasks t ON t.id = w.task_id WHERE t.project_id = ?1 AND w.folder IS NOT NULL \
                 ORDER BY 1, 2"
            ))?;
            let rows = stmt.query_map([p.id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?))
            })?;
            for row in rows {
                let (number, what, folder) = row?;
                if folder.is_none_or(|folder| Path::new(&folder).is_dir()) {
                    blocks.push(format!("{key}#{number} {what}"));
                }
            }
            if !blocks.is_empty() {
                return Err(Error::Invalid(format!("cannot unlink {id}: {}", blocks.join(", "))));
            }
        }
        tx.execute("DELETE FROM project_repos WHERE project_id = ?1 AND remote = ?2", params![p.id, id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(id)
    }

    /// Archives or unarchives a project. The tasks stay in the database. The lists hide an archived project, but lookups still find it.
    pub fn archive_project(&mut self, key: &str, archived: bool) -> Result<(), Error> {
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET archived = ?1 WHERE id = ?2", params![archived, p.id])?;
        if archived {
            // No agent works on a project that the human does not see.
            let tail = format!("WHERE t.project_id = ?1 AND r.state IN {ACTIVE_RUNS}");
            for run in service_workflow::load_runs(&tx, &tail, p.id)? {
                service_workflow::set_state(&tx, &run, crate::RunState::Cancelled, "the project is archived")?;
                service_workflow::keep_slot(&tx, &run)?;
            }
        }
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Pauses or resumes the agents on the project. Only a human can do it.
    pub fn set_paused(&mut self, actor: &Actor, key: &str, paused: bool) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot pause or resume a project".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        write_paused(&tx, p.id, paused)?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the WIP limit for `doing` of the project. 0 = no limit. Only a human can do it.
    pub fn set_wip_limit(&mut self, actor: &Actor, key: &str, limit: i64) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the WIP limit".into()));
        }
        if limit < 0 {
            return Err(Error::Invalid("WIP limit cannot be negative".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET wip_limit = ?1 WHERE id = ?2", params![limit, p.id])?;
        record(&tx, "project.wip_limit", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces the ordered check commands of the project, their mode and their option for a failure.
    /// An empty list removes the check. Only a human can do it.
    pub fn set_check(
        &mut self,
        actor: &Actor,
        key: &str,
        commands: &[CheckItem],
        mode: CheckMode,
        on_failure: CheckOnFailure,
    ) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the check command".into()));
        }
        if commands.iter().any(|c| !(1..=3600).contains(&c.timeout_s)) {
            return Err(Error::Invalid("the check time limit must be 1 to 3600 seconds".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let old = p.checks.clone();
        let new: CheckList = commands
            .iter()
            .filter_map(|item| {
                let command = item.command.trim();
                (!command.is_empty()).then(|| CheckItem { command: command.into(), timeout_s: item.timeout_s })
            })
            .collect();
        tx.execute(
            "UPDATE projects SET check_mode = ?1, check_on_failure = ?2 WHERE id = ?3",
            params![mode.as_str(), on_failure.as_str(), p.id],
        )?;
        tx.execute("DELETE FROM project_checks WHERE project_id = ?1", [p.id])?;
        for (position, item) in new.iter().enumerate() {
            tx.execute(
                "INSERT INTO project_checks (project_id, position, command, timeout_s) VALUES (?1, ?2, ?3, ?4)",
                params![p.id, position as i64, item.command, item.timeout_s],
            )?;
        }
        if !service_check::same_commands(&old, &new) {
            service_check::restart_checks(&tx, p.id, new.is_empty())?;
        }
        record(&tx, "project.check", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the command that prepares each new worktree, and its time limit in seconds. An empty
    /// command removes it. Only a human can do it.
    pub fn set_setup(&mut self, actor: &Actor, key: &str, command: &str, timeout_s: i64) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the setup command".into()));
        }
        if !(1..=3600).contains(&timeout_s) {
            return Err(Error::Invalid("the setup time limit must be 1 to 3600 seconds".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute(
            "UPDATE projects SET setup_command = ?1, setup_timeout_s = ?2 WHERE id = ?3",
            params![command.trim(), timeout_s, p.id],
        )?;
        record(&tx, "project.setup", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The sandbox of a new start of an agent of the CLI `agent` of the project `key` in `run_dir`. `None`:
    /// the project does not use it. All the starts of agents get the sandbox from here, at each start, so a
    /// change applies only to the next one. An error means: do not start the agent. `data` is the data
    /// folder of Kartaro, which the sandbox hides.
    // All starts of agents get their sandbox from here (A-39).
    pub fn sandbox_policy(&self, key: &str, run_dir: &Path, agent: &str, data: &Path) -> Result<Option<Policy>, Error> {
        self.project_sandbox(key)?.map(|sandbox| sandbox.policy(run_dir, agent, data, None)).transpose()
    }

    /// The agents of the project that log in through the keyring, so they get the session D-Bus (A-42):
    /// the default agent and the agents of the workflow.
    pub fn keyring_agents(&self, key: &str, default_agent: &str) -> Result<Vec<&'static str>, Error> {
        let workflow = serde_json::to_string(&self.workflow(key)?).map_err(|e| Error::Invalid(e.to_string()))?;
        let used = |agent: &&str| default_agent == *agent || workflow.contains(&format!(r#""agent":"{agent}""#));
        Ok(sandbox::KEYRING.iter().copied().filter(used).collect())
    }

    /// The sandbox choice of a project, to make the policy of a folder later. `None`: the option is off.
    pub fn project_sandbox(&self, key: &str) -> Result<Option<ProjectSandbox>, Error> {
        let project = self.project(key)?;
        Ok(project.sandbox.on.then_some(ProjectSandbox { project: project.key, settings: project.sandbox }))
    }

    /// Changes the sandbox choice and the path lists of a project, and returns the new values. Only a
    /// human can do it (A-38).
    pub fn set_sandbox(&mut self, actor: &Actor, key: &str, change: &SandboxChange) -> Result<SandboxSettings, Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the sandbox".into()));
        }
        let home = user_home().ok_or_else(|| Error::Invalid("the sandbox needs HOME".into()))?;
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let mut sandbox = p.sandbox;
        change_sandbox(&mut sandbox, change, &home)?;
        let text = serde_json::to_string(&sandbox).map_err(|e| Error::Invalid(e.to_string()))?;
        tx.execute("UPDATE projects SET sandbox = ?1 WHERE id = ?2", params![text, p.id])?;
        record(&tx, "project.sandbox", p.id, None)?;
        tx.commit()?;
        Ok(sandbox)
    }

    /// Sets the instructions of the project that the prompts of the agents get. An empty
    /// text removes them. Only a human can change them.
    pub fn set_project_instructions(&mut self, actor: &Actor, key: &str, text: &str) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot change the project instructions".into()));
        }
        let text = text.trim();
        if text.len() > MAX_PROJECT_INSTRUCTIONS_BYTES {
            return Err(Error::Invalid("the project instructions are larger than 8 KiB".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET instructions = ?1 WHERE id = ?2", params![text, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// The setup command of the project with its time limit. `None` = no setup.
    pub fn setup_for(&self, key: &str) -> Result<Option<crate::CheckCommand>, Error> {
        let p = find_project(&self.conn, key)?;
        let limit = Duration::from_secs(p.setup_timeout_s.max(1) as u64);
        Ok(Some(p.setup_command).filter(|c| !c.is_empty()).map(|c| (c, limit)))
    }

    /// The check that this update must pass before it writes: the ordered list of commands.
    /// `None` when the actor is a human, the update does not move the task into `review`, the
    /// project has no check command, or the update sends `none: true`. Also `None` when Kartaro runs the
    /// check after the move.
    pub fn check_for(&self, actor: &Actor, reference: &str, up: &TaskUpdate) -> Result<Option<CheckList>, Error> {
        let task = find_task(&self.conn, reference)?;
        Ok(match needed_check(&self.conn, actor, &task, up)? {
            NeededCheck::Now(commands) => Some(commands),
            NeededCheck::No | NeededCheck::Later => None,
        })
    }

    /// Adds the report of a check or setup to the work log of the task.
    pub fn record_check_failure(
        &mut self,
        actor: &Actor,
        reference: &str,
        outcome: &crate::check::CheckOutcome,
    ) -> Result<(), Error> {
        self.add_log(actor, reference, &service_check::failure_log(outcome)).map(|_| ())
    }

    /// Sets the icon of a project. An empty value gives the first letter. Returns an error
    /// for a name that is not in `PROJECT_ICONS`.
    pub fn set_project_icon(&mut self, key: &str, icon: &str) -> Result<(), Error> {
        let icon = icon.trim();
        if !icon.is_empty() && !crate::PROJECT_ICONS.contains(&icon) {
            return Err(Error::Invalid(format!("unknown project icon '{icon}'")));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET icon = ?1 WHERE id = ?2", params![icon, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the color of a project. An empty value gives the color from the key. Returns an
    /// error for a value that is not in `PROJECT_COLORS`.
    pub fn set_project_color(&mut self, key: &str, color: &str) -> Result<(), Error> {
        let color = color.trim();
        if !color.is_empty() && !crate::PROJECT_COLORS.contains(&color) {
            return Err(Error::Invalid(format!("unknown project color '{color}'")));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        tx.execute("UPDATE projects SET color = ?1 WHERE id = ?2", params![color, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Moves a project before the project `before`, or to the end when `before` is `None`.
    /// Only the visible (not archived) projects count. The new position is the middle value
    /// between the neighbours. When no value is free between them, the projects get new positions.
    pub fn reorder_project(&mut self, key: &str, before: Option<&str>) -> Result<(), Error> {
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        if p.archived {
            return Err(Error::Invalid(format!("project '{}' is archived", p.key)));
        }
        let visible: Vec<(i64, f64)> = {
            let mut stmt = tx.prepare("SELECT id, position FROM projects WHERE archived = 0 ORDER BY position, id")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let visible: Vec<(i64, f64)> = visible.into_iter().filter(|(id, _)| *id != p.id).collect();
        let position = match before {
            Some(target) => {
                let target_p = find_project(&tx, target)?;
                if target_p.id == p.id {
                    return Err(Error::Invalid("a project cannot go before itself".into()));
                }
                if target_p.archived {
                    return Err(Error::Invalid(format!("project '{}' is archived", target_p.key)));
                }
                let i = visible.iter().position(|(id, _)| *id == target_p.id).unwrap_or(visible.len());
                match (i.checked_sub(1).map(|j| visible[j].1), visible.get(i).map(|x| x.1)) {
                    (Some(a), Some(b)) if a < (a + b) / 2. && (a + b) / 2. < b => (a + b) / 2.,
                    (Some(_), Some(_)) => {
                        for (n, (id, _)) in visible.iter().enumerate() {
                            tx.execute("UPDATE projects SET position = ?1 WHERE id = ?2", params![n as f64, id])?;
                        }
                        i as f64 - 0.5
                    }
                    (None, Some(b)) => b - 1.,
                    (Some(a), None) => a + 1.,
                    (None, None) => 0.,
                }
            }
            None => {
                let max = visible.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
                if max.is_finite() { max + 1. } else { 1. }
            }
        };
        tx.execute("UPDATE projects SET position = ?1 WHERE id = ?2", params![position, p.id])?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a project and its repositories. A project with tasks needs `force = true`.
    /// Only a human can delete a project.
    pub fn delete_project(&mut self, actor: &Actor, key: &str, force: bool) -> Result<(), Error> {
        actor.check()?;
        if matches!(actor, Actor::Agent(_)) {
            return Err(Error::Forbidden("agents cannot delete projects".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let count: i64 = tx.query_row("SELECT count(*) FROM tasks WHERE project_id = ?1", [p.id], |r| r.get(0))?;
        if count > 0 && !force {
            return Err(Error::Invalid(format!(
                "project '{}' has tasks; delete the tasks first, or use --force",
                p.key
            )));
        }
        // The cascade removes the rows. The files go after the commit.
        let files = task_files(&tx, "SELECT id FROM tasks WHERE project_id = ?1", p.id)?;
        record(&tx, "project.deleted", p.id, None)?;
        tx.execute("DELETE FROM projects WHERE id = ?1", [p.id])?;
        tx.commit()?;
        remove_files(&self.files, files);
        Ok(())
    }

    /// Links a repository identity (git remote URL or `path:/dir`) to a project. `path` is the local
    /// folder of the repo (A-21). A new link of a linked repo with a new path changes the path.
    pub fn link_repo(&mut self, key: &str, remote: &str, path: Option<&Path>) -> Result<String, Error> {
        let id = repo::normalize_remote(remote);
        if id.is_empty() {
            return Err(Error::Invalid("the remote cannot be empty".into()));
        }
        let tx = self.write()?;
        let p = find_project(&tx, key)?;
        let linked: Option<i64> = tx
            .query_row("SELECT project_id FROM project_repos WHERE remote = ?1", [&id], |row| row.get(0))
            .optional()?;
        if let Some(project_id) = linked {
            if project_id != p.id {
                return Err(Error::Forbidden(format!("{id} is already linked to another project")));
            }
            if let Some(path) = path {
                let changed = tx.execute(
                    "UPDATE project_repos SET path = ?1 WHERE remote = ?2 AND path IS NOT ?1",
                    params![path.to_string_lossy(), id],
                )?;
                if changed > 0 {
                    record(&tx, "project.updated", p.id, None)?;
                    tx.commit()?;
                }
            }
            return Ok(id);
        }
        tx.execute(
            "INSERT INTO project_repos (project_id, remote, path) VALUES (?1, ?2, ?3)",
            params![p.id, id, path.map(|p| p.to_string_lossy().into_owned())],
        )?;
        record(&tx, "project.updated", p.id, None)?;
        tx.commit()?;
        Ok(id)
    }

    /// Saves `dir` as the folder of its linked repo when the repo has no folder (A-21).
    /// `kartaro mcp` calls it at start.
    pub fn remember_repo_path(&mut self, dir: &Path) -> Result<(), Error> {
        let ids = repo::identities(dir);
        let tx = self.write()?;
        for id in ids {
            let row: Option<(i64, Option<String>)> = tx
                .query_row("SELECT project_id, path FROM project_repos WHERE remote = ?1", [&id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            if let Some((project_id, path)) = row {
                if path.is_none() {
                    tx.execute(
                        "UPDATE project_repos SET path = ?1 WHERE remote = ?2",
                        params![dir.to_string_lossy(), id],
                    )?;
                    record(&tx, "project.updated", project_id, None)?;
                    tx.commit()?;
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// The first saved repo folder of the project that exists on disk (A-21).
    pub fn repo_path(&self, key: &str) -> Result<Option<PathBuf>, Error> {
        let p = find_project(&self.conn, key)?;
        let paths: Vec<String> = column(
            &self.conn,
            "SELECT path FROM project_repos WHERE project_id = ?1 AND path IS NOT NULL ORDER BY rowid",
            p.id,
        )?;
        Ok(paths.into_iter().map(PathBuf::from).find(|p| p.is_dir()))
    }

    /// Finds the project of a directory by its git remotes, then by its path.
    pub fn resolve_project(&self, dir: &Path) -> Result<Option<Project>, Error> {
        // With a limit, the folder does not select the project: the agent can change the folder.
        if let Some(own) = scope(&self.conn)? {
            return self.project(&own).map(Some);
        }
        for id in repo::identities(dir) {
            let key: Option<String> = self
                .conn
                .query_row(
                    "SELECT p.key FROM project_repos r JOIN projects p ON p.id = r.project_id WHERE r.remote = ?1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(key) = key {
                return self.project(&key).map(Some);
            }
        }
        Ok(None)
    }
}

fn change_sandbox(sandbox: &mut SandboxSettings, change: &SandboxChange, home: &Path) -> Result<(), Error> {
    sandbox.on = change.on.unwrap_or(sandbox.on);
    for path in &change.write {
        let path = sandbox_path(path)?;
        // Also the folders above the home, and a link to one of them.
        let full = full_path(&path, home);
        if full.parent().is_none() || full_path("~", home).starts_with(&full) {
            return Err(Error::Invalid(format!("the sandbox cannot let the agents write in all of {path}")));
        }
        add_path(&mut sandbox.writable, path, home);
    }
    for path in &change.no_write {
        let path = sandbox_path(path)?;
        if !remove_path(&mut sandbox.writable, &path, home) {
            return Err(Error::Invalid(format!("{path} is not in the writable list")));
        }
    }
    for path in &change.hide {
        let path = sandbox_path(path)?;
        match secret(&path, home) {
            // A default secret is hidden with no entry in the list.
            Some(secret) => sandbox.allowed.retain(|allowed| *allowed != secret),
            None => add_path(&mut sandbox.hidden, path, home),
        }
    }
    for path in &change.unhide {
        let path = sandbox_path(path)?;
        let removed = remove_path(&mut sandbox.hidden, &path, home);
        match secret(&path, home) {
            Some(secret) => add_path(&mut sandbox.allowed, secret, home),
            None if removed => {}
            None => return Err(Error::Invalid(format!("{path} is not in the hidden list"))),
        }
    }
    for program in &change.block {
        let program = blocked_entry(program)?;
        if !sandbox.blocked.iter().any(|entry| same_program(entry, &program, home)) {
            sandbox.blocked.push(program);
        }
    }
    for program in &change.unblock {
        let (program, len) = (blocked_entry(program)?, sandbox.blocked.len());
        sandbox.blocked.retain(|entry| !same_program(entry, &program, home));
        if sandbox.blocked.len() == len {
            return Err(Error::Invalid(format!("{program} is not in the blocked list")));
        }
    }
    Ok(())
}

/// `true` when the entry of the blocked list is a name to search in `PATH`, not a path.
fn is_name(program: &str) -> bool {
    !program.contains('/') && !program.starts_with('~')
}

/// The text that the blocked list keeps: a path as in `sandbox_path`, or the name of a program.
fn blocked_entry(text: &str) -> Result<String, Error> {
    let name = text.trim();
    if !is_name(name) {
        return sandbox_path(name);
    }
    // `docker push` would block nothing: the sandbox does not see the arguments.
    if name.is_empty() || name == "." || name == ".." || name.contains(char::is_whitespace) {
        return Err(Error::Invalid(format!("'{text}' is not the name or the path of one program")));
    }
    Ok(name.into())
}

fn same_program(a: &str, b: &str, home: &Path) -> bool {
    a == b || (!is_name(a) && !is_name(b) && full_path(a, home) == full_path(b, home))
}

/// The files of the blocked programs. A name gives its file in each folder of `path`.
fn blocked_files(blocked: &[String], path: &str, home: &Path) -> Vec<PathBuf> {
    let files = |program: &String| match is_name(program) {
        true => std::env::split_paths(path).map(|dir| dir.join(program)).filter(|file| file.is_file()).collect(),
        false => vec![full_path(program, home)],
    };
    blocked.iter().flat_map(files).collect()
}

/// The path that the list keeps: no `.` part and no `/` at the end.
fn sandbox_path(text: &str) -> Result<String, Error> {
    let path = Path::new(text.trim());
    if !(path.is_absolute() || path.starts_with("~")) {
        return Err(Error::Invalid(format!("'{text}' is not an absolute path or a path with ~")));
    }
    // `..` after a link goes to another folder than the text says.
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(Error::Invalid(format!("'{text}' cannot have '..'")));
    }
    let path: PathBuf = path.components().collect();
    Ok(path.to_string_lossy().into_owned())
}

/// The folder or file that `path` means: with the home for `~`, and with no link when it exists.
pub(crate) fn full_path(path: &str, home: &Path) -> PathBuf {
    let path = match Path::new(path).strip_prefix("~") {
        Ok(rest) => home.join(rest).components().collect(),
        Err(_) => PathBuf::from(path),
    };
    real_path(&path).unwrap_or(path)
}

/// The default secret that `path` is, as `~/` and its entry in `SECRETS`.
fn secret(path: &str, home: &Path) -> Option<String> {
    let full = full_path(path, home);
    let entry = SECRETS.iter().find(|s| full_path(&format!("~/{s}"), home) == full)?;
    Some(format!("~/{entry}"))
}

fn add_path(list: &mut Vec<String>, path: String, home: &Path) {
    if !list.iter().any(|entry| full_path(entry, home) == full_path(&path, home)) {
        list.push(path);
    }
}

/// `true` when the list had the path.
fn remove_path(list: &mut Vec<String>, path: &str, home: &Path) -> bool {
    let (full, len) = (full_path(path, home), list.len());
    list.retain(|entry| full_path(entry, home) != full);
    list.len() < len
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn an_extra_folder_in_the_data_folder_is_not_writable() {
        if let Err(why) = platform::sandbox_ready() {
            assert!(why.contains("bwrap") || why.contains("sandbox"), "{why}");
            return;
        }
        let root = std::env::temp_dir().join(format!("kartaro-extra-{}", std::process::id()));
        for folder in ["data/extra", "run", "other"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let write = ["data", "data/extra", "other"].map(|f| root.join(f).display().to_string()).to_vec();
        let change = SandboxChange { on: Some(true), write, ..Default::default() };
        svc.set_sandbox(&Actor::Human, "api", &change).unwrap();
        let policy = svc.sandbox_policy("api", &root.join("run"), "claude", &root.join("data")).unwrap().unwrap();
        assert!(policy.writable.contains(&root.join("other")));
        assert!(!policy.writable.iter().any(|p| p.starts_with(root.join("data"))), "{:?}", policy.writable);
        assert_eq!(policy.private, Some(root.join("data")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn change(sandbox: &mut SandboxSettings, f: impl FnOnce(&mut SandboxChange)) -> Result<(), Error> {
        let mut change = SandboxChange::default();
        f(&mut change);
        // Not in `/home`: on macOS it is a link.
        change_sandbox(sandbox, &change, Path::new("/nohome/u"))
    }

    #[test]
    fn keeps_the_lists_and_the_exceptions() {
        let mut s = SandboxSettings::default();
        change(&mut s, |c| {
            c.on = Some(true);
            c.write = vec!["~/out/".into(), "/nohome/u/out".into(), "/srv/./data".into()];
            c.hide = vec!["~/private".into()];
            c.unhide = vec!["/nohome/u/.ssh".into(), "~/.ssh/".into()];
        })
        .unwrap();
        assert!(s.on);
        assert_eq!(
            (&s.writable[..], &s.hidden[..]),
            (&["~/out".into(), "/srv/data".into()][..], &["~/private".into()][..])
        );
        assert_eq!(s.allowed, ["~/.ssh"]);
        change(&mut s, |c| {
            c.no_write = vec!["/nohome/u/out".into()];
            c.unhide = vec!["~/private".into()];
            c.hide = vec!["~/.ssh".into()];
        })
        .unwrap();
        assert!(s.on && s.hidden.is_empty() && s.allowed.is_empty());
        assert_eq!(s.writable, ["/srv/data"]);
    }

    #[test]
    fn blocks_a_program_by_name_or_path() {
        let mut s = SandboxSettings::default();
        change(&mut s, |c| {
            c.block = vec![" docker ".into(), "docker".into(), "~/bin/tool".into(), "/nohome/u/bin/tool".into()];
        })
        .unwrap();
        assert_eq!(s.blocked, ["docker", "~/bin/tool"]);
        for program in ["", "docker push", "..", "bin/tool", "~bob", "/a/../b"] {
            assert!(change(&mut s, |c| c.block = vec![program.into()]).is_err(), "{program}");
        }
        assert!(change(&mut s, |c| c.unblock = vec!["podman".into()]).is_err());
        change(&mut s, |c| c.unblock = vec!["docker".into(), "/nohome/u/bin/tool".into()]).unwrap();
        assert!(s.blocked.is_empty());
    }

    #[test]
    fn a_blocked_name_gives_the_file_of_each_folder_of_the_path() {
        let root = std::env::temp_dir().join(format!("kartaro-blocked-{}", std::process::id()));
        for folder in ["a", "b", "c/tool"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let files = ["a/tool", "b/tool"].map(|f| root.join(f));
        for file in &files {
            std::fs::write(file, "").unwrap();
        }
        let path = std::env::join_paths(["a", "b", "c", "none"].map(|f| root.join(f))).unwrap();
        let blocked = ["tool".to_string(), "missing".into(), "~/x".into()];
        let found = blocked_files(&blocked, path.to_str().unwrap(), Path::new("/nohome/u"));
        assert_eq!(found, [files[0].clone(), files[1].clone(), "/nohome/u/x".into()]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn refuses_bad_paths() {
        let mut s = SandboxSettings::default();
        for path in ["/", "~", "~/", "/nohome", "/nohome/u", "out", "", "~bob", "/a/../b"] {
            assert!(change(&mut s, |c| c.write = vec![path.into()]).is_err(), "{path}");
        }
        assert!(change(&mut s, |c| c.hide = vec!["out".into()]).is_err());
        assert!(change(&mut s, |c| c.no_write = vec!["~/out".into()]).is_err());
        assert!(change(&mut s, |c| c.unhide = vec!["~/out".into()]).is_err());
        assert_eq!(s, SandboxSettings::default());
    }
}
