//! User settings in `config.toml`, in the data directory (`db::home_dir()`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Status};

const FILE: &str = "config.toml";

/// The theme the GUI uses.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follow the macOS appearance.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System];

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeChoice::System => "system",
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

fn default_waiting_statuses() -> Vec<Status> {
    vec![Status::AwaitingHuman, Status::Review]
}

/// The text of the counters of the menu bar item. The item shows one counter for each status
/// of `waiting_statuses` that has cards (G-75).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuBarFormat {
    /// A code and the number, for example `A2 R5 ✓3`.
    #[default]
    Code,
    /// The name of the status and the number, for example `Awaiting human 2 · Review 5 · Done 3`.
    Name,
    /// Only the numbers, for example `2 · 5 · 3`, in board order.
    Number,
}

impl MenuBarFormat {
    pub const ALL: [MenuBarFormat; 3] = [MenuBarFormat::Code, MenuBarFormat::Name, MenuBarFormat::Number];

    pub fn as_str(self) -> &'static str {
        match self {
            MenuBarFormat::Code => "code",
            MenuBarFormat::Name => "name",
            MenuBarFormat::Number => "number",
        }
    }

    /// The text of the button in Settings.
    pub fn label(self) -> &'static str {
        match self {
            MenuBarFormat::Code => "Code and number",
            MenuBarFormat::Name => "Name and number",
            MenuBarFormat::Number => "Numbers",
        }
    }
}

/// The terminal app of "Run agent" in terminal mode (G-86).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalApp {
    #[default]
    Terminal,
    Iterm2,
    Ghostty,
}

impl TerminalApp {
    pub const ALL: [TerminalApp; 3] = [TerminalApp::Terminal, TerminalApp::Iterm2, TerminalApp::Ghostty];

    /// The text of the button in Settings.
    pub fn label(self) -> &'static str {
        match self {
            TerminalApp::Terminal => "Terminal",
            TerminalApp::Iterm2 => "iTerm2",
            TerminalApp::Ghostty => "Ghostty",
        }
    }
}

/// A saved filter (G-85): a sidebar view of all the projects and a preset of the filter box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedView {
    pub name: String,
    pub query: String,
}

fn default_my_tasks_query() -> String {
    "is:human is:open".into()
}

fn default_true() -> bool {
    true
}

/// The `[gui]` section: the theme, the statuses that wait for the user, the format of the menu bar
/// counters, the "My tasks" query and the Quick add shortcut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuiConfig {
    #[serde(default)]
    pub theme: ThemeChoice,
    /// The statuses that wait for the user. The menu bar, the Dock badge,
    /// the notifications and the "Waiting for me" view use this list.
    #[serde(default = "default_waiting_statuses")]
    pub waiting_statuses: Vec<Status>,
    /// The text of the counters of the menu bar item, one for each status of `waiting_statuses`
    /// that has cards (G-75).
    #[serde(default)]
    pub menubar_format: MenuBarFormat,
    /// The search query of the "My tasks" view.
    #[serde(default = "default_my_tasks_query")]
    pub my_tasks_query: String,
    /// The global shortcut of the Quick add window, for example `cmd-shift-k`. `None` = off.
    #[serde(default)]
    pub quick_add_shortcut: Option<String>,
    /// The visible columns of each project, in order, by project key (G-30).
    /// A column that is not in the list is hidden. A project without a key uses `Status::ALL`.
    #[serde(default)]
    pub columns: HashMap<String, Vec<Status>>,
    /// The position and size of the board window from the last run (G-39).
    #[serde(default)]
    pub window_x: Option<f32>,
    #[serde(default)]
    pub window_y: Option<f32>,
    #[serde(default)]
    pub window_width: Option<f32>,
    #[serde(default)]
    pub window_height: Option<f32>,
    /// The view of the last run: `project:<key>`, `waiting` or `my-tasks` (G-39).
    #[serde(default)]
    pub last_view: Option<String>,
    /// Play a system sound when an agent asks a question, sends a card to review or a lease expires (G-42).
    #[serde(default)]
    pub sounds: bool,
    /// Show the confetti when a move of the user empties the review column (G-42).
    #[serde(default = "default_true")]
    pub celebrations: bool,
    /// The time the user last opened the activity bell. `None` = never opened (G-44).
    #[serde(default)]
    pub activity_seen_at: Option<i64>,
    /// The terminal app of "Run agent" (G-86).
    #[serde(default)]
    pub terminal_app: TerminalApp,
    /// The saved filters, in sidebar order (G-85).
    #[serde(default)]
    pub views: Vec<SavedView>,
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            waiting_statuses: default_waiting_statuses(),
            menubar_format: MenuBarFormat::default(),
            my_tasks_query: default_my_tasks_query(),
            quick_add_shortcut: None,
            columns: HashMap::new(),
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            last_view: None,
            sounds: false,
            celebrations: true,
            activity_seen_at: None,
            terminal_app: TerminalApp::default(),
            views: Vec::new(),
        }
    }
}

