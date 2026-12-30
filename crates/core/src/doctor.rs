//! The checks of `kartaro doctor` (A-25). They change nothing: no migration of the database and no
//! rename of a bad `config.toml`.
//! Doc: docs/cli/commands.md

use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

use rusqlite::Connection;

use crate::config::{self, Config, RUN_AGENTS};
use crate::connect::{self, ConnectState};
use crate::forge::{Client, ForgeSettings};
use crate::service::full_path;
use crate::{RuleKind, SandboxSettings, StorageUse, Workflow, backup, db, platform, session, worktree};

/// The oldest git that can merge a card, and the oldest one for the changes since the last round
/// after a rebase.
const GIT_MERGE: (u32, u32) = (2, 38);
const GIT_ROUNDS: (u32, u32) = (2, 40);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// The result of one check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub level: Level,
    pub name: String,
    pub detail: String,
    /// What the user can do. Empty: nothing.
    pub fix: String,
}

fn found(level: Level, name: &str, detail: impl Into<String>, fix: &str) -> Finding {
    Finding { level, name: name.into(), detail: detail.into(), fix: fix.into() }
}

/// Runs all the checks. `home` is the data folder. `path` is the `PATH` with the agent CLIs.
pub fn run(home: &Path, path: &str) -> Vec<Finding> {
    let mut list = Vec::new();
    let mut config = match config::read(home) {
        Ok(config) => {
            list.push(found(Level::Ok, "config.toml", "valid", ""));
            config
        }
        Err(e) => {
            let fix = "correct the file; else the next start moves it to config.toml.bad";
            list.push(found(Level::Error, "config.toml", e.trim(), fix));
            Config::default()
        }
    };
    let file = home.join("kartaro.db");
    let conn = database(&file, &mut list);
    storage(home, &file, &config, &mut list);
    list.push(git(Command::new("git")
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into())));
    if let Err(e) = platform::shell_ready() {
        list.push(found(Level::Error, "shell", e, "the agents and the checks need it"));
    }
    for (bin, what) in platform::OPTIONAL_PROGRAMS {
        list.push(match connect::find_on_path(bin, path) {
            Some(_) => found(Level::Ok, bin, "installed", ""),
            None => found(Level::Warn, bin, format!("not installed; there are no {what}"), &format!("install {bin}")),
        });
    }
    agents(path, &mut list);
    config.find_agents(path);
    if let Some(conn) = conn
        && let Err(e) = projects(&conn, &config, path, &mut list)
    {
        let fix = "open the board one time to update the database";
        list.push(found(Level::Warn, "projects", format!("cannot read the projects: {e}"), fix));
    }
    list
}

fn database(file: &Path, list: &mut Vec<Finding>) -> Option<Connection> {
    if !file.exists() {
        list.push(found(Level::Ok, "database", "no database yet; the first start makes it", ""));
        return None;
    }
    let read = |conn: &Connection| -> rusqlite::Result<(String, usize)> {
        let check = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        Ok((check, conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize))
    };
    let result = session::open(file).and_then(|conn| read(&conn).map(|x| (conn, x)));
    let restore = "run `kartaro restore` to put a backup back";
    let latest = db::schema_version();
    let (finding, conn) = match result {
        Err(e) => (found(Level::Error, "database", e.to_string(), restore), None),
        Ok((_, (check, _))) if check != "ok" => {
            (found(Level::Error, "database", format!("damaged: {check}"), restore), None)
        }
        Ok((_, (_, version))) if version > latest => {
            let detail = format!("version {version} is newer than this kartaro ({latest})");
            (found(Level::Error, "database", detail, "update kartaro"), None)
        }
        Ok((conn, (_, version))) => {
            let old = if version < latest { "; the next start updates it" } else { "" };
            (found(Level::Ok, "database", format!("version {version}{old}"), ""), Some(conn))
        }
    };
    list.push(finding);
    conn
}

