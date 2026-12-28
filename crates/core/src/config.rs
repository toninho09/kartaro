//! User settings in `config.toml`, in the data directory (`db::home_dir()`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::journal::Level;
use crate::prompts::PromptKind;
use serde::{Deserialize, Serialize};

use crate::workflow::AgentChoice;
use crate::{Error, Status, connect, platform, session};

mod agents;
mod alerts;
mod gui;
mod integrations;

pub use agents::{
    AgentCommands, AgentDefaults, AgentOption, RUN_AGENTS, RunMode, default_command, fill_project_instructions,
    fill_prompt,
};
pub use alerts::{ALERT_DELAY_MINUTES, AlertKind, AlertWhen, AlertsConfig};
pub use gui::{
    CODE_FONT_SIZES, GuiConfig, MenuBarFormat, NotificationKind, ProjectGroup, SavedView, TERMINAL_FONT_SIZES,
    TERMINAL_IDLE_SECONDS, TalkDetail, TerminalApp, ThemeChoice, ZOOM_STEP, ZOOMS,
};
pub use integrations::{Destination, IntegrationsConfig, NtfyConfig, SlackConfig, SlackMode, TelegramConfig};

const FILE: &str = "config.toml";

/// The limits of `stop_grace_s`.
pub const STOP_GRACE_SECONDS: std::ops::RangeInclusive<u64> = 1..=300;

fn default_stop_grace_s() -> u64 {
    10
}

fn default_quiet_minutes() -> u32 {
    15
}

fn default_merge_stash_days() -> u32 {
    7
}

/// The limits of the data folder and the ages of the archived cards that Settings shows (P-53).
pub const STORAGE_LIMITS_MB: [u64; 4] = [500, 1024, 5120, 0];
pub const CLEANUP_DAYS: [u32; 3] = [30, 90, 180];

fn default_storage_limit_mb() -> u64 {
    1024
}

fn default_cleanup_days() -> u32 {
    90
}

