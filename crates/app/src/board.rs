//! The board: its views, the lanes and the order of its cards.

use kartaro_core::{HUMAN, Project, Task};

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

#[cfg(test)]
mod tests {
    use kartaro_core::Service;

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
}
