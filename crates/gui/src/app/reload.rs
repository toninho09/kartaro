//! The reads of the board: the watcher, the sounds and the reload of the cards.
//! Doc: docs/architecture/runtime.md

use kartaro_core::alert::notice;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Instant;

use gpui::{Context, Window};
use kartaro_core::config::NotificationKind;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{RoundCheck, Status, Task, TaskDetail, TaskState, now};

use crate::{notify, sound};

use super::bench::{lap, ms, unix_us};
use super::{ARCHIVED_SHOWN, KartaroApp, Scope, navigation};

impl KartaroApp {
    pub(super) fn poll(&mut self, cx: &mut Context<Self>) {
        let Some(dv) = self.svc.data_version().or_log("read.data_version") else { return };
        if dv == self.data_version {
            self.poll_lease_sound();
            self.poll_idle();
            return;
        }
        self.data_version = dv;
        self.reload_held();
        if self.bench_poll {
            eprintln!("kartaro: change seen at {} us", unix_us());
        }
        // The tasks that a human moved in another process (the CLI), and the ones that need no human. Their
        // moves do not sound.
        let mut human_moved = Vec::new();
        let mut told = HashSet::new();
        match self.svc.events_since(self.cursor_seq) {
            Ok(Some(events)) => {
                for ev in &events {
                    self.cursor_seq = self.cursor_seq.max(ev.seq);
                    if ev.kind == "merge.failed" {
                        if let Some(Ok(Some(t))) = ev.task_id.map(|id| self.svc.task_by_id(id))
                            && !self.held.cards.contains(&t.id)
                        {
                            let title = notice::not_merged_title(&t.reference);
                            self.notify_if(NotificationKind::MergeFailed, title, t.title);
                        }
                        continue;
                    }
                    if ev.kind == "plan.merge_failed" {
                        let (title, body) = notice::PLAN_NOT_MERGED;
                        self.notify_if(NotificationKind::MergeFailed, title.into(), body.into());
                        continue;
                    }
                    // The end of the check makes the card ready for the review.
                    let checked = ev.kind == "check.passed";
                    if ev.kind != "task.moved" && !checked {
                        continue;
                    }
                    let Some(Ok(Some(t))) = ev.task_id.map(|id| self.svc.task_by_id(id)) else { continue };
                    // The coordinator works on it. `reload_held` tells when it needs the human.
                    if ev.human_move || self.held.cards.contains(&t.id) {
                        human_moved.push(t.reference);
                        continue;
                    }
                    // The reviewer approves this card. `notify_stalled` tells when it needs the human.
                    let automatic = self.svc.reviews_itself(&t).or_log("read.workflow").unwrap_or_default();
                    if automatic {
                        human_moved.push(t.reference);
                        continue;
                    }
                    if checked && (t.status != Status::Review || told.contains(&t.id)) {
                        continue;
                    }
                    // `notify_stalled` tells when Kartaro cannot run the check.
                    if matches!(t.check, Some(RoundCheck::Pending | RoundCheck::Error(_))) {
                        continue;
                    }
                    if self.is_extra() || !self.config.gui.notifies_status(t.status) {
                        continue;
                    }
                    told.insert(t.id);
                    let body = if t.status == Status::AwaitingHuman {
                        self.first_question(&t.reference, t.title.clone())
                    } else {
                        t.title.clone()
                    };
                    notify::send(notice::waiting_title(&t), body);
                }
            }
            Ok(None) => self.cursor_seq = self.svc.last_seq().or_log("read.last_seq").unwrap_or(self.cursor_seq),
            Err(e) => self.error(e.to_string(), cx),
        }
        self.notify_stalled();
        let reload = Instant::now();
        self.reload_changed(cx);
        self.check_sounds(&human_moved);
        if self.bench_poll {
            eprintln!("kartaro: reload {:.2} ms", ms(reload.elapsed()));
        }
    }

