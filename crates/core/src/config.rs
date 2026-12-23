//! User settings in `config.toml`, in the data directory (`db::home_dir()`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::journal::Level;
use crate::prompts::PromptKind;
use serde::{Deserialize, Serialize};

use crate::workflow::AgentChoice;
use crate::{Error, Status, platform, session};

const FILE: &str = "config.toml";

/// The theme the GUI uses.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follow the appearance of the system.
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

/// A named group of projects in the sidebar (G-93). `projects` holds the project keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectGroup {
    pub name: String,
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub collapsed: bool,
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
    /// The position of the floating card window (G-48).
    #[serde(default)]
    pub floating_x: Option<f32>,
    #[serde(default)]
    pub floating_y: Option<f32>,
    /// The view of the last run: `project:<key>`, `waiting` or `my-tasks` (G-39).
    #[serde(default)]
    pub last_view: Option<String>,
    /// Play a system sound when an agent asks a question, sends a card to review or a lease expires (G-42).
    #[serde(default)]
    pub sounds: bool,
    /// Show the confetti when a move of the user empties the review column (G-42, G-117).
    #[serde(default)]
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
    /// The keys of the pinned projects (G-93). They show in the PINNED section of the sidebar.
    #[serde(default)]
    pub pinned: Vec<String>,
    /// The project groups, in sidebar order (G-93).
    #[serde(default)]
    pub groups: Vec<ProjectGroup>,
    /// Post a notification when a card goes to a status that waits for the user (G-94).
    #[serde(default = "default_true")]
    pub notifications: bool,
    /// Show the count of the waiting cards on the Dock icon (G-94).
    #[serde(default = "default_true")]
    pub dock_badge: bool,
    /// Show the text counters next to the menu bar icon (G-94). The icon stays.
    #[serde(default = "default_true")]
    pub menubar_counters: bool,
    /// The zoom of the interface in percent (G-98). `zoom()` clamps it.
    #[serde(default = "default_zoom")]
    pub zoom: u16,
    /// The font size of the terminals in points (G-94). `terminal_font_size()` clamps it.
    #[serde(default = "default_terminal_font_size")]
    pub terminal_font_size: f32,
    /// The seconds with no output until a terminal is idle (G-94). `terminal_idle()` clamps it.
    #[serde(default = "default_terminal_idle_s")]
    pub terminal_idle_s: u64,
}

/// The limits and the step of the interface zoom, in percent (G-98).
pub const ZOOMS: std::ops::RangeInclusive<u16> = 80..=200;
pub const ZOOM_STEP: u16 = 10;

fn default_zoom() -> u16 {
    100
}

/// The limits of the terminal settings (G-94).
pub const TERMINAL_FONT_SIZES: std::ops::RangeInclusive<f32> = 10.0..=20.0;
pub const TERMINAL_IDLE_SECONDS: std::ops::RangeInclusive<u64> = 2..=60;

fn default_terminal_font_size() -> f32 {
    13.
}

