//! The `[gui]` section.
//! Doc: docs/architecture/config.md

use super::*;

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

/// How much of the work of an agent a conversation shows (G-161).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TalkDetail {
    /// One line for the tool calls, the changed files and the thoughts that follow each other.
    #[default]
    Summary,
    /// The same line. The changed files show their changes.
    Changes,
    /// Each tool call, changed file and thought.
    Full,
}

impl TalkDetail {
    pub const ALL: [TalkDetail; 3] = [TalkDetail::Summary, TalkDetail::Changes, TalkDetail::Full];

    /// The text of the button in Settings.
    pub fn label(self) -> &'static str {
        match self {
            TalkDetail::Summary => "Summary",
            TalkDetail::Changes => "Summary and file changes",
            TalkDetail::Full => "All details",
        }
    }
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

/// An event that sends a notification of the system (G-154). The status changes of the cards are not
/// here: `GuiConfig::notify_statuses` selects them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationKind {
    PlanReady,
    PlanChange,
    PlanComplete,
    AgentsIdle,
    ScheduleDone,
    ConversationWaiting,
    CardStopped,
    AgentFailed,
    AgentQuiet,
    MergeFailed,
    ScheduleFailed,
    PlanFailed,
    DayBudget,
    PlanBudget,
    UsageLimit,
    CardConflict,
    RequestProblem,
}

impl NotificationKind {
    /// The kinds that tell about the progress, in the order of Settings.
    pub const PROGRESS: [Self; 6] = [
        Self::PlanReady,
        Self::PlanChange,
        Self::PlanComplete,
        Self::AgentsIdle,
        Self::ScheduleDone,
        Self::ConversationWaiting,
    ];

    /// The kinds that tell about a problem, in the order of Settings.
    pub const PROBLEMS: [Self; 11] = [
        Self::CardStopped,
        Self::AgentFailed,
        Self::AgentQuiet,
        Self::MergeFailed,
        Self::ScheduleFailed,
        Self::PlanFailed,
        Self::DayBudget,
        Self::PlanBudget,
        Self::UsageLimit,
        Self::CardConflict,
        Self::RequestProblem,
    ];

    /// The label and the hint of the switch in Settings.
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Self::PlanReady => ("Plan ready", "The draft of a plan waits for your review."),
            Self::PlanChange => ("Plan change", "A change to an approved plan waits for your decision."),
            Self::PlanComplete => ("Plan complete", "All the cards of an approved plan are finished."),
            Self::AgentsIdle => ("Agents have no work", "The agents of a project stopped and no card can start."),
            Self::ScheduleDone => ("Schedule finished", "The agent of a schedule ended with no error."),
            Self::ConversationWaiting => {
                ("Conversation waits for you", "An agent needs a permission, an answer or a message.")
            }
            Self::CardStopped => ("Card stopped", "A card of an automatic project cannot continue without you."),
            Self::AgentFailed => ("Agent failed", "The run of an agent on a card failed."),
            Self::AgentQuiet => ("Quiet agent", "An agent shows no activity for some time."),
            Self::MergeFailed => ("Merge failed", "The merge queue did not merge a card or a plan."),
            Self::ScheduleFailed => ("Schedule failed", "The agent of a schedule failed."),
            Self::PlanFailed => ("Planning failed", "The agent stopped before it sent a plan."),
            Self::DayBudget => ("Daily budget reached", "No agent of the project starts again today."),
            Self::PlanBudget => ("Plan budget reached", "No new automatic run starts in the plan."),
            Self::UsageLimit => {
                ("Usage limit", "An agent CLI is at its usage limit. The text gives the time of the restart.")
            }
            Self::CardConflict => ("Cards in conflict", "Two open cards change the same files."),
            Self::RequestProblem => {
                ("Pull request needs you", "The CI failed, a person asks for changes, or the server closed it.")
            }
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
    /// The statuses that wait for the user. The menu bar, the tray icon and the Dock badge use this list.
    #[serde(default = "default_waiting_statuses")]
    pub waiting_statuses: Vec<Status>,
    /// The text of the counters of the menu bar item, one for each status of `waiting_statuses`
    /// that has cards (G-75).
    #[serde(default)]
    pub menubar_format: MenuBarFormat,
    /// How much of the work of an agent a conversation shows (G-161).
    #[serde(default)]
    pub talk_detail: TalkDetail,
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
    /// The Backlog column is a narrow strip on all the boards (G-134).
    #[serde(default)]
    pub backlog_collapsed: bool,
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
    /// The project of the last run: `project:<key>` (G-39, G-159). Old versions also wrote other views.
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
    /// The time the user last opened the activity bell of a project, by its key (G-159). A project
    /// that is not in the map uses `activity_seen_at`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub activity_seen: BTreeMap<String, i64>,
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
    /// Post the notifications of the system (G-94). `false` stops all the kinds.
    #[serde(default = "default_true")]
    pub notifications: bool,
    /// A card that goes to one of these statuses sends a notification (G-154). A file without the key
    /// uses `waiting_statuses`: `config::read` copies it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_statuses: Option<Vec<Status>>,
    /// The kinds that the user turned off (G-154). A new kind is thus on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted_notifications: Vec<NotificationKind>,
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
    /// The font size of the code text in points (G-137). `code_font_size()` clamps it.
    #[serde(default = "default_code_font_size")]
    pub code_font_size: f32,
    /// The seconds with no output until a terminal is idle (G-94). `terminal_idle()` clamps it.
    #[serde(default = "default_terminal_idle_s")]
    pub terminal_idle_s: u64,
    /// Close the terminal of a workflow run when its work is done (G-140).
    #[serde(default = "default_true")]
    pub close_finished_terminals: bool,
    /// The guide "Getting started" is in the sidebar (G-155). `None` = the user never saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide_open: Option<bool>,
}