    /// Reads the events that the coordinators work on. A question or a merge that a coordinator did not solve
    /// sends its notification now.
    fn reload_held(&mut self) {
        let on = self.projects.iter().any(|p| p.coordinator.on);
        let new = on.then(|| self.svc.held_events().or_log("read.held_events")).flatten().unwrap_or_default();
        let old = std::mem::replace(&mut self.held, new);
        for id in old.cards.difference(&self.held.cards.clone()) {
            let Some(Some(t)) = self.svc.task_by_id(*id).or_log("read.task") else { continue };
            if t.status == Status::AwaitingHuman {
                if !self.is_extra() && self.config.gui.notifies_status(t.status) {
                    let body = self.first_question(&t.reference, t.title.clone());
                    notify::send(notice::waiting_title(&t), body);
                }
            } else if self
                .svc
                .merge_queue()
                .or_log("read.merge_queue")
                .is_some_and(|queue| queue.iter().any(|q| q.task_id == *id && !q.reason.is_empty()))
            {
                self.notify_if(NotificationKind::MergeFailed, notice::not_merged_title(&t.reference), t.title);
            }
        }
    }

    /// Tells the human about the cards of the automatic projects that stopped.
    fn notify_stalled(&mut self) {
        if self.is_extra() {
            return;
        }
        let Some(mut cards) = self.svc.stalled_cards().or_log("read.stalled_cards") else { return };
        cards.retain(|id, _| !self.held.cards.contains(id));
        if let Some(old) = &self.stalled {
            for (id, reason) in cards.iter().filter(|(id, _)| !old.contains(*id)) {
                if let Some(Some(t)) = self.svc.task_by_id(*id).or_log("read.task") {
                    let title = notice::stopped_title(&t.reference);
                    self.notify_if(NotificationKind::CardStopped, title, notice::stopped_body(&t.title, reason));
                }
            }
        }
        self.stalled = Some(cards.into_keys().collect());
    }

    /// The open tasks as the sound comparison sees them.
    /// `None` on a read error: the callers then keep the old snapshot. An empty snapshot
    /// makes every expired lease sound again.
    pub(super) fn sound_snapshot(&self) -> Option<Vec<TaskState>> {
        self.svc.open_task_states().or_log("read.open_task_states")
    }

    /// Sets the sound snapshot without a sound. Human writes call this, so they never sound.
    pub(super) fn reset_sound_state(&mut self) {
        if let Some(snapshot) = self.sound_snapshot() {
            self.sound_state = Some((snapshot, now()));
        }
    }

    /// Plays the system sounds of the events of the last sound check.
    pub(super) fn play_sounds(&self, events: Vec<sound::SoundEvent>) {
        if self.is_extra() || !self.config.gui.sounds {
            return;
        }
        for event in events {
            sound::play(event);
        }
    }

    /// Compares the sound snapshot with the open tasks after a change of the database.
    /// The moves of the tasks in `human_moved` do not sound.
    pub(super) fn check_sounds(&mut self, human_moved: &[String]) {
        let at = now();
        let Some(new) = self.sound_snapshot() else { return };
        let events = match &self.sound_state {
            Some((old, old_at)) => sound::sound_events(old, &new, *old_at, at, human_moved),
            None => Vec::new(),
        };
        self.sound_state = Some((new, at));
        self.play_sounds(events);
    }

    /// Checks lease expiry between changes of the database.
    pub(super) fn poll_lease_sound(&mut self) {
        let at = now();
        let Some((snapshot, old_at)) = &self.sound_state else { return };
        if *old_at == at {
            return;
        }
        let events = sound::sound_events(snapshot, snapshot, *old_at, at, &[]);
        let snapshot = snapshot.clone();
        self.sound_state = Some((snapshot, at));
        self.play_sounds(events);
    }

    /// The number of cards in Review in the view. The search box does not filter the count:
    /// a card that the search box hides is still in Review.
    pub(super) fn review_count(&self) -> Option<usize> {
        match self.scope {
            Some(Scope::MyTasks | Scope::View(_)) => {
                let query = self.cross_query().map(|q| format!("{q} status:review"))?;
                self.svc.count_tasks(self.current, &query).or_log("read.count_tasks")
            }
            Some(Scope::Project(_) | Scope::Review) => {
                self.svc.count_tasks(self.current, "status:review").or_log("read.count_tasks")
            }
            None | Some(Scope::Overview | Scope::Inbox | Scope::Agents | Scope::Guide) => None,
        }
    }

    /// The header and text of the first open question of a task, or `fallback`.
    pub(super) fn first_question(&mut self, reference: &str, fallback: String) -> String {
        let Some(d) = journal::found("read.task_detail", self.svc.task_detail(reference)) else { return fallback };
        notice::question_text(&d.comment_list, &fallback)
    }

