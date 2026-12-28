//! The board: its views, its cards, the lanes and the order of the cards.

use std::collections::HashMap;

use kartaro_core::config::GuiConfig;
use kartaro_core::journal::OrLog;
use kartaro_core::{Error, HUMAN, Project, Service, Status, Task};

/// The view of the main area. The interface keeps its project, or all the projects (G-159).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scope {
    Project(i64),
    /// "Waiting for me": the open questions of the agents (G-64).
    Inbox,
    /// "To review": the cards in Review (G-135).
    Review,
    /// "My tasks": the tasks that match `[gui] my_tasks_query`.
    MyTasks,
    /// The agents (G-110).
    Agents,
    /// "Getting started" (G-155).
    Guide,
    /// A saved filter (G-85): the tasks that match `[[gui.views]]` item `n`.
    View(usize),
}

/// The number of archived cards that the board shows with no search (G-92).
pub const ARCHIVED_SHOWN: usize = 10;

/// What an interface shows now.
pub struct View<'a> {
    pub scope: Option<Scope>,
    /// The project of the view. `None` = all the projects.
    pub project: Option<i64>,
    /// The text of the filter box.
    pub search: &'a str,
    /// The text of the search of the column Archived.
    pub archive_search: &'a str,
    /// It has the saved filters and the query of "My tasks".
    pub gui: &'a GuiConfig,
}

/// The query of a view with a filter: My tasks or a saved filter. `None` for the other views.
pub fn cross_query(scope: Option<Scope>, gui: &GuiConfig) -> Option<String> {
    match scope? {
        Scope::MyTasks => gui.my_tasks_query(),
        Scope::View(i) => gui.views.get(i).map(|v| v.query.clone()),
        _ => None,
    }
}

/// The number of cards in Review in the view. The filter box does not change the count (G-69): a card
/// that the filter hides is still in Review.
pub fn review_count(svc: &Service, scope: Option<Scope>, project: Option<i64>, gui: &GuiConfig) -> Option<usize> {
    let query = match scope? {
        Scope::MyTasks | Scope::View(_) => format!("{} status:review", cross_query(scope, gui)?),
        Scope::Project(_) | Scope::Review => "status:review".to_string(),
        Scope::Inbox | Scope::Agents | Scope::Guide => return None,
    };
    svc.count_tasks(project, &query).or_log("read.count_tasks")
}

/// How `Board::sync` changed the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Synced {
    /// It read all the cards.
    Full,
    /// It read only the cards of the new events (G-66).
    Cards,
}

/// The cards of a view, in one column for each status.
pub struct Board {
    /// The columns, in the order of `Status::ALL`.
    pub columns: Vec<Vec<Task>>,
    /// The number of archived cards. The column can show less (G-92).
    pub archived_total: usize,
    /// The project of the last full read and the sequence of the last event in the board. `None`: the next
    /// sync reads all the cards.
    synced: Option<(i64, i64)>,
}

impl Default for Board {
    fn default() -> Self {
        Self { columns: vec![Vec::new(); Status::ALL.len()], archived_total: 0, synced: None }
    }
}

impl Board {
    /// Reads all the cards. An error gives an empty board.
    pub fn read(&mut self, svc: &Service, view: &View) -> Result<(), Error> {
        self.synced = None;
        self.archived_total = 0;
        self.columns.iter_mut().for_each(Vec::clear);
        // Read the sequence before the cards. The events after it come in the next sync.
        let seq = svc.last_seq().or_log("read.last_seq");
        let search = view.search;
        let tasks = match view.scope {
            // The feed is not a board. It has no columns.
            None | Some(Scope::Inbox | Scope::Agents | Scope::Guide) => return Ok(()),
            Some(Scope::Project(id)) => svc.list_tasks(Some(id), search, None)?,
            Some(Scope::Review) => svc.list_tasks(view.project, &format!("status:review {search}"), None)?,
            Some(Scope::MyTasks | Scope::View(_)) => match cross_query(view.scope, view.gui) {
                Some(q) => svc.list_tasks(view.project, &format!("{q} {search}"), None)?,
                None => return Ok(()),
            },
        };
        for t in tasks {
            self.columns[t.status.index()].push(t);
        }
        match view.scope {
            // The board uses the position order. `sort:` applies to the views with a filter.
            Some(Scope::Project(id)) => {
                self.columns.iter_mut().for_each(sort_by_position);
                self.synced = seq.filter(|_| search.is_empty()).map(|seq| (id, seq));
            }
            // "To review" has one list: the card that waits for the longest time is the first (G-135).
            Some(Scope::Review) => self.columns[Status::Review.index()].sort_by_key(|t| (t.status_at, t.id)),
            _ => {}
        }
        self.trim_archived(view.archive_search);
        Ok(())
    }