fn storage(home: &Path, file: &Path, config: &Config, list: &mut Vec<Finding>) {
    if file.exists() {
        let modified = |name: &String| backup::dir(file).join(format!("{name}.db")).metadata().ok()?.modified().ok();
        let newest = backup::list(file).unwrap_or_default().iter().filter_map(modified).max();
        let age = newest.map(|at| SystemTime::now().duration_since(at).unwrap_or_default());
        let fix = "open the board, or start an agent with `kartaro mcp`";
        list.push(match age {
            None => found(Level::Warn, "backup", "no backup", fix),
            Some(age) if age > Duration::from_secs(3 * 86_400) => {
                found(Level::Warn, "backup", format!("the last one is {} days old", age.as_secs() / 86_400), fix)
            }
            Some(_) => found(Level::Ok, "backup", "recent", ""),
        });
    }
    let mb = StorageUse::of(home, &db::files_dir(file), false).counted() / (1024 * 1024);
    let limit = config.storage_limit_mb;
    list.push(if limit > 0 && mb > limit {
        found(Level::Warn, "storage", format!("{mb} MB, over the limit of {limit} MB"), "Settings → Storage")
    } else {
        found(Level::Ok, "storage", format!("{mb} MB"), "")
    });
}

/// `text` is the output of `git --version`.
fn git(text: Option<String>) -> Finding {
    let version = text.as_deref().and_then(|t| {
        let mut parts = t.trim().strip_prefix("git version ")?.split('.').map(|n| n.parse::<u32>().ok());
        Some((parts.next()??, parts.next()??))
    });
    match version {
        None => found(Level::Error, "git", "not found", "install git"),
        Some((a, b)) if (a, b) < GIT_MERGE => {
            found(Level::Error, "git", format!("{a}.{b}; the merge of a card needs 2.38"), "update git")
        }
        Some((a, b)) if (a, b) < GIT_ROUNDS => {
            let detail = format!("{a}.{b}; the changes since the last round need 2.40 after a rebase");
            found(Level::Warn, "git", detail, "update git")
        }
        Some((a, b)) => found(Level::Ok, "git", format!("{a}.{b}"), ""),
    }
}

fn agents(path: &str, list: &mut Vec<Finding>) {
    let targets = connect::targets("kartaro");
    for (bin, name) in RUN_AGENTS {
        if connect::find_on_path(bin, path).is_none() {
            list.push(found(Level::Ok, name, "not installed", ""));
            continue;
        }
        let state = targets.iter().find(|t| t.bin == bin).map_or(ConnectState::Unknown, connect::state);
        list.push(match state {
            ConnectState::Connected => found(Level::Ok, name, "installed and connected", ""),
            ConnectState::NotConnected => found(Level::Warn, name, "not connected", "run `kartaro connect`"),
            ConnectState::Unknown => found(
                Level::Warn,
                name,
                "the state of the connection is not known",
                "look at the config file of the CLI",
            ),
        });
    }
}

/// The CLI and the login for each git server that a project uses (P-90).
fn git_servers(conn: &Connection, path: &str, list: &mut Vec<Finding>) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("SELECT DISTINCT forge FROM projects WHERE archived = 0 AND forge <> '{}'")?;
    let rows: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut seen = std::collections::BTreeSet::new();
    for forge in rows.iter().filter_map(|text| serde_json::from_str::<ForgeSettings>(text).ok()) {
        let Some(kind) = forge.kind.filter(|_| !forge.host.is_empty()) else { continue };
        if !seen.insert(forge.host.clone()) {
            continue;
        }
        let name = format!("git server {}", forge.host);
        list.push(match connect::find_on_path(kind.bin(), path) {
            None => found(
                Level::Error,
                &name,
                format!("{} is not installed", kind.bin()),
                &format!("install {}", kind.bin()),
            ),
            Some(program) => match Client::with_program(&forge, program).and_then(|c| c.test()) {
                Ok(c) => found(Level::Ok, &name, format!("connected as {}", c.user), ""),
                Err(e) => {
                    found(Level::Error, &name, e.to_string(), "test the connection in the settings of the project")
                }
            },
        });
    }
    Ok(())
}

