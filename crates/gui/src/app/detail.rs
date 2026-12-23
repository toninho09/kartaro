//! The task dialog and the "New card" dialog. Both use the same task fields.

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClipboardEntry, ClipboardItem, Context, ElementId, ExternalPaths, KeyDownEvent, Pixels,
    SharedString, WeakEntity, Window, div, img,
};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, Textarea};
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::resizable::{h_resizable, resizable_panel};
use gpui_component::switch::Switch;
use gpui_component::text::TextView;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{
    Actor, AgentChoice, Attachment, CommentKind, Error, HUMAN, SessionOwner, Status, Step, Task, TaskDetail,
    TaskUpdate, age, now, size_text,
};
use kartaro_core::{config, connect, run, session};

use super::dialogs::{PendingDiscard, TASK_W};
use crate::theme::px;

mod agent;
mod attachments;
mod fields;
mod menus;
mod new_card;
mod text;

pub(super) use agent::{RUN_MODES, RunTarget, can_run, mode_label, run_label};
pub(super) use attachments::PasteTarget;
use attachments::has_file_payload;
use fields::{property, ref_chip, ref_links, status_pill};
use menus::status_menu;
pub(super) use menus::{fill_task_menu, priority_menu};
pub(super) use text::{markdown, rich_text, segment};
use text::{muted, quoted_line};

/// The smallest and the largest width of the task side of the split task dialog.
const TASK_MIN_W: f32 = 420.;
const TASK_MAX_W: f32 = 900.;
/// The smallest width of the code and terminal side of the split task dialog.
const PANEL_MIN_W: f32 = 360.;
use super::{KartaroApp, avatar, copy, owner_chip, priority_bars, question, section_label, tooltip_text};
use crate::theme;
use gpui_kit_assets::IconName as Lucide;

const LABEL_W: f32 = 108.;

/// Runs when the user selects a value in a property menu.
pub(super) type OnPick<T> = fn(&mut KartaroApp, T, &mut Context<KartaroApp>);

/// The values loaded into the task dialog fields. The close guard compares the fields with these.
#[derive(Clone, PartialEq)]
pub(super) struct DetailBaseline {
    pub(super) title: String,
    pub(super) description: String,
    pub(super) tags: String,
    pub(super) waits: String,
    pub(super) parent: String,
    pub(super) steps: Vec<Step>,
}

impl KartaroApp {
    // ------------------------------------------------------------ task dialog

    pub(super) fn render_detail_title(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(t) = self.detail.as_ref().map(|d| &d.task) else { return div().into_any_element() };
        let reference = t.reference.clone();
        let status = t.status;
        // The reference has the key, so the name comes after it. An archived project has only the key here.
        let project = self.projects.iter().find(|p| p.key == t.project).map_or(&t.project, |p| &p.name).clone();
        let weak = cx.entity().downgrade();
        let prompts = self.task_prompts(&reference);
        let menu_reference = reference.clone();
        let runnable = can_run(t);
        let more = Button::new("detail-more").icon(IconName::Ellipsis).ghost().xsmall().tooltip("More").dropdown_menu(
            move |menu, window, cx| {
                fill_task_menu(menu, menu_reference.clone(), prompts.clone(), runnable, weak.clone(), window, cx)
            },
        );
        let code = self.code_toggle(cx);
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;
        h_flex()
            .gap_2()
            .text_sm()
            // The dialog draws its close button in the top right corner. This
            // padding keeps the "More" button clear of it (G-55).
            .pr(px(28.))
            .child(status_pill(status, cx))
            .child(div().font_weight(FontWeight::MEDIUM).font_family(mono).child(reference))
            .child(div().text_color(muted).child(project))
            .child(div().flex_1())
            .children(code)
            .child(more)
            .into_any_element()
    }

    /// Copies the text `text` to the clipboard and shows the "Copied" toast (G-38, G-68).
    fn copy_text(&mut self, text: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.notice("Copied", cx);
    }