fn default_terminal_idle_s() -> u64 {
    5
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
            floating_x: None,
            floating_y: None,
            last_view: None,
            sounds: false,
            celebrations: false,
            activity_seen_at: None,
            terminal_app: TerminalApp::default(),
            views: Vec::new(),
            pinned: Vec::new(),
            groups: Vec::new(),
            notifications: true,
            dock_badge: true,
            menubar_counters: true,
            zoom: default_zoom(),
            terminal_font_size: default_terminal_font_size(),
            terminal_idle_s: default_terminal_idle_s(),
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

    /// The zoom of the interface in percent, in `ZOOMS`.
    pub fn zoom(&self) -> u16 {
        self.zoom.clamp(*ZOOMS.start(), *ZOOMS.end())
    }

    /// The font size of the terminals, in `TERMINAL_FONT_SIZES`. A bad value gives the default.
    pub fn terminal_font_size(&self) -> f32 {
        let size = self.terminal_font_size;
        if size.is_finite() {
            size.clamp(*TERMINAL_FONT_SIZES.start(), *TERMINAL_FONT_SIZES.end())
        } else {
            default_terminal_font_size()
        }
    }

    /// The time with no output until a terminal is idle, in `TERMINAL_IDLE_SECONDS`.
    pub fn terminal_idle(&self) -> std::time::Duration {
        let s = self.terminal_idle_s.clamp(*TERMINAL_IDLE_SECONDS.start(), *TERMINAL_IDLE_SECONDS.end());
        std::time::Duration::from_secs(s)
    }

    /// Adds the group `name`, or renames the group `old` to `name` (G-93).
    /// The name must not be empty and must be unique.
    pub fn save_group(&mut self, old: Option<&str>, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("the group name cannot be empty".into()));
        }
        if self.groups.iter().any(|g| g.name == name && Some(g.name.as_str()) != old) {
            return Err(Error::Invalid(format!("a group with the name '{name}' exists")));
        }
        match old {
            Some(old) => match self.groups.iter_mut().find(|g| g.name == old) {
                Some(g) => g.name = name.to_string(),
                None => return Err(Error::Invalid(format!("the group '{old}' does not exist"))),
            },
            None => self.groups.push(ProjectGroup { name: name.to_string(), projects: Vec::new(), collapsed: false }),
        }
        Ok(())
    }

    /// Removes the group `name`. Its projects go to no group.
    pub fn remove_group(&mut self, name: &str) {
        self.groups.retain(|g| g.name != name);
    }

    /// Moves the group `name` one place up (`delta` < 0) or down (`delta` > 0).
    pub fn move_group(&mut self, name: &str, delta: i32) {
        let Some(i) = self.groups.iter().position(|g| g.name == name) else { return };
        let j = i as i64 + delta.signum() as i64;
        if (0..self.groups.len() as i64).contains(&j) {
            self.groups.swap(i, j as usize);
        }
    }

    /// Puts the project `key` in the group `group`. `None` = no group.
    pub fn set_group(&mut self, key: &str, group: Option<&str>) {
        for g in &mut self.groups {
            g.projects.retain(|k| k != key);
        }
        if let Some(g) = group.and_then(|name| self.groups.iter_mut().find(|g| g.name == name)) {
            g.projects.push(key.to_string());
        }
    }

    /// The name of the group of the project `key`, or `None`.
    pub fn group_of(&self, key: &str) -> Option<&str> {
        self.groups.iter().find(|g| g.projects.iter().any(|k| k == key)).map(|g| g.name.as_str())
    }

    pub fn is_pinned(&self, key: &str) -> bool {
        self.pinned.iter().any(|k| k == key)
    }

    /// Pins the project `key`, or unpins it when it is pinned.
    pub fn toggle_pin(&mut self, key: &str) {
        if self.is_pinned(key) {
            self.pinned.retain(|k| k != key);
        } else {
            self.pinned.push(key.to_string());
        }
    }

    /// Removes the project `key` from the pins, the groups and the columns (after a delete).
    pub fn forget_project(&mut self, key: &str) {
        self.pinned.retain(|k| k != key);
        self.set_group(key, None);
        self.columns.remove(key);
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    /// The binary of the custom agent of "Run agent", for example `aider` (G-89). Empty: none.
    /// Its commands are in `agent_commands` under this name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub custom_agent: String,
    /// The CLI that works when the user selects no other one (P-44). Empty: the first visible one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_agent: String,
    /// The binaries of the agents that the lists and the commands of the board do not show (G-104).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_agents: Vec<String>,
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

/// The options of one agent CLI when the user selects nothing else (P-44). An empty text: the CLI decides.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentDefaults {
    pub profile: String,
    pub model: String,
    pub effort: String,
    /// The models that the lists show for the custom agent. Kartaro cannot ask its CLI.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
}

/// An option of an agent CLI (P-44).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentOption {
    Profile,
    Model,
    Effort,
}

impl AgentOption {
    /// The field of a command template. Kartaro puts the value there.
    pub fn field(self) -> &'static str {
        match self {
            AgentOption::Profile => "{agent}",
            AgentOption::Model => "{model}",
            AgentOption::Effort => "{effort}",
        }
    }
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

/// The agent CLIs of "Run agent": the binary and the name in the UI (G-86, G-89).
pub const RUN_AGENTS: [(&str, &str); 7] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("agy", "Antigravity CLI"),
    ("gemini", "Gemini CLI"),
    ("opencode", "OpenCode"),
    ("pi", "Pi"),
    ("cursor-agent", "Cursor CLI"),
];

