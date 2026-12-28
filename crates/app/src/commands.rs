//! The commands of the palette (cmd-k): their labels, icons and groups. Each interface runs them.

use kartaro_core::config::{Config, RunMode, ThemeChoice};
use kartaro_core::{Project, Service, Status, Task};

use crate::agents::{can_run, run_label, run_modes};
use crate::projects::neighbour;
use crate::text::plain_title;

/// The largest number of cards that the palette shows.
const CARDS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Open the card with this reference (G-132).
    Card(String),
    Move(Status),
    /// The board of a project (G-04).
    Project(i64),
    /// The views of all the projects together (G-159).
    AllProjects,
    /// The project switcher (G-159).
    Switcher,
    /// The settings of the current project (G-102).
    ProjectSettings,
    Inbox,
    /// The "To review" view (G-135).
    Review,
    MyTasks,
    /// The "Agents" view (G-110).
    Agents,
    /// The guide "Getting started" (G-155).
    Guide,
    /// Open the saved filter `n` as a view (G-85).
    View(usize),
    /// Put the query of the saved filter `n` in the filter box (G-85).
    ApplyFilter(usize),
    /// Start the agent CLI for the selected task (G-86).
    RunAgent(String, RunMode),
    /// Show the terminal with this ID (G-87).
    Terminal(u64),
    NewTerminal,
    /// "Plan with agent…" for the current project (G-111).
    Plan,
    /// The tab "Plans" of the current project (P-38).
    Plans,
    /// The page "Conversations" of the current project, with the fields of a new one (P-89).
    Chats,
    /// The tab "Schedules" of the current project (P-47).
    Schedules,
    NewSchedule,
    /// The tab "Costs" of the current project (P-52).
    Costs,
    /// The dialog "Import issues" of the current project (P-91).
    Issues,
    NewCard,
    Release,
    ToggleHuman,
    Priority(Option<u8>),
    ToggleAgentsFinish,
    SetPaused(bool),
    ProjectUp,
    ProjectDown,
    Theme(ThemeChoice),
    Settings,
    Help,
    Undo,
    Floating,
    /// Open another board window with the current view (G-158).
    NewWindow,
}

impl Cmd {
    /// The name of a file of Lucide.
    pub fn icon(&self) -> &'static str {
        match self {
            Cmd::Card(_) => "kanban",
            Cmd::Move(_) => "circle-dot",
            Cmd::Project(_) => "folder",
            Cmd::AllProjects => "layers",
            Cmd::Switcher => "chevrons-up-down",
            Cmd::ProjectSettings => "settings",
            Cmd::Inbox => "inbox",
            Cmd::Review => "eye",
            Cmd::MyTasks | Cmd::ToggleHuman => "user",
            Cmd::Agents | Cmd::RunAgent(..) | Cmd::ToggleAgentsFinish => "bot",
            Cmd::Guide => "rocket",
            Cmd::View(_) | Cmd::ApplyFilter(_) => "bookmark",
            Cmd::Terminal(_) | Cmd::NewTerminal => "square-terminal",
            Cmd::Plan | Cmd::Plans => "list-ordered",
            Cmd::Chats => "message-square",
            Cmd::Schedules | Cmd::NewSchedule => "calendar",
            Cmd::Issues => "download",
            Cmd::Costs => "coins",
            Cmd::NewCard => "plus",
            Cmd::Release => "corner-up-left",
            Cmd::Priority(_) | Cmd::ProjectUp => "arrow-up",
            Cmd::ProjectDown => "arrow-down",
            Cmd::SetPaused(true) => "pause",
            Cmd::SetPaused(false) => "play",
            Cmd::Theme(ThemeChoice::Light) => "sun",
            Cmd::Theme(ThemeChoice::Dark) => "moon",
            Cmd::Theme(ThemeChoice::System) => "monitor",
            Cmd::Settings => "settings-2",
            Cmd::Help => "info",
            Cmd::Undo => "undo-2",
            Cmd::Floating => "maximize",
            Cmd::NewWindow => "app-window",
        }
    }

    /// The key that runs the same action on the board, if one exists. The key of Undo is not the same on each
    /// system, so the interface gives it.
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Cmd::NewCard => Some("N"),
            Cmd::Switcher => Some("P"),
            Cmd::Inbox => Some("I"),
            Cmd::Review => Some("R"),
            Cmd::MyTasks => Some("U"),
            Cmd::Agents => Some("A"),
            Cmd::Help => Some("?"),
            _ => None,
        }
    }
}

/// One row of the palette. The rows of one group are together, below the title of the group.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub group: String,
    pub label: String,
    pub cmd: Cmd,
}

/// `true` when the row `ix` is the first row of its group.
pub fn starts_group(items: &[Item], ix: usize) -> bool {
    items.get(ix).is_some_and(|item| ix == 0 || items[ix - 1].group != item.group)
}

