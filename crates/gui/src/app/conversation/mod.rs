//! The conversations with the ACP agents. `kartaro run-exec` and `kartaro acp-exec` talk to the
//! agent. This view reads their event file and writes the messages and the answers with `Service`.
//! A conversation has an ID of the terminals, so the sidebar, the tabs and the menus show it in the same way.
//! Doc: docs/gui/agents/conversations.md

mod events;
mod mentions;
mod menu;
mod view;

use kartaro_core::alert::notice;
use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{Context, Entity, ListAlignment, ListState, Task, WeakEntity, Window};
use gpui_component::WindowExt;
use gpui_component::input::TextareaState;
use kartaro_core::acp;
use kartaro_core::config::{NotificationKind, TalkDetail};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::{AcpRequest, AcpRequestKind};
use kartaro_core::{AgentSession, SessionOwner, Status, db};

use super::KartaroApp;
use super::plan::PlanTab;
use super::question::AnswerForm;
use super::terminals::TerminalState;
use crate::theme::px;
use events::Log;
pub(super) use events::Step;

/// The time between two reads of the event file of a conversation that shows.
const READ: Duration = Duration::from_millis(150);

/// One conversation and the content that the GUI read.
pub(in crate::app) struct Conversation {
    /// The ID in the window. It comes from the same counter as the ID of a terminal.
    pub id: u64,
    pub session: AgentSession,
    pub title: String,
    pub reference: Option<String>,
    pub project: Option<String>,
    status: Option<Status>,
    /// The human answered the question of the card after the end of the turn, so the agent did not get
    /// the answer.
    late_answer: bool,
    /// The messages, the permission requests and the questions that are open.
    requests: Vec<AcpRequest>,
    /// The forms of the open questions. They stay, so the text that the human typed stays too.
    forms: Vec<Entity<AnswerForm>>,
    app: WeakEntity<KartaroApp>,
    visible: bool,
    log: Log,
    list: ListState,
    /// The tool calls and the thoughts that the user opened.
    open: std::collections::HashSet<usize>,
    /// The groups that the user opened, by the index of their first item.
    open_groups: std::collections::HashSet<usize>,
    detail: TalkDetail,
    /// The first render makes the field, because it needs the window.
    input: Option<Entity<TextareaState>>,
    focus_input: bool,
    /// The text that the field gets when the first render makes it. Only `--open talk-commands` and
    /// `talk-files` set it.
    draft: Option<&'static str>,
    menu: menu::Menu,
    mentions: mentions::Mentions,
    _read: Task<()>,
}

impl Conversation {
    fn new(id: u64, session: AgentSession, app: WeakEntity<KartaroApp>, cx: &mut Context<Self>) -> Self {
        let path = acp::events_path(&db::home_dir(), session.id);
        let list = ListState::new(0, ListAlignment::Top, px(400.));
        list.set_follow_mode(gpui::FollowMode::Tail);
        Self {
            id,
            title: session.agent.clone(),
            session,
            reference: None,
            project: None,
            status: None,
            late_answer: false,
            requests: Vec::new(),
            forms: Vec::new(),
            app,
            visible: false,
            log: Log::default(),
            list,
            open: Default::default(),
            open_groups: Default::default(),
            detail: TalkDetail::default(),
            input: None,
            focus_input: false,
            draft: None,
            menu: Default::default(),
            mentions: Default::default(),
            _read: Self::read(path, cx),
        }
    }

