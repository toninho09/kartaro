//! The autonomous mode of a project in the GUI: the state and the bar of the conversation of the coordinator.
//! `options.rs` has the options, `start.rs` the dialog that turns the mode on, `notes.rs` its memory.
//! Doc: docs/gui/agents/coordinator.md

mod notes;
mod options;
mod start;
#[cfg(test)]
mod tests;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{InputState, TextareaState};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, CoordinatorDecision, CoordinatorNote, CoordinatorStatus};

use super::plan::note;
use super::schedules::clock;
use super::settings::choice;
use super::{AgentPicker, KartaroApp};
use crate::theme;
use start::StartForm;

/// The number of decisions in the tab "Decisions".
const DECISIONS: i64 = 200;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum CoordinatorTab {
    #[default]
    Conversation,
    Memory,
    Decisions,
}

pub(super) struct CoordinatorView {
    /// The coordinator of the current project. `None`: the mode is off.
    status: Option<CoordinatorStatus>,
    project: Option<String>,
    pub(super) tab: CoordinatorTab,
    /// The page waits for the first conversation.
    wait: bool,
    notes: Vec<CoordinatorNote>,
    decisions: Vec<CoordinatorDecision>,
    new_note: Entity<TextareaState>,
    /// The note in edit mode.
    editing: Option<i64>,
    note_text: Entity<TextareaState>,
    /// Why the edited project cannot have the mode.
    blocked: Option<String>,
    /// What the workflow of the edited project does not have for the mode.
    missing: Vec<&'static str>,
    agent: Entity<AgentPicker>,
    /// The fields of a new row of the permitted models.
    model: Entity<AgentPicker>,
    cost: Entity<InputState>,
    tokens: Entity<InputState>,
    start: Option<StartForm>,
}

impl KartaroApp {
    /// Reads the coordinator of the current project. The page goes to a new conversation of the coordinator
    /// when it shows the old one.
    pub(super) fn reload_coordinator(&mut self) {
        let project = self.project().filter(|p| p.coordinator.on).map(|p| p.key.clone());
        let status = project
            .as_ref()
            .and_then(|key| self.svc.coordinator_status(key).or_log("read.coordinator_status"))
            .flatten();
        let view = &mut self.coordinator;
        let same = view.project == project;
        let old = view.status.take().and_then(|s| s.chat);
        let new = status.as_ref().and_then(|s| s.chat);
        view.status = status;
        if !same {
            (view.tab, view.editing) = Default::default();
        }
        if same && new.is_some() && new != old && (view.wait || (old.is_some() && self.chats.shown == old)) {
            view.wait = false;
            self.chats.shown = new;
        }
        view.project = project.clone();
        let (mut notes, mut decisions) = (Vec::new(), Vec::new());
        if let Some(key) = project.filter(|_| self.chats_open()) {
            notes = self.svc.coordinator_notes(&key).or_log("read.coordinator_notes").unwrap_or_default();
            decisions = self
                .svc
                .coordinator_decisions(&key, DECISIONS)
                .or_log("read.coordinator_decisions")
                .unwrap_or_default();
        }
        (self.coordinator.notes, self.coordinator.decisions) = (notes, decisions);
    }

    /// The conversation of the coordinator of the current project.
    pub(super) fn coordinator_chat(&self) -> Option<i64> {
        self.coordinator.status.as_ref()?.chat
    }

    /// `true` when the current project is in the autonomous mode.
    pub(super) fn coordinator_on(&self) -> bool {
        self.coordinator.status.is_some()
    }

    /// `true` while the page shows that the first conversation starts.
    pub(super) fn waits_for_coordinator(&self) -> bool {
        self.coordinator.wait && self.coordinator_on()
    }

    pub(super) fn set_coordinator_tab(&mut self, tab: CoordinatorTab) {
        self.coordinator.tab = tab;
    }

    pub(super) fn stop_coordinator_wait(&mut self) {
        self.coordinator.wait = false;
    }