/// What the palette knows about the board.
pub struct Context<'a> {
    pub config: &'a Config,
    pub projects: &'a [Project],
    pub project: Option<&'a Project>,
    /// The selected card.
    pub card: Option<&'a Task>,
    /// The project has a git server with issues (G-165).
    pub issues: bool,
    /// The interface has terminals and windows of its own.
    pub native: bool,
    /// The open terminals, then the open conversations: the ID and the title.
    pub terminals: Vec<(u64, String)>,
    pub talks: Vec<(u64, String)>,
}

impl Context<'_> {
    /// The commands that match the text, in groups.
    pub fn items(&self, text: &str) -> Vec<Item> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let groups = [
            (self.card.map(|t| t.reference.as_str()).unwrap_or_default(), self.card_commands()),
            ("Go to", self.places()),
            ("Create", self.creates()),
            ("Project", self.project_commands()),
            ("App", self.app_commands()),
        ];
        let items = groups.into_iter().flat_map(|(group, commands)| {
            commands.into_iter().map(move |(label, cmd)| Item { group: group.to_string(), label, cmd })
        });
        items
            .filter(|item| {
                let label = item.label.to_lowercase();
                words.iter().all(|w| label.contains(w))
            })
            .collect()
    }

    fn card_commands(&self) -> Vec<(String, Cmd)> {
        let Some(card) = self.card else { return Vec::new() };
        let moves = Status::ALL.into_iter().map(|s| (format!("Move to {}", s.label()), Cmd::Move(s)));
        let mut list: Vec<(String, Cmd)> = moves.collect();
        list.push(("Release task (back to Todo)".into(), Cmd::Release));
        list.push(("Toggle human-only".into(), Cmd::ToggleHuman));
        list.extend((0..4).map(|p| (format!("Priority P{p}"), Cmd::Priority(Some(p)))));
        list.push(("Priority none".into(), Cmd::Priority(None)));
        if self.native {
            list.push(("Open in floating window".into(), Cmd::Floating));
        }
        if can_run(card) {
            for (bin, name) in self.config.run_agents() {
                for mode in run_modes(self.config, &bin, self.native) {
                    list.push((format!("Run agent: {}", run_label(&name, mode)), Cmd::RunAgent(bin.clone(), mode)));
                }
            }
        }
        list
    }

    fn places(&self) -> Vec<(String, Cmd)> {
        let mut list: Vec<(String, Cmd)> = vec![
            ("Switch project".into(), Cmd::Switcher),
            ("Go to All projects".into(), Cmd::AllProjects),
            ("Go to Waiting for me".into(), Cmd::Inbox),
            ("Go to To review".into(), Cmd::Review),
            ("Go to My tasks".into(), Cmd::MyTasks),
            ("Go to Agents".into(), Cmd::Agents),
        ];
        let terminal = |what: &str, (id, title): &(u64, String)| (format!("Go to {what} {title}"), Cmd::Terminal(*id));
        list.extend(self.terminals.iter().map(|t| terminal("terminal", t)));
        list.extend(self.talks.iter().map(|t| terminal("conversation", t)));
        for (i, v) in self.config.gui.views.iter().enumerate() {
            list.push((format!("Open view {}", v.name), Cmd::View(i)));
            list.push((format!("Apply filter {}", v.name), Cmd::ApplyFilter(i)));
        }
        list.extend(
            self.projects.iter().map(|p| (format!("Go to project {} ({})", p.name, p.key), Cmd::Project(p.id))),
        );
        list
    }

    fn creates(&self) -> Vec<(String, Cmd)> {
        let mut list = vec![("New card".to_string(), Cmd::NewCard)];
        if self.native {
            list.push(("New terminal".into(), Cmd::NewTerminal));
        }
        list
    }

    fn project_commands(&self) -> Vec<(String, Cmd)> {
        let Some(p) = self.project else { return Vec::new() };
        let mut list = vec![
            (format!("Plans of {}", p.name), Cmd::Plans),
            (format!("Plan with agent in {}", p.name), Cmd::Plan),
            (format!("Conversations of {}", p.name), Cmd::Chats),
            (format!("New conversation in {}", p.name), Cmd::Chats),
            (format!("Schedules of {}", p.name), Cmd::Schedules),
            (format!("Costs of {}", p.name), Cmd::Costs),
        ];
        if self.issues {
            list.push((format!("Import issues in {}", p.name), Cmd::Issues));
        }
        list.push((format!("New schedule in {}", p.name), Cmd::NewSchedule));
        list.push((format!("Settings of {}", p.name), Cmd::ProjectSettings));
        let state = if p.agents_can_finish { "on" } else { "off" };
        list.push((format!("Toggle agents can finish (now {state})"), Cmd::ToggleAgentsFinish));
        let pause = if p.paused { "Resume" } else { "Pause" };
        list.push((format!("{pause} agents in {}", p.name), Cmd::SetPaused(!p.paused)));
        if let Some(pos) = self.projects.iter().position(|x| x.id == p.id) {
            if neighbour(self.projects, &self.config.gui, pos, -1).is_some() {
                list.push(("Move project up".into(), Cmd::ProjectUp));
            }
            if neighbour(self.projects, &self.config.gui, pos, 1).is_some() {
                list.push(("Move project down".into(), Cmd::ProjectDown));
            }
        }
        list
    }

    fn app_commands(&self) -> Vec<(String, Cmd)> {
        let mut list = vec![("Undo last change".to_string(), Cmd::Undo)];
        list.extend(ThemeChoice::ALL.map(|choice| (format!("Theme: {}", theme_label(choice)), Cmd::Theme(choice))));
        if self.native {
            list.push(("New window".into(), Cmd::NewWindow));
        }
        list.push(("Settings".into(), Cmd::Settings));
        list.push(("Getting started".into(), Cmd::Guide));
        list.push(("Keyboard shortcuts".into(), Cmd::Help));
        list
    }
}