impl GuiConfig {
    /// The search query that finds the cards that wait for the user, or
    /// `None` when no status waits.
    pub fn waiting_query(&self) -> Option<String> {
        let names: Vec<&str> =
            Status::ALL.into_iter().filter(|s| self.waiting_statuses.contains(s)).map(Status::as_str).collect();
        (!names.is_empty()).then(|| format!("status:{}", names.join(",")))
    }

    /// The search query of the "My tasks" view, or `None` when the query is empty.
    pub fn my_tasks_query(&self) -> Option<String> {
        let q = self.my_tasks_query.trim();
        (!q.is_empty()).then(|| q.to_string())
    }

    /// The global shortcut of the Quick add window, or `None` when it is empty or not set.
    pub fn quick_add_shortcut(&self) -> Option<String> {
        let s = self.quick_add_shortcut.as_deref()?.trim();
        (!s.is_empty()).then(|| s.to_string())
    }

    /// Adds or changes the saved filter `name` (G-85). `old` is the name of the filter to change;
    /// `None` adds a new filter. The name must not be empty and must be unique.
    pub fn save_view(&mut self, old: Option<&str>, name: &str, query: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("the filter name cannot be empty".into()));
        }
        if self.views.iter().any(|v| v.name == name && Some(v.name.as_str()) != old) {
            return Err(Error::Invalid(format!("a filter with the name '{name}' exists")));
        }
        let view = SavedView { name: name.to_string(), query: query.trim().to_string() };
        match old.and_then(|old| self.views.iter_mut().find(|v| v.name == old)) {
            Some(v) => *v = view,
            None => self.views.push(view),
        }
        Ok(())
    }

    /// The visible columns of the project `key`, in order. `None` gives `Status::ALL`.
    /// A board has at least one visible column: an empty list also gives `Status::ALL`.
    pub fn columns_for(&self, key: &str) -> Vec<Status> {
        match self.columns.get(key) {
            None => Status::ALL.to_vec(),
            Some(list) if list.is_empty() => Status::ALL.to_vec(),
            Some(list) => {
                let mut columns = Vec::new();
                for status in list {
                    if !columns.contains(status) {
                        columns.push(*status);
                    }
                }
                columns
            }
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// The binary of the custom agent of "Run agent", for example `aider` (G-89). Empty: none.
    /// Its commands are in `agent_commands` under this name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_agent: String,
    #[serde(default)]
    pub gui: GuiConfig,
    /// The prompt per agent for "Send to agent". `{ref}` becomes the task reference (G-46).
    #[serde(default)]
    pub agent_prompts: HashMap<String, String>,
    /// The commands of "Run agent" per CLI, for example `[agent_commands.claude]` (G-86).
    #[serde(default)]
    pub agent_commands: HashMap<String, AgentCommands>,
}

/// The command templates of one agent CLI (G-86). `{prompt}` becomes the quoted prompt.
/// An empty text gives the default command.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCommands {
    #[serde(default)]
    pub terminal: String,
    #[serde(default)]
    pub headless: String,
}

/// The mode of "Run agent" (G-86).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    /// The agent runs in a terminal window, and the user can talk to it.
    Terminal,
    /// The agent runs with no window. Its output goes to a log file.
    Headless,
    /// The agent runs in a terminal in the Kartaro window (G-87). It uses the terminal command.
    Kartaro,
}

impl RunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RunMode::Terminal => "terminal",
            RunMode::Headless => "headless",
            RunMode::Kartaro => "kartaro",
        }
    }
}

/// The prompt of "Send to agent" and "Run agent" when the agent has no text (G-46, G-86).
pub const DEFAULT_AGENT_PROMPT: &str = "Work on {ref} in Kartaro. Read the task with get_task, then move it to doing.";

/// The agent CLIs of "Run agent": the binary and the name in the UI (G-86, G-89).
pub const RUN_AGENTS: [(&str, &str); 5] =
    [("claude", "Claude Code"), ("codex", "Codex"), ("gemini", "Gemini CLI"), ("opencode", "OpenCode"), ("pi", "Pi")];