fn projects(conn: &Connection, config: &Config, path: &str, list: &mut Vec<Finding>) -> rusqlite::Result<()> {
    git_servers(conn, path, list)?;
    sandboxes(conn, platform::sandbox_ready, list)?;
    let mut stmt = conn.prepare("SELECT id, key, workflow FROM projects WHERE archived = 0 ORDER BY key")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    for row in rows {
        let (id, key, text) = row?;
        let name = format!("project {key}");
        let before = list.len();
        let Ok(wf) = serde_json::from_str::<Workflow>(&text) else {
            list.push(found(
                Level::Error,
                &name,
                "the saved workflow is not valid",
                "save the workflow again in Settings",
            ));
            continue;
        };
        let mut stmt =
            conn.prepare_cached("SELECT path FROM project_repos WHERE project_id = ?1 AND path IS NOT NULL")?;
        let folders: Vec<String> = stmt.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        // A rule needs a folder. Without a rule, a missing folder only stops "Run agent".
        let level = if wf.enabled() { Level::Error } else { Level::Warn };
        let link = "link the repository folder in the settings of the project";
        if folders.is_empty() && wf.enabled() {
            list.push(found(level, &name, "the workflow has no repository folder", link));
        }
        for folder in &folders {
            let folder = Path::new(folder);
            if !folder.is_dir() {
                list.push(found(level, &name, format!("the folder {} does not exist", folder.display()), link));
            } else if crate::repo::git(folder, &["rev-parse", "--git-dir"]).is_none() {
                let detail = format!("{} is not a git repository", folder.display());
                list.push(found(Level::Warn, &name, detail, link));
            } else if let Some(e) = worktree::base_error(folder, &wf.base_branch) {
                list.push(found(level, &name, e, "select a base branch in Settings → Workflow"));
            }
        }
        for kind in RuleKind::ALL {
            let rule = wf.rule(kind);
            if !rule.enabled {
                continue;
            }
            let saved = wf.rule(wf.agent_rule(kind)).choice.clone();
            let choice = &crate::service::expand(conn, saved.clone()).unwrap_or(saved);
            let mode = config.run_mode(choice, rule.mode);
            let agent = config.resolve(choice.clone(), mode).agent;
            let command = config.command_for(&agent, mode);
            let bin = command.split(' ').next().unwrap_or_default();
            let exists = if bin.contains(std::path::is_separator) {
                Path::new(bin).is_file()
            } else {
                connect::find_on_path(bin, path).is_some()
            };
            if !exists {
                let detail = format!("the rule {} needs {bin}, which is not installed", kind.as_str());
                list.push(found(Level::Error, &name, detail, "install it, or select a different agent"));
            }
        }
        if list.len() == before {
            list.push(found(Level::Ok, &name, "ready", ""));
        }
    }
    Ok(())
}

