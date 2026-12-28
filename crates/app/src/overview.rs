//! The numbers and the lists next to the board: what waits for the human, the unread cards, the activity.

use std::collections::{HashMap, HashSet};

use kartaro_core::config::GuiConfig;
use kartaro_core::journal::OrLog;
use kartaro_core::{ActivityItem, Attention, Error, InboxItem, Project, Service, Status};

use crate::board::{Scope, View, cross_query};

/// The number of lines of the activity that a reload reads.
const ACTIVITY: usize = 100;

#[derive(Default)]
pub struct Overview {
    /// The items of the "Waiting for me" feed, newest first (G-64). Empty in the other views.
    pub inbox: Vec<InboxItem>,
    /// What waits for the human in each project (G-159).
    pub attention: HashMap<i64, Attention>,
    /// The open questions of the project of the view or of all the projects, without the filter.
    pub inbox_count: usize,
    /// The number of cards in Review of the project of the view or of all the projects (G-135).
    pub review_total: usize,
    pub my_tasks_count: usize,
    /// The number of cards of each saved filter, in the order of `[[gui.views]]` (G-85).
    pub view_counts: Vec<usize>,
    /// The number of cards of the view without the filter (G-36).
    pub filter_total: usize,
    /// The number of cards in `doing` of the project, without the filter (P-17).
    pub doing_count: usize,
    /// The cards with unseen agent changes or comments (G-43).
    pub unread: HashSet<i64>,
    /// The recent activity of the agents, newest first (G-44).
    pub activity: Vec<ActivityItem>,
    /// The project and the last event of `activity`.
    activity_of: Option<(Option<i64>, i64)>,
}

/// `true` when the user did not open the activity of the project after this item (G-159).
pub fn is_new(gui: &GuiConfig, a: &ActivityItem) -> bool {
    gui.activity_seen(&a.project).is_none_or(|seen| a.created_at > seen)
}

/// `true` when the card of this item waits for the human (G-44).
pub fn needs_action(a: &ActivityItem) -> bool {
    matches!(a.status, Status::AwaitingHuman | Status::Review)
}

impl Overview {
    /// The number of items of the activity that the user did not see.
    pub fn new_activity(&self, gui: &GuiConfig) -> usize {
        self.activity.iter().filter(|a| is_new(gui, a)).count()
    }

    /// Reads all the fields. An error is the error of the filter of the feed: the other fields are correct.
    pub fn read(&mut self, svc: &Service, view: &View, projects: &[Project]) -> Result<(), Error> {
        let count = |project, query: &str| svc.count_tasks(project, query).or_log("read.count_tasks").unwrap_or(0);
        let (scope, project) = (view.scope, view.project);
        self.my_tasks_count = cross_query(Some(Scope::MyTasks), view.gui).map_or(0, |q| count(project, &q));
        self.view_counts = view.gui.views.iter().map(|v| count(project, &v.query)).collect();
        self.attention = svc.attention().or_log("read.attention").unwrap_or_default();
        let shown = self.attention.iter().filter(|(id, _)| project.is_none_or(|p| p == **id));
        (self.inbox_count, self.review_total) = shown.fold((0, 0), |(q, r), (_, a)| (q + a.questions, r + a.reviews));
        self.filter_total = match scope {
            None | Some(Scope::Agents | Scope::Guide) => 0,
            Some(Scope::Project(id)) => count(Some(id), ""),
            Some(Scope::Inbox) => self.inbox_count,
            Some(Scope::Review) => self.review_total,
            Some(Scope::MyTasks) => self.my_tasks_count,
            Some(Scope::View(i)) => self.view_counts.get(i).copied().unwrap_or(0),
        };
        self.doing_count = project.map_or(0, |id| count(Some(id), "status:doing"));
        let unread = |id| svc.unread(id).or_log("read.unread").unwrap_or_default();
        self.unread = match project {
            Some(id) => unread(id),
            None => projects.iter().flat_map(|p| unread(p.id)).collect(),
        };
        if let Some(seq) = svc.last_seq().or_log("read.last_seq")
            && self.activity_of != Some((project, seq))
            && let Some(activity) = svc.activity(project, ACTIVITY).or_log("read.activity")
        {
            self.activity = activity;
            self.activity_of = Some((project, seq));
        }
        self.inbox.clear();
        if scope == Some(Scope::Inbox) {
            self.inbox = svc.inbox(project, view.search)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::config::{GuiConfig, SavedView};
    use kartaro_core::{Actor, NewTask, Question, Status, TaskUpdate};

    use super::*;

    #[test]
    fn the_numbers_follow_the_project_and_not_the_filter() {
        let mut svc = Service::open_in_memory().unwrap();
        let api = svc.create_project("api", "API").unwrap().id;
        let web = svc.create_project("web", "Web").unwrap().id;
        let agent = Actor::Agent("claude".into());
        for (project, title, status) in [
            ("api", "Login", Status::Review),
            ("api", "Tokens", Status::Doing),
            ("web", "Page", Status::Review),
            ("web", "Menu", Status::Todo),
        ] {
            let new = NewTask { title: title.into(), status: Some(status), ..Default::default() };
            svc.create_task(&Actor::Human, project, new).unwrap();
        }
        svc.next_task("claude", web, "").unwrap();
        let question = Question { question: "Which color?".into(), ..Default::default() };
        svc.ask_human("claude", "web#2", &[question]).unwrap();
        svc.update_task(&agent, "api#2", TaskUpdate { comment: Some("Done".into()), ..Default::default() }).unwrap();
        let mut gui = GuiConfig { my_tasks_query: "status:doing".into(), ..Default::default() };
        gui.views.push(SavedView { name: "Pages".into(), query: "page".into() });
        let projects = svc.list_projects().unwrap();
        let mut o = Overview::default();
        let mut read = |scope, project, search| {
            let view = View { scope, project, search, archive_search: "", gui: &gui };
            let result = o.read(&svc, &view, &projects);
            let numbers = [o.inbox_count, o.review_total, o.my_tasks_count, o.filter_total, o.doing_count];
            (result.is_ok(), numbers, o.view_counts.clone(), o.inbox.len(), o.unread.len(), o.activity.is_empty())
        };
        assert_eq!(read(Some(Scope::Inbox), None, ""), (true, [1, 2, 1, 1, 0], vec![1], 1, 2, false));
        assert_eq!(read(Some(Scope::Inbox), None, "login"), (true, [1, 2, 1, 1, 0], vec![1], 0, 2, false));
        assert_eq!(read(Some(Scope::Inbox), None, "status:none"), (false, [1, 2, 1, 1, 0], vec![1], 0, 2, false));
        assert_eq!(read(Some(Scope::Project(api)), Some(api), "x"), (true, [0, 1, 1, 2, 1], vec![0], 0, 1, false));
        assert_eq!(read(Some(Scope::Review), Some(web), ""), (true, [1, 1, 0, 1, 0], vec![1], 0, 1, false));
        assert_eq!(read(Some(Scope::MyTasks), None, "").1[3], 1);
        assert_eq!(read(Some(Scope::View(0)), None, "").1[3], 1);
        assert_eq!(read(Some(Scope::Agents), None, "").1[3], 0);
    }
}