    /// Copies the task `reference` as Markdown (G-38).
    fn copy_markdown_of(&mut self, reference: &str, cx: &mut Context<Self>) {
        match self.svc.task_detail(reference) {
            Ok(d) => {
                let text = copy::task_markdown(&d);
                self.copy_text(&text, cx);
            }
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    pub(super) fn render_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(d) = self.detail.clone() else {
            return muted("This task does not exist anymore.", cx);
        };
        self.sync_answer_form(&d, window, cx);
        self.sync_detail_fields(&d.task, window, cx);
        let t = &d.task;
        let status = status_menu(
            t.status,
            |this, s, cx| {
                if let Some(r) = this.detail.as_ref().map(|d| d.task.reference.clone()) {
                    this.move_task(&r, s, None, cx);
                }
            },
            cx,
        );
        let priority = priority_menu(
            t.priority,
            |this, p, cx| {
                this.update_selected(TaskUpdate { priority: Some(p), ..Default::default() }, cx);
            },
            cx,
        );
        let owner = match &t.owner {
            Some(o) => h_flex()
                .gap_2()
                .items_center()
                .child(owner_chip(o, "detail-owner"))
                .child(
                    Button::new("release")
                        .icon(gpui_kit_assets::IconName::CornerUpLeft)
                        .label("Release")
                        .ghost()
                        .xsmall()
                        .tooltip("Release to Todo")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(r) = this.detail.as_ref().map(|d| d.task.reference.clone()) {
                                this.move_task(&r, Status::Todo, None, cx);
                            }
                        })),
                )
                .into_any_element(),
            None => muted("Nobody", cx),
        };
        let human = Switch::new("human").checked(t.human).small().on_click(cx.listener(|this, value: &bool, _, cx| {
            this.update_selected(TaskUpdate { human: Some(*value), ..Default::default() }, cx);
        }));
        let mut properties = v_flex()
            .gap_0p5()
            .child(property(Lucide::CircleDashed, "Status", status, cx))
            .child(property(Lucide::Flag, "Priority", priority, cx))
            .child(property(Lucide::CircleUser, "Owner", owner, cx))
            .child(property(Lucide::User, "Human only", human.into_any_element(), cx))
            .when(self.detail_agent, |d| d.child(property(Lucide::Bot, "Agent", self.agent_field(t, cx), cx)))
            .child(property(Lucide::Tag, "Tags", Input::new(&self.tags_input).small().into_any_element(), cx))
            .child(property(Lucide::Link, "Waits on", self.waits_field(&t.waits_on, t.waiting, cx), cx))
            .child(property(Lucide::ListChecks, "Steps", self.steps_field(cx), cx));
        // One level of subtasks (P-30): a task with subtasks has no parent, and a subtask has no subtasks.
        if t.children.1 == 0 {
            properties = properties.child(property(Lucide::CornerDownRight, "Parent", self.parent_field(t, cx), cx));
        }
        if t.parent.is_none() {
            properties = properties.child(property(Lucide::ListTree, "Subtasks", self.subtasks_field(&d, cx), cx));
        }
        if !d.blocks.is_empty() {
            let links = ref_links(d.blocks.iter().map(|b| (b.reference.as_str(), Some(b.status))), cx);
            properties = properties.child(property(Lucide::Hash, "Blocks", links, cx));
        }

        // The activity is a timeline: one avatar for each entry, on a line (G-78).
        // The activity is one timeline, oldest first: the changes, the log lines and the comments (G-84).
        // The second key keeps the order change, log line, comment for the entries with the same time.
        let mut entries: Vec<(i64, u8, AnyElement, AnyElement, Option<SharedString>)> = Vec::new();
        let now = now();
        for (i, change) in d.changes.iter().rev().enumerate() {
            let (name, actor_tooltip) = if change.actor_kind == HUMAN {
                (HUMAN, "Human".to_string())
            } else {
                (change.actor_name.as_str(), format!("Agent: {}", change.actor_name))
            };
            let mark = div().id(("change-avatar", i)).tooltip(tooltip_text(actor_tooltip)).child(avatar(name, 24.));
            let line = div().pt(px(3.)).text_sm().child(change.line(now));
            entries.push((change.created_at, 0, mark.into_any_element(), line.into_any_element(), None));
        }
        // The GUI only reads the work log; agents and the CLI write it (G-81).
        for entry in &d.logs {
            let author = if entry.author_kind == HUMAN { HUMAN } else { entry.author.as_str() };
            let tooltip =
                if entry.author_kind == HUMAN { "Human".to_string() } else { format!("Agent: {}", entry.author) };
            let mark =
                div().id(("log-avatar", entry.id as u64)).tooltip(tooltip_text(tooltip)).child(avatar(author, 24.));
            let muted = cx.theme().muted_foreground;
            let body = v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_1()
                        .text_xs()
                        .child(owner_chip(&entry.author, ("log-author", entry.id as u64)))
                        .child(div().text_color(muted).child("logged"))
                        .child(div().text_color(muted).child(format!("· {} ago", age(entry.created_at, now)))),
                )
                .child(div().w_full().text_sm().child(entry.body.clone()));
            entries.push((entry.created_at, 1, mark.into_any_element(), body.into_any_element(), None));
        }
        let open_id = question::open_question(&d).map(|q| q.id);
        for c in &d.comment_list {
            let question = c.kind == CommentKind::Question;
            let kind = match c.kind {
                CommentKind::Question => Some("asked"),
                CommentKind::Answer => Some("answered"),
                CommentKind::Note => None,
            };
            let editing = self.editing_comment == Some(c.id);
            let group = SharedString::from(format!("comment-{}", c.id));
            let mut header = h_flex()
                .gap_1()
                .text_xs()
                .child(owner_chip(&c.author, ("comment-author", c.id as u64)))
                .children(kind.map(|k| div().text_color(cx.theme().muted_foreground).child(k)))
                .child(div().text_color(cx.theme().muted_foreground).child(format!("· {} ago", age(c.created_at, now))))
                .when(c.edited_at.is_some(), |d| {
                    d.child(div().text_color(cx.theme().muted_foreground).child("(edited)"))
                })
                .when_some(c.note.as_ref(), |d, n| {
                    let state = if c.open_note() { "open" } else { "resolved" };
                    let place = format!("on {}:{} · round {} · {state}", n.path, n.lines(), n.round);
                    d.child(div().text_color(cx.theme().muted_foreground).truncate().child(place))
                });
            if c.kind == CommentKind::Note && !editing {
                let edit_id = c.id;
                let edit_body = c.body.clone();
                let delete_id = c.id;
                let confirmed = self.confirm_delete_comment == Some(c.id);
                header = header.child(div().flex_1()).child(
                    h_flex()
                        .gap_1()
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .child(Button::new(("edit-comment", c.id as u64)).label("Edit").ghost().xsmall().on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.start_edit_comment(edit_id, &edit_body, window, cx)
                            }),
                        ))
                        .child(
                            Button::new(("delete-comment", c.id as u64))
                                .label(if confirmed { "Click again to delete" } else { "Delete" })
                                .danger()
                                .when(!confirmed, |b| b.ghost())
                                .xsmall()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.delete_comment_clicked(delete_id, cx)),
                                ),
                        ),
                );
            }
            let mut body = v_flex().flex_1().min_w_0().gap_1().child(header);
            let open = open_id == Some(c.id);
            if editing {
                let id = c.id;
                body = body.child(
                    v_flex().gap_2().child(Textarea::new(&self.comment_edit)).child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("save-comment")
                                    .label("Save")
                                    .primary()
                                    .small()
                                    .on_click(cx.listener(move |this, _, _, cx| this.save_edit_comment(id, cx))),
                            )
                            .child(
                                Button::new("cancel-comment")
                                    .label("Cancel")
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| this.cancel_edit_comment(cx))),
                            ),
                    ),
                );
            } else if open {
                body = body.child(muted("Answer it at the top", cx));
            } else if question && !c.questions.is_empty() {
                let answer = kartaro_core::answer_of(&d.comment_list, c.id);
                body = body.child(question::render_answered(c, answer, cx));
            } else if c.kind == CommentKind::Answer && !c.answers.is_empty() {
                // The question above shows the selected options.
                body = body.child(muted("Sent the answer", cx));
            } else {
                if let Some(n) = &c.note {
                    body = body.child(quoted_line(n, cx));
                }
                let app = cx.weak_entity();
                let body_text = rich_text(format!("comment-body-{}", c.id), &c.body, app, cx);
                body = body.child(div().w_full().text_sm().child(body_text));
            }
            let author = if c.author_kind == HUMAN { HUMAN } else { c.author.as_str() };
            let mut mark = avatar(author, 24.);
            if question {
                let color = theme::question_color();
                mark = mark.bg(color).border_color(color).text_color(gpui::white());
            }
            let mark = div()
                .id(("comment-avatar", c.id as u64))
                .tooltip(tooltip_text(if c.author_kind == HUMAN {
                    "Human".to_string()
                } else {
                    format!("Agent: {}", c.author)
                }))
                .child(mark);
            entries.push((c.created_at, 2, mark.into_any_element(), body.into_any_element(), Some(group)));
        }
        entries.sort_by_key(|entry| (entry.0, entry.1));
        let line_color = cx.theme().border;
        let last = entries.len().saturating_sub(1);
        let mut activity = v_flex();
        for (i, (_, _, mark, body, group)) in entries.into_iter().enumerate() {
            activity = activity.child(
                h_flex()
                    .when_some(group, |d, g| d.group(g))
                    .items_stretch()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_none()
                            .items_center()
                            .child(mark)
                            .when(i < last, |d| d.child(div().w(px(1.)).flex_1().min_h(px(8.)).bg(line_color))),
                    )
                    .child(div().flex_1().min_w_0().when(i < last, |d| d.pb_4()).child(body)),
            );
        }
        if d.changes.is_empty() && d.comment_list.is_empty() && d.logs.is_empty() {
            activity = activity.child(muted("No activity yet", cx));
        }

        let created = format!("Created by {} · {} ago", t.created_by, age(t.created_at, now));
        let body = v_flex()
            .gap_4()
            .pb_2()
            // The agent waits for this answer, so it is the first thing in the dialog (G-121).
            .children(self.answer_form.clone().map(|form| {
                let color = theme::question_color();
                div()
                    .p_3()
                    .rounded(cx.theme().radius_lg)
                    .border_1()
                    .border_color(color.opacity(0.4))
                    .bg(color.opacity(0.06))
                    .child(form)
            }))
            .child(self.task_text(cx))
            .child(self.attachments_section(&d.attachments, cx))
            .child(v_flex().gap_2().child(section_label("Properties", cx)).child(properties))
            .children(self.queue_section(d.task.id, cx))
            .children(self.runs_section(&d, cx))
            .children(self.conversation_section(&d, cx))
            .child(
                v_flex()
                    .gap_3()
                    .child(section_label("Activity", cx))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(created))
                    .child(activity),
            );

        let root = v_flex()
            .id("detail")
            .key_context("TaskDialog")
            .track_focus(&self.task_focus)
            .on_key_down(cx.listener(Self::on_task_key));
        if !self.panel_visible(cx) {
            return root.child(body).into_any_element();
        }
        // The split task dialog: the task on the left, the code and the terminals on the right
        // (G-80, G-90). Each side scrolls alone. The user drags the divider to change the width
        // of the two sides, in the limits of `TASK_MIN_W` and `PANEL_MIN_W`.
        let code = self.render_detail_panel(window, cx);
        // `min_h_0` and `overflow_hidden` keep both sides as tall as the dialog (G-90).
        root.size_full()
            .min_h_0()
            .overflow_hidden()
            .child(
                h_resizable("detail-split")
                    .child(
                        resizable_panel()
                            .size(px(TASK_W - 48.))
                            .size_range(px(TASK_MIN_W)..px(TASK_MAX_W))
                            .fixed()
                            .child(
                                div().id("detail-task").size_full().min_h_0().overflow_y_scroll().pr_4().child(body),
                            ),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(PANEL_MIN_W)..Pixels::MAX)
                            .child(div().size_full().min_w_0().min_h_0().pl_4().pb_2().child(code)),
                    ),
            )
            .into_any_element()
    }

    /// The reply box and the actions of the task, under the dialog body. They do not scroll (G-121).
    pub(super) fn render_detail_footer(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return div().into_any_element();
        }
        let Some(d) = self.detail.clone() else { return div().into_any_element() };
        let t = &d.task;
        let review = t.status == Status::Review;
        // A delete of a parent also deletes its subtasks (P-30).
        let delete_label: SharedString = match (self.confirm_delete, t.children.1) {
            (false, _) => "Delete".into(),
            (true, 0) => "Click again to delete".into(),
            (true, 1) => "Click again to delete with 1 subtask".into(),
            (true, n) => format!("Click again to delete with {n} subtasks").into(),
        };
        let edited = self.fields_edited(cx);
        let mut actions = h_flex()
            .w_full()
            .gap_2()
            .child(
                Button::new("save")
                    .icon(IconName::Check)
                    .label("Save")
                    .small()
                    // In review, "Approve" is the one main action (G-121).
                    .map(|b| if review { b.outline() } else { b.primary() })
                    .disabled(!edited)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_detail(cx);
                    })),
            )
            .child(
                Button::new("delete")
                    .icon(IconName::Delete)
                    .label(delete_label)
                    .danger()
                    .when(!self.confirm_delete, |b| b.ghost())
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.delete_detail(window, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("send")
                    .label("Comment")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.send_reply(window, cx))),
            );
        if review {
            let approve_ref = t.reference.clone();
            let changes_ref = t.reference.clone();
            let branch = self.review_branches.contains_key(&t.id);
            actions = actions
                .child(
                    Button::new("request-changes-task")
                        .icon(gpui_kit_assets::IconName::MessageSquare)
                        .label("Request changes")
                        .outline()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_changes(&changes_ref, window, cx);
                        })),
                )
                .child(
                    Button::new("approve-task")
                        .icon(IconName::Check)
                        .label(if branch { "Approve and merge…" } else { "Approve" })
                        .primary()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.approve(&approve_ref, window, cx);
                        })),
                );
        }
        let weak = cx.weak_entity();
        let on_paste = move |item: &ClipboardItem, window: &mut Window, cx: &mut App| {
            if !has_file_payload(item) {
                return false;
            }
            let _ = weak.update(cx, |this, cx| this.paste_attachment(item, PasteTarget::Reply, window, cx));
            true
        };
        v_flex()
            .id("detail-reply")
            .w_full()
            .gap_2()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_attachments(paths, PasteTarget::Reply, window, cx);
            }))
            .child(Textarea::new(&self.reply).on_paste(on_paste))
            .child(actions)
            .into_any_element()
    }

    /// With the focus on the dialog body (not in a field), `j`/`k` and the up/down arrows select
    /// the next or the previous card of the column and show it.
    fn on_task_key(&mut self, ev: &KeyDownEvent, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if !self.task_focus.is_focused(window) || ev.keystroke.modifiers.modified() {
            return;
        }
        let (c, r) = self.cursor;
        // The columns can change after the key event, for example when a filter gives fewer columns.
        let Some(column) = self.columns.get(c) else { return };
        let row = match ev.keystroke.key.as_str() {
            "j" | "down" => (r + 1).min(column.len().saturating_sub(1)),
            "k" | "up" => r.saturating_sub(1),
            _ => return,
        };
        cx.stop_propagation();
        if row == r {
            return;
        }
        if self.has_unsaved_changes(cx) {
            let reference = column[row].reference.clone();
            self.open_discard(PendingDiscard::Switch(reference), window, cx);
        } else {
            self.select(c, row, window, cx);
        }
    }

    /// `true` when a field that "Save" writes differs from the value it was loaded with.
    fn fields_edited(&self, cx: &Context<Self>) -> bool {
        self.detail_baseline.as_ref().is_some_and(|base| {
            base.title.as_str() != &*self.title_input.read(cx).value()
                || base.parent.as_str() != self.parent_input.read(cx).value().trim()
                || base.description.as_str() != &*self.description.read(cx).value()
                || base.tags.as_str() != &*self.tags_input.read(cx).value()
                || base.waits.as_str() != &*self.waits_input.read(cx).value()
                || base.steps != self.steps
        })
    }

    /// `true` when a field of the open dialog differs from the value it was loaded with.
    /// The text of a reply, of a line note, of a comment in edit or of an answer form also counts.
    pub(super) fn has_unsaved_changes(&self, cx: &Context<Self>) -> bool {
        let reply = !self.reply.read(cx).value().trim().is_empty();
        // The edit box keeps its text after a cancel, so only a comment in edit counts.
        let comment = self.editing_comment.is_some() && !self.comment_edit.read(cx).value().trim().is_empty();
        let answer = self.answer_form.as_ref().is_some_and(|f| f.read(cx).has_text(cx));
        if self.detail_baseline.is_some() {
            return self.fields_edited(cx) || reply || comment || answer || self.has_note_text(cx);
        }
        if self.new_card.is_some() {
            return !self.title_input.read(cx).value().trim().is_empty()
                || !self.description.read(cx).value().trim().is_empty();
        }
        if let Some((name, key)) = &self.project_form {
            return [name, key].iter().any(|s| !s.read(cx).value().trim().is_empty());
        }
        self.plan_has_changes(cx) || self.schedule_has_changes(cx)
    }

    /// Puts a change of another writer in the fields that the user did not edit. An edited field
    /// keeps its text.
    fn sync_detail_fields(&mut self, t: &Task, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut base) = self.detail_baseline.clone() else { return };
        let mut fields = [
            (&self.title_input, &mut base.title, t.title.clone()),
            (&self.tags_input, &mut base.tags, t.tags.join(", ")),
            (&self.waits_input, &mut base.waits, t.waits_on.join(", ")),
            (&self.parent_input, &mut base.parent, t.parent.clone().unwrap_or_default()),
        ];
        for (input, base, new) in &mut fields {
            if **base != *new && input.read(cx).value().as_str() == base.as_str() {
                input.update(cx, |s, cx| s.set_value(new.clone(), window, cx));
                **base = new.clone();
            }
        }
        if base.description != t.description && self.description.read(cx).value().as_str() == base.description {
            self.description.update(cx, |s, cx| s.set_value(t.description.clone(), window, cx));
            base.description = t.description.clone();
        }
        if base.steps != t.steps && self.steps == base.steps {
            self.steps = t.steps.clone();
            base.steps = t.steps.clone();
        }
        self.detail_baseline = Some(base);
    }

    /// The baseline of the open task dialog fields.
    pub(super) fn baseline_from_fields(&self, cx: &Context<Self>) -> DetailBaseline {
        DetailBaseline {
            title: self.title_input.read(cx).value().to_string(),
            description: self.description.read(cx).value().to_string(),
            tags: self.tags_input.read(cx).value().to_string(),
            waits: self.waits_input.read(cx).value().to_string(),
            parent: self.parent_input.read(cx).value().trim().to_string(),
            steps: self.steps.clone(),
        }
    }

    /// The agent of the workflow for this card, and its options (P-41, P-44).
    fn agent_field(&self, t: &Task, cx: &mut Context<Self>) -> AnyElement {
        let choice = t.agent.clone().unwrap_or_default();
        self.card_picker.update(cx, |p, cx| p.sync(&choice, None, Some(&t.project), cx));
        self.card_picker.clone().into_any_element()
    }

    // --------------------------------------------------------- new card dialog

    // -------------------------------------------------------- comment editing

    fn start_edit_comment(&mut self, id: i64, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_comment = Some(id);
        self.confirm_delete_comment = None;
        self.comment_edit.update(cx, |s, cx| s.set_value(body.to_string(), window, cx));
        cx.notify();
    }

    fn cancel_edit_comment(&mut self, cx: &mut Context<Self>) {
        self.editing_comment = None;
        cx.notify();
    }

    fn save_edit_comment(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        let body = self.comment_edit.read(cx).value().trim().to_string();
        if self.write(cx, |svc| svc.update_comment(&Actor::Human, &reference, id, &body)) {
            self.editing_comment = None;
            cx.notify();
        }
    }

    fn delete_comment_clicked(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.confirm_delete_comment != Some(id) {
            self.confirm_delete_comment = Some(id);
            return cx.notify();
        }
        self.confirm_delete_comment = None;
        let Some(reference) = self.detail.as_ref().map(|d| d.task.reference.clone()) else { return };
        if self.write(cx, |svc| svc.delete_comment(&Actor::Human, &reference, id)) && self.editing_comment == Some(id) {
            self.editing_comment = None;
        }
    }

    // ----------------------------------------------------------------- shared

    /// The large title field and the description with Edit/Preview.
    fn task_text(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let preview = self.desc_preview;
        let desc = self.description.read(cx).value().to_string();
        let body = if preview {
            let inner = if desc.trim().is_empty() {
                div().text_sm().text_color(cx.theme().muted_foreground).child("No description.").into_any_element()
            } else {
                let app = cx.weak_entity();
                div().w_full().text_sm().child(rich_text("description-preview", &desc, app, cx)).into_any_element()
            };
            div().w_full().min_h(px(72.)).child(inner).into_any_element()
        } else {
            let weak = cx.weak_entity();
            let on_paste = move |item: &ClipboardItem, window: &mut Window, cx: &mut App| {
                if !has_file_payload(item) {
                    return false;
                }
                let _ = weak.update(cx, |this, cx| this.paste_attachment(item, PasteTarget::Description, window, cx));
                true
            };
            Textarea::new(&self.description).appearance(false).on_paste(on_paste).into_any_element()
        };
        v_flex()
            .id("detail-text")
            .gap_2()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_attachments(paths, PasteTarget::Description, window, cx);
            }))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    // The default line has the height of the text, so the font of Windows loses the end of a "g".
                    .child(
                        Input::new(&self.title_input)
                            .appearance(false)
                            .large()
                            .text_xl()
                            .line_height(gpui::relative(1.4))
                            .px_0(),
                    ),
            )
            .child(
                h_flex().child(
                    h_flex()
                        .p_0p5()
                        .gap_0p5()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .child(segment("desc-edit", "Edit", !preview, cx).on_click(cx.listener(|this, _, _, cx| {
                            this.desc_preview = false;
                            cx.notify();
                        })))
                        .child(segment("desc-preview", "Preview", preview, cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.desc_preview = true;
                                cx.notify();
                            },
                        ))),
                ),
            )
            .child(body)
    }
}
