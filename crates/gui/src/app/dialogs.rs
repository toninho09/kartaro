//! Modal dialogs. The board stays open behind them, and only one dialog is open at a time. Only the
//! question before a delete opens over another dialog.
//! Doc: docs/gui/settings/dialogs.md

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, KeyDownEvent, Keystroke, SharedString, Subscription, Window, div};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::kbd::Kbd;
use gpui_component::{ActiveTheme, Disableable, IconName, Sizable, h_flex, v_flex};

use kartaro_core::{AgentChoice, Autonomy, Status, Workflow, key_from_name, repo};

use super::autonomy::autonomy_cards;
use super::code::DIALOG_MARGIN;
use super::{KartaroApp, NewCardForm, Scope, section_label};
use crate::theme::px;

const SETTINGS_W: f32 = 820.;
const PROJECT_W: f32 = 400.;
const HELP_W: f32 = 560.;
pub(super) const CONFIRM_W: f32 = 400.;
pub(super) const TASK_W: f32 = 640.;

/// The action that the menu of the Done and Archived columns starts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColumnAction {
    /// Move the cards of Done to Archived.
    Archive,
    /// Delete the archived cards that the column shows.
    Delete,
    /// Delete all archived cards of the project.
    DeleteAll,
}

/// "1 card" or "4 cards".
pub(super) fn cards_text(count: usize) -> String {
    format!("{count} card{}", if count == 1 { "" } else { "s" })
}

struct HelpRow {
    keys: &'static [&'static str],
    desc: &'static str,
}

struct HelpSection {
    title: &'static str,
    rows: &'static [HelpRow],
}

/// The shortcut table of the help dialog. The doc `docs/gui.md` is the reference.
const HELP: &[HelpSection] = &[
    HelpSection {
        title: "Board",
        rows: &[
            HelpRow { keys: &["h j k l", "↑ ↓ ← →"], desc: "Move the selection" },
            HelpRow { keys: &["enter"], desc: "Open the task dialog" },
            HelpRow { keys: &["n"], desc: "Open the New card dialog (status todo)" },
            HelpRow { keys: &["/"], desc: "Focus the search box" },
            HelpRow { keys: &["m"], desc: "Palette with \"Move to …\" commands" },
            HelpRow { keys: &["i"], desc: "Show \"Waiting for me\"" },
            HelpRow { keys: &["r"], desc: "Show \"To review\"" },
            HelpRow { keys: &["u"], desc: "Show \"My tasks\"" },
            HelpRow { keys: &["a"], desc: "Show \"Agents\"" },
            HelpRow { keys: &["p"], desc: "Switch the project" },
            HelpRow { keys: &["secondary-1", "secondary-9"], desc: "Open the project 1 to 9 of the switcher" },
            HelpRow { keys: &["shift-a"], desc: "Approve the card in Review" },
            HelpRow { keys: &["shift-r"], desc: "Request changes on the card in Review" },
            HelpRow { keys: &["secondary-z"], desc: "Undo the last change" },
            HelpRow { keys: &["x"], desc: "Select or unselect the focused card" },
            HelpRow { keys: &["?"], desc: "Show this help" },
        ],
    },
    HelpSection {
        title: "Task dialog",
        rows: &[
            HelpRow { keys: &["j", "k", "up", "down"], desc: "Next or previous card of the same column" },
            HelpRow { keys: &["shift-a", "shift-r"], desc: "Approve, or request changes (card in Review)" },
            HelpRow { keys: &["escape"], desc: "Close the dialog" },
        ],
    },
    HelpSection {
        title: "Plan",
        rows: &[
            HelpRow { keys: &["up", "down", "left", "right"], desc: "Select a card" },
            HelpRow { keys: &["space"], desc: "Create the card or leave it out" },
            HelpRow { keys: &["enter"], desc: "Edit the card" },
            HelpRow { keys: &["escape"], desc: "Go back" },
        ],
    },
    HelpSection {
        title: "Palette",
        rows: &[
            HelpRow { keys: &["up", "down"], desc: "Select a command" },
            HelpRow { keys: &["enter"], desc: "Run the command" },
            HelpRow { keys: &["escape"], desc: "Close the palette" },
        ],
    },
    HelpSection {
        title: "General",
        rows: &[
            HelpRow { keys: &["secondary-k"], desc: "Command palette" },
            HelpRow { keys: &["secondary-/", "?"], desc: "Keyboard shortcuts" },
            HelpRow { keys: &["secondary-=", "secondary--"], desc: "Zoom in and out" },
            HelpRow { keys: &["secondary-0"], desc: "Normal size" },
            HelpRow { keys: &["secondary-1", "secondary-9"], desc: "Open the project 1 to 9" },
            HelpRow { keys: &["secondary-q"], desc: "Quit" },
        ],
    },
];

/// A key label as a `Kbd` tag. A string with spaces is a label as it is.
fn kbd(key: &'static str) -> Kbd {
    if key.contains(' ') {
        Kbd::label(key)
    } else {
        // `secondary` is cmd on macOS and ctrl on Linux.
        let os = crate::platform::OS;
        match Keystroke::parse_with_os(key, os) {
            Ok(stroke) => Kbd::new(stroke),
            Err(_) => Kbd::label(key),
        }
    }
}