    /// Puts the changes of the database in the board after a write. It reads only the cards of the new
    /// events when the view is one project with no filter and each event is of one task (G-66).
    pub fn sync(&mut self, svc: &Service, view: &View) -> Result<Synced, Error> {
        if self.sync_cards(svc, view).is_some() {
            return Ok(Synced::Cards);
        }
        self.read(svc, view).map(|()| Synced::Full)
    }

    /// The short path of `sync`. `None`: the board needs a full read, and it did not change.
    fn sync_cards(&mut self, svc: &Service, view: &View) -> Option<()> {
        let (project, seq) = self.synced?;
        if view.scope != Some(Scope::Project(project)) || !view.search.is_empty() {
            return None;
        }
        // `None`: the sequence is too old.
        let events = svc.events_since(seq).or_log("read.events_since")??;
        let mut ids = events.iter().map(|ev| ev.task_id).collect::<Option<Vec<i64>>>()?;
        // A linked card has no event, but its `waiting` and its count of subtasks can change (G-142).
        for i in 0..ids.len() {
            ids.extend(svc.linked_tasks(ids[i]).or_log("read.linked_tasks").unwrap_or_default());
        }
        ids.sort_unstable();
        ids.dedup();
        let tasks: Vec<Option<Task>> =
            ids.iter().map(|id| svc.task_by_id(*id).or_log("read.task_by_id").flatten()).collect();
        // A change in Archived can change the last 10 (G-92).
        let archived = &self.columns[Status::Archived.index()];
        if ids.iter().any(|id| archived.iter().any(|t| t.id == *id))
            || tasks.iter().flatten().any(|t| t.status == Status::Archived)
        {
            return None;
        }
        // The database does not have the old links of a deleted task or of a task with a new parent.
        let old_link = |(id, task): (&i64, &Option<Task>)| match task {
            None => true,
            Some(new) => self.cards().any(|old| old.id == *id && old.parent != new.parent),
        };
        if ids.iter().zip(&tasks).any(old_link) {
            return None;
        }
        let mut dirty = vec![false; self.columns.len()];
        for (id, task) in ids.iter().zip(tasks) {
            for (c, col) in self.columns.iter_mut().enumerate() {
                if let Some(i) = col.iter().position(|t| t.id == *id) {
                    col.remove(i);
                    dirty[c] = true;
                }
            }
            // A card that is in a different project now leaves the board.
            if let Some(t) = task.filter(|t| t.project_id == project) {
                let c = t.status.index();
                self.columns[c].push(t);
                dirty[c] = true;
            }
        }
        self.columns.iter_mut().zip(dirty).filter(|(_, dirty)| *dirty).for_each(|(col, _)| sort_by_position(col));
        if let Some(last) = events.last() {
            self.synced = Some((project, last.seq));
        }
        Some(())
    }

    /// Keeps the last 10 archived cards, or all the cards that match the column search (G-92).
    fn trim_archived(&mut self, search: &str) {
        let text = search.trim().to_lowercase();
        let col = &mut self.columns[Status::Archived.index()];
        col.sort_by_key(|t| std::cmp::Reverse((t.status_at, t.id)));
        self.archived_total = col.len();
        if text.is_empty() {
            col.truncate(ARCHIVED_SHOWN);
        } else {
            col.retain(|t| {
                t.title.to_lowercase().contains(&text)
                    || t.reference.to_lowercase().contains(&text)
                    || t.tags.iter().any(|tag| tag.to_lowercase().contains(&text))
            });
        }
    }

    /// The cards of all the columns.
    pub fn cards(&self) -> impl Iterator<Item = &Task> {
        self.columns.iter().flatten()
    }
}

#[allow(clippy::ptr_arg)] // `iter_mut` of the columns gives this type.
fn sort_by_position(col: &mut Vec<Task>) {
    col.sort_by(|a, b| a.position.total_cmp(&b.position));
}

