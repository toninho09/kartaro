//! The merge queue in the board (P-67): the marks of the cards and the dialog for some selected cards.
//! Doc: docs/gui/task-dialog/other.md

use std::path::Path;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::{ActiveTheme, Disableable, Icon, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::merge::{self, MergeKind};
use kartaro_core::{Actor, MergeOrder, QueuedMerge, Status};

use super::dialogs::DialogSpec;
use super::merge::option_menu;
use super::{KartaroApp, section_label, tooltip_text};
use crate::theme;
use crate::theme::px;

const QUEUE_W: f32 = 480.;

/// A selected card that can go in the queue.
struct QueueCard {
    reference: String,
    title: String,
    branch: String,
    /// The commit when the dialog opened: the human approves this code.
    commit: Option<String>,
}

/// A selected card that goes in the merge queue.
enum QueueTarget {
    /// A card of a plan with one branch: the target is the branch of its plan (P-152).
    Plan { reference: String, commit: String },
    /// Other card: the target and the kind are from the dialog.
    Other { reference: String, order: MergeOrder },
}

/// The state of the dialog "Merge N cards".
pub(super) struct QueueForm {
    cards: Vec<QueueCard>,
    /// The number of selected cards that cannot merge.
    left_out: usize,
    targets: Vec<String>,
    target: String,
    kind: MergeKind,
    delete_branch: bool,
}

/// Why a queued card waits, for the mark and the task dialog.
fn queue_text(queue: &[QueuedMerge], q: &QueuedMerge) -> String {
    if !q.reason.is_empty() {
        return format!("Not merged: {}", q.reason);
    }
    if q.working {
        return format!("Merging into {}…", q.order.target);
    }
    let waits = |o: &&QueuedMerge| o.project == q.project && o.reason.is_empty();
    let place = queue.iter().filter(waits).position(|o| o.id == q.id).unwrap_or(0) + 1;
    format!("Merge queue: number {place}, into {}", q.order.target)
}

impl KartaroApp {
    fn queue_state(&self, task_id: i64, cx: &gpui::App) -> Option<(Icon, String)> {
        let q = self.merge_queue.iter().find(|q| q.task_id == task_id)?;
        let color = if q.reason.is_empty() { theme::hex(theme::ACCENT) } else { cx.theme().danger };
        Some((Icon::new(Lucide::GitMerge).xsmall().text_color(color), queue_text(&self.merge_queue, q)))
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
        let reference = self.merge_queue.iter().find(|q| q.task_id == task_id)?.reference.clone();
        let remove = Button::new("queue-remove").label("Remove from queue").outline().xsmall().on_click(cx.listener(
            move |this, _, _, cx| {
                this.write(cx, |svc| svc.unqueue_merge(&Actor::Human, &reference));
            },
        ));
        let row = h_flex().gap_2().text_sm().child(icon).child(div().flex_1().min_w_0().child(text)).child(remove);
        Some(v_flex().gap_2().child(section_label("Merge", cx)).child(row).into_any_element())
    }

    /// `true` when a card uses the merge queue of Kartaro, not a pull request (P-152).
    fn queues_locally(&self, project: &str, reference: &str) -> bool {
        self.request_name(project).is_none()
            || self.svc.shared_plan_branch_of(reference).or_log("read.shared_plan_branch").flatten().is_some()
    }

    /// `true` when a selected card has a branch to merge.
    pub(super) fn can_queue_selection(&self) -> bool {
        self.columns[Status::Review.index()]
            .iter()
            .filter(|t| self.queues_locally(&t.project, &t.reference))
            .any(|t| self.selection.contains(&t.id) && self.review_branches.contains_key(&t.id))
    }

    /// Opens the dialog that adds the selected cards to the merge queue.
    pub(super) fn open_queue_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mut cards, mut project) = (Vec::new(), None);
        for t in self.columns[Status::Review.index()].iter().filter(|t| self.selection.contains(&t.id)) {
            let Some(card) = self.review_branches.get(&t.id) else { continue };
            if !self.queues_locally(&t.project, &t.reference) {
                continue;
            }
            if project.get_or_insert_with(|| t.project.clone()) != &t.project {
                return self.error("Select the cards of one project to merge them", cx);
            }
            cards.push(QueueCard {
                reference: t.reference.clone(),
                title: t.title.clone(),
                branch: card.branch.clone(),
                commit: None,
            });
        }
        let Some(project) = project else { return };
        let Some(Some(repo)) = self.svc.repo_path(&project).or_log("read.repo_path") else {
            return self.error("The repository folder does not exist.", cx);
        };
        let wf = self.svc.workflow(&project).or_log("read.workflow").unwrap_or_default();
        let prefs = self.svc.merge_prefs(&project).or_log("read.merge_prefs").unwrap_or_default();
        let spec = DialogSpec {
            width: QUEUE_W,
            title: |_, _, _| div().child("Approve and add to the merge queue").into_any_element(),
            body: |app, _, cx| app.render_queue_dialog(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let branches: Vec<String> = cards.iter().map(|c| c.branch.clone()).collect();
        self.queue_form = Some(QueueForm {
            left_out: self.selection.len().saturating_sub(cards.len()),
            cards,
            targets: Vec::new(),
            target: String::new(),
            kind: wf.merge_kind,
            delete_branch: wf.delete_branch,
        });
        let work = cx.background_executor().spawn(async move { read_branches(&repo, &branches) });
        cx.spawn(async move |this, cx| {
            let (targets, current, commits) = work.await;
            let _ = this.update(cx, |this, cx| {
                // Another open of the dialog can have other cards.
                let same = |f: &&mut QueueForm| {
                    f.targets.is_empty() && f.cards.iter().map(|c| &c.branch).eq(commits.iter().map(|(b, _)| b))
                };
                let Some(form) = this.queue_form.as_mut().filter(same) else { return };
                for (card, (_, commit)) in form.cards.iter_mut().zip(commits) {
                    card.commit = commit;
                }
                form.target = merge::default_target(&targets, &prefs.target, current);
                form.targets = targets;
                cx.notify();
            });
        })
        .detach();
    }

    fn add_to_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.queue_form else { return };
        let pending: Vec<QueueTarget> = form
            .cards
            .iter()
            .filter_map(|c| {
                let commit = c.commit.clone()?;
                let plan =
                    self.svc.shared_plan_branch_of(&c.reference).or_log("read.shared_plan_branch").flatten().is_some();
                if plan {
                    return Some(QueueTarget::Plan { reference: c.reference.clone(), commit });
                }
                let order = MergeOrder {
                    target: form.target.clone(),
                    kind: form.kind,
                    message: merge::message(&c.title, &c.reference),
                    delete_branch: form.delete_branch,
                    branch_commit: commit,
                };
                Some(QueueTarget::Other { reference: c.reference.clone(), order })
            })
            .collect();
        let mut added = 0;
        for item in &pending {
            let (reference, ok) = match item {
                QueueTarget::Plan { reference, commit } => {
                    (reference, self.write(cx, |svc| svc.queue_plan_card(&Actor::Human, reference, commit)))
                }
                QueueTarget::Other { reference, order } => {
                    (reference, self.write(cx, |svc| svc.queue_merge(&Actor::Human, reference, order)))
                }
            };
            // Each error shows, and the other cards go in the queue. The dialog keeps only the cards with an error.
            if ok {
                added += 1;
                if let Some(form) = &mut self.queue_form {
                    form.cards.retain(|c| c.reference != *reference);
                }
            }
        }
        if added == pending.len() {
            self.notice(format!("Added {} to the merge queue", super::merge::count(added, "card")), cx);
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
        let kinds = [("Merge commit", MergeKind::Merge), ("Squash", MergeKind::Squash)];
        let kind = h_flex().gap_1p5().children(kinds.into_iter().enumerate().map(|(i, (label, kind))| {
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
        let rows = form.cards.iter().map(|c| {
            h_flex()
                .gap_2()
                .text_sm()
                .child(div().flex_none().text_color(muted).child(c.reference.clone()))
                .child(div().flex_1().min_w_0().truncate().child(crate::app::widgets::plain_title(&c.title)))
                .when(!form.targets.is_empty() && c.commit.is_none(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(crate::theme::text_color(cx.theme().danger, cx))
                            .child("no branch"),
                    )
                })
        });
        let count = form.cards.iter().filter(|c| c.commit.is_some()).count();
        let left_out = (form.left_out > 0).then(|| {
            small(format!("{} not in Review with a branch: left out", super::merge::count(form.left_out, "card")))
        });
        let text = "The cards merge one after the other, in this order. A card with a conflict or a failed check goes back to Todo, and the queue continues.";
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
            .child(small(text.into()))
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
                                super::merge::count(count, "card")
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

/// The possible targets, the open branch of the repository, and the commit of each branch.
type Branches = (Vec<String>, Option<String>, Vec<(String, Option<String>)>);

fn read_branches(repo: &Path, branches: &[String]) -> Branches {
    let commits = branches.iter().map(|b| (b.clone(), merge::branch_commit(repo, b))).collect();
    (merge::targets(repo), merge::current_branch(repo), commits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_has_the_place_in_the_queue_of_the_project() {
        let q = |id, project: &str, working, reason: &str| QueuedMerge {
            id,
            task_id: id,
            reference: format!("{project}#{id}"),
            project: project.into(),
            order: MergeOrder {
                target: "main".into(),
                kind: MergeKind::Merge,
                message: "m".into(),
                delete_branch: true,
                branch_commit: "c".into(),
            },
            working,
            reason: reason.into(),
            approved_by: String::new(),
        };
        let queue = [q(1, "api", true, ""), q(2, "web", false, ""), q(3, "api", false, "x"), q(4, "api", false, "")];
        let text: Vec<_> = queue.iter().map(|q| queue_text(&queue, q)).collect();
        let place = |n| format!("Merge queue: number {n}, into main");
        assert_eq!(text, ["Merging into main…".to_string(), place(1), "Not merged: x".into(), place(2)]);
    }
}