/// Renders one part of a dialog (title, body or footer) from the app state.
pub(super) type PartFn = fn(&mut KartaroApp, &mut Window, &mut Context<KartaroApp>) -> AnyElement;

/// One part of a dialog. It renders again when the app changes.
struct DialogPart {
    app: Entity<KartaroApp>,
    part: PartFn,
    _sub: Subscription,
}

impl DialogPart {
    fn new(app: Entity<KartaroApp>, part: PartFn, cx: &mut Context<Self>) -> Self {
        let sub = cx.observe(&app, |_, _, cx| cx.notify());
        DialogPart { app, part, _sub: sub }
    }
}

impl Render for DialogPart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.part;
        self.app.update(cx, |app, cx| part(app, window, cx))
    }
}

/// The parts of a dialog.
pub(super) struct DialogSpec {
    pub width: f32,
    pub title: PartFn,
    pub body: PartFn,
    pub footer: Option<PartFn>,
}

/// The action that waits for the answer of the "Discard changes?" layer.
#[derive(Clone)]
pub(super) enum PendingDiscard {
    /// Close the dialog.
    Close,
    /// Show the card of the reference. The board can change while the question is open.
    Switch(String),
    /// Close the dialog, then open the task dialog of the reference. It comes from the socket.
    OpenTask(String),
    /// Close the dialog, then open the plan of a card: the plan and the project of the card.
    Plan(i64, i64),
    /// Close the dialog, then open the page of a member of the team.
    Member(i64),
    /// Open the merge dialog of the reference.
    Merge(String),
    /// Open the revert dialog of the reference.
    Revert(String),
    /// Move the card of the reference to Done and close the dialog.
    Approve(String),
    OpenDialog(fn(&mut KartaroApp, &mut Window, &mut Context<KartaroApp>)),
    /// Open the "New card" dialog: the status and the parent of a subtask.
    NewCard(Status, Option<String>),
    /// Open the issues of the project.
    Issues(String),
    /// Open "Plan with an agent" for the project.
    PlanGoal(String),
    /// Open the dialog that turns on the autonomous mode of the project.
    Coordinator(String),
    /// Open the dialog of a schedule: its ID, or the start of a new one.
    Schedule(Option<i64>, Option<i64>),
    /// Open the dialog of a saved filter from Settings: its name and its query.
    View(String, String),
    /// Open the dialog of a group from Settings: its name, or `None` for a new group.
    Group(Option<String>),
}

impl KartaroApp {
    /// Drops the connections of the page Integrations that run.
    fn cancel_connections(&mut self) {
        self.telegram.cancel();
        self.slack.cancel();
        self.ntfy.cancel();
    }

