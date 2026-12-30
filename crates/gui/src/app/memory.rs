//! The memory of a project (P-43): the suggestions in "Waiting for me" and the page Memory of the
//! settings.
//! Doc: docs/gui/agents/views.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, MAX_MEMORY_BYTES, Note};

use super::KartaroApp;
use crate::theme;
use crate::theme::px;

pub(super) struct MemoryForm {
    /// The suggestions of all the projects.
    pub(super) pending: Vec<Note>,
    /// The memory of the project of the settings.
    notes: Vec<Note>,
    /// The text of a new note.
    new: Entity<TextareaState>,
    /// The note in edit mode, and its text.
    editing: Option<i64>,
    text: Entity<TextareaState>,
}

impl MemoryForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        let placeholder = "For example: use the test database of docker compose, not a mock.";
        Self {
            pending: Vec::new(),
            notes: Vec::new(),
            new: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder(placeholder)),
            editing: None,
            text: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8)),
        }
    }
}

impl KartaroApp {
    pub(super) fn reload_pending_notes(&mut self) {
        self.memory_form.pending = self.svc.pending_notes().or_log("read.pending_notes").unwrap_or_default();
    }

    /// Reads the memory for the page of the settings.
    pub(super) fn reload_memory(&mut self) {
        let key = self.edited_project().map(|p| p.key.clone());
        self.memory_form.notes = key.and_then(|key| self.svc.memory(&key).or_log("read.memory")).unwrap_or_default();
    }

    /// Empties the fields when the settings open.
    pub(super) fn refresh_memory_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.memory_form.editing = None;
        self.memory_form.new.update(cx, |s, cx| s.set_value("", window, cx));
    }

    /// `true` when a new note or a note in edit mode is not saved.
    /// The fields keep a discarded text until Settings opens again.
    pub(super) fn memory_has_changes(&self, cx: &gpui::App) -> bool {
        if !self.settings_open {
            return false;
        }
        let form = &self.memory_form;
        let text = form.text.read(cx).value();
        let edited = form.editing.is_some_and(|id| {
            form.notes.iter().chain(&form.pending).find(|n| n.id == id).is_some_and(|n| n.body.trim() != text.trim())
        });
        edited || !form.new.read(cx).value().trim().is_empty()
    }

    fn save_note(&mut self, id: i64, text: String, cx: &mut Context<Self>) {
        if self.write(cx, |svc| svc.accept_note(&Actor::Human, id, &text)) {
            self.memory_form.editing = None;
            self.reload_memory();
            cx.notify();
        }
    }

    /// One note with its buttons, or its text field in edit mode.
    fn render_note(&self, note: &Note, cx: &mut Context<Self>) -> AnyElement {
        let id = note.id;
        let key = id as u64;
        if self.memory_form.editing == Some(id) {
            let save = Button::new(("note-save", key)).label("Save").primary().small();
            let save = save.on_click(cx.listener(move |this, _, _, cx| {
                let text = this.memory_form.text.read(cx).value().to_string();
                this.save_note(id, text, cx);
            }));
            let cancel = Button::new(("note-cancel", key)).label("Cancel").ghost().small();
            let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
                this.memory_form.editing = None;
                cx.notify();
            }));
            let buttons = h_flex().gap_2().child(save).child(cancel);
            return v_flex()
                .py_2()
                .gap_2()
                .child(Textarea::new(&self.memory_form.text))
                .child(buttons)
                .into_any_element();
        }
        let body = note.body.clone();
        let edit = Button::new(("note-edit", key)).label("Edit").ghost().small();
        let edit = edit.on_click(cx.listener(move |this, _, window, cx| {
            this.memory_form.editing = Some(id);
            this.memory_form.text.update(cx, |s, cx| {
                s.set_value(body.clone(), window, cx);
                s.focus(window, cx);
            });
            cx.notify();
        }));
        let (label, heading, effect) = if note.pending {
            ("Discard", "Discard the suggestion?", "The agents do not suggest it again. You cannot undo this.")
        } else {
            ("Delete", "Delete the note?", "The agents do not get it anymore. You cannot undo this.")
        };
        let delete = Button::new(("note-delete", key)).label(label);
        let delete = delete.ghost().small().on_click(cx.listener(move |this, _, window, cx| {
            let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.write(cx, |svc| svc.delete_note(&Actor::Human, id));
                this.reload_memory();
            };
            this.ask_delete(heading, effect, label, run, window, cx);
        }));
        let accept = note.pending.then(|| {
            let body = note.body.clone();
            let accept = Button::new(("note-accept", key)).label("Accept").primary().small();
            accept.on_click(cx.listener(move |this, _, _, cx| this.save_note(id, body.clone(), cx)))
        });
        h_flex()
            .py_2()
            .gap_3()
            .items_start()
            .child(div().flex_1().min_w_0().text_sm().child(SharedString::from(note.body.clone())))
            .child(h_flex().flex_none().gap_1().child(delete).child(edit).children(accept))
            .into_any_element()
    }

    /// The suggestions in "Waiting for me".
    pub(super) fn render_note_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (muted, border, card) = {
            let t = cx.theme();
            (t.muted_foreground, t.border, t.background)
        };
        let notes = self.memory_form.pending.iter().filter(|n| self.in_view(&n.project));
        notes
            .map(|note| {
                let title = format!("{} suggests a note for the memory of {}", note.author, note.project);
                let head = h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(Lucide::BookOpen).xsmall().text_color(theme::question_color()))
                    .child(title);
                v_flex()
                    .flex_none()
                    .w_full()
                    .px_4()
                    .pt_3()
                    .pb_1()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .bg(card)
                    .child(head)
                    .child(self.render_note(note, cx))
                    .into_any_element()
            })
            .collect()
    }

    /// The rows of the page Memory: the suggestions of the project, then the notes.
    pub(super) fn memory_rows(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let key = self.edited_project().map(|p| p.key.clone()).unwrap_or_default();
        let form = &self.memory_form;
        let pending = form.pending.iter().filter(|n| n.project == key).map(|n| self.render_note(n, cx)).collect();
        let notes = form.notes.iter().map(|n| self.render_note(n, cx)).collect();
        (pending, notes)
    }

    /// The part of the memory that is in use, for example `1.2 of 8 KiB`.
    pub(super) fn memory_size(&self) -> String {
        let bytes: usize = self.memory_form.notes.iter().map(|n| n.body.len()).sum();
        format!("{:.1} of {} KiB", bytes as f64 / 1024., MAX_MEMORY_BYTES / 1024)
    }

    /// The field of a new note.
    pub(super) fn new_note_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let add = Button::new("note-add").label("Add").primary().small();
        let add = add.on_click(cx.listener(|this, _, window, cx| {
            let Some(key) = this.edited_project().map(|p| p.key.clone()) else { return };
            let text = this.memory_form.new.read(cx).value().to_string();
            if this.write(cx, |svc| svc.add_note(&Actor::Human, &key, &text)) {
                this.memory_form.new.update(cx, |s, cx| s.set_value("", window, cx));
                this.reload_memory();
                cx.notify();
            }
        }));
        let field = Textarea::new(&self.memory_form.new);
        v_flex().py_2().gap_2().child(field).child(h_flex().child(add)).into_any_element()
    }

    /// "Save to memory" of an answer of the open card.
    pub(super) fn remember_answer(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(key) = self.detail.as_ref().map(|d| d.task.project.clone()) else { return };
        if self.write(cx, |svc| svc.add_note(&Actor::Human, &key, text)) {
            self.notice(format!("Saved to the memory of {key}"), cx);
        }
    }
}
