//! The conversations of the agent CLIs (P-39): the arguments that start or continue one, and the
//! search for its ID in the files of the CLI. Kartaro only reads these files. They can change with
//! a new version of the CLI: then the search finds nothing and "Continue" is not available.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};

use crate::config::RunMode;
use crate::{Error, Service, connect};

/// What an agent works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionOwner {
    Run(i64),
    Plan(i64),
}

/// One conversation of an agent CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSession {
    pub id: i64,
    pub owner: SessionOwner,
    /// The CLI, for example `claude`.
    pub agent: String,
    /// The ID that the CLI knows. Empty: not known, so the agent cannot continue.
    pub session: String,
    pub folder: PathBuf,
    pub created_at: i64,
    /// The last start of the process.
    pub started_at: i64,
}

/// A CLI creates its conversation at the first prompt. The user can need some time to trust the folder.
const FIND_SECS: i64 = 600;

/// `true` when the arguments of the command select a conversation already.
fn selects_session(agent: &str, words: &[&str]) -> bool {
    let flags: &[&str] = match agent {
        "claude" => &["--session-id", "--resume", "-r", "--continue", "-c"],
        "pi" => &["--session-id", "--session", "--resume", "-r", "--continue", "-c", "--no-session"],
        "opencode" => &["--session", "-s", "--continue", "-c"],
        "agy" => &["--conversation", "--resume", "-r", "--continue", "-c"],
        "codex" => &["resume", "fork"],
        _ => return true,
    };
    words.iter().any(|w| flags.contains(&w.split('=').next().unwrap_or(w)))
}

/// `true` when Kartaro can give a model to the CLI.
pub fn takes_model(agent: &str) -> bool {
    matches!(agent, "claude" | "codex" | "agy" | "gemini" | "opencode" | "pi")
}

/// The command with `--model`. It replaces the model of a command that has one. An empty model
/// changes nothing. An error is better than a run with a different model.
pub(crate) fn with_model(agent: &str, template: &str, model: &str) -> Result<String, Error> {
    if model.is_empty() {
        return Ok(template.to_string());
    }
    let mut words: Vec<&str> = template.trim().split(' ').collect();
    let bin = Path::new(words[0]).file_name().unwrap_or_default();
    if bin != agent || !takes_model(agent) {
        return Err(Error::Invalid(format!("the command of {agent} cannot take the model {model}")));
    }
    let model = connect::quote(model);
    let joined = format!("--model={model}");
    if let Some(i) = words.iter().position(|w| matches!(*w, "--model" | "-m")) {
        words.splice(i + 1..words.len().min(i + 2), [model.as_str()]);
    } else if let Some(i) = words.iter().position(|w| w.starts_with("--model=")) {
        words[i] = &joined;
    } else {
        // The subcommand has its own options.
        let at = if words.get(1).is_some_and(|w| matches!(*w, "run" | "exec")) { 2 } else { 1 };
        words.splice(at..at, ["--model", &model]);
    }
    Ok(words.join(" "))
}

/// The words of a command that Kartaro can change: it starts with the CLI and has a prompt.
fn plain_words<'a>(agent: &str, template: &'a str) -> Option<Vec<&'a str>> {
    // The text stays the same except for the new arguments, so quotes with spaces are safe.
    let words: Vec<&str> = template.trim().split(' ').collect();
    let bin = Path::new(words[0]).file_name()?;
    let plain = bin == agent && words.contains(&"{prompt}") && !selects_session(agent, &words[1..]);
    plain.then_some(words)
}

/// The command that starts a conversation with the ID `id`. `None`: the CLI selects the ID itself.
fn start_command(agent: &str, template: &str, id: &str) -> Option<String> {
    if !matches!(agent, "claude" | "pi") {
        return None;
    }
    let mut words = plain_words(agent, template)?;
    words.splice(1..1, ["--session-id", id]);
    Some(words.join(" "))
}