    /// Reads the new events while the conversation shows. One read has many chunks, so the view draws
    /// a few times each second and not one time for each chunk.
    fn read(path: PathBuf, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let mut offset = 0;
            loop {
                let Ok(visible) = this.update(cx, |this, _| this.visible) else { break };
                if visible {
                    let file = path.clone();
                    let read = cx.background_executor().spawn(async move { events::read_from(&file, offset) }).await;
                    // The file does not exist before the first event.
                    if let Ok((events, next)) = read
                        && next != offset
                    {
                        offset = next;
                        let _ = this.update(cx, |this, cx| this.add(&events, cx));
                    }
                }
                cx.background_executor().timer(READ).await;
            }
        })
    }

    fn add(&mut self, events: &[serde_json::Value], cx: &mut Context<Self>) {
        let before = self.log.items.len();
        let mut changed: Vec<usize> = events.iter().filter_map(|e| self.log.apply(e)).collect();
        changed.sort_unstable();
        changed.dedup();
        let mut end = 0;
        for at in changed {
            if at < end {
                continue;
            }
            // The line of a group changes with each of its items.
            let range = self.log.work(at).unwrap_or(at..at + 1);
            end = range.end;
            if range.start < before {
                self.list.remeasure_items(range.start..range.end.min(before));
            }
        }
        self.list.splice(before..before, self.log.items.len() - before);
        cx.notify();
    }

    fn set_detail(&mut self, detail: TalkDetail) {
        if self.detail != detail {
            self.detail = detail;
            self.open_groups.clear();
            self.list.remeasure_items(0..self.log.items.len());
        }
    }

    /// The steps of the agent after the last message to it, oldest first.
    pub(super) fn steps(&self) -> Vec<Step> {
        events::steps(&self.log.items)
    }

    pub fn running(&self) -> bool {
        self.session.running
    }

    pub fn state(&self) -> TerminalState {
        if !self.running() {
            TerminalState::Exited(0)
        } else if self.requests.iter().any(AcpRequest::waits) {
            TerminalState::Asks
        } else if self.session.turn != "idle" {
            TerminalState::Working
        } else if self.waits() {
            TerminalState::Bell
        } else {
            TerminalState::Idle
        }
    }

    /// `true` when the turn ended and the card is not finished. A question of the card and the draft of
    /// a plan have their own items in "Waiting for me".
    fn waits(&self) -> bool {
        self.status.is_some_and(notice::card_waits_for_message)
    }

    pub fn state_text(&self) -> &'static str {
        match self.state() {
            TerminalState::Exited(_) => "The conversation ended",
            TerminalState::Asks if acp::questions(&self.requests).next().is_some() => "Asks a question",
            TerminalState::Asks => notice::PERMISSION_TEXT,
            TerminalState::Bell if self.late_answer => "Your answer came late. Send a message to continue",
            TerminalState::Bell => notice::MESSAGE_TEXT,
            TerminalState::Working => "Working",
            TerminalState::Idle => "Idle",
        }
    }

    pub fn needs_human(&self) -> bool {
        matches!(self.state(), TerminalState::Asks | TerminalState::Bell)
    }

    pub fn plan(&self) -> Option<i64> {
        match self.session.owner {
            SessionOwner::Plan(id) => Some(id),
            _ => None,
        }
    }

    /// The plan whose planner or reviewer waits only for the answer to a question in this conversation.
    pub fn plan_of_question(&self) -> Option<i64> {
        let mut waiting = self.requests.iter().filter(|r| r.waits()).peekable();
        waiting.peek()?;
        match self.session.owner {
            SessionOwner::Plan(id) | SessionOwner::DraftReview(id) => {
                waiting.all(|r| r.kind == AcpRequestKind::Question).then_some(id)
            }
            _ => None,
        }
    }

    /// `true` for a conversation of a project with no card.
    pub fn chat(&self) -> bool {
        matches!(self.session.owner, SessionOwner::Chat(_))
    }

    /// The field of the next message.
    pub(super) fn message_input(&self) -> Option<&Entity<TextareaState>> {
        self.input.as_ref()
    }

    /// Types `text` in the field of a new conversation view, for a screenshot.
    pub(super) fn set_draft(&mut self, text: &'static str) {
        self.draft = Some(text);
    }

    fn focus(&mut self, cx: &mut Context<Self>) {
        self.focus_input = true;
        cx.notify();
    }

    fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }
}