/// The default command of `bin` in `mode` (G-86). An unknown CLI gets `<bin> {prompt}`.
pub fn default_command(bin: &str, mode: RunMode) -> String {
    let text = match (bin, mode) {
        ("claude", RunMode::Headless) => "claude -p {prompt}",
        ("codex", RunMode::Headless) => "codex exec {prompt}",
        ("gemini", RunMode::Terminal | RunMode::Kartaro) => "gemini -i {prompt}",
        ("gemini", RunMode::Headless) => "gemini -p {prompt}",
        ("opencode", RunMode::Terminal | RunMode::Kartaro) => "opencode --prompt {prompt}",
        ("opencode", RunMode::Headless) => "opencode run {prompt}",
        ("pi", RunMode::Headless) => "pi -p {prompt}",
        _ => return format!("{bin} {{prompt}}"),
    };
    text.to_string()
}

impl Config {
    /// The agents of "Run agent": `RUN_AGENTS`, then the custom agent when it is set (G-89).
    /// The custom agent has its binary as its name.
    pub fn run_agents(&self) -> Vec<(String, String)> {
        let mut agents: Vec<(String, String)> =
            RUN_AGENTS.iter().map(|(bin, name)| (bin.to_string(), name.to_string())).collect();
        let custom = self.custom_agent.trim();
        if !custom.is_empty() && !agents.iter().any(|(bin, _)| bin == custom) {
            agents.push((custom.to_string(), custom.to_string()));
        }
        agents
    }

    /// The prompt template for `agent`: the saved text, or the default when it is missing or empty.
    pub fn prompt_for(&self, agent: &str) -> String {
        self.agent_prompts
            .get(agent)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_AGENT_PROMPT)
            .to_string()
    }

    /// The command template of `bin` in `mode`: the saved text, or the default (G-86).
    pub fn command_for(&self, bin: &str, mode: RunMode) -> String {
        let saved = self.agent_commands.get(bin).map(|c| match mode {
            RunMode::Terminal | RunMode::Kartaro => c.terminal.trim(),
            RunMode::Headless => c.headless.trim(),
        });
        match saved {
            Some(text) if !text.is_empty() => text.to_string(),
            _ => default_command(bin, mode),
        }
    }
}

