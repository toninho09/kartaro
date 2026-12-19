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

fn default_my_tasks_query() -> String {
    "is:human is:open".into()
}

/// The `[gui]` section: the theme, the statuses that wait for the user, the "My tasks" query
/// and the Quick add shortcut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuiConfig {
    #[serde(default)]
    pub theme: ThemeChoice,
    /// The statuses that wait for the user. The menu bar, the Dock badge,
    /// the notifications and the "Waiting for me" view use this list.
    #[serde(default = "default_waiting_statuses")]
    pub waiting_statuses: Vec<Status>,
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
    /// The time the user last opened the activity bell. `None` = never opened (G-44).
    #[serde(default)]
    pub activity_seen_at: Option<i64>,
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            waiting_statuses: default_waiting_statuses(),
            my_tasks_query: default_my_tasks_query(),
            quick_add_shortcut: None,
            columns: HashMap::new(),
            window_x: None,
            window_y: None,
            window_width: None,
            window_height: None,
            last_view: None,
            sounds: false,
            activity_seen_at: None,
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

    /// The visible columns of the project `key`, in order. `None` gives `Status::ALL`.
    pub fn columns_for(&self, key: &str) -> Vec<Status> {
        match self.columns.get(key) {
            None => Status::ALL.to_vec(),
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
    #[serde(default)]
    pub gui: GuiConfig,
}

/// Returns the path of `config.toml` in `dir`.
pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// Reads `config.toml` from `dir`. A missing file gives the default config.
pub fn load(dir: &Path) -> Result<Config, Error> {
    let file = path(dir);
    match std::fs::read_to_string(&file) {
        Ok(text) => toml::from_str(&text).map_err(|e| Error::Invalid(format!("{}: {e}", file.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(Error::Invalid(format!("{}: {e}", file.display()))),
    }
}

/// Writes `config.toml` to `dir`. Creates `dir` if it does not exist.
pub fn save(dir: &Path, cfg: &Config) -> Result<(), Error> {
    let file = path(dir);
    let text = toml::to_string(cfg).map_err(|e| Error::Invalid(e.to_string()))?;
    std::fs::create_dir_all(dir)
        .and_then(|_| std::fs::write(&file, text))
        .map_err(|e| Error::Invalid(format!("{}: {e}", file.display())))
}
