//! The merge queue in the board (P-67): the marks of the cards and the dialog for some selected cards.

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::marks::queue_text;
use kartaro_app::merge::KINDS;
use kartaro_app::queue::{self, QUEUE_TEXT, QueueCard, QueueStart};
use kartaro_core::merge::MergeKind;
use kartaro_core::{Actor, MergeOrder, Status, Task};

use super::dialogs::DialogSpec;
use super::merge::option_menu;
use super::{KartaroApp, section_label, tooltip_text};
use crate::theme;
use crate::theme::px;

const QUEUE_W: f32 = 480.;

/// The state of the dialog "Merge N cards".
pub(super) struct QueueForm {
    /// Each open of the dialog has its own mark, thus an old result does not go in a new form.
    mark: Arc<()>,
    /// The cards, with the commit when the dialog opened: the human approves this code.
    cards: Vec<(QueueCard, Option<String>)>,
    /// The number of selected cards that cannot merge.
    left_out: usize,
    targets: Vec<String>,
    target: String,
    kind: MergeKind,
    delete_branch: bool,
}

impl KartaroApp {
    fn queue_state(&self, task_id: i64, cx: &gpui::App) -> Option<(Icon, String)> {
        let q = self.runs.merge_queue.iter().find(|q| q.task_id == task_id)?;
        let color = if q.reason.is_empty() { theme::hex(theme::ACCENT) } else { cx.theme().danger };
        Some((Icon::new(Lucide::GitMerge).xsmall().text_color(color), queue_text(&self.runs.merge_queue, q)))
    }

    /// The mark of a card in the merge queue.
    pub(super) fn queue_mark(&self, task_id: i64, cx: &gpui::App) -> Option<AnyElement> {
        let (icon, text) = self.queue_state(task_id, cx)?;
        let mark = div().id(("card-queue", task_id as u64)).flex_none().tooltip(tooltip_text(text)).child(icon);
        Some(mark.into_any_element())
    }

    /// The place in the merge queue, with "Remove from queue", for the task dialog.
    pub(super) fn queue_section(&self, task_id: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (icon, text) = self.queue_state(task_id, cx)?;
        let reference = self.runs.merge_queue.iter().find(|q| q.task_id == task_id)?.reference.clone();
        let remove = Button::new("queue-remove").label("Remove from queue").outline().xsmall().on_click(cx.listener(
            move |this, _, _, cx| {
                this.write(cx, |svc| svc.unqueue_merge(&Actor::Human, &reference));
            },
        ));
        let row = h_flex().gap_2().text_sm().child(icon).child(div().flex_1().min_w_0().child(text)).child(remove);
        Some(v_flex().gap_2().child(section_label("Merge", cx)).child(row).into_any_element())
    }

    /// `true` when a selected card has a branch to merge.
    pub(super) fn can_queue_selection(&self) -> bool {
        self.board.columns[Status::Review.index()]
            .iter()
            .filter(|t| self.request_name(&t.project).is_none())
            .any(|t| self.selection.contains(&t.id) && self.runs.branches.contains_key(&t.id))
    }