pub fn theme_label(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => "System",
        ThemeChoice::Light => "Light",
        ThemeChoice::Dark => "Dark",
    }
}

/// The cards that match the text of the palette: `api#12`, or words as in the filter box.
pub fn cards(svc: &Service, text: &str) -> Vec<Item> {
    let text = text.trim();
    if text.chars().count() < 2 {
        return Vec::new();
    }
    let query = if text.contains('#') { format!("id:{text}") } else { text.to_string() };
    // A text that is not a correct filter finds no card. This is not an error here.
    let cards = svc.list_tasks(None, &query, Some(CARDS)).unwrap_or_default();
    let item = |t: Task| Item {
        group: "Cards".into(),
        label: format!("{}  {}", t.reference, plain_title(&t.title)),
        cmd: Cmd::Card(t.reference),
    };
    cards.into_iter().map(item).collect()
}

#[cfg(test)]
mod tests {
    use kartaro_core::config::SavedView;
    use kartaro_core::{Actor, NewTask};

    use super::*;

    #[test]
    fn the_commands_follow_the_card_the_project_and_the_interface() {
        let mut svc = Service::open_in_memory().unwrap();
        for key in ["api", "web"] {
            svc.create_project(key, key).unwrap();
        }
        let card = NewTask { title: "Rotate the keys".into(), ..Default::default() };
        let card = svc.create_task(&Actor::Human, "api", card).unwrap();
        let mut config = Config::default();
        config.gui.views.push(SavedView { name: "Bugs".into(), query: "tag:bug".into() });
        let projects = svc.list_projects().unwrap();
        let mut c = Context {
            config: &config,
            projects: &projects,
            project: None,
            card: None,
            issues: true,
            native: true,
            terminals: vec![(1, "zsh".into())],
            talks: vec![(2, "api#1".into())],
        };
        let has = |c: &Context, cmd: Cmd| c.items("").iter().any(|item| item.cmd == cmd);
        assert!(!has(&c, Cmd::Release) && !has(&c, Cmd::Plans) && has(&c, Cmd::NewWindow));
        assert!(has(&c, Cmd::Terminal(1)) && has(&c, Cmd::Terminal(2)) && has(&c, Cmd::ApplyFilter(0)));
        (c.card, c.project) = (Some(&card), Some(&projects[0]));
        assert!(has(&c, Cmd::Issues) && has(&c, Cmd::SetPaused(true)) && has(&c, Cmd::Floating));
        assert!(has(&c, Cmd::ProjectDown) && !has(&c, Cmd::ProjectUp));
        let found = c.items("move DONE");
        assert_eq!(found, [Item { group: "api#1".into(), label: "Move to Done".into(), cmd: Cmd::Move(Status::Done) }]);
        // Only the GUI has windows and terminals.
        (c.native, c.issues) = (false, false);
        for cmd in [Cmd::Floating, Cmd::NewWindow, Cmd::NewTerminal, Cmd::Issues] {
            assert!(!has(&c, cmd));
        }
        let modes = c.items("run agent").into_iter().filter_map(|i| match i.cmd {
            Cmd::RunAgent(_, mode) => Some(mode),
            _ => None,
        });
        assert!(modes.into_iter().all(|m| matches!(m, RunMode::Acp | RunMode::Headless)));
        let items = c.items("");
        assert_eq!((0..items.len()).filter(|i| starts_group(&items, *i)).count(), 5);
        assert!(!starts_group(&items, items.len()));
    }

    #[test]
    fn a_text_finds_cards() {
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let card = NewTask { title: "Rotate the `keys`".into(), ..Default::default() };
        svc.create_task(&Actor::Human, "api", card).unwrap();
        for text in ["api#1", "rotate"] {
            assert_eq!(cards(&svc, text)[0].cmd, Cmd::Card("api#1".into()), "{text}");
        }
        assert!(cards(&svc, "r").is_empty() && cards(&svc, "status:none").is_empty());
        assert!(cards(&svc, "api#1")[0].label.starts_with("api#1  Rotate the keys"));
    }
}