/// How the cards of a column are grouped into lanes (G-29). The choice is not saved.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum GroupBy {
    #[default]
    None,
    Priority,
    Owner,
    Tag,
}

impl GroupBy {
    /// The label of the menu item and of the button.
    pub fn label(self) -> &'static str {
        match self {
            GroupBy::None => "None",
            GroupBy::Priority => "Priority",
            GroupBy::Owner => "Owner",
            GroupBy::Tag => "Tag",
        }
    }
}

/// The lanes of `tasks` for `group_by`: the name of each lane and the rows of `tasks` in it.
/// Empty lanes are not in the result. The rows keep the order of `tasks`.
pub fn lanes_for(tasks: &[Task], group_by: GroupBy) -> Vec<(String, Vec<usize>)> {
    match group_by {
        GroupBy::None => Vec::new(),
        GroupBy::Priority => [Some(0u8), Some(1), Some(2), Some(3), None]
            .into_iter()
            .filter_map(|p| {
                let rows: Vec<usize> = tasks
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.priority.filter(|p| *p <= 3) == p)
                    .map(|(i, _)| i)
                    .collect();
                if rows.is_empty() {
                    return None;
                }
                let name = p.map_or("No priority".to_string(), |p| format!("P{p}"));
                Some((name, rows))
            })
            .collect(),
        GroupBy::Owner => {
            let rows = |owner: Option<&str>| -> Vec<usize> {
                tasks.iter().enumerate().filter(|(_, t)| t.owner.as_deref() == owner).map(|(i, _)| i).collect()
            };
            let mut lanes = Vec::new();
            let you = rows(Some(HUMAN));
            if !you.is_empty() {
                lanes.push(("You".to_string(), you));
            }
            let mut agents: Vec<&str> =
                tasks.iter().filter_map(|t| t.owner.as_deref()).filter(|owner| *owner != HUMAN).collect();
            agents.sort_unstable();
            agents.dedup();
            for agent in agents {
                lanes.push((agent.to_string(), rows(Some(agent))));
            }
            let none = rows(None);
            if !none.is_empty() {
                lanes.push(("Unassigned".to_string(), none));
            }
            lanes
        }
        GroupBy::Tag => {
            let mut tags: Vec<&str> = tasks.iter().flat_map(|t| t.tags.iter().map(String::as_str)).collect();
            tags.sort_unstable();
            tags.dedup();
            let mut lanes: Vec<(String, Vec<usize>)> = tags
                .into_iter()
                .map(|tag| {
                    let rows = tasks
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.tags.iter().any(|x| x == tag))
                        .map(|(i, _)| i)
                        .collect();
                    (tag.to_string(), rows)
                })
                .collect();
            let none: Vec<usize> =
                tasks.iter().enumerate().filter(|(_, t)| t.tags.is_empty()).map(|(i, _)| i).collect();
            if !none.is_empty() {
                lanes.push(("No tag".to_string(), none));
            }
            lanes
        }
    }
}

/// The view and the project after a reload. A project or a saved filter can go away at any time.
/// No view (the start) and a deleted project give the board of the first project.
pub fn valid_view(
    scope: Option<Scope>,
    current: Option<i64>,
    projects: &[i64],
    views: usize,
) -> (Option<Scope>, Option<i64>) {
    let current = if let Some(Scope::Project(id)) = scope { Some(id) } else { current };
    let first = projects.first().copied();
    let lost = current.is_some_and(|id| !projects.contains(&id));
    let current = if lost { first } else { current };
    let board = |id: Option<i64>| (id.map(Scope::Project), id);
    match scope {
        Some(Scope::Guide) => (scope, current),
        _ if lost => board(first),
        None => board(current.or(first)),
        Some(Scope::View(i)) if i >= views => match current {
            Some(_) => board(current),
            None => (Some(Scope::Inbox), None),
        },
        _ => (scope, current),
    }
}

/// The project of `[gui] last_view`. An old value can be a view of all projects: it gives `None`.
pub fn last_project(saved: Option<&str>, projects: &[Project]) -> Option<i64> {
    let key = saved?.strip_prefix("project:")?;
    projects.iter().find(|p| p.key == key).map(|p| p.id)
}

/// The human dropped a card on itself.
#[derive(Debug, PartialEq, Eq)]
pub struct SameCard;

