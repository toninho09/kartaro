//! Navigation: the open project, the selected card, the last view and the keys that move.
//! Doc: docs/gui/input.md

use gpui::Focusable;

use super::*;

impl KartaroApp {
    /// Opens the task dialog of `reference`. `Err` gives the text for the error toast.
    pub(crate) fn open_reference(
        &mut self,
        reference: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // A dialog with unsaved changes asks first. The new dialog opens after the user discards.
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            self.open_discard(dialogs::PendingDiscard::OpenTask(reference.to_string()), window, cx);
            return Ok(());
        }
        let found = self
            .columns
            .iter()
            .enumerate()
            .find_map(|(c, col)| col.iter().position(|t| t.reference == reference).map(|r| (c, r)));
        match found {
            // The task dialog replaces the open dialog. A merge in the background must not find its old form:
            // at its end it closes the dialog.
            Some((c, r)) => {
                self.clear_dialog_state();
                self.select(c, r, window, cx);
                self.open_task(window, cx);
                Ok(())
            }
            None => match self.svc.task_detail(reference) {
                Ok(d) => {
                    self.clear_dialog_state();
                    self.fill_detail(d, window, cx);
                    self.open_detail_dialog(window, cx);
                    Ok(())
                }
                Err(e) => {
                    let text = e.to_string();
                    self.error(text.clone(), cx);
                    Err(text)
                }
            },
        }
    }

    /// The project that the window shows. `None` = "All projects", or no project exists.
    pub(super) fn project(&self) -> Option<&Project> {
        self.current.and_then(|id| self.projects.iter().find(|p| p.id == id))
    }

    /// The project whose board shows. A view with a filter does not use its columns and its WIP limit.
    pub(super) fn board_project(&self) -> Option<&Project> {
        self.project().filter(|p| self.scope == Some(Scope::Project(p.id)))
    }

    /// The project that the open dialog changes: the project of the menu, else the current project.
    pub(super) fn edited_project(&self) -> Option<&Project> {
        match &self.project_edit_key {
            Some(key) => self.projects.iter().find(|p| p.key == *key),
            None => self.project(),
        }
    }

    pub(super) fn selected(&self) -> Option<&Task> {
        self.columns[self.cursor.0].get(self.cursor.1)
    }

    /// The view and its project, to show them again: in a new window, or after a change of the saved filters.
    pub(super) fn place(&self) -> Place {
        let view = match self.scope {
            Some(Scope::Project(_)) => "board",
            Some(Scope::Overview) => "overview",
            Some(Scope::Inbox) => "waiting",
            Some(Scope::Review) => "review",
            Some(Scope::MyTasks) => "my-tasks",
            Some(Scope::Agents) => "agents",
            Some(Scope::Guide) => "guide",
            Some(Scope::View(i)) => {
                let name = self.config.gui.views.get(i).map(|v| format!("view:{}", v.name));
                return Place { project: self.current, view: name.unwrap_or_default() };
            }
            None => "",
        };
        Place { project: self.current, view: view.to_string() }
    }

    /// Shows a saved place. A view that does not exist gives the board, or "Overview" with no project.
    pub(super) fn restore_place(&mut self, place: &Place, cx: &mut Context<Self>) {
        let scope = match place.view.as_str() {
            "overview" => Some(Scope::Overview),
            "waiting" => Some(Scope::Inbox),
            "review" => Some(Scope::Review),
            "my-tasks" => Some(Scope::MyTasks),
            "agents" => Some(Scope::Agents),
            "guide" if self.guide_active() => Some(Scope::Guide),
            other => other
                .strip_prefix("view:")
                .and_then(|name| self.config.gui.views.iter().position(|v| v.name == name))
                .map(Scope::View),
        };
        self.current = place.project;
        self.set_scope(scope.unwrap_or(place.project.map_or(Scope::Overview, Scope::Project)));
        self.reload(cx);
        cx.notify();
    }

    /// Shows the view `scope` in the main area. The project stays the same, but a board opens its project.
    pub(super) fn open_view(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if matches!(scope, Scope::Project(id) if self.current != Some(id)) {
            self.remember_page(cx);
        }
        self.hide_terminal(cx);
        // "Board" of the open project must close the Team page too.
        self.leave_team();
        self.set_scope(scope);
        self.reload(cx);
        cx.notify();
    }

    /// "All projects": the views of all the projects together. The first one is "Overview".
    pub(super) fn open_all_projects(&mut self, cx: &mut Context<Self>) {
        self.remember_page(cx);
        self.open_view(Scope::Overview, cx);
    }

    /// Opens the view `scope` of the project `id`.
    pub(super) fn open_project_view(&mut self, id: i64, scope: Scope, cx: &mut Context<Self>) {
        self.remember_page(cx);
        self.current = Some(id);
        self.open_view(scope, cx);
    }

    /// Opens the project `id` with the page that it had when the human left it (G-195). For the open project,
    /// this is the item "Board" and shows the board.
    pub(super) fn open_project(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.last_pages.get(&id).cloned().filter(|_| self.current != Some(id));
        self.open_view(Scope::Project(id), cx);
        // The page of a plan of the other project had the focus.
        self.focus_main(window, cx);
        // The content of a page can go away at any time. Then the board or the list stays.
        match page {
            None => {}
            Some(ProjectPage::View(place)) => self.restore_place(&place, cx),
            Some(ProjectPage::Terminal(terminal)) => self.show_terminal(terminal, window, cx),
            Some(ProjectPage::Talk(session)) => {
                if let Some(talk) = self.talk_of_session(session, cx) {
                    self.show_terminal(talk, window, cx);
                    self.reload_talks(cx);
                }
            }
            Some(ProjectPage::Plan(plan, tab)) => {
                if self.plans.iter().any(|p| p.id == plan) {
                    self.open_plan(plan, tab, window, cx);
                }
            }
            Some(ProjectPage::Plans(view)) => {
                let open = view.open.filter(|id| self.project_plans.iter().any(|p| p.plan.id == *id));
                self.show_plans(open, cx);
                self.show_plan_mode(view.mode, cx);
            }
            Some(ProjectPage::Chats(shown)) => self.show_chats(shown, window, cx),
            Some(ProjectPage::Schedules) => self.show_schedules(cx),
            Some(ProjectPage::Costs) => self.show_costs(cx),
            Some(ProjectPage::Team(member)) => self.show_team(member, window, cx),
        }
    }

    /// Keeps the page of the current project. Call it before the window shows a different project.
    pub(super) fn remember_page(&mut self, cx: &gpui::App) {
        let Some(project) = self.current else { return };
        let page = if let Some(id) = self.terminal_open {
            match self.talk(id, cx) {
                Some(talk) => ProjectPage::Talk(talk.read(cx).session.id),
                None => ProjectPage::Terminal(id),
            }
        } else if let Some(page) = &self.plan_page {
            ProjectPage::Plan(page.id, page.tab)
        } else if let Some(view) = self.plans_view.filter(|_| self.plans_open()) {
            ProjectPage::Plans(view)
        } else if self.chats_open() {
            ProjectPage::Chats(self.chats.shown)
        } else if self.schedules_open() {
            ProjectPage::Schedules
        } else if self.costs_open() {
            ProjectPage::Costs
        } else if self.team_open() {
            ProjectPage::Team(self.team_member())
        } else if self.board_project().is_some() {
            self.last_pages.remove(&project);
            return;
        } else {
            ProjectPage::View(self.place())
        };
        self.last_pages.insert(project, page);
    }

    /// Changes the view. The board of a project makes that project the current one. "Overview" has no project.
    pub(super) fn set_scope(&mut self, scope: Scope) {
        self.scope = Some(scope);
        match scope {
            Scope::Project(id) => self.current = Some(id),
            Scope::Overview => self.current = None,
            _ => {}
        }
    }

    /// Shows the board of the current project under its pages Plans, Conversations, Team, Schedules and Costs.
    pub(super) fn show_own_board(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.current
            && self.scope != Some(Scope::Project(id))
        {
            self.set_scope(Scope::Project(id));
            self.reload(cx);
        }
    }

    /// `true` when the views show the things of the project `key`.
    pub(super) fn in_view(&self, key: &str) -> bool {
        self.project().is_none_or(|p| p.key == key)
    }

    /// Saves the window bounds and the last project in `config.toml` (G-39, G-159).
    pub(crate) fn save_window_state(&mut self, bounds: Option<Bounds<Pixels>>) {
        if let Some(b) = bounds {
            self.config.gui.window_x = Some(f32::from(b.origin.x));
            self.config.gui.window_y = Some(f32::from(b.origin.y));
            self.config.gui.window_width = Some(f32::from(b.size.width));
            self.config.gui.window_height = Some(f32::from(b.size.height));
        }
        if let Some(p) = self.projects.iter().find(|p| Some(p.id) == self.last_project) {
            self.config.gui.last_view = Some(format!("project:{}", p.key));
        }
        // Read the file again: a change of the user in the file while the board was open stays.
        let dir = db::home_dir();
        let mut config = match config::read(&dir) {
            Ok(config) => config,
            Err(e) => return journal::warn("window.save", "", e),
        };
        let gui = &self.config.gui;
        config.gui.window_x = gui.window_x;
        config.gui.window_y = gui.window_y;
        config.gui.window_width = gui.window_width;
        config.gui.window_height = gui.window_height;
        config.gui.floating_x = gui.floating_x;
        config.gui.floating_y = gui.floating_y;
        config.gui.last_view = gui.last_view.clone();
        if let Err(e) = config::save(&dir, &config) {
            journal::warn("window.save", "", e);
        }
    }

    /// Moves the cursor out of a hidden or a collapsed column. Else a key changes a card that does not show.
    pub(super) fn show_cursor(&mut self) {
        let (visible, _) = self.board_columns();
        let open = |s: &Status| !self.is_collapsed(*s);
        if visible.iter().any(|s| s.index() == self.cursor.0 && open(s)) {
            return;
        }
        if let Some(col) = visible.iter().find(|s| open(s)).map(|s| s.index()) {
            self.cursor = (col, self.cursor.1.min(self.columns[col].len().saturating_sub(1)));
        }
    }

    pub(super) fn select(&mut self, col: usize, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // A collapsed column opens when the cursor goes into it (G-50). This does not change the saved choice.
        let status = Status::ALL[col];
        if self.is_collapsed(status) {
            self.open_collapsed.insert(status);
        }
        if self.scope == Some(Scope::Review) {
            self.review_scroll.scroll_to_item(row);
        }
        self.cursor = (col, row);
        // In a small window, the board scrolls to the column of the card (G-122).
        if let Some(ix) = self.board_columns().0.iter().position(|s| *s == status) {
            self.board_scroll.scroll_to_item(ix);
        }
        if let Some(ix) = self.grouped_row(col, row) {
            self.lane_scrolls[col].scroll_to_reveal_item(ix);
        } else {
            self.scrolls[col].scroll_to_item(row, ScrollStrategy::Nearest);
        }
        // In the task dialog, the arrow keys show the newly selected task.
        if self.detail.is_some() && window.has_active_dialog(cx) {
            self.load_detail(window, cx);
        }
        cx.notify();
    }

    pub(super) fn on_up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &self.palette {
            return self.select_palette_row(p.selected.saturating_sub(1), cx);
        }
        let (c, r) = self.cursor;
        self.select(c, r.saturating_sub(1), window, cx);
    }

    pub(super) fn on_down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &self.palette {
            return self.select_palette_row(p.selected + 1, cx);
        }
        let (c, r) = self.cursor;
        let last = self.columns[c].len().saturating_sub(1);
        self.select(c, (r + 1).min(last), window, cx);
    }

    pub(super) fn on_side(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        // "To review" has only one column.
        if self.scope == Some(Scope::Review) {
            return;
        }
        let (visible, _) = self.board_columns();
        if visible.is_empty() {
            return;
        }
        let current = visible.iter().position(|s| s.index() == self.cursor.0).unwrap_or(0) as isize;
        let next = (current + step).clamp(0, visible.len() as isize - 1) as usize;
        let c = visible[next].index();
        let r = self.cursor.1.min(self.columns[c].len().saturating_sub(1));
        self.select(c, r, window, cx);
    }

    /// Esc closes the palette or clears the batch selection. The dialogs close themselves on Esc.
    pub(super) fn on_close(&mut self, _: &Close, window: &mut Window, cx: &mut Context<Self>) {
        // `Close` comes before the Esc of an open menu. The propagation gives the key to the menu.
        if window.context_stack().iter().any(|c| c.contains("PopupMenu")) {
            return cx.propagate();
        }
        // The first Esc in the search of the plans clears its text (G-151).
        let list = self.plans_open() && self.plans_view.is_some_and(|v| v.open.is_none());
        let search = self.plan_search.read(cx);
        if list && search.focus_handle(cx).is_focused(window) && !search.value().is_empty() {
            return cx.propagate();
        }
        if self.palette.is_some() {
            self.palette = None;
        } else if self.switcher_open {
            self.switcher_open = false;
        } else if !self.selection.is_empty() {
            self.selection.clear();
        } else if self.plan_page.is_some() && self.terminal_open.is_none() {
            return self.leave_plan_page(window, cx);
        } else if self.terminal_open.is_none() && self.leave_plans(cx) {
            // `leave_plans` closed one level.
        } else if self.terminal_open.is_none() && self.team_open() {
            return self.team_back(window, cx);
        } else if self.terminal_open.is_none() {
            self.leave_schedules();
            self.leave_costs();
            self.leave_chats();
            self.sync_terminal_visible(cx);
        }
        self.focus_main(window, cx);
        cx.notify();
    }
}

