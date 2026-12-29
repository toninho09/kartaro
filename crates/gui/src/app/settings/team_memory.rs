//! The memory of one member on the page Team (P-137): the notes, their edit and the history.
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, ClipboardItem, Context, Entity, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, MAX_MEMORY_BYTES, MemberNote, NoteAction, NoteChange, age, now};

use super::{hint, page, rows, settings_group};
use crate::app::KartaroApp;

pub(super) struct MemberMemory {
    /// The ID of the member whose memory is open.
    pub(super) member: Option<i64>,
    notes: Vec<MemberNote>,
    history: Vec<NoteChange>,
    show_history: bool,
    /// The text of a new note.
    new: Entity<TextareaState>,
    /// The note in edit mode and its text at the start of the edit.
    editing: Option<(i64, String)>,
    text: Entity<TextareaState>,
}

impl MemberMemory {
    pub(super) fn new(window: &mut Window, cx: &mut Context<KartaroApp>) -> Self {
        Self {
            member: None,
            notes: Vec::new(),
            history: Vec::new(),
            show_history: false,
            new: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).placeholder("A note for this member.")),
            editing: None,
            text: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8)),
        }
    }

    /// `true` when the note in edit mode is not saved.
    fn edit_has_changes(&self, cx: &gpui::App) -> bool {
        self.editing.as_ref().is_some_and(|(_, start)| self.text.read(cx).value().trim() != start.trim())
    }

    /// `true` when a new note or a note in edit mode is not saved.
    pub(super) fn has_changes(&self, cx: &gpui::App) -> bool {
        self.member.is_some() && (self.edit_has_changes(cx) || !self.new.read(cx).value().trim().is_empty())
    }
}

/// Who wrote, for the human.
fn who(author: &str) -> &str {
    if author == "human" { "You" } else { author }
}

impl KartaroApp {
    /// Reads the notes and the history of the open member. The fields keep the text of the human.
    pub(super) fn reload_member_memory(&mut self) {
        let Some(id) = self.team_form.memory.member else { return };
        self.team_form.memory.notes = self.svc.member_notes(id).or_log("read.member_notes").unwrap_or_default();
        self.team_form.memory.history =
            self.svc.member_note_history(id).or_log("read.member_note_history").unwrap_or_default();
    }

    /// Opens the memory of the member `id`.
    pub(in crate::app) fn open_member_memory(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let memory = &mut self.team_form.memory;
        memory.member = Some(id);
        memory.editing = None;
        memory.show_history = false;
        memory.new.update(cx, |s, cx| s.set_value("", window, cx));
        self.reload_member_memory();
        cx.notify();
    }

    /// Opens the list "History" of the open memory, for a screenshot.
    pub(in crate::app) fn show_member_history(&mut self) {
        self.team_form.memory.show_history = true;
    }

    fn save_member_note(&mut self, member: i64, cx: &mut Context<Self>) {
        let Some((id, _)) = self.team_form.memory.editing else { return };
        let text = self.team_form.memory.text.read(cx).value().to_string();
        // The member can delete the note during the edit. Then the text becomes a new note.
        let gone = !self.team_form.memory.notes.iter().any(|n| n.id == id);
        let saved = self.write(cx, |svc| match gone {
            true => svc.add_member_note(&Actor::Human, member, &text).map(drop),
            false => svc.update_member_note(&Actor::Human, member, id, &text),
        });
        if saved {
            self.team_form.memory.editing = None;
            self.reload_member_memory();
            cx.notify();
        }
    }