/// The reference of the card before which `reference` goes in `column`.
pub fn anchor_before(
    column: &[Task],
    reference: &str,
    project_id: i64,
    row: usize,
) -> Result<Option<String>, SameCard> {
    if column.get(row).is_some_and(|t| t.reference == reference) {
        return Err(SameCard);
    }
    Ok(column
        .iter()
        .skip(row)
        .find(|t| t.reference != reference && t.project_id == project_id)
        .map(|t| t.reference.clone()))
}

/// For a block of the cards `moving` that goes above the row `row` of `column`: the card before which the cards
/// of each project go. The key is the row ID of the project. A project with no card there goes to the end.
pub fn anchors(column: &[Task], row: usize, moving: &[i64]) -> HashMap<i64, String> {
    let mut anchors = HashMap::new();
    for task in column.iter().skip(row).filter(|t| !moving.contains(&t.id)) {
        anchors.entry(task.project_id).or_insert_with(|| task.reference.clone());
    }
    anchors
}

#[cfg(test)]
mod tests {
    use kartaro_core::config::SavedView;
    use kartaro_core::{Actor, NewTask, TaskUpdate};

    use super::*;
    use crate::tests::task;

    #[test]
    fn lanes_by_priority_owner_and_tag() {
        let tasks = vec![
            task(1, Some(1), Some("claude"), &["ui", "bug"]),
            task(2, None, None, &[]),
            task(3, Some(0), Some("human"), &["ui"]),
            task(4, Some(1), Some("codex"), &["api"]),
        ];

        let lanes = lanes_for(&tasks, GroupBy::Priority);
        let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["P0", "P1", "No priority"]);
        assert_eq!(lanes[1].1, [0, 3]);
        assert_eq!(lanes[2].1, [1]);