/// The view and the project that a window shows (G-158, G-159).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Place {
    /// `None` = "All projects".
    pub(super) project: Option<i64>,
    /// `board`, `waiting`, `review`, `my-tasks`, `agents`, `guide` or `view:<name>`.
    pub(super) view: String,
}

/// The page of a project that is not its board (G-195).
#[derive(Clone)]
pub(super) enum ProjectPage {
    /// "Waiting for me", "To review", "My tasks", "Agents", the guide or a saved filter.
    View(Place),
    Terminal(u64),
    /// A conversation in the main area, by its session. Its view can go away when the agent ends.
    Talk(i64),
    Plan(i64, plan::PlanTab),
    Plans(plan::PlansView),
    Chats(Option<i64>),
    Schedules,
    Costs,
    /// The page "Team", with the open member.
    Team(Option<i64>),
}

/// The view and the project after a reload. A project or a saved filter can go away at any time.
/// No view (the start) and a deleted project give the board of the first project.
pub(super) fn valid_view(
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
            None => (Some(Scope::Overview), None),
        },
        _ => (scope, current),
    }
}

/// The project of `[gui] last_view`. An old value can be a view of all projects: it gives `None`.
pub(super) fn last_project(saved: Option<&str>, projects: &[Project]) -> Option<i64> {
    let key = saved?.strip_prefix("project:")?;
    projects.iter().find(|p| p.key == key).map(|p| p.id)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(valid_view(Some(Scope::View(1)), None, &ids, 1), (Some(Scope::Overview), None));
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
}