    /// The forms of the page Integrations of a Settings dialog that opens: empty.
    fn reset_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_connections();
        (self.telegram.error, self.slack.calls.error, self.slack.way) = (None, None, None);
        self.ntfy.error = None;
        let inputs = [
            &self.telegram_token_input,
            &self.slack_webhook_input,
            &self.slack_token_input,
            &self.slack_search_input,
            &self.ntfy_topic_input,
            &self.ntfy_token_input,
        ];
        for input in inputs {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    /// Opens a dialog. It first closes the open dialog: a dialog never opens on top of another one.
    /// When the dialog closes (any way), `dialog_closed` clears the dialog state.
    // "Settings" and "New project" are modal dialogs.
    pub(super) fn open_dialog(&mut self, spec: DialogSpec, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog_seq += 1;
        let seq = self.dialog_seq;
        self.cancel_connections();
        if window.has_active_dialog(cx) {
            window.close_all_dialogs(cx);
        }
        self.palette = None;
        self.switcher_open = false;
        let app = cx.entity();
        let part = |f: PartFn, cx: &mut Context<Self>| {
            let app = app.clone();
            cx.new(|cx| DialogPart::new(app, f, cx))
        };
        let title = part(spec.title, cx);
        let body = part(spec.body, cx);
        let footer = spec.footer.map(|f| part(f, cx));
        let weak = cx.entity().downgrade();
        body.update(cx, |_, cx| {
            cx.on_release(move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.dialog_closed(seq, cx));
            })
            .detach();
        });
        let width = spec.width;
        let cancel_app = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, window, cx| {
            // The task dialog with the code panel is wide and as tall as the window.
            let wide = cancel_app.upgrade().map(|a| a.read(cx).dialog_width(seq, width, window, cx));
            let dialog = match wide {
                Some(w) if w > width => {
                    let h = f32::from(window.viewport_size().height) / crate::theme::zoom() - 2. * DIALOG_MARGIN;
                    // The wide body does not go in the scroll area of the dialog: there it gets the
                    // height of its content. Its two sides scroll alone and keep the dialog height.
                    let body = body.clone();
                    dialog
                        .w(px(w))
                        .h(px(h))
                        .margin_top(px(DIALOG_MARGIN))
                        .title(title.clone())
                        .content(move |content, _, _| content.min_h_0().child(body.clone()))
                }
                _ => dialog.w(px(width)).title(title.clone()).child(body.clone()),
            };
            let dialog = match &footer {
                Some(f) => dialog.footer(f.clone()),
                None => dialog,
            };
            let app = cancel_app.clone();
            let ok_app = cancel_app.clone();
            dialog
                // Enter in a one-line field also confirms the dialog, and by default this closes it with no
                // question. The fields and the buttons that finish a dialog close it.
                // In the question "Discard changes?", Enter keeps editing.
                .on_ok(move |_, window, cx| {
                    let _ = ok_app.update(cx, |app, cx| {
                        if app.discard.is_some() {
                            app.keep_editing(window, cx);
                        }
                    });
                    false
                })
                .on_cancel(move |_, window, cx| app.update(cx, |app, cx| app.dialog_cancel(window, cx)).unwrap_or(true))
        });
    }

    /// Asks before a delete, or before the stop of a terminal. This dialog opens over the open dialog
    /// and does not change its state, so its fields stay after "Cancel". `run` deletes, after the question closes.
    pub(super) fn ask_delete(
        &mut self,
        heading: impl Into<SharedString>,
        note: impl Into<SharedString>,
        button: &'static str,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (heading, note) = (heading.into(), note.into());
        self.palette = None;
        self.switcher_open = false;
        let app = cx.entity().downgrade();
        // A second click during the close animation must not delete again.
        let run = Rc::new(Cell::new(Some(run)));
        // A menu gives the focus back after its click, so the dialog opens after it.
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, _, cx| {
                let (app, run) = (app.clone(), run.clone());
                let cancel = Button::new("ask-delete-cancel").label("Cancel").ghost().small();
                let delete = Button::new("ask-delete-confirm").label(button).danger().small();
                let delete = delete.on_click(move |_, window, cx| {
                    let Some(run) = run.take() else { return };
                    window.close_dialog(cx);
                    let _ = app.update(cx, |this, cx| run(this, window, cx));
                });
                let body = v_flex()
                    .gap_4()
                    .py_2()
                    .child(div().text_base().font_weight(FontWeight::MEDIUM).child(heading.clone()))
                    .child(div().text_sm().text_color(cx.theme().muted_foreground).child(note.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(cancel.on_click(|_, window, cx| window.close_dialog(cx)))
                            .child(delete),
                    );
                dialog.w(px(CONFIRM_W)).title("Confirm").child(body)
            });
        });
        cx.notify();
    }

    /// Clears the state of the dialog `seq` after it closes. A newer dialog keeps its state.
    fn dialog_closed(&mut self, seq: u64, cx: &mut Context<Self>) {
        if seq != self.dialog_seq {
            return;
        }
        self.clear_dialog_state();
        self.sync_terminal_visible(cx);
        cx.notify();
    }

    pub(super) fn clear_dialog_state(&mut self) {
        self.settings_open = false;
        self.settings_return = false;
        self.cancel_connections();
        self.detail = None;
        self.detail_baseline = None;
        self.code = None;
        self.discard = None;
        self.answer_form = None;
        self.new_card = None;
        self.project_form = None;
        self.project_folder = None;
        self.folder_git.reset();
        self.project_subs.clear();
        self.group_edit = None;
        self.merge_form = None;
        self.merge_branches_form = None;
        self.revert_form = None;
        self.request_form = None;
        self.issues_form = None;
        self.queue_form = None;
        self.goal_form = None;
        self.close_coordinator_start();
        self.schedule_form = None;
        self.delete_project = None;
        self.column_action = None;
        self.project_edit_key = None;
        self.editing_comment = None;
        self.key_suggestion.clear();
    }

    /// Asks before a new dialog replaces the current dialog.
    pub(super) fn prepare_dialog(
        &mut self,
        pending: PendingDiscard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            self.open_discard(pending, window, cx);
            return false;
        }
        self.clear_dialog_state();
        true
    }

    /// Called when the dialog asks to close (Esc, the close button, a click outside).
    /// It shows the "Discard changes?" layer when a field is edited and vetoes the close.
    pub(super) fn dialog_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.discard.is_some() {
            self.keep_editing(window, cx);
            return false;
        }
        // The large image of the code panel closes before the dialog.
        if self.close_code_image(cx) {
            return false;
        }
        self.save_open_limits(window, cx);
        if self.has_unsaved_changes(cx) {
            self.open_discard(PendingDiscard::Close, window, cx);
            return false;
        }
        true
    }

    /// Closes the dialog through the "Discard changes?" guard.
    // The guard asks before a close drops the text of a field.
    pub(super) fn try_close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_cancel(window, cx) {
            window.close_dialog(cx);
        }
    }

    /// Shows the "Discard changes?" layer for the action `pending`.
    // Esc or a click outside must not drop a changed text without a question.
    pub(super) fn open_discard(&mut self, pending: PendingDiscard, window: &mut Window, cx: &mut Context<Self>) {
        self.discard = Some(pending);
        self.discard_focus.focus(window, cx);
        cx.notify();
    }

    /// Hides the "Discard changes?" layer and puts the focus back in the dialog.
    pub(super) fn keep_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.discard = None;
        if self.settings_open {
            self.discard_focus.focus(window, cx);
        } else if self.detail.is_some() {
            self.task_focus.focus(window, cx);
        } else if self.new_card.is_some() {
            self.title_input.update(cx, |s, cx| s.focus(window, cx));
        } else if let Some((name, _)) = self.project_form.clone() {
            name.update(cx, |s, cx| s.focus(window, cx));
        } else if let Some(input) = self.merge_form.as_ref().map(|f| f.message.clone()) {
            input.update(cx, |s, cx| s.focus(window, cx));
        } else if let Some(input) = self.request_form.as_ref().map(|f| f.title.clone()) {
            input.update(cx, |s, cx| s.focus(window, cx));
        } else if let Some(input) = self.revert_form.as_ref().map(|f| f.reason.clone()) {
            input.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus_plan_goal(window, cx);
        }
        cx.notify();
    }

    /// Closes the dialog or shows the other card after the user discards the fields.
    pub(super) fn discard_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.discard.take() else { return };
        match pending {
            PendingDiscard::Close => window.close_dialog(cx),
            PendingDiscard::Switch(reference) => {
                match self.find_card(&reference) {
                    Some((col, row)) => self.select(col, row, window, cx),
                    None => self.error(format!("{reference} is not on the board now"), cx),
                }
                self.task_focus.focus(window, cx);
            }
            PendingDiscard::OpenTask(reference) => {
                window.close_dialog(cx);
                self.clear_dialog_state();
                let _ = self.open_reference(&reference, window, cx);
            }
            PendingDiscard::Plan(id, project_id) => {
                window.close_dialog(cx);
                self.clear_dialog_state();
                self.open_plan_of_card(id, project_id, window, cx);
            }
            PendingDiscard::Member(id) => {
                window.close_dialog(cx);
                self.clear_dialog_state();
                self.open_member(id, window, cx);
            }
            PendingDiscard::Merge(reference) => {
                self.clear_dialog_state();
                self.open_merge(&reference, window, cx);
            }
            PendingDiscard::Revert(reference) => {
                self.clear_dialog_state();
                self.open_revert(&reference, window, cx);
            }
            PendingDiscard::Approve(reference) => self.approve_task(&reference, window, cx),
            PendingDiscard::OpenDialog(open) => {
                self.clear_dialog_state();
                open(self, window, cx);
            }
            PendingDiscard::NewCard(status, parent) => {
                self.clear_dialog_state();
                self.open_new_card(status, parent, window, cx);
            }
            PendingDiscard::Issues(key) => {
                self.clear_dialog_state();
                self.open_issues(&key, window, cx);
            }
            PendingDiscard::PlanGoal(key) => {
                self.clear_dialog_state();
                self.open_plan_goal(&key, window, cx);
            }
            PendingDiscard::Coordinator(key) => {
                self.clear_dialog_state();
                self.open_coordinator_start(&key, window, cx);
                self.settings_return = true;
            }
            PendingDiscard::Schedule(id, at) => {
                self.clear_dialog_state();
                self.open_schedule(id, at, window, cx);
            }
            PendingDiscard::View(name, query) => {
                self.clear_dialog_state();
                self.settings_return = true;
                self.open_view_dialog(Some(name), query, window, cx);
            }
            PendingDiscard::Group(name) => {
                self.clear_dialog_state();
                self.settings_return = true;
                self.open_group_dialog(name, None, window, cx);
            }
        }
        cx.notify();
    }

    /// The "Discard changes?" layer. "Keep editing" is the default button; `Enter` keeps editing.
    pub(super) fn render_discard(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .id("discard")
            .track_focus(&self.discard_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "enter" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    this.keep_editing(window, cx);
                }
            }))
            .gap_4()
            .py_2()
            .child(div().text_base().font_weight(FontWeight::MEDIUM).child("Discard changes?"))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("The fields of this dialog have changes that are not saved."),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("discard-changes")
                            .label("Discard")
                            .danger()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.discard_changes(window, cx))),
                    )
                    .child(
                        Button::new("keep-editing")
                            .label("Keep editing")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.keep_editing(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Static dialog title.
    pub(super) fn title_part(text: &'static str) -> AnyElement {
        div().child(text).into_any_element()
    }

    /// Opens the dialog that renames the project `key`.
    pub(super) fn open_rename_project(
        &mut self,
        key: String,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_edit_key = Some(key);
        self.project_name_input.update(cx, |s, cx| s.set_value(name, window, cx));
        let spec = DialogSpec {
            width: PROJECT_W,
            title: |_, _, _| Self::title_part("Rename project"),
            body: |app, _, cx| app.render_rename_project(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    /// The body of the rename dialog: the name field and the buttons.
    pub(super) fn render_rename_project(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .gap_3()
            .py_1()
            .child(div().text_sm().child("Name"))
            .child(Input::new(&self.project_name_input))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("rename-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("rename-save")
                            .label("Save")
                            .primary()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.save_renamed_project(window, cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn save_renamed_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.project_edit_key.clone() else { return };
        let name = self.project_name_input.read(cx).value().trim().to_string();
        if self.write(cx, |svc| svc.rename_project(&key, &name)) {
            window.close_dialog(cx);
        }
    }

    /// Opens the confirmation of the action of the Done or Archived column.
    /// `count` is the number of cards that the action changes.
    pub(super) fn open_column_confirm(
        &mut self,
        action: ColumnAction,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The action changes only the cards that the human confirms, not the cards that come later.
        let references = match action {
            ColumnAction::Archive => self.done_references(),
            ColumnAction::Delete => {
                self.columns[Status::Archived.index()].iter().map(|t| t.reference.clone()).collect()
            }
            ColumnAction::DeleteAll => Vec::new(),
        };
        let count = if matches!(action, ColumnAction::DeleteAll) { count } else { references.len() };
        self.column_action = Some((action, count, references));
        let spec = DialogSpec {
            width: CONFIRM_W,
            title: |_, _, _| Self::title_part("Confirm"),
            body: |app, _, cx| app.render_column_confirm(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    /// The body of the confirmation dialog: the count, the effect and the buttons.
    pub(super) fn render_column_confirm(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((action, count, _)) = self.column_action else { return div().into_any_element() };
        let cards = cards_text(count);
        let (heading, note, button, danger) = match action {
            ColumnAction::Archive => {
                ("Archive the cards of Done?", format!("{cards} in Done. The cards go to Archived."), "Archive", false)
            }
            ColumnAction::Delete => (
                "Delete the archived cards that you see?",
                format!("{cards} in the column. This cannot be undone."),
                "Delete",
                true,
            ),
            ColumnAction::DeleteAll => (
                "Delete all archived cards?",
                format!("{cards} in Archived, also the cards that the column does not show. This cannot be undone."),
                "Delete all",
                true,
            ),
        };
        v_flex()
            .gap_4()
            .py_2()
            .child(div().text_base().font_weight(FontWeight::MEDIUM).child(heading))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(note))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("column-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, window, cx| window.close_dialog(cx))),
                    )
                    .child(
                        Button::new("column-confirm")
                            .label(button)
                            .when(danger, |b| b.danger())
                            .when(!danger, |b| b.primary())
                            .small()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let references = this.column_action.take().map(|(_, _, r)| r).unwrap_or_default();
                                match action {
                                    ColumnAction::Archive => this.archive_done(references, cx),
                                    ColumnAction::Delete => this.delete_archived_cards(references, cx),
                                    ColumnAction::DeleteAll => this.delete_all_archived(cx),
                                }
                                window.close_dialog(cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    /// Opens the keyboard shortcuts dialog.
    pub(super) fn open_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prepare_dialog(PendingDiscard::OpenDialog(Self::open_help), window, cx) {
            return;
        }
        let spec = DialogSpec {
            width: HELP_W,
            title: |_, _, _| Self::title_part("Keyboard shortcuts"),
            body: |app, _, cx| app.render_help(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    fn render_help(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut sections = v_flex().gap_3();
        for section in HELP {
            let mut list = v_flex().gap_1();
            for row in section.rows {
                let tags = row.keys.iter().map(|k| kbd(k)).collect::<Vec<_>>();
                list = list.child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(h_flex().w(px(150.)).flex_none().gap_1().children(tags))
                        .child(div().text_sm().text_color(muted).child(row.desc)),
                );
            }
            sections = sections.child(v_flex().gap_1().child(section_label(section.title, cx)).child(list));
        }
        let guide = Button::new("help-guide").label("Open the guide \"Getting started\"").outline().small().on_click(
            cx.listener(|this, _, window, cx| {
                this.try_close_dialog(window, cx);
                this.run_cmd(super::palette::Cmd::Guide, window, cx);
            }),
        );
        v_flex().gap_3().pb_2().child(h_flex().child(guide)).child(sections).into_any_element()
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prepare_dialog(PendingDiscard::OpenDialog(Self::open_settings), window, cx) {
            self.open_settings_dialog(window, cx);
        }
    }

    /// Opens Settings at the Agents page.
    pub(super) fn open_settings_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prepare_dialog(PendingDiscard::OpenDialog(Self::open_settings_agents), window, cx) {
            self.settings_page = super::settings::SettingsPage::Agents;
            self.open_settings_dialog(window, cx);
        }
    }

    /// Opens the settings dialog of the project `key`: only the pages Project, Workflow and Columns.
    /// The board does not change.
    pub(super) fn open_project_settings(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_dialog_state();
        self.project_edit_key = Some(key.to_string());
        self.settings_page = super::settings::SettingsPage::Project;
        self.open_settings_dialog(window, cx);
    }

    /// Shows why an agent cannot start and opens the settings where the human links the folder.
    pub(super) fn need_repo(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = project.to_string();
        if self.in_main(cx, move |app, window, cx| app.need_repo(&key, window, cx)) {
            return;
        }
        self.open_project_settings(project, window, cx);
        self.error("Link the repository folder first", cx);
    }

    /// Opens the Settings dialog at `settings_page`. A page that the board does not have gives General.
    pub(super) fn open_settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_return = false;
        self.reload_settings_lists();
        self.detail_baseline = None;
        self.discard = None;
        self.refresh_agents(cx);
        self.refresh_prompt_inputs(window, cx);
        self.refresh_command_inputs(window, cx);
        self.refresh_workflow_inputs(window, cx);
        self.refresh_memory_inputs(window, cx);
        self.refresh_server_inputs(window, cx);
        self.refresh_sandbox(window, cx);
        if let Some(name) = self.edited_project().map(|p| p.name.clone()) {
            self.project_name_input.update(cx, |s, cx| s.set_value(name, window, cx));
        }
        if let Some(p) = self.edited_project() {
            let limit = p.wip_limit.to_string();
            let (setup, setup_timeout) = (p.setup_command.clone(), p.setup_timeout_s.to_string());
            let instructions = p.instructions.clone();
            self.instructions_input.update(cx, |s, cx| s.set_value(instructions, window, cx));
            self.setup_command_input.update(cx, |s, cx| s.set_value(setup, window, cx));
            self.setup_timeout_input.update(cx, |s, cx| s.set_value(setup_timeout, window, cx));
            self.wip_limit_input.update(cx, |s, cx| s.set_value(limit, window, cx));
        }
        self.refresh_check_inputs(window, cx);
        self.refresh_alert_inputs(window, cx);
        self.reset_connections(window, cx);
        if self.settings_page == super::settings::SettingsPage::Integrations {
            self.check_git_logins(cx);
        }
        let q = self.config.gui.my_tasks_query.clone();
        self.my_tasks_input.update(cx, |s, cx| s.set_value(q, window, cx));
        let (font, idle) =
            (self.config.gui.terminal_font_size().to_string(), self.config.gui.terminal_idle().as_secs().to_string());
        self.terminal_font_input.update(cx, |s, cx| s.set_value(font, window, cx));
        self.terminal_idle_input.update(cx, |s, cx| s.set_value(idle, window, cx));
        let code_font = self.config.gui.code_font_size().to_string();
        self.code_font_input.update(cx, |s, cx| s.set_value(code_font, window, cx));
        if !self.settings_pages().contains(&self.settings_page) {
            self.settings_page = super::settings::SettingsPage::General;
        }
        if self.settings_page == super::settings::SettingsPage::Storage {
            self.refresh_storage(cx);
        }
        if self.settings_page == super::settings::SettingsPage::Log {
            self.watch_log(cx);
        }
        self.shortcut_recording = false;
        let spec = DialogSpec {
            width: SETTINGS_W,
            title: |app, _, _| match app.project_edit_key.as_ref().and(app.edited_project()) {
                Some(p) => div().child(format!("Settings of {}", p.name)).into_any_element(),
                None => Self::title_part("Settings"),
            },
            body: |app, _, cx| app.render_settings(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
    }

    /// Opens the task dialog of the selected card.
    pub(super) fn open_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
            if let Some(reference) = self.selected().map(|task| task.reference.clone()) {
                self.open_discard(PendingDiscard::OpenTask(reference), window, cx);
            }
            return;
        }
        if !self.load_detail(window, cx) {
            return;
        }
        self.open_detail_dialog(window, cx);
    }

    /// Opens the task dialog with the task in `self.detail`.
    pub(super) fn open_detail_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spec = DialogSpec {
            width: TASK_W,
            title: |app, _, cx| app.render_detail_title(cx),
            body: |app, window, cx| app.render_detail(window, cx),
            footer: Some(|app, _, cx| app.render_detail_footer(cx)),
        };
        self.open_dialog(spec, window, cx);
        self.code_seq = self.dialog_seq;
        // Focus the dialog body, not a field, so the arrow keys select other cards.
        self.task_focus.focus(window, cx);
        self.sync_terminal_visible(cx);
    }

    /// Opens the "New card" dialog. The status is the column of the card.
    /// Opens the "New card" dialog. `parent` makes the new card a subtask of that task.
    pub(super) fn open_new_card(
        &mut self,
        status: Status,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project().is_none() && parent.is_none() {
            return self.error("select a project first", cx);
        }
        if !self.prepare_dialog(PendingDiscard::NewCard(status, parent.clone()), window, cx) {
            return;
        }
        for input in [&self.tags_input, &self.waits_input] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.title_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.description.update(cx, |s, cx| s.set_value("", window, cx));
        self.desc_preview = false;
        let spec = DialogSpec {
            width: TASK_W,
            title: |app, _, _| {
                let text = match app.new_card.as_ref().and_then(|n| n.parent.as_deref()) {
                    Some(parent) => format!("New subtask of {parent}"),
                    None => format!("New card in {}", app.project().map(|p| p.name.as_str()).unwrap_or_default()),
                };
                div().child(SharedString::from(text)).into_any_element()
            },
            body: |app, _, cx| app.render_new_card(cx),
            footer: Some(|app, _, cx| app.render_new_card_footer(cx)),
        };
        self.open_dialog(spec, window, cx);
        // Set the state after `open_dialog`, which can close an old dialog.
        self.detail = None;
        self.detail_baseline = None;
        self.discard = None;
        self.new_card = Some(NewCardForm {
            status,
            priority: None,
            human: false,
            parent,
            error: None,
            project: String::new(),
            reviewers: None,
            workflow: None,
        });
        self.sync_new_card();
        self.title_input.update(cx, |s, cx| s.focus(window, cx));
    }

    pub(super) fn show_project_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prepare_dialog(PendingDiscard::OpenDialog(Self::show_project_form), window, cx) {
            return;
        }
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("For example Public API"));
        let key = cx.new(|cx| InputState::new(window, cx).placeholder("For example public-api"));
        let mut subs: Vec<Subscription> = Vec::new();
        // The key follows the name until the user types a different key.
        subs.push(cx.subscribe_in(&name, window, |this, input, ev: &InputEvent, window, cx| {
            if !matches!(ev, InputEvent::Change) {
                return;
            }
            let Some((_, key)) = &this.project_form else { return };
            let suggestion = key_from_name(&input.read(cx).value());
            let current = key.read(cx).value().to_string();
            if current.is_empty() || current == this.key_suggestion {
                key.update(cx, |s, cx| s.set_value(suggestion.clone(), window, cx));
            }
            this.key_suggestion = suggestion;
        }));
        for input in [&name, &key] {
            subs.push(cx.subscribe_in(input, window, |this, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.create_project(window, cx);
                }
            }));
        }
        let spec = DialogSpec {
            width: PROJECT_W,
            title: |_, _, _| Self::title_part("New project"),
            body: |app, _, cx| app.render_project_form(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        // Set the state after `open_dialog`, which can close an old dialog.
        self.project_subs = subs;
        self.project_form = Some((name.clone(), key));
        self.detail_baseline = None;
        self.discard = None;
        self.key_suggestion.clear();
        self.project_error = None;
        self.project_mode = None;
        self.project_skip = false;
        self.folder_git.reset();
        // `open_dialog` focuses the dialog. Focus the name input after it.
        name.update(cx, |s, cx| s.focus(window, cx));
    }

    fn create_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, key)) = &self.project_form else { return };
        // `Enter` in a field also comes here.
        if self.folder_git.blocks_create() {
            return;
        }
        let name = name.read(cx).value().trim().to_string();
        // An empty key comes from the name.
        let key = key.read(cx).value().trim().to_string();
        let key = if key.is_empty() { key_from_name(&name) } else { key };
        if name.is_empty() {
            self.project_error = Some("Enter a name.".into());
            return cx.notify();
        }
        let Some(mode) = self.project_mode else {
            self.project_error = Some("Select how the agents work.".into());
            return cx.notify();
        };
        let setup = self.config.autonomy_setup(mode, &AgentChoice::default());
        // The project and its link are one write: a bad link creates no project.
        let link = match self.project_folder.clone() {
            Some(dir) => match repo::identities(&dir).into_iter().next() {
                Some(id) => Some((id, dir)),
                None => {
                    self.project_error = Some(format!("cannot read the folder {}", dir.display()).into());
                    return cx.notify();
                }
            },
            None => None,
        };
        let created = self.try_write(cx, |svc| {
            let link = link.as_ref().map(|(id, dir)| (id.as_str(), Some(dir.as_path())));
            svc.create_project_with(&key, &name, link, &setup).map(|(p, _)| p)
        });
        match created {
            Ok(p) => {
                if self.project_skip && mode == Autonomy::Automatic {
                    let (can, _) = self.asking_agents(&Workflow::default().with_autonomy(&setup, true));
                    self.skip_permissions_of(&can, cx);
                }
                self.remember_page(cx);
                self.hide_terminal(cx);
                // The guide continues with the new project.
                if self.scope == Some(Scope::Guide) {
                    self.guide.project_id = Some(p.id);
                    self.current = Some(p.id);
                } else {
                    self.set_scope(Scope::Project(p.id));
                }
                self.reload(cx);
                window.close_dialog(cx);
            }
            Err(e) => {
                self.project_error = Some(e.to_string().into());
                cx.notify();
            }
        }
    }

    /// "Open a repository…" of the empty state: the "New project" dialog and its folder dialog.
    pub(super) fn open_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_project_form(window, cx);
        self.pick_project_folder(window, cx);
    }

    /// Opens the folder dialog for the "New project" dialog.
    fn pick_project_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.project_form.as_ref().map(|(name, _)| name.entity_id()) else { return };
        self.pick_folder(window, cx, move |this, dir, window, cx| {
            // The user can close the dialog while the folder dialog is open.
            let same = this.project_form.as_ref().is_some_and(|(name, _)| name.entity_id() == form);
            if same && !this.folder_git.committing() {
                this.name_from_folder(&dir, window, cx);
                this.project_folder = Some(dir.clone());
                this.project_error = None;
                this.read_folder_git(dir, cx);
                cx.notify();
            }
        });
    }

    /// The name and the key follow the folder until the user types a different text.
    fn name_from_folder(&mut self, dir: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, key)) = &self.project_form else { return };
        let old = self.project_folder.as_deref().map(folder_name).unwrap_or_default();
        let current = name.read(cx).value().trim().to_string();
        if !current.is_empty() && current != old {
            return;
        }
        let text = folder_name(dir);
        let suggestion = key_from_name(&text);
        let current_key = key.read(cx).value().to_string();
        if current_key.is_empty() || current_key == self.key_suggestion {
            key.update(cx, |s, cx| s.set_value(suggestion.clone(), window, cx));
        }
        name.update(cx, |s, cx| s.set_value(text, window, cx));
        self.key_suggestion = suggestion;
    }

    /// What the user must know about a preset before the project exists.
    fn autonomy_notes(&self, mode: Autonomy, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut notes = Vec::new();
        let mut skip = None;
        if mode != Autonomy::Off {
            if self.config.run_agents().is_empty() {
                notes.push("No agent CLI is connected. Connect one in Settings > Agents.".to_string());
            }
            if self.project_folder.is_none() {
                notes.push("The agents start after you link the repository.".to_string());
            }
        }
        if mode == Autonomy::Automatic {
            notes.push(
                "Code merges into the base branch with no look of a human. Kartaro does not push. The cost has no \
                 limit: set one in Settings → Budget."
                    .to_string(),
            );
            let setup = self.config.autonomy_setup(mode, &AgentChoice::default());
            let (can, cannot) = self.asking_agents(&Workflow::default().with_autonomy(&setup, true));
            if !cannot.is_empty() {
                let names = self.agent_names(&cannot);
                notes.push(format!("{names} can stop to ask for permissions. Permit them in the CLI."));
            }
            if !can.is_empty() {
                let label =
                    format!("Let {} run all commands with no question, in all the projects", self.agent_names(&can));
                skip = Some(Checkbox::new("project-skip").checked(self.project_skip).label(label).on_click(
                    cx.listener(|this, on: &bool, _, cx| {
                        this.project_skip = *on;
                        cx.notify();
                    }),
                ));
            }
        }
        v_flex()
            .gap_1p5()
            .pt_1()
            .children(notes.into_iter().map(|note| div().text_xs().text_color(muted).child(note)))
            .when_some(skip, |d, skip| {
                let text = "Without this permission, a card can stop and wait for you.";
                d.child(skip).child(div().text_xs().text_color(muted).child(text))
            })
            .into_any_element()
    }

    fn render_project_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        if let Some(confirm) = self.render_first_commit(cx) {
            return confirm;
        }
        let Some((name, key)) = &self.project_form else { return div().into_any_element() };
        let committing = self.folder_git.committing();
        let folder_git = self.render_folder_git(cx);
        let (muted_fg, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let field = |label: &'static str, help: &'static str, input: &Entity<InputState>| {
            v_flex()
                .gap_1()
                .child(div().text_sm().child(label))
                .child(Input::new(input))
                .child(div().text_xs().text_color(muted_fg).child(help))
        };
        let picked = self.project_folder.as_ref().map(|dir| SharedString::from(dir.display().to_string()));
        let folder = v_flex()
            .gap_1()
            .child(div().text_sm().child("Repository folder (optional)"))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .when(picked.is_none(), |d| d.text_color(muted_fg))
                            .child(picked.clone().unwrap_or_else(|| "No folder".into())),
                    )
                    .when(picked.is_some(), |row| {
                        let clear = Button::new("project-folder-clear").label("Clear").ghost().small();
                        row.child(clear.disabled(committing).on_click(cx.listener(|this, _, _, cx| {
                            this.project_folder = None;
                            this.project_error = None;
                            this.folder_git.reset();
                            cx.notify();
                        })))
                    })
                    .child(
                        Button::new("project-folder")
                            .icon(IconName::FolderOpen)
                            .label("Choose folder…")
                            .outline()
                            .small()
                            .disabled(committing)
                            .on_click(cx.listener(|this, _, window, cx| this.pick_project_folder(window, cx))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted_fg)
                    .child("Links the repository, so the agents that start in this folder find the project."),
            )
            .children(folder_git);
        v_flex()
            .gap_4()
            .child(field("Name", "The name in the sidebar.", name))
            .child(field(
                "Key",
                "Made from the name. You can change it. Task IDs use it, for example public-api#12.",
                key,
            ))
            .child(folder)
            .child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().child("How the agents work"))
                    .child(autonomy_cards(
                        self.project_mode,
                        true,
                        |this, mode, _, cx| {
                            this.project_mode = Some(mode);
                            this.project_error = None;
                            cx.notify();
                        },
                        cx,
                    ))
                    .children(self.project_mode.map(|mode| self.autonomy_notes(mode, cx))),
            )
            .children(
                self.project_error
                    .clone()
                    .map(|e| div().text_sm().text_color(crate::theme::text_color(danger, cx)).child(e)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("project-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("project-create")
                            .label("Create project")
                            .primary()
                            .small()
                            .disabled(committing)
                            .on_click(cx.listener(|this, _, window, cx| this.create_project(window, cx))),
                    ),
            )
            .into_any_element()
    }
}

/// The name of the last folder of `dir`, for example `kartaro` for `~/code/kartaro`.
fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