        let lanes = lanes_for(&tasks, GroupBy::Owner);
        let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["You", "claude", "codex", "Unassigned"]);
        assert_eq!(lanes[1].1, [0]);

        let lanes = lanes_for(&tasks, GroupBy::Tag);
        let names: Vec<&str> = lanes.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["api", "bug", "ui", "No tag"]);
        // Task 1 is in two lanes: `ui` and `bug`.
        assert_eq!(lanes[1].1, [0]);
        assert_eq!(lanes[2].1, [0, 2]);
        assert_eq!(lanes[3].1, [1]);
        assert!(lanes_for(&tasks, GroupBy::None).is_empty());
    }

    #[test]
    fn a_view_stays_in_its_project() {
        let ids = [1, 2];
        assert_eq!(valid_view(Some(Scope::Inbox), Some(2), &ids, 0), (Some(Scope::Inbox), Some(2)));
        assert_eq!(valid_view(Some(Scope::Inbox), None, &ids, 0), (Some(Scope::Inbox), None));
        assert_eq!(valid_view(Some(Scope::Project(2)), Some(1), &ids, 0), (Some(Scope::Project(2)), Some(2)));
    }

    #[test]
    fn a_missing_view_or_project_gives_a_board() {
        let ids = [1, 2];
        let first = (Some(Scope::Project(1)), Some(1));
        assert_eq!(valid_view(None, None, &ids, 0), first);
        assert_eq!(valid_view(Some(Scope::Project(9)), Some(9), &ids, 0), first);
        assert_eq!(valid_view(Some(Scope::Review), Some(9), &ids, 0), first);
        assert_eq!(valid_view(Some(Scope::View(1)), Some(2), &ids, 1), (Some(Scope::Project(2)), Some(2)));
        assert_eq!(valid_view(Some(Scope::View(1)), None, &ids, 1), (Some(Scope::Inbox), None));
        assert_eq!(valid_view(Some(Scope::Project(9)), Some(9), &[], 0), (None, None));
        assert_eq!(valid_view(Some(Scope::Guide), None, &[], 0), (Some(Scope::Guide), None));
    }

    #[test]
    fn the_start_opens_the_last_project() {
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let web = svc.create_project("web", "Web").unwrap().id;
        let projects = svc.list_projects().unwrap();
        assert_eq!(last_project(Some("project:web"), &projects), Some(web));
        assert_eq!(last_project(Some("project:gone"), &projects), None);
        // An old version saved the views of all projects too.
        assert_eq!(last_project(Some("waiting"), &projects), None);
        assert_eq!(last_project(None, &projects), None);
    }

    #[test]
    fn drop_anchor_in_same_column_keeps_the_target_before() {
        let column: Vec<Task> = (1..=3).map(|id| task(id, None, None, &[])).collect();
        assert_eq!(anchor_before(&column, "api#1", 1, 2), Ok(Some("api#3".into())));
        assert_eq!(anchor_before(&column, "api#1", 1, 1), Ok(Some("api#2".into())));
        assert_eq!(anchor_before(&column, "api#3", 1, 0), Ok(Some("api#1".into())));
        assert_eq!(anchor_before(&column, "api#1", 1, 0), Err(SameCard));
    }

    fn add(svc: &mut Service, project: &str, title: &str, status: Status) -> Task {
        let new = NewTask { title: title.into(), status: Some(status), ..Default::default() };
        svc.create_task(&Actor::Human, project, new).unwrap()
    }

    fn change(svc: &mut Service, reference: &str, up: TaskUpdate) {
        svc.update_task(&Actor::Human, reference, up).unwrap();
    }

    fn view<'a>(scope: Scope, project: Option<i64>, search: &'a str, gui: &'a GuiConfig) -> View<'a> {
        View { scope: Some(scope), project, search, archive_search: "", gui }
    }

    /// A board with the projects `api` and `web`. The ID of `api`.
    fn two_projects() -> (Service, i64) {
        let mut svc = Service::open_in_memory().unwrap();
        let api = svc.create_project("api", "API").unwrap().id;
        svc.create_project("web", "Web").unwrap();
        (svc, api)
    }

    fn titles(board: &Board, status: Status) -> Vec<&str> {
        board.columns[status.index()].iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn a_sync_gives_the_same_board_as_a_full_read() {
        let (mut svc, api) = two_projects();
        let gui = GuiConfig::default();
        for title in ["One", "Two", "Three", "Four"] {
            add(&mut svc, "api", title, Status::Todo);
        }
        let mut board = Board::default();
        let view = view(Scope::Project(api), Some(api), "", &gui);
        // The first sync has no cards yet.
        assert_eq!(board.sync(&svc, &view).unwrap(), Synced::Full);

        type Step = (&'static str, Synced, fn(&mut Service));
        let steps: [Step; 9] = [
            ("nothing", Synced::Cards, |_| {}),
            ("add", Synced::Cards, |s| drop(add(s, "api", "Five", Status::Doing))),
            ("move", Synced::Cards, |s| {
                change(s, "api#1", TaskUpdate { status: Some(Status::Review), ..Default::default() })
            }),
            ("link", Synced::Cards, |s| {
                change(s, "api#3", TaskUpdate { waits_on: Some(vec!["api#2".into()]), ..Default::default() })
            }),
            // api#3 waits on api#2 and has no event of its own (G-142).
            ("free", Synced::Cards, |s| {
                change(s, "api#2", TaskUpdate { status: Some(Status::Done), ..Default::default() })
            }),
            ("other project", Synced::Cards, |s| drop(add(s, "web", "Web", Status::Todo))),
            ("archive", Synced::Full, |s| {
                change(s, "api#2", TaskUpdate { status: Some(Status::Archived), ..Default::default() })
            }),
            ("parent", Synced::Full, |s| {
                change(s, "api#4", TaskUpdate { parent: Some(Some("api#3".into())), ..Default::default() })
            }),
            ("delete", Synced::Full, |s| s.delete_task(&Actor::Human, "api#5").unwrap()),
        ];
        for (name, how, step) in steps {
            step(&mut svc);
            assert_eq!(board.sync(&svc, &view).unwrap(), how, "{name}");
            let mut full = Board::default();
            full.read(&svc, &view).unwrap();
            assert_eq!(format!("{:?}", board.columns), format!("{:?}", full.columns), "{name}");
            assert_eq!(board.archived_total, full.archived_total, "{name}");
            let waits = board.cards().find(|t| t.reference == "api#3").unwrap().waiting;
            // At the end it waits for its subtask.
            assert_eq!(waits, matches!(name, "link" | "parent" | "delete"), "{name}");
        }
        assert_eq!(titles(&board, Status::Todo), ["Three", "Four"]);
        assert_eq!(board.cards().count(), 4);
    }

    #[test]
    fn a_filter_or_a_new_project_needs_a_full_read() {
        let (mut svc, api) = two_projects();
        let gui = GuiConfig::default();
        add(&mut svc, "api", "Login", Status::Todo);
        let web = add(&mut svc, "web", "Page", Status::Todo).project_id;
        let mut board = Board::default();
        board.read(&svc, &view(Scope::Project(api), Some(api), "", &gui)).unwrap();
        assert_eq!(board.sync(&svc, &view(Scope::Project(web), Some(web), "", &gui)).unwrap(), Synced::Full);
        assert_eq!(titles(&board, Status::Todo), ["Page"]);
        for _ in 0..2 {
            let view = view(Scope::Project(web), Some(web), "status:doing", &gui);
            assert_eq!(board.sync(&svc, &view).unwrap(), Synced::Full);
            assert_eq!(board.cards().count(), 0);
        }
        // The change of a project is an event with no task.
        let all = view(Scope::Project(web), Some(web), "", &gui);
        assert_eq!(board.sync(&svc, &all).unwrap(), Synced::Full);
        svc.rename_project("web", "Site").unwrap();
        assert_eq!(board.sync(&svc, &all).unwrap(), Synced::Full);
        // A bad filter gives an error and an empty board, and the next read is a full one.
        assert!(board.sync(&svc, &view(Scope::Project(web), Some(web), "status:none", &gui)).is_err());
        assert_eq!(board.cards().count(), 0);
        assert_eq!(board.sync(&svc, &all).unwrap(), Synced::Full);
        assert_eq!(board.cards().count(), 1);
    }

    #[test]
    fn the_views_of_many_projects_have_their_own_cards() {
        let (mut svc, _) = two_projects();
        let mut gui = GuiConfig { my_tasks_query: "is:human".into(), ..Default::default() };
        gui.views.push(SavedView { name: "Pages".into(), query: "page".into() });
        add(&mut svc, "api", "Login", Status::Review);
        add(&mut svc, "web", "Page", Status::Review);
        let new = NewTask { title: "Mine".into(), human: true, ..Default::default() };
        let api = svc.create_task(&Actor::Human, "api", new).unwrap().project_id;
        let mut board = Board::default();
        let mut found = |scope, project| {
            board.read(&svc, &view(scope, project, "", &gui)).unwrap();
            board.cards().map(|t| t.title.clone()).collect::<Vec<_>>()
        };
        assert_eq!(found(Scope::Review, None), ["Login", "Page"]);
        assert_eq!(found(Scope::Review, Some(api)), ["Login"]);
        assert_eq!(found(Scope::MyTasks, None), ["Mine"]);
        assert_eq!(found(Scope::View(0), None), ["Page"]);
        assert!(found(Scope::View(1), None).is_empty());
        assert!(found(Scope::Inbox, None).is_empty());

        let count = |scope, project| review_count(&svc, Some(scope), project, &gui);
        assert_eq!(count(Scope::Review, None), Some(2));
        assert_eq!(count(Scope::Project(api), Some(api)), Some(1));
        assert_eq!(count(Scope::View(0), None), Some(1));
        assert_eq!(count(Scope::MyTasks, None), Some(0));
        assert_eq!(count(Scope::Agents, None), None);
        assert_eq!(review_count(&svc, None, None, &gui), None);
    }

    #[test]
    fn the_archive_shows_the_last_cards_or_the_result_of_its_search() {
        let (mut svc, api) = two_projects();
        let gui = GuiConfig::default();
        for n in 1..=ARCHIVED_SHOWN + 2 {
            add(&mut svc, "api", &format!("Old {n}"), Status::Archived);
        }
        let mut board = Board::default();
        let mut view = view(Scope::Project(api), Some(api), "", &gui);
        board.read(&svc, &view).unwrap();
        let archived = titles(&board, Status::Archived);
        assert_eq!((archived.len(), archived[0]), (ARCHIVED_SHOWN, "Old 12"));
        assert_eq!(board.archived_total, 12);
        view.archive_search = "none";
        board.read(&svc, &view).unwrap();
        assert!(titles(&board, Status::Archived).is_empty());
        view.archive_search = " OLD 1 ";
        board.read(&svc, &view).unwrap();
        assert_eq!(titles(&board, Status::Archived), ["Old 12", "Old 11", "Old 10", "Old 1"]);
    }
}