    /// Opens the note `id` in the text field. It asks before it discards a text that is not saved.
    fn edit_member_note(&mut self, id: i64, body: String, window: &mut Window, cx: &mut Context<Self>) {
        let open = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.team_form.memory.editing = Some((id, body.clone()));
            this.team_form.memory.text.update(cx, |s, cx| {
                s.set_value(body.clone(), window, cx);
                s.focus(window, cx);
            });
            cx.notify();
        };
        if self.team_form.memory.edit_has_changes(cx) {
            let effect = "The change that you did not save is lost.";
            self.ask_delete("Discard the text?", effect, "Discard", open, window, cx);
        } else {
            open(self, window, cx);
        }
    }

    /// The text field of the note in edit mode.
    fn member_note_editor(&self, member: i64, gone: bool, cx: &mut Context<Self>) -> AnyElement {
        let save = Button::new("member-note-save").label(if gone { "Add as a new note" } else { "Save" });
        let save = save.primary().small();
        let save = save.on_click(cx.listener(move |this, _, _, cx| this.save_member_note(member, cx)));
        let cancel = Button::new("member-note-cancel").label("Cancel").ghost().small();
        let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.team_form.memory.editing = None;
            cx.notify();
        }));
        // The member can change the note during the edit. "Save" replaces that text.
        let memory = &self.team_form.memory;
        let changed = memory
            .editing
            .as_ref()
            .is_some_and(|(id, start)| memory.notes.iter().any(|n| n.id == *id && n.body != *start));
        v_flex()
            .py_2()
            .gap_2()
            .when(changed, |d| d.child(hint("The note changed during your edit. \"Save\" replaces the new text.", cx)))
            .when(gone, |d| d.child(hint("The member deleted this note during your edit.", cx)))
            .child(Textarea::new(&self.team_form.memory.text))
            .child(h_flex().gap_2().child(save).child(cancel))
            .into_any_element()
    }

    fn member_note_row(&self, note: &MemberNote, writable: bool, cx: &mut Context<Self>) -> AnyElement {
        let (id, member, key) = (note.id, note.member, note.id as u64);
        let now = now();
        let mut about = format!("{} · {}", who(&note.author), age(note.created_at, now));
        if note.updated_at != note.created_at {
            about += &format!(" · changed {}", age(note.updated_at, now));
        }
        let text = v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(div().text_sm().child(SharedString::from(note.body.clone())))
            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(about));
        let buttons = writable.then(|| {
            let body = note.body.clone();
            let edit = Button::new(("member-note-edit", key)).label("Edit").ghost().small();
            let edit = edit
                .on_click(cx.listener(move |this, _, window, cx| this.edit_member_note(id, body.clone(), window, cx)));
            let delete = Button::new(("member-note-delete", key)).label("Delete").ghost().small();
            let delete = delete.on_click(cx.listener(move |this, _, window, cx| {
                let run = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    this.write(cx, |svc| svc.delete_member_note(&Actor::Human, member, id));
                    this.reload_member_memory();
                };
                let effect = "The member does not get it anymore. The history keeps its text.";
                this.ask_delete("Delete the note?", effect, "Delete", run, window, cx);
            }));
            h_flex().flex_none().gap_1().child(delete).child(edit)
        });
        h_flex().py_2().gap_3().items_start().child(text).children(buttons).into_any_element()
    }

    fn note_change_row(&self, index: usize, change: &NoteChange, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let action = match change.action {
            NoteAction::Add => "added",
            NoteAction::Change => "changed",
            NoteAction::Delete => "deleted",
        };
        let title = format!("{} {action} a note · {}", who(&change.actor), age(change.created_at, now()));
        let line = |label: &str, body: &str| {
            h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .child(div().flex_none().w_8().text_xs().text_color(muted).child(label.to_string()))
                .child(div().flex_1().min_w_0().child(SharedString::from(body.to_string())))
        };
        // The old text is the one that the human can lose.
        let copy = change.old_body.clone().map(|body| {
            let copy = Button::new(("member-note-copy", index)).label("Copy old text").ghost().small();
            copy.on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(body.clone()));
                this.notice("Copied the old text".to_string(), cx);
            }))
        });
        v_flex()
            .py_2()
            .gap_1()
            .child(h_flex().gap_2().child(div().flex_1().text_xs().text_color(muted).child(title)).children(copy))
            .children(change.old_body.as_deref().map(|body| line("Old", body)))
            .children(change.new_body.as_deref().map(|body| line("New", body)))
            .into_any_element()
    }

    pub(super) fn render_member_memory(&self, member: i64, cx: &mut Context<Self>) -> AnyElement {
        let memory = &self.team_form.memory;
        let found = self.team_form.find(member);
        let name = found.map(|m| m.name.clone()).unwrap_or_default();
        let writable = found.is_some_and(|m| m.archived_at.is_none());
        let back = Button::new("member-memory-back").label("Team").icon(IconName::ArrowLeft).ghost().small();
        let back = back.on_click(cx.listener(|this, _, window, cx| {
            let leave = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.team_form.memory.member = None;
                cx.notify();
            };
            if this.team_form.memory.has_changes(cx) {
                let effect = "The note that you did not save is lost.";
                this.ask_delete("Discard the text?", effect, "Discard", leave, window, cx);
            } else {
                leave(this, window, cx);
            }
        }));
        let bytes: usize = memory.notes.iter().map(|n| n.body.len()).sum();
        let used = format!("{:.1} of {} KiB in use.", bytes as f64 / 1024., MAX_MEMORY_BYTES / 1024);
        let text = if writable {
            format!(
                "The member gets these notes when a conversation starts, and it writes them with no approval. {used}"
            )
        } else {
            format!("The member is archived, so you can only read its memory. {used}")
        };
        let mut items = vec![hint(text, cx)];
        let editing = memory.editing.as_ref().map(|(id, _)| *id).filter(|_| writable);
        for note in &memory.notes {
            items.push(if editing == Some(note.id) {
                self.member_note_editor(member, false, cx)
            } else {
                self.member_note_row(note, writable, cx)
            });
        }
        if memory.notes.is_empty() {
            items.push(hint("No notes yet.", cx));
        }
        if editing.is_some_and(|id| !memory.notes.iter().any(|n| n.id == id)) {
            items.push(self.member_note_editor(member, true, cx));
        }
        if writable {
            let add = Button::new("member-note-add").label("Add").primary().small();
            let add = add.on_click(cx.listener(move |this, _, window, cx| {
                let text = this.team_form.memory.new.read(cx).value().to_string();
                if this.write(cx, |svc| svc.add_member_note(&Actor::Human, member, &text).map(drop)) {
                    this.team_form.memory.new.update(cx, |s, cx| s.set_value("", window, cx));
                    this.reload_member_memory();
                    cx.notify();
                }
            }));
            let field = v_flex().py_2().gap_2().child(Textarea::new(&memory.new)).child(h_flex().child(add));
            items.push(field.into_any_element());
        }
        let title = format!("Memory of {name}");
        let mut groups = vec![
            h_flex().child(back).into_any_element(),
            settings_group(Icon::new(Lucide::BookOpen), title, rows(items, cx), cx),
        ];
        if !memory.history.is_empty() {
            let open = memory.show_history;
            let toggle = Button::new("member-history")
                .label(format!("History ({})", memory.history.len()))
                .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.team_form.memory.show_history = !this.team_form.memory.show_history;
                    cx.notify();
                }));
            let mut history = vec![h_flex().py_1().child(toggle).into_any_element()];
            if open {
                history.extend(memory.history.iter().enumerate().map(|(i, c)| self.note_change_row(i, c, cx)));
            }
            groups.push(rows(history, cx));
        }
        page(groups)
    }
}
