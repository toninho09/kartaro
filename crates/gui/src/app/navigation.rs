//! Navigation: the open project, the selected card, the last view and the keys that move.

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
            Some((c, r)) => {
                self.select(c, r, window, cx);
                self.open_task(window, cx);
                Ok(())
            }
            None => match self.svc.task_detail(reference) {
                Ok(d) => {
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

    pub(super) fn project(&self) -> Option<&Project> {
        match self.scope {
            Some(Scope::Project(id)) => self.projects.iter().find(|p| p.id == id),
            _ => None,
        }
    }

    /// The project that the open dialog changes: the project of the menu, else the project of the board.
    pub(super) fn edited_project(&self) -> Option<&Project> {
        match &self.project_edit_key {
            Some(key) => self.projects.iter().find(|p| p.key == *key),
            None => self.project(),
        }
    }

    pub(super) fn selected(&self) -> Option<&Task> {
        self.columns[self.cursor.0].get(self.cursor.1)
    }

    /// The view for `[gui] last_view`: `project:<key>`, `waiting`, `review`, `my-tasks`, `agents`, `guide` or `view:<name>` (G-39, G-85).
    pub(super) fn last_view(&self) -> String {
        match self.scope {
            Some(Scope::Project(id)) => match self.projects.iter().find(|p| p.id == id) {
                Some(p) => format!("project:{}", p.key),
                None => String::new(),
            },
            Some(Scope::Inbox) => "waiting".to_string(),
            Some(Scope::Review) => "review".to_string(),
            Some(Scope::MyTasks) => "my-tasks".to_string(),
            Some(Scope::Agents) => "agents".to_string(),
            Some(Scope::Guide) => "guide".to_string(),
            Some(Scope::View(i)) => {
                self.config.gui.views.get(i).map(|v| format!("view:{}", v.name)).unwrap_or_default()
            }
            None => String::new(),
        }
    }

    /// Restores the view of the last run after the first frame (G-39).
    pub(super) fn restore_view(&mut self, view: &str, cx: &mut Context<Self>) {
        match view {
            "waiting" => self.scope = Some(Scope::Inbox),
            "review" => self.scope = Some(Scope::Review),
            "my-tasks" => self.scope = Some(Scope::MyTasks),
            "agents" => self.scope = Some(Scope::Agents),
            "guide" if self.guide_active() => self.scope = Some(Scope::Guide),
            other => {
                if let Some(key) = other.strip_prefix("project:")
                    && let Some(id) = self.projects.iter().find(|p| p.key == key).map(|p| p.id)
                {
                    self.scope = Some(Scope::Project(id));
                }
                if let Some(name) = other.strip_prefix("view:")
                    && let Some(i) = self.config.gui.views.iter().position(|v| v.name == name)
                {
                    self.scope = Some(Scope::View(i));
                }
            }
        }
        self.reload(cx);
        cx.notify();
    }

    /// Saves the window bounds and the last view in `config.toml` (G-39).
    pub(crate) fn save_window_state(&mut self, bounds: Option<Bounds<Pixels>>) {
        if let Some(b) = bounds {
            self.config.gui.window_x = Some(f32::from(b.origin.x));
            self.config.gui.window_y = Some(f32::from(b.origin.y));
            self.config.gui.window_width = Some(f32::from(b.size.width));
            self.config.gui.window_height = Some(f32::from(b.size.height));
        }
        let view = self.last_view();
        if !view.is_empty() {
            self.config.gui.last_view = Some(view);
        }
        if let Err(e) = config::save(&db::home_dir(), &self.config) {
            journal::warn("window.save", "", e);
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
        } else if !self.selection.is_empty() {
            self.selection.clear();
            self.confirm_delete_selection = false;
        } else if self.plan_page.is_some() && self.terminal_open.is_none() {
            return self.leave_plan_page(window, cx);
        } else if self.terminal_open.is_none() && self.leave_plans(cx) {
            // `leave_plans` closed one level.
        } else if self.terminal_open.is_none() {
            self.leave_schedules();
            self.leave_costs();
        }
        self.focus_main(window, cx);
        cx.notify();
    }
}