/// The default command of `bin` in `mode` (G-86). An unknown CLI gets `<bin> {prompt}`.
pub fn default_command(bin: &str, mode: RunMode) -> String {
    let text = match (bin, mode) {
        ("claude", RunMode::Headless) => "claude -p {prompt}",
        ("codex", RunMode::Headless) => "codex exec {prompt}",
        ("agy", RunMode::Terminal | RunMode::Kartaro) => "agy -i {prompt}",
        ("agy", RunMode::Headless) => "agy -p {prompt}",
        ("gemini", RunMode::Terminal | RunMode::Kartaro) => "gemini -i {prompt}",
        ("gemini", RunMode::Headless) => "gemini -p {prompt}",
        ("opencode", RunMode::Terminal | RunMode::Kartaro) => "opencode --prompt {prompt}",
        ("opencode", RunMode::Headless) => "opencode run {prompt}",
        ("pi", RunMode::Headless) => "pi -p {prompt}",
        // Without `--trust`, a headless run stops in each new folder, for example a worktree (P-46).
        ("cursor-agent", RunMode::Headless) => "cursor-agent -p --trust {prompt}",
        _ => return format!("{bin} {{prompt}}"),
    };
    text.to_string()
}

impl Config {
    /// The time that a cancelled agent has to end, in `STOP_GRACE_SECONDS`.
    pub fn stop_grace(&self) -> std::time::Duration {
        let s = self.stop_grace_s.clamp(*STOP_GRACE_SECONDS.start(), *STOP_GRACE_SECONDS.end());
        std::time::Duration::from_secs(s)
    }

    /// Removes the custom agent and its commands (G-97). The commands of a known agent stay.
    pub fn remove_custom_agent(&mut self) {
        let custom = std::mem::take(&mut self.custom_agent);
        let custom = custom.trim();
        if !RUN_AGENTS.iter().any(|(bin, _)| *bin == custom) {
            self.agent_commands.remove(custom);
            self.agent_defaults.remove(custom);
            if self.default_agent == custom {
                self.default_agent.clear();
            }
            self.show_agent(custom, true);
        }
    }

    /// Shows or hides an agent in the lists and the commands (G-104).
    pub fn show_agent(&mut self, bin: &str, show: bool) {
        self.hidden_agents.retain(|b| b != bin);
        if !show {
            self.hidden_agents.push(bin.to_string());
        }
    }

    /// The agents that the lists and the commands show: `all_agents` without the hidden ones (G-104).
    pub fn run_agents(&self) -> Vec<(String, String)> {
        self.all_agents().into_iter().filter(|(bin, _)| !self.hidden_agents.contains(bin)).collect()
    }

    /// The agents of "Run agent": `RUN_AGENTS`, then the custom agent when it is set (G-89).
    /// The custom agent has its binary as its name.
    pub fn all_agents(&self) -> Vec<(String, String)> {
        let mut agents: Vec<(String, String)> =
            RUN_AGENTS.iter().map(|(bin, name)| (bin.to_string(), name.to_string())).collect();
        let custom = self.custom_agent.trim();
        if !custom.is_empty() && !agents.iter().any(|(bin, _)| bin == custom) {
            agents.push((custom.to_string(), custom.to_string()));
        }
        agents
    }