/// The sandbox of the computer and the extra folders, for the projects with the option on (A-38). Without
/// such a project, it does nothing.
fn sandboxes(
    conn: &Connection,
    ready: impl FnOnce() -> Result<(), String>,
    list: &mut Vec<Finding>,
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare("SELECT key, sandbox FROM projects WHERE archived = 0 ORDER BY key")?;
    let rows: Vec<(String, String)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let on: Vec<(String, SandboxSettings)> = rows
        .into_iter()
        .filter_map(|(key, text)| Some((key, serde_json::from_str::<SandboxSettings>(&text).ok()?)))
        .filter(|(_, sandbox)| sandbox.on)
        .collect();
    if on.is_empty() {
        return Ok(());
    }
    let keys: Vec<&str> = on.iter().map(|(key, _)| key.as_str()).collect();
    let keys = keys.join(", ");
    list.push(match ready() {
        Ok(()) => found(Level::Ok, "sandbox", format!("works; on in {keys}"), ""),
        Err(why) => {
            let detail = format!("{why}; the agents of {keys} do not start");
            found(Level::Error, "sandbox", detail, platform::SANDBOX_FIX)
        }
    });
    let Some(home) = platform::user_home() else { return Ok(()) };
    for (key, sandbox) in &on {
        for folder in sandbox.writable.iter().filter(|folder| !full_path(folder, &home).exists()) {
            let detail = format!("the extra writable folder {folder} does not exist");
            let fix = "make the folder, or remove it in the settings of the project";
            list.push(found(Level::Warn, &format!("sandbox of {key}"), detail, fix));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RunMode;
    use crate::{Actor, AgentChoice, Rule, SandboxChange, Service};

    fn home(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kartaro-doctor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn get<'a>(list: &'a [Finding], name: &str) -> &'a Finding {
        list.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no {name} in {list:?}"))
    }

    #[test]
    fn the_version_of_git() {
        let level = |t: &str| git(Some(t.into())).level;
        assert_eq!(level("git version 2.56.1\n"), Level::Ok);
        assert_eq!(level("git version 2.39.5 (Apple Git-154)"), Level::Warn);
        assert_eq!(level("git version 2.37.0"), Level::Error);
        assert_eq!(level("nothing"), Level::Error);
        assert_eq!(git(None).detail, "not found");
    }

    #[test]
    fn a_new_home_has_no_error_and_gets_no_file() {
        let dir = home("new");
        let list = run(&dir, "");
        assert!(list.iter().all(|f| f.level != Level::Error || f.name == "git"), "{list:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_reports_the_problems_and_changes_nothing() {
        let dir = home("bad");
        let file = dir.join("kartaro.db");
        let mut s = Service::open(&file).unwrap();
        for key in ["gone", "norepo", "plain"] {
            s.create_project(key, key).unwrap();
        }
        s.link_repo("gone", "path:/no/such", Some(Path::new("/no/such"))).unwrap();
        s.link_repo("norepo", "path:/x", Some(&dir)).unwrap();
        let wf = Workflow { work: Rule { enabled: true, ..Default::default() }, ..Default::default() };
        s.set_workflow(&Actor::Human, "gone", wf).unwrap();
        drop(s);
        std::fs::write(dir.join("config.toml"), "not toml").unwrap();
        let list = run(&dir, "");
        assert_eq!(get(&list, "config.toml").level, Level::Error);
        assert!(dir.join("config.toml").exists() && !dir.join("config.toml.bad").exists());
        assert_eq!(get(&list, "backup").level, Level::Warn);
        let gone: Vec<_> = list.iter().filter(|f| f.name == "project gone").collect();
        assert_eq!(gone.len(), 2, "{gone:?}");
        assert!(gone.iter().all(|f| f.level == Level::Error));
        assert_eq!(get(&list, "project norepo").level, Level::Warn);
        assert_eq!(get(&list, "project plain").level, Level::Ok);

        // An old and a newer database keep their versions.
        for (version, level) in [(5, Level::Ok), (9999, Level::Error)] {
            Connection::open(&file).unwrap().pragma_update(None, "user_version", version).unwrap();
            assert_eq!(get(&run(&dir, ""), "database").level, level);
            let conn = Connection::open(&file).unwrap();
            assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), version);
        }
        std::fs::write(&file, "this is not a database, but it is long enough to have a header".repeat(20)).unwrap();
        assert_eq!(get(&run(&dir, ""), "database").level, Level::Error);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_looks_at_the_agents_the_backups_and_the_repositories() {
        let dir = home("setup");
        let (bin, repo) = (dir.join("bin"), dir.join("repo"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&repo).unwrap();
        for name in ["claude", "codex"] {
            let program = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            std::fs::write(&program, "").unwrap();
            platform::make_executable(&program).unwrap();
        }
        assert!(Command::new("git").arg("-C").arg(&repo).args(["init", "-q"]).status().unwrap().success());
        let file = dir.join("kartaro.db");
        let mut s = Service::open(&file).unwrap();
        // Without a choice, the rule uses an agent that this computer has.
        let choice = AgentChoice::of("claude");
        let work = Rule { enabled: true, mode: Some(RunMode::Headless), choice, ..Default::default() };
        for (key, base) in [("good", ""), ("base", "gone"), ("empty", "")] {
            s.create_project(key, key).unwrap();
            // The agent of `work` does the changes, so the agent that is not installed does not matter (P-63).
            let changes = Rule { choice: AgentChoice::of("pi"), ..work.clone() };
            let wf = Workflow { work: work.clone(), changes, base_branch: base.into(), ..Default::default() };
            s.set_workflow(&Actor::Human, key, wf).unwrap();
        }
        s.link_repo("good", "path:/good", Some(&repo)).unwrap();
        s.link_repo("base", "path:/base", Some(&repo)).unwrap();
        s.create_project("broken", "broken").unwrap();
        drop(s);
        Connection::open(&file)
            .unwrap()
            .execute("UPDATE projects SET workflow = 'x' WHERE key = 'broken'", [])
            .unwrap();
        let copy = backup::daily(&file).unwrap().unwrap();
        let list = run(&dir, &bin.to_string_lossy());
        assert_eq!(get(&list, "backup").level, Level::Ok);
        assert_ne!(get(&list, "Claude Code").detail, "not installed");
        assert_eq!(get(&list, "Pi").detail, "not installed");
        assert_eq!(get(&list, "project good").level, Level::Ok, "{list:?}");
        assert!(get(&list, "project base").detail.contains("gone does not exist"));
        assert!(get(&list, "project empty").detail.contains("no repository folder"));
        assert!(get(&list, "project broken").detail.contains("not valid"));

        // An old copy, and a data folder over its limit.
        let old = SystemTime::now() - Duration::from_secs(5 * 86_400);
        std::fs::File::options().write(true).open(&copy).unwrap().set_modified(old).unwrap();
        std::fs::write(dir.join("config.toml"), "storage_limit_mb = 1\n").unwrap();
        std::fs::create_dir_all(dir.join("files")).unwrap();
        std::fs::write(dir.join("files/big"), vec![0; 3 * 1024 * 1024]).unwrap();
        let list = run(&dir, "");
        assert!(get(&list, "backup").detail.contains("5 days old"));
        assert_eq!(get(&list, "storage").level, Level::Warn);
        assert_eq!([Level::Ok, Level::Warn, Level::Error].map(Level::as_str), ["ok", "warn", "error"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn it_connects_to_the_git_servers() {
        use crate::forge::ForgeKind;
        let dir = home("server");
        let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
        for (key, host) in [("a", "git.acme.com"), ("b", "git.acme.com"), ("c", "other.com")] {
            s.create_project(key, key).unwrap();
            let kind = Some(ForgeKind::GitLab);
            let forge = ForgeSettings { kind, host: host.into(), path: "g/p".into(), ..Default::default() };
            s.set_forge(&Actor::Human, key, forge).unwrap();
        }
        let list = run(&dir, "");
        assert_eq!(list.iter().filter(|f| f.name.starts_with("git server")).count(), 2, "{list:?}");
        assert_eq!(get(&list, "git server other.com").detail, "glab is not installed");

        let program = dir.join("glab");
        let script = "#!/bin/sh\n[ \"$GITLAB_HOST\" = git.acme.com ] || exit 1\necho '{\"username\":\"ana\"}'\n";
        // A child writes the file. A fork of another test could keep a file of this process open, and then
        // the script does not start ("Text file busy").
        std::fs::write(dir.join("text"), script).unwrap();
        assert!(Command::new("cp").arg(dir.join("text")).arg(&program).status().unwrap().success());
        platform::make_executable(&program).unwrap();
        let list = run(&dir, &dir.display().to_string());
        assert_eq!(get(&list, "git server git.acme.com").detail, "connected as ana");
        assert_eq!(get(&list, "git server other.com").level, Level::Error);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_checks_the_sandbox_only_for_projects_with_the_option_on() {
        let dir = home("sandbox");
        let mut svc = Service::open(&dir.join("kartaro.db")).unwrap();
        svc.create_project("api", "api").unwrap();
        let conn = || session::open(&dir.join("kartaro.db")).unwrap();
        let check = |ready: Result<(), String>| {
            let mut list = Vec::new();
            sandboxes(&conn(), || ready, &mut list).unwrap();
            list
        };
        assert_eq!(check(Err("no".into())), []);

        let extra = dir.join("extra").to_string_lossy().into_owned();
        let change = SandboxChange { on: Some(true), write: vec![extra.clone()], ..Default::default() };
        svc.set_sandbox(&Actor::Human, "api", &change).unwrap();
        let list = check(Ok(()));
        assert_eq!(get(&list, "sandbox").level, Level::Ok);
        assert_eq!(get(&list, "sandbox of api").level, Level::Warn);
        assert!(get(&list, "sandbox of api").detail.contains(&extra));

        std::fs::create_dir(&extra).unwrap();
        let list = check(Err("bwrap is not installed (package bubblewrap)".into()));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].level, Level::Error);
        assert!(list[0].detail.ends_with("the agents of api do not start"), "{}", list[0].detail);
        assert!(!list[0].fix.is_empty());
    }
}