/// Replaces `{ref}` with the task reference in a prompt (G-46).
pub fn fill_prompt(template: &str, reference: &str) -> String {
    template.replace("{ref}", reference)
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
    let error = match std::fs::read_to_string(&file) {
        Ok(text) => match toml::from_str(&text) {
            Ok(config) => return Ok(config),
            Err(e) => e.to_string(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => e.to_string(),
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

/// Writes `config.toml` to `dir`. Creates `dir` if it does not exist.
/// The text goes to a temporary file first. A stop during the write does not leave a partial file.
pub fn save(dir: &Path, cfg: &Config) -> Result<(), Error> {
    let file = path(dir);
    let text = toml::to_string(cfg).map_err(|e| Error::Invalid(e.to_string()))?;
    let tmp = file.with_extension("toml.tmp");
    std::fs::create_dir_all(dir)
        .and_then(|_| {
            let mut f = std::fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut f, text.as_bytes())?;
            // The data must be on disk before the rename. Else a power loss can leave an empty file.
            f.sync_all()
        })
        .and_then(|_| std::fs::rename(&tmp, &file))
        .map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_prompts_with_and_without_section() {
        let cfg: Config = toml::from_str("").unwrap();
        assert!(cfg.agent_prompts.is_empty());
        let cfg: Config = toml::from_str("[gui]\ntheme = \"dark\"\n").unwrap();
        assert!(cfg.agent_prompts.is_empty());
        let cfg: Config = toml::from_str("[agent_prompts]\npi = \"Start {ref}\"\n").unwrap();
        assert_eq!(cfg.agent_prompts.get("pi").map(String::as_str), Some("Start {ref}"));
    }

    #[test]
    fn prompt_uses_the_default_when_empty() {
        let mut cfg = Config::default();
        assert_eq!(cfg.prompt_for("pi"), DEFAULT_AGENT_PROMPT);
        cfg.agent_prompts.insert("pi".into(), "  ".into());
        assert_eq!(cfg.prompt_for("pi"), DEFAULT_AGENT_PROMPT);
        cfg.agent_prompts.insert("pi".into(), "Do {ref}".into());
        assert_eq!(cfg.prompt_for("pi"), "Do {ref}");
        assert_eq!(fill_prompt("Do {ref} now", "api#1"), "Do api#1 now");
    }

    #[test]
    fn commands_use_the_default_when_empty() {
        let mut cfg = Config::default();
        assert_eq!(cfg.command_for("claude", RunMode::Terminal), "claude {prompt}");
        assert_eq!(cfg.command_for("claude", RunMode::Headless), "claude -p {prompt}");
        assert_eq!(cfg.command_for("codex", RunMode::Headless), "codex exec {prompt}");
        assert_eq!(cfg.command_for("gemini", RunMode::Terminal), "gemini -i {prompt}");
        assert_eq!(cfg.command_for("gemini", RunMode::Kartaro), "gemini -i {prompt}");
        assert_eq!(cfg.command_for("opencode", RunMode::Terminal), "opencode --prompt {prompt}");
        assert_eq!(cfg.command_for("opencode", RunMode::Headless), "opencode run {prompt}");
        assert_eq!(cfg.command_for("pi", RunMode::Terminal), "pi {prompt}");
        assert_eq!(cfg.command_for("pi", RunMode::Headless), "pi -p {prompt}");
        assert_eq!(cfg.command_for("aider", RunMode::Headless), "aider {prompt}");
        cfg.agent_commands.insert(
            "claude".into(),
            AgentCommands { terminal: " ".into(), headless: "claude -p --verbose {prompt}".into() },
        );
        assert_eq!(cfg.command_for("claude", RunMode::Terminal), "claude {prompt}");
        assert_eq!(cfg.command_for("claude", RunMode::Headless), "claude -p --verbose {prompt}");
        let text = toml::to_string(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn custom_agent_comes_after_the_known_agents() {
        let mut cfg = Config::default();
        assert_eq!(cfg.run_agents().len(), RUN_AGENTS.len());
        cfg.custom_agent = " claude ".into();
        assert_eq!(cfg.run_agents().len(), RUN_AGENTS.len(), "a known CLI is not added again");
        cfg.custom_agent = "aider".into();
        assert_eq!(cfg.run_agents().last(), Some(&("aider".to_string(), "aider".to_string())));
        let text = toml::to_string(&cfg).unwrap();
        assert!(text.starts_with("custom_agent = \"aider\""));
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);
    }

    #[test]
    fn saved_views_have_unique_names() {
        let mut gui = GuiConfig::default();
        gui.save_view(None, " Bugs ", "tag:bug").unwrap();
        assert!(gui.save_view(None, "Bugs", "x").is_err());
        assert!(gui.save_view(None, "  ", "x").is_err());
        gui.save_view(Some("Bugs"), "Bugs", "tag:bug is:open").unwrap();
        gui.save_view(Some("Bugs"), "All bugs", "tag:bug").unwrap();
        assert_eq!(gui.views, vec![SavedView { name: "All bugs".into(), query: "tag:bug".into() }]);
        let cfg: Config = toml::from_str(
            "[gui]
terminal_app = \"ghostty\"\n[[gui.views]]\nname = \"A\"\nquery = \"is:open\"\n",
        )
        .unwrap();
        assert_eq!(cfg.gui.terminal_app, TerminalApp::Ghostty);
        assert_eq!(cfg.gui.views.len(), 1);
    }

    #[test]
    fn celebration_is_on_by_default() {
        let cfg: Config = toml::from_str("").unwrap();
        assert!(cfg.gui.celebrations);
        let cfg: Config = toml::from_str("[gui]\nsounds = true\n").unwrap();
        assert!(cfg.gui.celebrations);
        let cfg: Config = toml::from_str("[gui]\ncelebrations = false\n").unwrap();
        assert!(!cfg.gui.celebrations);
    }

    #[test]
    fn load_save_and_bad_file() {
        let dir = std::env::temp_dir().join(format!("kartaro-config-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(&dir).unwrap();
        // A missing file gives the default config.
        let cfg = load(&dir).unwrap();
        assert_eq!(cfg.gui.theme, ThemeChoice::default());
        // Save, then load.
        let mut cfg = Config::default();
        cfg.gui.theme = ThemeChoice::Dark;
        cfg.agent_prompts.insert("pi".into(), "Do {ref}".into());
        save(&dir, &cfg).unwrap();
        assert_eq!(load(&dir).unwrap().gui.theme, ThemeChoice::Dark);
        assert!(!dir.join("config.toml.tmp").exists());
        // A bad file gives an error and moves to `config.toml.bad`. The next load gives the default.
        std::fs::write(dir.join(FILE), "[gui]\ntheme = \\").unwrap();
        let err = load(&dir).unwrap_err().to_string();
        assert!(err.contains("config.toml.bad"), "{err}");
        assert!(dir.join("config.toml.bad").exists());
        assert!(!dir.join(FILE).exists());
        assert_eq!(load(&dir).unwrap().gui.theme, ThemeChoice::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A different text for each test run.
    fn unique() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }
}