impl KartaroApp {
    /// Reads the open conversations. One that ended stays only while it shows.
    pub(super) fn reload_talks(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.svc.open_talks().or_log("read.open_talks") else { return };
        for s in &open {
            if !self.talks.iter().any(|t| t.read(cx).session.id == s.id) {
                self.add_talk(s.clone(), cx);
            }
        }
        for talk in self.talks.clone() {
            let id = talk.read(cx).session.id;
            let session = match open.iter().find(|s| s.id == id) {
                Some(s) => Some(s.clone()),
                None => journal::found("read.session", self.svc.session(id)),
            };
            let Some(session) = session else { continue };
            let detail = self.config.gui.talk_detail;
            let requests = self.svc.acp_requests(id).or_log("read.acp_requests").unwrap_or_default();
            let (reference, project, status) = self.talk_owner(&session);
            let title = match (&reference, &project) {
                _ if matches!(session.owner, SessionOwner::Chat(_)) => session.title.clone(),
                (r, p) => {
                    let plan = matches!(session.owner, SessionOwner::Plan(_) | SessionOwner::DraftReview(_));
                    notice::talk_title(&session.agent, r.as_deref(), p.as_deref(), plan)
                }
            };
            let (before, new, answered, text) = talk.update(cx, |t, cx| {
                let (before, worked) = (t.needs_human(), t.state() == TerminalState::Working);
                let asked = t.status == Some(Status::AwaitingHuman) && t.session.turn == "idle";
                (t.session, t.requests) = (session, requests);
                t.late_answer = (t.late_answer || asked) && status == Some(Status::Doing) && t.session.turn == "idle";
                t.set_detail(detail);
                (t.reference, t.project, t.status, t.title) = (reference, project, status, title);
                cx.notify();
                // The end of a turn in a chat does not wait for the human, so it only sends a notification.
                // An event of the board started the turn. The events that need the human have their own one.
                let answered = t.chat() && worked && !t.visible && t.state() == TerminalState::Idle && !t.log.woken();
                (before, t.needs_human(), answered, (t.title.clone(), t.state_text()))
            });
            if new && !before {
                self.notify_if(NotificationKind::ConversationWaiting, text.0, text.1.to_string());
            } else if answered {
                self.notify_if(NotificationKind::ConversationWaiting, text.0, "The agent answered".to_string());
            }
        }
        let shown = (self.main_terminal(cx), self.dialog_terminal(cx));
        self.talks.retain(|t| {
            let t = t.read(cx);
            // An ended conversation of a project accepts a message, so its draft stays.
            // A deleted conversation has no title.
            let draft = t.chat()
                && !t.session.title.is_empty()
                && t.input.as_ref().is_some_and(|i| !i.read(cx).value().trim().is_empty());
            t.running() || draft || shown.0 == Some(t.id) || shown.1 == Some(t.id)
        });
        self.sync_terminal_visible(cx);
    }

    fn add_talk(&mut self, session: AgentSession, cx: &mut Context<Self>) -> u64 {
        let id = super::terminals::next_id();
        let app = cx.weak_entity();
        self.talks.push(cx.new(|cx| Conversation::new(id, session, app, cx)));
        id
    }

    /// The reference, the project and the status of the card of a conversation.
    fn talk_owner(&self, session: &AgentSession) -> (Option<String>, Option<String>, Option<Status>) {
        let task = match session.owner {
            SessionOwner::Task(id) => Some(id),
            SessionOwner::Run(id) => journal::found("read.run", self.svc.run(id)).map(|r| r.task_id),
            SessionOwner::Plan(_)
            | SessionOwner::DraftReview(_)
            | SessionOwner::Schedule(_)
            | SessionOwner::Chat(_) => {
                return (None, Some(session.project.clone()), None);
            }
        };
        match task.and_then(|id| self.svc.task_by_id(id).or_log("read.task_by_id").flatten()) {
            Some(t) => (Some(t.reference), Some(t.project), Some(t.status)),
            None => (None, None, None),
        }
    }

    pub(super) fn talk(&self, id: u64, cx: &gpui::App) -> Option<Entity<Conversation>> {
        self.talks.iter().find(|t| t.read(cx).id == id).cloned()
    }