    /// Opens the dialog that adds the selected cards to the merge queue.
    pub(super) fn open_queue_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let review = &self.board.columns[Status::Review.index()];
        let selected: Vec<Task> = review.iter().filter(|t| self.selection.contains(&t.id)).cloned().collect();
        let mut start = match QueueStart::new(&self.svc, &selected) {
            Ok(Some(start)) => start,
            Ok(None) => return,
            Err(e) => return self.error(e.to_string(), cx),
        };
        start.left_out = self.selection.len().saturating_sub(start.cards.len());
        let spec = DialogSpec {
            width: QUEUE_W,
            title: |_, _, _| div().child("Approve and add to the merge queue").into_any_element(),
            body: |app, _, cx| app.render_queue_dialog(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let mark = Arc::new(());
        self.queue_form = Some(QueueForm {
            mark: mark.clone(),
            left_out: start.left_out,
            cards: start.cards.iter().map(|c| (c.clone(), None)).collect(),
            targets: Vec::new(),
            target: String::new(),
            kind: start.prefs.kind,
            delete_branch: true,
        });
        let work = cx.background_executor().spawn(async move { start.branches() });
        cx.spawn(async move |this, cx| {
            let branches = work.await;
            let _ = this.update(cx, |this, cx| {
                // Another open of the dialog can have other cards.
                let Some(form) = this.queue_form.as_mut().filter(|f| Arc::ptr_eq(&f.mark, &mark)) else { return };
                for ((_, own), commit) in form.cards.iter_mut().zip(branches.commits) {
                    *own = commit;
                }
                form.target = branches.first;
                form.targets = branches.targets;
                cx.notify();
            });
        })
        .detach();
    }

    fn add_to_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.queue_form else { return };
        let orders: Vec<(String, MergeOrder)> = form
            .cards
            .iter()
            .filter_map(|(card, commit)| {
                let order = queue::order(card, commit.clone()?, &form.target, form.kind, form.delete_branch);
                Some((card.reference.clone(), order))
            })
            .collect();
        let mut added = 0;
        for (reference, order) in &orders {
            // Each error shows, and the other cards go in the queue. The dialog keeps only the cards with an error.
            if self.write(cx, |svc| svc.queue_merge(&Actor::Human, reference, order)) {
                added += 1;
                if let Some(form) = &mut self.queue_form {
                    form.cards.retain(|(c, _)| c.reference != *reference);
                }
            }
        }
        if added == orders.len() {
            self.notice(format!("Added {} to the merge queue", kartaro_app::text::count(added, "card")), cx);
            window.close_dialog(cx);
            self.clear_selection(cx);
        }
    }

    fn render_queue_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.queue_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let small = |text: String| div().text_xs().text_color(muted).child(text);
        let options = form.targets.iter().map(|b| (b.clone(), b.clone())).collect();
        let target = option_menu(
            "queue-target",
            Lucide::GitBranch,
            form.target.clone(),
            options,
            form.target.clone(),
            |this, target, _, cx| {
                if let Some(form) = &mut this.queue_form {
                    form.target = target;
                    cx.notify();
                }
            },
            cx,
        );
        let kind = h_flex().gap_1p5().children(KINDS.into_iter().enumerate().map(|(i, (kind, label, _))| {
            let button = Button::new(("queue-kind", i)).label(label).small();
            let button = if form.kind == kind { button.primary() } else { button.outline() };
            button.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.queue_form {
                    form.kind = kind;
                    cx.notify();
                }
            }))
        }));
        let delete = Checkbox::new("queue-delete").label("Delete the branches").checked(form.delete_branch).on_click(
            cx.listener(|this, on: &bool, _, cx| {
                if let Some(form) = &mut this.queue_form {
                    form.delete_branch = *on;
                    cx.notify();
                }
            }),
        );
        let rows = form.cards.iter().map(|(c, commit)| {
            h_flex()
                .gap_2()
                .text_sm()
                .child(div().flex_none().text_color(muted).child(c.reference.clone()))
                .child(div().flex_1().min_w_0().truncate().child(kartaro_app::text::plain_title(&c.title)))
                .when(!form.targets.is_empty() && commit.is_none(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(crate::theme::text_color(cx.theme().danger, cx))
                            .child("no branch"),
                    )
                })
        });
        let count = form.cards.iter().filter(|(_, commit)| commit.is_some()).count();
        let left_out = (form.left_out > 0).then(|| {
            small(format!("{} not in Review with a branch: left out", kartaro_app::text::count(form.left_out, "card")))
        });
        v_flex()
            .gap_4()
            .py_1()
            .child(
                v_flex()
                    .id("queue-cards")
                    .gap_1()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .children(rows)
                    .children(left_out),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Merge into"))
                    .child(target),
            )
            .child(v_flex().gap_1p5().child(section_label("Type", cx)).child(kind))
            .child(delete)
            .child(small(QUEUE_TEXT.into()))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("queue-cancel")
                            .label("Cancel")
                            .outline()
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx))),
                    )
                    .child(
                        Button::new("queue-add")
                            .label(SharedString::from(format!(
                                "Approve and merge {}",
                                kartaro_app::text::count(count, "card")
                            )))
                            .icon(Lucide::GitMerge)
                            .primary()
                            .small()
                            .disabled(count == 0 || form.target.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.add_to_queue(window, cx))),
                    ),
            )
            .into_any_element()
    }
}