/// The command that continues the conversation `id`. `None`: not possible with this command.
fn resume_command(agent: &str, template: &str, mode: RunMode, id: &str) -> Option<String> {
    let mut words = plain_words(agent, template)?;
    let prompt = words.iter().position(|w| *w == "{prompt}")?;
    match agent {
        "claude" => drop(words.splice(1..1, ["--resume", id])),
        "pi" => drop(words.splice(1..1, ["--session-id", id])),
        "agy" => drop(words.splice(1..1, ["--conversation", id])),
        // Not tested with a real Codex: `codex resume <id> <prompt>` and `codex exec resume <id> <prompt>`.
        "codex" => drop(words.splice(prompt..prompt, ["resume", id])),
        "opencode" if mode == RunMode::Headless => {
            let run = words.iter().position(|w| *w == "run")? + 1;
            words.splice(run..run, ["--session", id]);
        }
        // `opencode --session <id> --prompt` opens the conversation and does not send the prompt.
        "opencode" => {
            if words[prompt - 1] != "--prompt" {
                return None;
            }
            words.remove(prompt - 1);
            words.splice(1..1, ["run", "-i", "--session", id]);
        }
        _ => return None,
    }
    Some(words.join(" "))
}

/// A random UUID (version 4).
fn new_id() -> Result<String, Error> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| Error::Invalid(format!("cannot make a session ID: {e}")))?;
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    Ok([&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-"))
}

/// Saves the start of an agent and gives the command for it. With `resume`, the agent continues
/// the last conversation of `owner`.
pub fn prepare(
    svc: &mut Service,
    owner: SessionOwner,
    agent: &str,
    template: &str,
    mode: RunMode,
    folder: &Path,
    resume: bool,
) -> Result<String, Error> {
    if resume {
        let old = svc.last_session(owner)?.filter(|s| !s.session.is_empty());
        let command = old.as_ref().and_then(|s| resume_command(agent, template, mode, &s.session));
        let (Some(old), Some(command)) = (old, command) else {
            return Err(Error::Invalid("the agent cannot continue its conversation; start over".into()));
        };
        svc.resume_session(old.id)?;
        return Ok(command);
    }
    let id = new_id()?;
    let command = start_command(agent, template, &id);
    svc.open_session(owner, agent, command.as_ref().map_or("", |_| &id), folder)?;
    Ok(command.unwrap_or_else(|| template.to_string()))
}

/// The agent process ended: finds the ID of its conversation, and saves its use and the end.
/// `end` is the end of the work. `None`: not known.
pub fn finish(svc: &mut Service, stores: &Stores, s: &AgentSession, end: Option<i64>) -> Result<(), Error> {
    save(svc, stores, s, end, true)
}

/// Saves the use of an agent that ended its work and whose process still runs.
pub(crate) fn measure(svc: &mut Service, stores: &Stores, s: &AgentSession, end: i64) -> Result<(), Error> {
    save(svc, stores, s, Some(end), false)
}

fn save(svc: &mut Service, stores: &Stores, s: &AgentSession, end: Option<i64>, ended: bool) -> Result<(), Error> {
    let id = if s.session.is_empty() {
        let known = svc.known_sessions(&s.agent)?;
        stores.find(&s.agent, &s.folder, s.created_at, &known).unwrap_or_default()
    } else if stores.exists(&s.agent, &s.session) {
        s.session.clone()
    } else {
        String::new()
    };
    let usage = crate::usage::read(stores, &s.agent, &id);
    svc.save_session(s.id, &id, usage, end, ended)
}

/// The folders where the CLIs keep their conversations.
#[derive(Clone, Debug)]
pub struct Stores {
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub pi: PathBuf,
    pub opencode: PathBuf,
    pub agy: PathBuf,
}

impl Stores {
    pub fn from_env() -> Self {
        Self::with(|name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from))
    }

    fn with(var: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let home = var("HOME").unwrap_or_default();
        let dir = |name: &str, default: &str| var(name).unwrap_or_else(|| home.join(default));
        Self {
            claude: dir("CLAUDE_CONFIG_DIR", ".claude").join("projects"),
            codex: dir("CODEX_HOME", ".codex").join("sessions"),
            pi: dir("PI_CODING_AGENT_DIR", ".pi/agent").join("sessions"),
            opencode: dir("XDG_DATA_HOME", ".local/share").join("opencode/opencode.db"),
            agy: home.join(".gemini/antigravity-cli"),
        }
    }

    /// The file of a conversation of Claude Code, Pi or Codex.
    pub(crate) fn file(&self, agent: &str, id: &str) -> Option<PathBuf> {
        let (root, end) = match agent {
            "claude" => (&self.claude, format!("{id}.jsonl")),
            "pi" => (&self.pi, format!("_{id}.jsonl")),
            "codex" => {
                let end = format!("-{id}.jsonl");
                return self.codex_files().find(|f| f.to_string_lossy().ends_with(&end));
            }
            _ => return None,
        };
        // One folder for each project.
        entries(root).into_iter().flat_map(|dir| entries(&dir)).find(|f| {
            let name = f.file_name().unwrap_or_default().to_string_lossy();
            if agent == "claude" { name == end } else { name.ends_with(&end) }
        })
    }

    /// The CLIs whose ID comes from `find` have the conversation already.
    fn exists(&self, agent: &str, id: &str) -> bool {
        !matches!(agent, "claude" | "pi") || self.file(agent, id).is_some()
    }

    /// The conversation that the CLI started in `folder` at `since` or a short time after it.
    /// `None` when there is none, or more than one: a wrong conversation is worse than a new one.
    fn find(&self, agent: &str, folder: &Path, since: i64, known: &[String]) -> Option<String> {
        let time = since..=since + FIND_SECS;
        let mut ids = match agent {
            "opencode" => self.find_opencode(folder, &time).ok()?,
            "agy" => self.find_agy(folder, &time).ok()?,
            "codex" => self.find_codex(folder, &time),
            _ => return None,
        };
        ids.retain(|id| !known.contains(id));
        if ids.len() == 1 { ids.pop() } else { None }
    }

    fn find_opencode(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> rusqlite::Result<Vec<String>> {
        let conn = open(&self.opencode)?;
        let mut stmt = conn.prepare(
            "SELECT id FROM session WHERE directory = ?1 AND parent_id IS NULL AND time_created / 1000 BETWEEN ?2 AND ?3",
        )?;
        stmt.query_map((folder.to_string_lossy(), time.start(), time.end()), |r| r.get(0))?.collect()
    }

    /// The database has no start time, so the time comes from the file of the conversation.
    fn find_agy(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> rusqlite::Result<Vec<String>> {
        let conn = open(&self.agy.join("conversation_summaries.db"))?;
        let mut stmt = conn.prepare(
            "SELECT conversation_id, workspace_uris FROM conversation_summaries WHERE parent_conversation_id = ''",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let uri = format!("file://{}", folder.display());
        let mut ids = Vec::new();
        for row in rows {
            let (id, uris) = row?;
            let here = serde_json::from_str::<Vec<String>>(&uris).is_ok_and(|list| list.contains(&uri));
            let file = self.agy.join("conversations").join(format!("{id}.db"));
            if here && created(&file).is_some_and(|t| time.contains(&t)) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    fn codex_files(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let days = entries(&self.codex).into_iter().flat_map(|y| entries(&y)).flat_map(|m| entries(&m));
        days.flat_map(|d| entries(&d))
    }

    /// Codex keeps one file for each conversation in `sessions/<year>/<month>/<day>`. The first
    /// line has the ID and the folder. Not tested with a real Codex.
    fn find_codex(&self, folder: &Path, time: &std::ops::RangeInclusive<i64>) -> Vec<String> {
        let files = self.codex_files().filter(|f| created(f).is_some_and(|t| time.contains(&t)));
        let id = |file: PathBuf| {
            let mut line = String::new();
            BufReader::new(std::fs::File::open(file).ok()?).read_line(&mut line).ok()?;
            let meta: serde_json::Value = serde_json::from_str(&line).ok()?;
            let meta = &meta["payload"];
            (meta["cwd"].as_str() == folder.to_str()).then(|| meta["id"].as_str().map(str::to_string))?
        };
        files.filter_map(id).collect()
    }
}

/// Opens a database of a CLI to read it.
pub(crate) fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(conn)
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map_or(Vec::new(), |list| list.flatten().map(|e| e.path()).collect())
}

/// The time when the file was made. Some file systems do not have it.
fn created(file: &Path) -> Option<i64> {
    let time: SystemTime = std::fs::metadata(file).ok()?.created().ok()?;
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_command;

    #[test]
    fn the_commands_start_and_continue_a_conversation() {
        let start = |agent, mode| start_command(agent, &default_command(agent, mode), "ID");
        let resume = |agent, mode| resume_command(agent, &default_command(agent, mode), mode, "ID");
        use RunMode::{Headless, Kartaro};
        assert_eq!(start("claude", Kartaro).unwrap(), "claude --session-id ID {prompt}");
        assert_eq!(start("pi", Headless).unwrap(), "pi --session-id ID -p {prompt}");
        assert_eq!(start("opencode", Headless), None);
        assert_eq!(resume("claude", Headless).unwrap(), "claude --resume ID -p {prompt}");
        assert_eq!(resume("pi", Kartaro).unwrap(), "pi --session-id ID {prompt}");
        assert_eq!(resume("agy", Kartaro).unwrap(), "agy --conversation ID -i {prompt}");
        assert_eq!(resume("opencode", Headless).unwrap(), "opencode run --session ID {prompt}");
        assert_eq!(resume("opencode", Kartaro).unwrap(), "opencode run -i --session ID {prompt}");
        assert_eq!(resume("codex", Kartaro).unwrap(), "codex resume ID {prompt}");
        assert_eq!(resume("codex", Headless).unwrap(), "codex exec resume ID {prompt}");
        assert_eq!(resume("gemini", Kartaro), None);
    }

    #[test]
    fn a_command_of_the_user_keeps_its_text() {
        let start = |text| start_command("claude", text, "ID");
        assert_eq!(
            start("/opt/claude --model 'a  b' {prompt}").unwrap(),
            "/opt/claude --session-id ID --model 'a  b' {prompt}"
        );
        for text in ["env A=1 claude {prompt}", "claude --resume=x {prompt}", "claude -c {prompt}", "claude"] {
            assert_eq!(start(text), None, "{text}");
        }
        assert_eq!(resume_command("opencode", "opencode {prompt}", RunMode::Kartaro, "ID"), None);
    }

    #[test]
    fn a_model_goes_into_the_command() {
        use RunMode::{Headless, Kartaro};
        let with = |agent, mode| with_model(agent, &default_command(agent, mode), "a/b").unwrap();
        assert_eq!(with("claude", Kartaro), "claude --model a/b {prompt}");
        assert_eq!(with("codex", Headless), "codex exec --model a/b {prompt}");
        assert_eq!(with("opencode", Kartaro), "opencode --model a/b --prompt {prompt}");
        assert_eq!(with("opencode", Headless), "opencode run --model a/b {prompt}");
        let resume = |agent, mode| resume_command(agent, &with(agent, mode), mode, "ID").unwrap();
        assert_eq!(resume("opencode", Kartaro), "opencode run -i --session ID --model a/b {prompt}");
        assert_eq!(resume("codex", Headless), "codex exec --model a/b resume ID {prompt}");
        // The model of the user's command goes away.
        for (text, new) in [
            ("claude --model old -p {prompt}", "claude --model x[1m] -p {prompt}".replace("x[1m]", "'x[1m]'")),
            ("claude --model=old {prompt}", "claude --model='x[1m]' {prompt}".into()),
        ] {
            assert_eq!(with_model("claude", text, "x[1m]").unwrap(), new);
        }
        assert_eq!(with_model("fake", "sh fake {prompt}", "").unwrap(), "sh fake {prompt}");
        assert!(with_model("fake", "fake {prompt}", "x").is_err());
        assert!(with_model("claude", "env A=1 claude {prompt}", "x").is_err());
    }

    #[test]
    fn new_ids_are_uuids() {
        let (a, b) = (new_id().unwrap(), new_id().unwrap());
        assert_ne!(a, b);
        assert_eq!((a.len(), &a[14..15]), (36, "4"));
    }

    #[test]
    fn the_folders_come_from_the_environment() {
        let s = Stores::with(|n| (n == "HOME").then(|| "/h".into()));
        assert_eq!(s.claude, Path::new("/h/.claude/projects"));
        assert_eq!(s.opencode, Path::new("/h/.local/share/opencode/opencode.db"));
        let s = Stores::with(|n| (n == "CODEX_HOME").then(|| "/c".into()));
        assert_eq!(s.codex, Path::new("/c/sessions"));
    }

    #[test]
    fn find_gives_an_id_only_when_it_is_sure() {
        let dir = std::env::temp_dir().join(format!("kartaro-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let stores = Stores::with(|n| (n == "HOME").then(|| dir.clone()));
        let write = |path: PathBuf, text: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let now = crate::now();
        let repo = Path::new("/repo");
        // No files at all.
        for agent in ["opencode", "agy", "codex", "claude", "gemini"] {
            assert_eq!(stores.find(agent, repo, now, &[]), None);
        }

        std::fs::create_dir_all(stores.opencode.parent().unwrap()).unwrap();
        let db = Connection::open(&stores.opencode).unwrap();
        db.execute_batch("CREATE TABLE session (id TEXT, directory TEXT, parent_id TEXT, time_created INTEGER)")
            .unwrap();
        let add = |id: &str, dir: &str, parent: Option<&str>, at: i64| {
            db.execute("INSERT INTO session VALUES (?1, ?2, ?3, ?4)", (id, dir, parent, at * 1000)).unwrap();
        };
        add("old", "/repo", None, now - 5);
        add("other", "/else", None, now + 1);
        add("child", "/repo", Some("a"), now + 1);
        add("late", "/repo", None, now + FIND_SECS + 5);
        add("a", "/repo", None, now + 1);
        assert_eq!(stores.find("opencode", repo, now, &[]).as_deref(), Some("a"));
        add("b", "/repo", None, now + 2);
        assert_eq!(stores.find("opencode", repo, now, &[]), None);
        assert_eq!(stores.find("opencode", repo, now, &["a".into()]).as_deref(), Some("b"));

        write(stores.agy.join("conversations/x.db"), "");
        let db = Connection::open(stores.agy.join("conversation_summaries.db")).unwrap();
        db.execute_batch(
            r#"CREATE TABLE conversation_summaries (conversation_id TEXT, workspace_uris TEXT, parent_conversation_id TEXT);
               INSERT INTO conversation_summaries VALUES ('x', '["file:///repo"]', ''), ('y', '["file:///repo2"]', '');"#,
        )
        .unwrap();
        assert_eq!(stores.find("agy", repo, now, &[]).as_deref(), Some("x"));
        assert_eq!(stores.find("agy", repo, now - FIND_SECS - 60, &[]), None);

        write(stores.codex.join("2026/01/02/rollout-1.jsonl"), "{\"payload\":{\"id\":\"c\",\"cwd\":\"/repo\"}}\n{}\n");
        write(stores.codex.join("2026/01/02/rollout-2.jsonl"), "not json\n");
        assert_eq!(stores.find("codex", repo, now, &[]).as_deref(), Some("c"));

        write(stores.claude.join("-repo/k.jsonl"), "");
        write(stores.pi.join("--repo--/2026_p.jsonl"), "");
        assert!(stores.exists("claude", "k") && !stores.exists("claude", "p"));
        assert!(stores.exists("pi", "p") && !stores.exists("pi", "k"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