    /// The conversations of the task in the task dialog.
    pub(super) fn task_talks(&self, cx: &gpui::App) -> Vec<Entity<Conversation>> {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.as_str()) else { return Vec::new() };
        self.talks.iter().filter(|t| t.read(cx).reference.as_deref() == Some(reference)).cloned().collect()
    }

    /// The view of the conversation `session`. One that ended opens again to read it.
    pub(super) fn talk_of_session(&mut self, session: i64, cx: &mut Context<Self>) -> Option<u64> {
        if let Some(t) = self.talks.iter().find(|t| t.read(cx).session.id == session) {
            return Some(t.read(cx).id);
        }
        let s = journal::found("read.session", self.svc.session(session)).filter(|s| s.acp)?;
        let owner = self.talk_owner(&s);
        let id = self.add_talk(s, cx);
        // `show_terminal` needs the project before `reload_talks`, which removes an ended view that does not show.
        if let Some(talk) = self.talk(id, cx) {
            talk.update(cx, |t, _| (t.reference, t.project, t.status) = owner);
        }
        Some(id)
    }

    /// Shows the last conversation of `owner` in the main area.
    pub(super) fn show_talk_of(&mut self, owner: SessionOwner, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.svc.last_session(owner).or_log("read.last_session").flatten();
        let Some(id) = session.and_then(|s| self.talk_of_session(s.id, cx)) else {
            return self.error("The conversation does not exist", cx);
        };
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
        }
        self.show_terminal(id, window, cx);
        self.reload_talks(cx);
    }

    /// Shows the conversation in the main area. `show_terminal` calls it for the ID of a conversation.
    pub(super) fn show_talk(&mut self, talk: &Entity<Conversation>, window: &mut Window, cx: &mut Context<Self>) {
        let (id, plan) = (talk.read(cx).id, talk.read(cx).plan());
        if let Some(plan) = plan.filter(|id| self.plans.iter().any(|p| p.id == *id)) {
            return self.open_plan(plan, PlanTab::Agent, window, cx);
        }
        let (chat, session) = (talk.read(cx).chat(), talk.read(cx).session.id);
        if chat {
            return self.show_chats(Some(session), window, cx);
        }
        self.close_plan_page(cx);
        self.terminal_open = Some(id);
        self.sync_terminal_visible(cx);
        if !window.has_active_dialog(cx) {
            talk.update(cx, |t, cx| t.focus(cx));
        }
        cx.notify();
    }

    /// Gives the focus to the message field, when `id` is a conversation.
    pub(super) fn focus_talk(&self, id: u64, cx: &mut Context<Self>) -> bool {
        let talk = self.talk(id, cx);
        if let Some(talk) = &talk {
            talk.update(cx, |t, cx| t.focus(cx));
        }
        talk.is_some()
    }

    pub(super) fn sync_talks_visible(&self, main: Option<u64>, dialog: Option<u64>, cx: &mut Context<Self>) {
        // The page of a plan shows the steps of the agent of the review.
        let review = self.plan_page.as_ref().and_then(|p| p.review.working_session());
        for t in &self.talks {
            t.update(cx, |t, _| {
                let id = Some(t.id);
                t.set_visible(main == id || dialog == id || review == Some(t.session.id));
            });
        }
    }

    /// The running conversation of the plan.
    pub(super) fn plan_talk(&self, plan: i64, cx: &gpui::App) -> Option<i64> {
        self.talks.iter().map(|t| t.read(cx)).find(|t| t.plan() == Some(plan) && t.running()).map(|t| t.session.id)
    }

    /// Sends the text of the message field.
    fn send_message(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(talk) = self.talk(id, cx) else { return };
        let (session, input) = (talk.read(cx).session.id, talk.read(cx).input.clone());
        let Some(input) = input else { return };
        let text = input.read(cx).value().trim().to_string();
        let ended = talk.read(cx).chat() && !talk.read(cx).running();
        let sent = !text.is_empty()
            && if ended {
                self.continue_chat(session, &text, cx)
            } else {
                self.write(cx, |svc| svc.send_acp(session, AcpRequestKind::Message, &text))
            };
        if sent {
            input.update(cx, |s, cx| s.set_value("", window, cx));
            talk.read(cx).list.scroll_to_end();
        }
    }

    pub(super) fn send_talk(&mut self, session: i64, kind: AcpRequestKind, cx: &mut Context<Self>) {
        self.write(cx, |svc| svc.send_acp(session, kind, ""));
    }

    /// Ends a running conversation, or removes one that ended from the window.
    pub(super) fn close_talk(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(talk) = self.talk(id, cx) else { return };
        if talk.read(cx).running() {
            return self.send_talk(talk.read(cx).session.id, AcpRequestKind::Close, cx);
        }
        self.talks.retain(|t| t.read(cx).id != id);
        if self.terminal_open == Some(id) {
            self.hide_terminal(cx);
            if !window.has_active_dialog(cx) {
                self.focus_main(window, cx);
            }
        }
        self.sync_terminal_visible(cx);
        cx.notify();
    }
}
