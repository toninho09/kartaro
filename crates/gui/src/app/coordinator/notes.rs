//! The memory of the coordinator, which the human can edit, and the list of its decisions.
//! Doc: docs/gui/agents/coordinator.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::Textarea;
use gpui_component::{ActiveTheme, Sizable, h_flex, v_flex};
use kartaro_core::{Actor, CoordinatorNote, CoordinatorNoteChange, MAX_MEMORY_BYTES, age, now};

use super::CoordinatorTab;
use crate::app::KartaroApp;
use crate::app::costs::group;
use crate::app::settings::{hint, rows};
use crate::app::team::who;

/// The action of a decision, for the human.
fn action_text(action: &str) -> &str {
    match action {
        "approve_plan" => "Approved the plan",
        "approve_change" => "Approved a change",
        "refuse_change" => "Refused a change",
        "answer" => "Answered a question",
        "retry" => "Started the card again",
        "fresh" => "Started the card in a new conversation",
        "stop" => "Stopped the card",
        "member" => "Changed the team",
        "memory" => "Wrote the project memory",
        other => other,
    }
}

impl KartaroApp {
    fn change_note(&mut self, change: CoordinatorNoteChange, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.coordinator.project.clone() else { return false };
        let saved = self.write(cx, |svc| svc.change_coordinator_notes(&Actor::Human, &key, None, &change));
        self.reload_coordinator();
        cx.notify();
        saved
    }

    /// The tab "Memory" or "Decisions", in place of the conversation.
    pub(in crate::app) fn coordinator_page(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let items = match self.coordinator.tab {
            CoordinatorTab::Conversation => return None,
            CoordinatorTab::Memory => self.memory_items(cx),
            CoordinatorTab::Decisions => self.decision_items(cx),
        };
        let list = group(vec![div().px_3().py_1().child(rows(items, cx)).into_any_element()], cx);
        let page = v_flex().id("coordinator-page").size_full().overflow_y_scroll().px_4().pb_4();
        Some(page.child(div().flex_none().child(list)).into_any_element())
    }

    fn memory_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = &self.coordinator;
        let bytes: usize = view.notes.iter().map(|n| n.body.len()).sum();
        let used = format!("{:.1} of {} KiB in use.", bytes as f64 / 1024., MAX_MEMORY_BYTES / 1024);
        let text = "The coordinator writes these notes. A new conversation gets them, so that it can continue.";
        let mut items = vec![hint(format!("{text} {used}"), cx)];
        for note in &view.notes {
            items.push(self.coordinator_note(note, cx));
        }
        if view.notes.is_empty() {
            items.push(hint("No notes yet.", cx));
        }
        let add = Button::new("coordinator-note-add").label("Add").primary().small();
        let add = add.on_click(cx.listener(|this, _, window, cx| {
            let text = this.coordinator.new_note.read(cx).value().to_string();
            if this.change_note(CoordinatorNoteChange::Add(text), cx) {
                this.coordinator.new_note.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }));
        let field = v_flex().py_2().gap_2().child(Textarea::new(&view.new_note)).child(h_flex().child(add));
        items.push(field.into_any_element());
        items
    }

    fn coordinator_note(&self, note: &CoordinatorNote, cx: &mut Context<Self>) -> AnyElement {
        let (id, key) = (note.id, note.id as u64);
        if self.coordinator.editing == Some(id) {
            let save = Button::new("coordinator-note-save").label("Save").primary().small();
            let save = save.on_click(cx.listener(move |this, _, _, cx| {
                let text = this.coordinator.note_text.read(cx).value().to_string();
                if this.change_note(CoordinatorNoteChange::Edit(id, text), cx) {
                    this.coordinator.editing = None;
                }
            }));
            let cancel = Button::new("coordinator-note-cancel").label("Cancel").ghost().small();
            let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
                this.coordinator.editing = None;
                cx.notify();
            }));
            let field = v_flex().py_2().gap_2().child(Textarea::new(&self.coordinator.note_text));
            return field.child(h_flex().gap_2().child(save).child(cancel)).into_any_element();
        }
        let about = format!("{} · {}", who(&note.author), age(note.created_at, now()));
        let body = note.body.clone();
        let edit = Button::new(("coordinator-note-edit", key)).label("Edit").ghost().small();
        let edit = edit.on_click(cx.listener(move |this, _, window: &mut Window, cx| {
            this.coordinator.editing = Some(id);
            this.coordinator.note_text.update(cx, |s, cx| {
                s.set_value(body.clone(), window, cx);
                s.focus(window, cx);
            });
            cx.notify();
        }));
        let delete = Button::new(("coordinator-note-delete", key)).label("Delete").ghost().small();
        let delete = delete.on_click(cx.listener(move |this, _, window, cx| {
            let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.change_note(CoordinatorNoteChange::Delete(id), cx);
            };
            this.ask_delete("Delete the note?", "The coordinator does not get it anymore.", "Delete", run, window, cx);
        }));
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(div().text_sm().child(SharedString::from(note.body.clone())))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(about));
        let buttons = h_flex().flex_none().gap_1().child(delete).child(edit);
        h_flex().py_2().gap_3().items_start().child(text).child(buttons).into_any_element()
    }

    fn decision_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let muted = cx.theme().muted_foreground;
        let mut items = vec![hint("What the coordinator decided in your place, the newest first.", cx)];
        for d in &self.coordinator.decisions {
            let title = format!("{} · {}", action_text(&d.action), d.reference);
            let row = v_flex()
                .py_2()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().truncate().text_sm().child(title))
                        .child(div().flex_none().text_xs().text_color(muted).child(age(d.created_at, now()))),
                )
                .child(div().text_xs().text_color(muted).child(SharedString::from(d.reason.clone())));
            items.push(row.into_any_element());
        }
        if self.coordinator.decisions.is_empty() {
            items.push(hint("No decisions yet.", cx));
        }
        items
    }
}