impl Default for Config {
    fn default() -> Self {
        Self {
            custom_agent: String::new(),
            default_agent: String::new(),
            hidden_agents: Vec::new(),
            shown_agents: Vec::new(),
            unconnected_agents: Vec::new(),
            skip_permissions: Vec::new(),
            missing_agents: Vec::new(),
            missing_adapters: Vec::new(),
            stop_grace_s: default_stop_grace_s(),
            quiet_minutes: default_quiet_minutes(),
            merge_stash_days: default_merge_stash_days(),
            storage_limit_mb: default_storage_limit_mb(),
            cleanup_days: default_cleanup_days(),
            log_level: Level::default(),
            gui: GuiConfig::default(),
            agent_prompts: HashMap::new(),
            prompts: BTreeMap::new(),
            agent_commands: HashMap::new(),
            agent_defaults: BTreeMap::new(),
            windows: WindowsConfig::default(),
            alerts: AlertsConfig::default(),
            integrations: IntegrationsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// The binary of the custom agent of "Run agent", for example `aider` (G-89). Empty: none.
    /// Its commands are in `agent_commands` under this name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_agent: String,
    /// The CLI that works when the user selects no other one (P-44). Empty: the first installed one (P-74).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_agent: String,
    /// The binaries of the agents that the lists and the commands of the board do not show (G-104).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_agents: Vec<String>,
    /// The binaries of the agents that the user shows, also when they are not connected (G-156).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown_agents: Vec<String>,
    /// The known CLIs that do not have the tools of the board (G-156). `find_agents` fills it. The file
    /// does not have it.
    #[serde(skip)]
    pub unconnected_agents: Vec<String>,
    /// The binaries of the agents that run without permission questions (P-79). Only the human adds one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip_permissions: Vec<String>,
    /// The known CLIs that are not on the `PATH` (P-74). `find_agents` fills it. The file does not have it.
    #[serde(skip)]
    pub missing_agents: Vec<String>,
    /// The agents whose ACP program is not on the `PATH`: they open in a terminal (P-88). `find_agents`
    /// fills it. The file does not have it.
    #[serde(skip)]
    pub missing_adapters: Vec<String>,
    /// The seconds that a cancelled agent has to end, before Kartaro kills it (P-50). `stop_grace()` clamps it.
    #[serde(default = "default_stop_grace_s")]
    pub stop_grace_s: u64,
    /// The board warns when a headless agent does nothing for more minutes (P-57). 0: never.
    #[serde(default = "default_quiet_minutes")]
    pub quiet_minutes: u32,
    /// The days that the changes from the check of a merge stay in `git stash` (P-50). 0: always.
    #[serde(default = "default_merge_stash_days")]
    pub merge_stash_days: u32,
    /// The board warns when the data folder is larger (P-53). 0: no limit.
    #[serde(default = "default_storage_limit_mb")]
    pub storage_limit_mb: u64,
    /// The cleanup deletes the cards that are archived for more days (P-53).
    #[serde(default = "default_cleanup_days")]
    pub cleanup_days: u32,
    /// The least important level in the service log (A-29).
    #[serde(default)]
    pub log_level: Level,
    #[serde(default)]
    pub gui: GuiConfig,
    /// The prompt per agent for "Copy prompt for". `{ref}` becomes the task reference (G-46).
    #[serde(default)]
    pub agent_prompts: HashMap<String, String>,
    /// The default prompts that the user changed, by `PromptKind::as_str` (G-112).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prompts: BTreeMap<String, String>,
    /// The commands of "Run agent" per CLI, for example `[agent_commands.claude]` (G-86).
    #[serde(default)]
    pub agent_commands: HashMap<String, AgentCommands>,
    /// The options per CLI, for example `[agent_defaults.claude]` (P-44).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agent_defaults: BTreeMap<String, AgentDefaults>,
    /// The options that only Windows uses. The other systems keep them.
    #[serde(default, skip_serializing_if = "WindowsConfig::is_default")]
    pub windows: WindowsConfig,
    /// The alerts that go out of the computer (P-108).
    #[serde(default, skip_serializing_if = "AlertsConfig::is_default")]
    pub alerts: AlertsConfig,
    /// The services that get the alerts (P-116).
    #[serde(default, skip_serializing_if = "IntegrationsConfig::is_default")]
    pub integrations: IntegrationsConfig,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowsConfig {
    /// The shell of the agents and of the checks (A-28).
    pub shell: WindowsShell,
}

impl WindowsConfig {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A shell of Windows. `cmd.exe` is not in the list: a prompt with more than one line does not pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowsShell {
    #[default]
    GitBash,
    Powershell,
}

impl WindowsShell {
    pub const ALL: [WindowsShell; 2] = [WindowsShell::GitBash, WindowsShell::Powershell];

    /// The text of the button in Settings.
    pub fn label(self) -> &'static str {
        match self {
            WindowsShell::GitBash => "Git Bash",
            WindowsShell::Powershell => "PowerShell 7",
        }
    }
}

impl Config {
    /// The time that a cancelled agent has to end, in `STOP_GRACE_SECONDS`.
    pub fn stop_grace(&self) -> std::time::Duration {
        let s = self.stop_grace_s.clamp(*STOP_GRACE_SECONDS.start(), *STOP_GRACE_SECONDS.end());
        std::time::Duration::from_secs(s)
    }
}

/// Returns the path of `config.toml` in `dir`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Reads `config.toml` from `dir`. A missing file gives the default config.
/// A file that the function cannot read or parse moves to `config.toml.bad`,
/// so that the next save does not replace it. The user can repair that copy.
pub fn load(dir: &Path) -> Result<Config, Error> {
    let file = path(dir);
    let error = match read(dir) {
        Ok(config) => return Ok(config),
        Err(e) => e,
    };
    // Do not replace an older bad copy: the user may not have repaired it.
    let mut bad = file.with_extension("toml.bad");
    if bad.exists() {
        bad = file.with_extension(format!("toml.bad.{}", crate::now()));
    }
    let note = match std::fs::rename(&file, &bad) {
        Ok(()) => format!("; the file is now {}", bad.display()),
        Err(_) => String::new(),
    };
    Err(Error::Invalid(format!("{}: {error}{note}", file.display())))
}

/// Reads `config.toml` in `dir` and changes no file. No file gives the defaults.
pub fn read(dir: &Path) -> Result<Config, String> {
    let text = match std::fs::read_to_string(path(dir)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(e.to_string()),
    };
    let mut config: Config = toml::from_str(&text).map_err(|e| e.to_string())?;
    for view in &mut config.gui.views {
        view.query = rename_closed(&view.query);
    }
    // From here the two lists are independent (G-154).
    if config.gui.notify_statuses.is_none() {
        config.gui.notify_statuses = Some(config.gui.waiting_statuses.clone());
    }
    Ok(config)
}

/// Changes the old status `closed` to `archived` in the `status:` terms of a saved query (P-31).
fn rename_closed(query: &str) -> String {
    query
        .split(' ')
        .map(|word| match word.trim_start_matches('-').strip_prefix("status:") {
            Some(values) => {
                let head = &word[..word.len() - values.len()];
                let values: Vec<&str> = values.split(',').map(|v| if v == "closed" { "archived" } else { v }).collect();
                format!("{head}{}", values.join(","))
            }
            None => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Writes in `config.toml` only the values that differ between `base` and `mine`. `base` is what the
/// caller read or wrote before. Thus the changes of another process or of the user stay (A-46).
/// A file with an error stays as it is, and the function returns the error.
pub fn save_changes(dir: &Path, base: &Config, mine: &Config) -> Result<(), Error> {
    let io = |e: std::io::Error| Error::Invalid(format!("cannot lock {FILE}: {e}"));
    std::fs::create_dir_all(dir).map_err(io)?;
    let lock = dir.join("config.lock");
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock).map_err(io)?;
    // The end of the function closes the file, and that releases the lock.
    lock.lock().map_err(io)?;
    let disk =
        read(dir).map_err(|e| Error::Invalid(format!("{}: {e}; the change is not saved", path(dir).display())))?;
    let table = |c: &Config| toml::Table::try_from(c).map_err(|e| Error::Invalid(e.to_string()));
    let mut merged = table(&disk)?;
    apply_changes(&table(base)?, &table(mine)?, &mut merged);
    save(dir, &merged.try_into().map_err(|e: toml::de::Error| Error::Invalid(e.to_string()))?)
}

/// Finds the changes of `config.toml` by another process (A-55).
#[derive(Default)]
pub struct Follower {
    /// The time and the size of the file at the last look.
    seen: Option<(std::time::SystemTime, u64)>,
}

impl Follower {
    /// `true` when the file is not the one of the last look. A file that is gone changes nothing: it can come back
    /// in a moment.
    pub fn changed(&mut self, dir: &Path) -> bool {
        let Ok(meta) = std::fs::metadata(path(dir)) else { return false };
        let now = meta.modified().ok().map(|time| (time, meta.len()));
        std::mem::replace(&mut self.seen, now) != now
    }

    /// Returns the config of the file, and this config with the unsaved changes of `mine`. `base` is what the
    /// caller read or wrote before. `None`: the file has the values of `base`. An error comes one time.
    pub fn news(&mut self, dir: &Path, base: &Config, mine: &Config) -> Result<Option<(Config, Config)>, String> {
        if !self.changed(dir) {
            return Ok(None);
        }
        let table = |c: &Config| toml::Table::try_from(c).map_err(|e| e.to_string());
        let (disk, base) = (read(dir)?, table(base)?);
        let mut merged = table(&disk)?;
        if merged == base {
            return Ok(None);
        }
        apply_changes(&base, &table(mine)?, &mut merged);
        let merged = merged.try_into().map_err(|e: toml::de::Error| e.to_string())?;
        // These lists are not in the file.
        let with_lists = |c: Config| Config {
            unconnected_agents: mine.unconnected_agents.clone(),
            missing_agents: mine.missing_agents.clone(),
            missing_adapters: mine.missing_adapters.clone(),
            ..c
        };
        Ok(Some((with_lists(disk), with_lists(merged))))
    }
}

/// Puts the difference between `base` and `mine` in `disk`. A list is one value.
fn apply_changes(base: &toml::Table, mine: &toml::Table, disk: &mut toml::Table) {
    use toml::{Table, Value};
    let none = Table::new();
    let table = |t: &Table, key: &str| t.get(key).and_then(Value::as_table).cloned();
    for key in base.keys().chain(mine.keys().filter(|key| !base.contains_key(*key))) {
        let (old, new) = (base.get(key), mine.get(key));
        if old == new {
            continue;
        }
        let tables = [old, new].into_iter().flatten().all(Value::is_table);
        if tables && disk.get(key).is_none_or(Value::is_table) {
            // Kartaro does not write an empty table, so a table can be absent on one side.
            let mut part = table(disk, key).unwrap_or_default();
            let (old, new) = (table(base, key), table(mine, key));
            apply_changes(old.as_ref().unwrap_or(&none), new.as_ref().unwrap_or(&none), &mut part);
            if part.is_empty() && new.is_none() {
                disk.remove(key);
            } else {
                disk.insert(key.clone(), Value::Table(part));
            }
        } else if let Some(new) = new {
            disk.insert(key.clone(), new.clone());
        } else {
            disk.remove(key);
        }
    }
}

/// Writes all of `config.toml` to `dir`. Creates `dir` if it does not exist. A process that keeps the
/// config in memory uses `save_changes`.
/// The text goes to a temporary file first. A stop during the write does not leave a partial file.
pub fn save(dir: &Path, cfg: &Config) -> Result<(), Error> {
    let file = path(dir);
    // The file can be a link into a folder of dotfiles. The link stays.
    let file = std::fs::canonicalize(&file)
        .or_else(|_| std::fs::read_link(&file).map(|target| dir.join(target)))
        .unwrap_or(file);
    let text = toml::to_string(cfg).map_err(|e| Error::Invalid(e.to_string()))?;
    let tmp = file.with_extension("toml.tmp");
    std::fs::create_dir_all(dir)
        .and_then(|_| {
            let mut f = std::fs::File::create(&tmp)?;
            if let Ok(old) = std::fs::metadata(&file) {
                f.set_permissions(old.permissions())?;
            }
            std::io::Write::write_all(&mut f, text.as_bytes())?;
            // The data must be on disk before the rename. Else a power loss can leave an empty file.
            f.sync_all()
        })
        .and_then(|_| std::fs::rename(&tmp, &file))
        .map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))?;
    platform::use_shell(cfg.windows.shell);
    Ok(())
}

#[cfg(test)]
mod tests;