/// The limits and the step of the interface zoom, in percent (G-98).
pub const ZOOMS: std::ops::RangeInclusive<u16> = 80..=200;

pub const ZOOM_STEP: u16 = 10;

fn default_zoom() -> u16 {
    100
}

/// The limits of the terminal settings (G-94).
pub const TERMINAL_FONT_SIZES: std::ops::RangeInclusive<f32> = 10.0..=20.0;

/// The limits of the code font size (G-137).
pub const CODE_FONT_SIZES: std::ops::RangeInclusive<f32> = 10.0..=20.0;

pub const TERMINAL_IDLE_SECONDS: std::ops::RangeInclusive<u64> = 2..=60;

fn default_terminal_font_size() -> f32 {
    13.
}

fn default_code_font_size() -> f32 {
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
            talk_detail: TalkDetail::default(),
            my_tasks_query: default_my_tasks_query(),
            quick_add_shortcut: None,
            columns: HashMap::new(),
            backlog_collapsed: false,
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
            activity_seen: BTreeMap::new(),
            terminal_app: TerminalApp::default(),
            views: Vec::new(),
            pinned: Vec::new(),
            groups: Vec::new(),
            notifications: true,
            notify_statuses: Some(default_waiting_statuses()),
            muted_notifications: Vec::new(),
            dock_badge: true,
            menubar_counters: true,
            zoom: default_zoom(),
            terminal_font_size: default_terminal_font_size(),
            code_font_size: default_code_font_size(),
            terminal_idle_s: default_terminal_idle_s(),
            close_finished_terminals: true,
            guide_open: None,
        }
    }
}

impl GuiConfig {
    /// `true` when the user wants the notifications of `kind` (G-154).
    pub fn notifies(&self, kind: NotificationKind) -> bool {
        self.notifications && !self.muted_notifications.contains(&kind)
    }

    /// The statuses that send a notification (G-154).
    pub fn notify_statuses(&self) -> &[Status] {
        self.notify_statuses.as_deref().unwrap_or(&self.waiting_statuses)
    }

    /// `true` when a card that goes to `status` sends a notification (G-154).
    pub fn notifies_status(&self, status: Status) -> bool {
        self.notifications && self.notify_statuses().contains(&status)
    }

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

    /// The font size of the code text, in `CODE_FONT_SIZES`. A bad value gives the default.
    pub fn code_font_size(&self) -> f32 {
        let size = self.code_font_size;
        if size.is_finite() {
            size.clamp(*CODE_FONT_SIZES.start(), *CODE_FONT_SIZES.end())
        } else {
            default_code_font_size()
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

    /// The time that the user last saw the activity of the project `key` (G-159).
    pub fn activity_seen(&self, key: &str) -> Option<i64> {
        self.activity_seen.get(key).copied().max(self.activity_seen_at)
    }

    /// Marks the activity as seen at `time`: of the project `key`, or of all the projects when `None`.
    pub fn see_activity(&mut self, key: Option<&str>, time: i64) {
        match key {
            Some(key) => {
                self.activity_seen.insert(key.to_string(), time);
            }
            None => {
                self.activity_seen_at = Some(time);
                self.activity_seen.clear();
            }
        }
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

    /// Removes the project `key` from the pins, the groups, the columns and the activity times (after a delete).
    pub fn forget_project(&mut self, key: &str) {
        self.pinned.retain(|k| k != key);
        self.set_group(key, None);
        self.columns.remove(key);
        self.activity_seen.remove(key);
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