    /// Opens the conversation of the coordinator, or the page that waits for it.
    pub(super) fn show_coordinator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reload_coordinator();
        let chat = self.coordinator_chat();
        self.show_chats(chat, window, cx);
        self.coordinator.wait = chat.is_none();
        cx.notify();
    }

    /// The mark in the header of a project in the autonomous mode.
    pub(super) fn coordinator_mark(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.coordinator.status.as_ref()?;
        let mark = Button::new("coordinator-mark")
            .icon(IconName::Bot)
            .label("Autonomous")
            .outline()
            .xsmall()
            .tooltip("Open the conversation with the coordinator")
            .on_click(cx.listener(|this, _, window, cx| this.show_coordinator(window, cx)));
        Some(mark.into_any_element())
    }

    fn renew_coordinator(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.coordinator.project.clone() else { return };
        if self.write(cx, |svc| svc.renew_coordinator(&Actor::Human, &key)) {
            self.notice("The coordinator starts a new conversation with its notes", cx);
        }
        self.reload_coordinator();
        cx.notify();
    }

    fn retry_coordinator(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.coordinator.project.clone() else { return };
        self.write(cx, |svc| svc.retry_coordinator(&Actor::Human, &key));
        self.reload_coordinator();
        cx.notify();
    }

    /// How many events wait for the coordinator of the current project.
    pub(super) fn coordinator_pending(&self) -> usize {
        self.coordinator.status.as_ref().map_or(0, |s| s.pending.len())
    }

    fn turn_coordinator_off(&mut self, key: &str, cx: &mut Context<Self>) {
        let off = self.write(cx, |svc| {
            let settings = kartaro_core::CoordinatorSettings { on: false, ..svc.project(key)?.coordinator };
            svc.set_coordinator(&Actor::Human, key, settings)
        });
        if off {
            self.notice("The autonomous mode is off. The cards at work continue with the workflow.", cx);
        }
        self.reload_coordinator();
        self.reload_workflow();
        cx.notify();
    }

    /// The tabs and the buttons above the conversation of the coordinator, and why it does not work now.
    pub(super) fn coordinator_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.coordinator.status.as_ref()?;
        let tabs = [
            (CoordinatorTab::Conversation, "Conversation".to_string()),
            (CoordinatorTab::Memory, format!("Memory ({})", self.coordinator.notes.len())),
            (CoordinatorTab::Decisions, "Decisions".to_string()),
        ];
        let tabs = tabs.into_iter().enumerate().map(|(i, (tab, label))| {
            choice(("coordinator-tab", i), label, self.coordinator.tab == tab)
                .xsmall()
                .debug_selector(|| format!("coordinator-tab-{i}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.coordinator.tab = tab;
                    cx.notify();
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        let new = |id: &'static str, cx: &mut Context<Self>| {
            Button::new(id)
                .label("New context")
                .debug_selector(|| id.into())
                .outline()
                .xsmall()
                .tooltip("The coordinator writes its notes, then continues in a new conversation")
                .on_click(cx.listener(|this, _, _, cx| this.renew_coordinator(cx)))
        };
        let off = Button::new("coordinator-off").label("Turn off").ghost().xsmall();
        let off = off.debug_selector(|| "coordinator-off".into()).on_click(cx.listener(|this, _, _, cx| {
            if let Some(key) = this.coordinator.project.clone() {
                this.turn_coordinator_off(&key, cx);
            }
        }));
        let again = |cx: &mut Context<Self>| {
            Button::new("coordinator-again")
                .label("Try again")
                .debug_selector(|| "coordinator-again".into())
                .outline()
                .xsmall()
                .tooltip("The coordinator continues in this conversation, with the events that wait")
                .on_click(cx.listener(|this, _, _, cx| this.retry_coordinator(cx)))
        };
        let pending = (!status.pending.is_empty()).then(|| {
            let label = match status.pending.len() {
                1 => "1 event waits".to_string(),
                n => format!("{n} events wait"),
            };
            Button::new("coordinator-pending")
                .icon(IconName::Bell)
                .label(label)
                .debug_selector(|| "coordinator-pending".into())
                .ghost()
                .xsmall()
                .tooltip(format!("The coordinator did not get these events:\n{}", status.pending.join("\n")))
        });
        let why = if status.stopped {
            let text = "The coordinator failed 4 times and stopped. Read the last error, then try again or start a new \
                        context.";
            Some(note(IconName::TriangleAlert, cx.theme().danger, text, [again(cx), new("coordinator-retry", cx)]))
        } else if let Some(p) = self.project().filter(|p| p.paused) {
            let key = p.key.clone();
            let resume = Button::new("coordinator-resume").label("Resume").outline().xsmall();
            let resume = resume.debug_selector(|| "coordinator-resume".into());
            let resume = resume.on_click(cx.listener(move |this, _, _, cx| {
                this.write(cx, |svc| svc.set_paused(&Actor::Human, &key, false));
            }));
            let text = "The project is paused. Kartaro starts no card and does not wake the coordinator.";
            Some(note(IconName::Pause, theme::question_color(), text, Some(resume)))
        } else if let Some(over) = &status.over_budget {
            let text = format!(
                "The project is over its {over}. Kartaro starts no card and does not wake the coordinator until \
                 tomorrow. You can change the budget in Project settings → Workflow."
            );
            Some(note(Lucide::Wallet, theme::question_color(), text, None))
        } else if let Some(at) = status.retry_at {
            let text = format!("The last turn failed. The coordinator tries again at {}.", clock(at));
            Some(note(Lucide::Clock, theme::question_color(), text, Some(again(cx))))
        } else if status.starting {
            let text = "A new conversation starts. It gets the notes and the state of the board.";
            Some(note(IconName::Bot, theme::hex(theme::ACCENT), text, None))
        } else {
            status.resume_at.map(|at| {
                let text = format!("The agent is at its usage limit. The coordinator continues at {}.", clock(at));
                note(Lucide::Clock, theme::question_color(), text, None)
            })
        };
        let row = h_flex().px_4().py_1p5().gap_2().justify_between();
        let row = row.child(h_flex().gap_1().children(tabs).children(pending));
        let row = row.child(h_flex().gap_1().child(new("coordinator-new", cx)).child(off));
        Some(v_flex().flex_none().child(row).children(why).into_any_element())
    }
}