    /// The default prompt `kind`: the text of the user, or the text of Kartaro (G-112).
    pub fn prompt(&self, kind: PromptKind) -> &str {
        self.prompts.get(kind.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or(kind.builtin())
    }

    /// Changes the default prompt `kind`. An empty text, or the text of Kartaro, removes the change.
    pub fn set_prompt(&mut self, kind: PromptKind, text: &str) -> Result<(), Error> {
        let text = text.trim();
        if text.is_empty() || text == kind.builtin() {
            self.prompts.remove(kind.as_str());
            return Ok(());
        }
        if let Some(field) = kind.required().iter().find(|f| !text.contains(**f)) {
            return Err(Error::Invalid(format!("the prompt needs {field}")));
        }
        self.prompts.insert(kind.as_str().into(), text.into());
        Ok(())
    }

    /// The prompt template for `agent`: the saved text, or the default when it is missing or empty.
    pub fn prompt_for(&self, agent: &str) -> String {
        self.agent_prompts
            .get(agent)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(self.prompt(PromptKind::Task))
            .to_string()
    }

    /// The CLI that works when the user selects no other one (P-44). A hidden agent does not count.
    pub fn default_agent(&self) -> String {
        let agents = self.run_agents();
        let saved = agents.iter().find(|(bin, _)| *bin == self.default_agent);
        saved.or(agents.first()).map_or_else(|| RUN_AGENTS[0].0.to_string(), |(bin, _)| bin.clone())
    }

    /// Fills the empty parts of `choice` with the defaults (P-44). An agent profile can have its own
    /// model, so a selected profile gets no default. The default profile is only for a choice with no
    /// options. An effort that the CLI cannot take in `mode` goes away.
    pub fn resolve(&self, mut choice: AgentChoice, mode: RunMode) -> AgentChoice {
        if choice.agent.is_empty() {
            choice.agent = self.default_agent();
        }
        if let Some(d) = self.agent_defaults.get(&choice.agent).filter(|_| choice.profile.is_empty()) {
            if choice.model.is_empty() && choice.effort.is_empty() {
                choice.profile = d.profile.clone();
            }
            for (value, default) in [(&mut choice.model, &d.model), (&mut choice.effort, &d.effort)] {
                if value.is_empty() {
                    *value = default.clone();
                }
            }
        }
        let known = RUN_AGENTS.iter().any(|(bin, _)| *bin == choice.agent);
        if known && !self.takes(&choice.agent, AgentOption::Effort, Some(mode)) {
            choice.effort.clear();
        }
        choice
    }

    /// `true` when `bin` can take the option: Kartaro knows its argument, or the command of the user
    /// has the field of the option. `None` = in one of the modes.
    pub fn takes(&self, bin: &str, option: AgentOption, mode: Option<RunMode>) -> bool {
        let modes = mode.map_or(vec![RunMode::Kartaro, RunMode::Headless], |m| vec![m]);
        modes.into_iter().any(|mode| {
            let command = self.command_for(bin, mode);
            command.contains(option.field()) || session::argument(bin, &command, option).is_some()
        })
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
        .map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))?;
    platform::use_shell(cfg.windows.shell);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_shell_is_optional() {
        let cfg: Config = toml::from_str("").unwrap();
        assert_eq!(cfg.windows.shell, WindowsShell::GitBash);
        assert!(!toml::to_string(&cfg).unwrap().contains("windows"));
        let cfg: Config = toml::from_str("[windows]\nshell = \"powershell\"\n").unwrap();
        assert_eq!(cfg.windows.shell, WindowsShell::Powershell);
        assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
        assert_eq!(WindowsShell::ALL.map(WindowsShell::label), ["Git Bash", "PowerShell 7"]);
    }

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
    fn the_user_changes_a_default_prompt() {
        let mut cfg = Config::default();
        for kind in PromptKind::ALL {
            assert_eq!(cfg.prompt(kind), kind.builtin());
            assert!(kind.required().iter().all(|f| kind.builtin().contains(f)));
        }
        cfg.set_prompt(PromptKind::Task, " Do {ref} ").unwrap();
        assert_eq!(cfg.prompt_for("pi"), "Do {ref}");
        cfg.agent_prompts.insert("pi".into(), "Pi {ref}".into());
        assert_eq!(cfg.prompt_for("pi"), "Pi {ref}");
        let e = cfg.set_prompt(PromptKind::Plan, "Plan {goal}").unwrap_err();
        assert_eq!(e.to_string(), "the prompt needs {plan}");
        let saved: Config = toml::from_str(&toml::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(saved, cfg);
        cfg.set_prompt(PromptKind::Task, PromptKind::Task.builtin()).unwrap();
        assert!(cfg.prompts.is_empty());
    }

    #[test]
    fn prompt_uses_the_default_when_empty() {
        let mut cfg = Config::default();
        assert_eq!(cfg.prompt_for("pi"), PromptKind::Task.builtin());
        cfg.agent_prompts.insert("pi".into(), "  ".into());
        assert_eq!(cfg.prompt_for("pi"), PromptKind::Task.builtin());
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
        assert_eq!(cfg.command_for("agy", RunMode::Terminal), "agy -i {prompt}");
        assert_eq!(cfg.command_for("agy", RunMode::Headless), "agy -p {prompt}");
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
    fn an_empty_choice_gets_the_defaults() {
        use RunMode::{Headless, Kartaro};
        let choice = |agent: &str, profile: &str, model: &str, effort: &str| AgentChoice {
            agent: agent.into(),
            model: model.into(),
            effort: effort.into(),
            profile: profile.into(),
        };
        let mut cfg = Config::default();
        assert_eq!(cfg.resolve(AgentChoice::default(), Headless), AgentChoice::of("claude"));
        cfg.default_agent = "opencode".into();
        let text = "[agent_defaults.opencode]\nprofile = \"build\"\nmodel = \"m\"\neffort = \"high\"\n";
        cfg.agent_defaults = toml::from_str::<Config>(text).unwrap().agent_defaults;
        for (given, mode, result) in [
            (choice("", "", "", ""), Headless, choice("opencode", "build", "m", "high")),
            // The terminal of OpenCode takes no effort.
            (choice("", "", "", ""), Kartaro, choice("opencode", "build", "m", "")),
            (choice("", "", "x", ""), Headless, choice("opencode", "", "x", "high")),
            (choice("", "review", "", ""), Headless, choice("opencode", "review", "", "")),
            (choice("claude", "", "", "max"), Kartaro, choice("claude", "", "", "max")),
            (choice("aider", "", "", "max"), Kartaro, choice("aider", "", "", "max")),
        ] {
            assert_eq!(cfg.resolve(given, mode), result);
        }
        assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
        cfg.show_agent("opencode", false);
        assert_eq!(cfg.default_agent(), "claude");
        for (bin, _) in RUN_AGENTS {
            cfg.show_agent(bin, false);
        }
        assert_eq!(cfg.default_agent(), "claude");

        cfg.custom_agent = "aider".into();
        assert_eq!(cfg.default_agent(), "aider");
        assert!(!cfg.takes("aider", AgentOption::Model, None));
        let commands = AgentCommands { headless: "aider -m {model} {prompt}".into(), ..Default::default() };
        cfg.agent_commands.insert("aider".into(), commands);
        assert!(cfg.takes("aider", AgentOption::Model, None));
        assert!(!cfg.takes("aider", AgentOption::Model, Some(Kartaro)));
        cfg.default_agent = "aider".into();
        cfg.agent_defaults.insert("aider".into(), AgentDefaults::default());
        cfg.remove_custom_agent();
        assert!(cfg.default_agent.is_empty() && !cfg.agent_defaults.contains_key("aider"));
    }

    #[test]
    fn remove_custom_agent_removes_its_commands() {
        let commands = AgentCommands { terminal: "x {prompt}".into(), headless: String::new() };
        let mut cfg = Config::default();
        for name in ["aider", "claude"] {
            cfg.agent_commands.insert(name.into(), commands.clone());
        }
        cfg.custom_agent = "aider".into();
        cfg.remove_custom_agent();
        assert_eq!(cfg.run_agents().len(), RUN_AGENTS.len());
        assert!(!cfg.agent_commands.contains_key("aider"));
        cfg.custom_agent = "claude".into();
        cfg.remove_custom_agent();
        assert!(cfg.custom_agent.is_empty() && cfg.agent_commands.contains_key("claude"));
    }

    #[test]
    fn a_hidden_agent_is_not_in_the_lists() {
        let mut cfg = Config { custom_agent: "aider".into(), ..Default::default() };
        cfg.show_agent("codex", false);
        cfg.show_agent("aider", false);
        cfg.show_agent("aider", false);
        assert!(!cfg.run_agents().iter().any(|(bin, _)| bin == "codex" || bin == "aider"));
        assert_eq!(cfg.all_agents().len(), RUN_AGENTS.len() + 1);
        assert_eq!(toml::from_str::<Config>(&toml::to_string(&cfg).unwrap()).unwrap(), cfg);
        // A custom agent that comes back shows again.
        cfg.remove_custom_agent();
        assert_eq!(cfg.hidden_agents, ["codex"]);
        cfg.show_agent("codex", true);
        assert_eq!(cfg.run_agents(), cfg.all_agents());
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
    fn celebration_is_off_by_default() {
        let cfg: Config = toml::from_str("").unwrap();
        assert!(!cfg.gui.celebrations);
        let cfg: Config = toml::from_str("[gui]\nsounds = true\n").unwrap();
        assert!(!cfg.gui.celebrations);
        let cfg: Config = toml::from_str("[gui]\ncelebrations = true\n").unwrap();
        assert!(cfg.gui.celebrations);
    }

    #[test]
    fn saved_views_rename_closed() {
        assert_eq!(
            rename_closed("tag:a -status:done,closed status:closed"),
            "tag:a -status:done,archived status:archived"
        );
        assert_eq!(rename_closed("closed status:todo"), "closed status:todo");
    }

    #[test]
    fn project_groups_and_pins() {
        let mut gui = GuiConfig::default();
        gui.save_group(None, " Work ").unwrap();
        gui.save_group(None, "Home").unwrap();
        assert!(gui.save_group(None, "Work").unwrap_err().to_string().contains("exists"));
        assert!(gui.save_group(None, " ").is_err());
        gui.set_group("api", Some("Work"));
        gui.set_group("api", Some("Home"));
        assert_eq!(gui.group_of("api"), Some("Home"));
        assert!(gui.groups[0].projects.is_empty());
        gui.save_group(Some("Home"), "Personal").unwrap();
        assert!(gui.save_group(Some("Home"), "Other").unwrap_err().to_string().contains("does not exist"));
        assert_eq!(gui.group_of("api"), Some("Personal"));
        gui.move_group("Personal", -1);
        assert_eq!(gui.groups[0].name, "Personal");
        gui.move_group("Personal", -1);
        assert_eq!(gui.groups[0].name, "Personal");
        gui.toggle_pin("api");
        assert!(gui.is_pinned("api"));
        gui.columns.insert("api".into(), vec![Status::Todo]);
        gui.forget_project("api");
        assert!(!gui.is_pinned("api") && gui.group_of("api").is_none() && gui.columns.is_empty());
        gui.set_group("web", Some("Work"));
        gui.remove_group("Work");
        assert_eq!(gui.group_of("web"), None);
        assert_eq!(gui.groups.len(), 1);
    }

    #[test]
    fn notification_and_terminal_settings() {
        // An old file has none of the keys: the defaults apply.
        let cfg: Config = toml::from_str("[gui]\ntheme = \"dark\"\n").unwrap();
        assert!(cfg.gui.notifications && cfg.gui.dock_badge && cfg.gui.menubar_counters);
        assert_eq!(cfg.gui.zoom(), 100);
        assert_eq!(cfg.gui.terminal_font_size(), 13.);
        assert_eq!(cfg.gui.terminal_idle().as_secs(), 5);
        assert_eq!(cfg.gui, GuiConfig { theme: ThemeChoice::Dark, ..GuiConfig::default() });
        // A bad hand edit is clamped.
        let mut gui = GuiConfig { zoom: 999, terminal_font_size: 99., terminal_idle_s: 0, ..GuiConfig::default() };
        assert_eq!(gui.zoom(), 200);
        assert_eq!(gui.terminal_font_size(), 20.);
        assert_eq!(gui.terminal_idle().as_secs(), 2);
        gui.terminal_font_size = f32::NAN;
        assert_eq!(gui.terminal_font_size(), 13.);
    }

    #[test]
    fn load_groups_and_pins() {
        let text =
            "[gui]\npinned = [\"api\"]\n\n[[gui.groups]]\nname = \"Work\"\nprojects = [\"web\"]\ncollapsed = true\n";
        let cfg: Config = toml::from_str(text).unwrap();
        assert_eq!(cfg.gui.pinned, vec!["api".to_string()]);
        assert_eq!(
            cfg.gui.groups,
            vec![ProjectGroup { name: "Work".into(), projects: vec!["web".into()], collapsed: true }]
        );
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