    /// Puts the database in the GUI: the counts, then the full board.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_counts(cx);
        self.reload_board(cx);
    }

    /// Puts the database in the GUI after a write. Only the cards of the new events change
    /// when the events permit it. The other reloads read the full board.
    pub(super) fn reload_changed(&mut self, cx: &mut Context<Self>) {
        let changed = self.changed_cards(cx);
        self.reload_counts(cx);
        match changed {
            Some(ids) => self.reload_cards(&ids, cx),
            None => self.reload_board(cx),
        }
    }

    /// The IDs of the tasks of the events after the last sync of the board. `None` means that
    /// the board needs a full read: the cursor is unknown or too old, the view is not one project
    /// with no filter, or an event is not of one task. The cursor goes to the last event.
    pub(super) fn changed_cards(&mut self, cx: &mut Context<Self>) -> Option<Vec<i64>> {
        let seq = self.board_seq?;
        if !matches!(self.scope, Some(Scope::Project(_))) || !self.search.read(cx).value().is_empty() {
            return None;
        }
        let events = self.svc.events_since(seq).or_log("read.events_since")??;
        let mut ids = Vec::with_capacity(events.len());
        for ev in &events {
            ids.push(ev.task_id?);
        }
        // The cursor moves to the last event. A full read sets it again.
        if let Some(last) = events.last() {
            self.board_seq = Some(last.seq);
        }
        ids.sort_unstable();
        ids.dedup();
        Some(ids)
    }

    /// The sidebar, the counts, the menu bar and the activity. A reload always runs it.
    pub(super) fn reload_counts(&mut self, cx: &mut Context<Self>) {
        let on = self.bench_poll;
        let mut t = Instant::now();
        match self.svc.list_projects() {
            Ok(p) => self.projects = p,
            Err(e) => self.error(e.to_string(), cx),
        }
        self.agent_names = self.svc.agents().or_log("read.agents").unwrap_or_default();
        self.reload_members();
        self.reload_runs();
        self.reload_merge(cx);
        // The Settings dialog reads no SQL at each render: a reload reads its lists while it is open.
        if self.settings_open {
            self.reload_settings_lists();
        }
        lap("projects", &mut t, on);
        let ids: Vec<i64> = self.projects.iter().map(|p| p.id).collect();
        let (scope, current) = navigation::valid_view(self.scope, self.current, &ids, self.config.gui.views.len());
        (self.scope, self.current) = (scope, current);
        self.last_project = current.or(self.last_project);
        self.reload_agents();
        self.reload_overview();
        self.reload_plans();
        self.reload_guide();
        self.reload_chats();
        self.reload_talks(cx);
        self.reload_schedules();
        self.check_alerts();
        self.reload_costs();
        self.reload_team();
        self.reload_away();
        self.reload_pending_notes();
        // The menu needs only the first cards. A counter needs no row.
        let waiting_query = self.config.gui.waiting_query();
        let waiting = waiting_query
            .as_deref()
            .and_then(|q| self.svc.list_tasks(None, q, Some(crate::menubar::MAX_CARDS)).or_log("read.list_tasks"))
            .unwrap_or_default();
        self.waiting_counts = Status::ALL
            .into_iter()
            .filter(|s| self.config.gui.waiting_statuses.contains(s))
            .map(|s| {
                (
                    s,
                    self.svc
                        .count_tasks(None, &format!("status:{}", s.as_str()))
                        .or_log("read.count_tasks")
                        .unwrap_or_default(),
                )
            })
            .collect();
        let my_query = self.config.gui.my_tasks_query();
        self.my_tasks_count = my_query
            .as_deref()
            .and_then(|q| self.svc.count_tasks(current, q).or_log("read.count_tasks"))
            .unwrap_or_default();
        self.view_counts = self
            .config
            .gui
            .views
            .iter()
            .map(|v| self.svc.count_tasks(current, &v.query).or_log("read.count_tasks").unwrap_or_default())
            .collect();
        self.inbox = Vec::new();
        // The search box filters the feed too.
        let query = self.search.read(cx).value().to_string();
        if matches!(scope, Some(Scope::Inbox | Scope::Overview)) {
            // "Overview" has no search box.
            let query = if scope == Some(Scope::Overview) { "" } else { query.as_str() };
            match self.svc.inbox(current, query) {
                Ok(items) => self.inbox = items,
                Err(e) => self.error(e.to_string(), cx),
            }
        }
        // The sidebar counts are the numbers with no filter.
        self.attention = self.svc.attention().or_log("read.attention").unwrap_or_default();
        let shown = self.attention.iter().filter(|(id, _)| current.is_none_or(|c| c == **id));
        (self.inbox_count, self.review_total) = shown.fold((0, 0), |(q, r), (_, a)| (q + a.questions, r + a.reviews));
        self.filter_total = match scope {
            None | Some(Scope::Overview | Scope::Agents | Scope::Guide) => 0,
            Some(Scope::Project(id)) => self.svc.count_tasks(Some(id), "").or_log("read.count_tasks").unwrap_or(0),
            Some(Scope::Inbox) => self.inbox_count,
            Some(Scope::Review) => self.review_total,
            Some(Scope::MyTasks) => self.my_tasks_count,
            Some(Scope::View(i)) => self.view_counts.get(i).copied().unwrap_or(0),
        };
        self.doing_count = match current {
            Some(id) => self.svc.count_tasks(Some(id), "status:doing").or_log("read.count_tasks").unwrap_or(0),
            None => 0,
        };
        self.unread = match current {
            Some(id) => self.svc.unread(id).or_log("read.unread").unwrap_or_default(),
            None => self
                .projects
                .iter()
                .flat_map(|p| self.svc.unread(p.id).or_log("read.unread").unwrap_or_default())
                .collect(),
        };
        if let Some(seq) = self.svc.last_seq().or_log("read.last_seq")
            && self.activity_seq != Some((current, seq))
            && let Some(activity) = self.svc.activity(current, 100).or_log("read.activity")
        {
            self.activity = activity;
            self.activity_seq = Some((current, seq));
        }
        lap("waiting", &mut t, on);
        self.menu_cards = waiting
            .iter()
            .map(|t| crate::menubar::WaitingCard {
                text: format!("{} · {}", notice::waiting_title(t), t.title),
                reference: t.reference.clone(),
            })
            .collect::<Vec<_>>();
        self.reload_terminal_tasks(cx);
        self.update_menubar(cx);
        lap("menu", &mut t, on);
    }

    /// Reads the full board.
    pub(super) fn reload_board(&mut self, cx: &mut Context<Self>) {
        let on = self.bench_poll;
        let mut t = Instant::now();
        // Read the sequence before the tasks. The events after it come in the next sync.
        self.board_seq = self.svc.last_seq().or_log("read.last_seq");
        // The search box filters the board.
        let query = self.search.read(cx).value().to_string();
        let tasks = match self.scope {
            // The feed is not a board. It has no columns.
            None | Some(Scope::Overview | Scope::Inbox | Scope::Agents | Scope::Guide) => Ok(Vec::new()),
            Some(Scope::Project(id)) => self.svc.list_tasks(Some(id), &query, None),
            Some(Scope::Review) => self.svc.list_tasks(self.current, &format!("status:review {query}"), None),
            Some(Scope::MyTasks | Scope::View(_)) => match self.cross_query() {
                Some(q) => self.svc.list_tasks(self.current, &format!("{q} {query}"), None),
                None => Ok(Vec::new()),
            },
        };
        lap("tasks", &mut t, on);
        let selected = self.selected().map(|t| t.id);
        for col in &mut self.columns {
            col.clear();
        }
        match tasks {
            Ok(tasks) => {
                for t in tasks {
                    self.columns[t.status.index()].push(t);
                }
                // The board uses the position order. sort: applies to the My tasks view.
                if matches!(self.scope, Some(Scope::Project(_))) {
                    for col in &mut self.columns {
                        col.sort_by(|a, b| a.position.total_cmp(&b.position));
                    }
                }
            }
            Err(e) => self.error(e.to_string(), cx),
        }
        // "To review" has one list: the card that waits for the longest time is the first.
        if self.scope == Some(Scope::Review) {
            let review = Status::Review.index();
            self.columns[review].sort_by_key(|t| (t.status_at, t.id));
            self.cursor.0 = review;
        }
        self.trim_archived(cx);
        let present: Vec<i64> = self.columns.iter().flatten().map(|t| t.id).collect();
        self.selection.retain(|id| present.contains(id));
        self.finish_board(selected, cx);
        lap("rest", &mut t, on);
    }

    /// Keeps the last 10 archived cards, or all the cards that match the column search.
    pub(super) fn trim_archived(&mut self, cx: &mut Context<Self>) {
        let text = self.archive_search.read(cx).value().trim().to_lowercase();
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

    /// Puts the cards of the tasks `ids`, and of the tasks linked to them, in the columns. A card
    /// that is not in the project of the scope leaves the board.
    pub(super) fn reload_cards(&mut self, ids: &[i64], cx: &mut Context<Self>) {
        let on = self.bench_poll;
        let mut t = Instant::now();
        let Some(Scope::Project(project_id)) = self.scope else { return };
        // A linked card has no event, but its `waiting` and its count of subtasks can change.
        let mut ids = ids.to_vec();
        for i in 0..ids.len() {
            ids.extend(self.svc.linked_tasks(ids[i]).or_log("read.linked_tasks").unwrap_or_default());
        }
        ids.sort_unstable();
        ids.dedup();
        // A change in Archived can change the last 10. Read the full board then.
        let archived = Status::Archived.index();
        let tasks: Vec<Option<Task>> =
            ids.iter().map(|id| self.svc.task_by_id(*id).or_log("read.task_by_id").flatten()).collect();
        let in_archive = |id: &i64| self.columns[archived].iter().any(|t| t.id == *id);
        if ids.iter().any(in_archive) || tasks.iter().flatten().any(|t| t.status == Status::Archived) {
            return self.reload_board(cx);
        }
        // The database does not have the old links of a deleted task or of a task with a new parent.
        let old_link = |(id, task): (&i64, &Option<Task>)| match task {
            None => true,
            Some(new) => self.columns.iter().flatten().any(|old| old.id == *id && old.parent != new.parent),
        };
        if ids.iter().zip(&tasks).any(old_link) {
            return self.reload_board(cx);
        }
        let selected = self.selected().map(|t| t.id);
        let mut removed = Vec::new();
        let mut dirty = vec![false; self.columns.len()];
        for (id, task) in ids.iter().zip(tasks) {
            for (c, col) in self.columns.iter_mut().enumerate() {
                if let Some(i) = col.iter().position(|t| t.id == *id) {
                    col.remove(i);
                    dirty[c] = true;
                }
            }
            match task {
                Some(t) if t.project_id == project_id => {
                    let c = t.status.index();
                    self.columns[c].push(t);
                    dirty[c] = true;
                }
                _ => removed.push(*id),
            }
        }
        for (c, col) in self.columns.iter_mut().enumerate() {
            if dirty[c] {
                col.sort_by(|a, b| a.position.total_cmp(&b.position));
            }
        }
        lap("cards", &mut t, on);
        self.selection.retain(|id| !removed.contains(id));
        self.finish_board(selected, cx);
        lap("rest", &mut t, on);
    }

    /// The end of a sync of the board: the cursor, the open dialog and the floating window.
    /// The cursor stays on the card `selected` when its row changes. When the card leaves the column, the
    /// cursor stays on the row.
    fn finish_board(&mut self, selected: Option<i64>, cx: &mut Context<Self>) {
        self.card_costs = self.svc.card_costs().or_log("read.card_costs").unwrap_or_default();
        self.rebuild_lanes();
        let (c, r) = self.cursor;
        let row = selected.and_then(|id| self.columns[c].iter().position(|t| t.id == id));
        self.cursor = (c, row.unwrap_or(r.min(self.columns[c].len().saturating_sub(1))));
        self.show_cursor();
        if let Some(d) = &self.detail {
            match self.svc.task_detail(&d.task.reference) {
                Ok(d) => self.detail = Some(Rc::new(d)),
                Err(kartaro_core::Error::NotFound(_)) => self.detail = None,
                // A failed read keeps the open task.
                Err(e) => self.error(e.to_string(), cx),
            }
            self.read_revertable();
            self.read_card_line();
            self.read_card_reviewers();
            self.sync_code(cx);
        }
        self.sync_new_card();
        if let Some((_, view)) = &self.floating {
            // `sync` updates this entity, so it runs after the current update. A direct call panics.
            let view = view.clone();
            cx.defer(move |cx| view.update(cx, |f, cx| f.sync(cx)));
        }
        cx.notify();
    }

    pub(super) fn projects_by_key(&mut self, key: &str, cx: &mut Context<Self>) -> Option<Scope> {
        self.reload(cx);
        let found = self.projects.iter().find(|p| p.key == key).map(|p| Scope::Project(p.id));
        if found.is_none() {
            self.error(format!("no project with key {key}"), cx);
        }
        found.or(self.scope)
    }

    /// Loads the selected task into the task fields. Returns `false` when no task is selected or on an error.
    pub(super) fn load_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(reference) = self.selected().map(|t| t.reference.clone()) else { return false };
        let ok = match self.svc.task_detail(&reference) {
            Ok(d) => {
                self.fill_detail(d, window, cx);
                true
            }
            Err(e) => {
                self.error(e.to_string(), cx);
                false
            }
        };
        cx.notify();
        ok
    }

    /// The project of the card of the "New card" dialog. A subtask goes in the project of its parent.
    pub(super) fn new_card_project(&self) -> Option<String> {
        let parent = self.new_card.as_ref()?.parent.as_deref();
        let key = parent.and_then(|p| p.split_once('#')).map(|(key, _)| key.to_string());
        key.or_else(|| self.project().map(|p| p.key.clone()))
    }

    /// Gives the "New card" dialog its project and the workflow of that project.
    pub(super) fn sync_new_card(&mut self) {
        let Some(key) = self.new_card_project() else { return };
        let workflow = self.svc.workflow(&key).or_log("read.workflow");
        if let Some(n) = &mut self.new_card {
            n.set_project(&key);
            n.workflow = workflow;
        }
    }

    /// Reads the reviewers of the open card. The renders run no SQL.
    fn read_card_reviewers(&mut self) {
        let read = self.detail.as_ref().and_then(|d| {
            let wf = self.svc.workflow(&d.task.project).or_log("read.workflow")?;
            Some((wf, self.svc.card_reviewers(&d.task.reference).or_log("read.card_reviewers")?))
        });
        self.detail_reviewers = read;
    }

    /// Puts the task and its activity in the task dialog fields.
    pub(super) fn fill_detail(&mut self, d: TaskDetail, window: &mut Window, cx: &mut Context<Self>) {
        let tags = d.task.tags.join(", ");
        let waits = d.task.waits_on.join(", ");
        let parent = d.task.parent.clone().unwrap_or_default();
        // The agent of a card has no use without a workflow.
        self.detail_agent = d.task.agent.is_some()
            || self.svc.workflow(&d.task.project).or_log("read.workflow").is_some_and(|wf| wf.enabled());
        let baseline = super::detail::DetailBaseline {
            parent: parent.clone(),
            title: d.task.title.clone(),
            description: d.task.description.clone(),
            tags: tags.clone(),
            waits: waits.clone(),
            steps: d.task.steps.clone(),
        };
        let desc_preview = !d.task.description.trim().is_empty();
        self.title_input.update(cx, |s, cx| s.set_value(d.task.title.clone(), window, cx));
        self.tags_input.update(cx, |s, cx| s.set_value(tags, window, cx));
        self.waits_input.update(cx, |s, cx| s.set_value(waits, window, cx));
        self.parent_input.update(cx, |s, cx| s.set_value(parent, window, cx));
        self.description.update(cx, |s, cx| s.set_value(d.task.description.clone(), window, cx));
        self.reply.update(cx, |s, cx| s.set_value("", window, cx));
        self.step_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.steps = d.task.steps.clone();
        // The next render makes a new form with empty fields.
        self.answer_form = None;
        let reference = d.task.reference.clone();
        let id = d.task.id;
        self.detail = Some(Rc::new(d));
        self.detail_baseline = Some(baseline);
        self.read_revertable();
        self.read_card_line();
        self.read_card_reviewers();
        self.card_zoom.go_to_end();
        self.card_zoom.unhover();
        self.sync_code(cx);
        if let Err(e) = self.svc.mark_seen(&reference) {
            self.error(e.to_string(), cx);
        }
        self.unread.remove(&id);
        self.discard = None;
        self.new_card = None;
        self.editing_comment = None;
        self.desc_preview = desc_preview;
    }
}
