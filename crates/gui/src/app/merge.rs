//! The merge dialog of a card in review (P-34, G-108).

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::merge::{self, MergeKind, Merged, Preview};
use kartaro_core::{Actor, CardBranch, Concurrency, RuleKind, Status, TaskUpdate};

use super::dialogs::{DialogSpec, PendingDiscard};
use super::{KartaroApp, section_label};
use crate::theme;
use crate::theme::px;

const MERGE_W: f32 = 520.;
/// The conflict files that the dialog shows.
const CONFLICTS_SHOWN: usize = 8;

/// The state of the merge dialog.
pub(super) struct MergeForm {
    reference: String,
    repo: PathBuf,
    card: CardBranch,
    /// The branches that can be the target.
    targets: Vec<String>,
    target: String,
    kind: MergeKind,
    message: Entity<InputState>,
    delete_branch: bool,
    /// The branch that the next worktrees start at, when the project uses worktrees.
    base: Option<String>,
    /// `true` when the workflow starts an agent for a card that goes back to Todo.
    changes_rule: bool,
    /// `None` while git calculates.
    preview: Option<Result<Preview, String>>,
    /// The merge is in progress.
    busy: bool,
    /// The number of the last calculation. An older result is not shown.
    seq: u64,
}

/// A button with a menu. Each option has a label and a value.
pub(super) fn option_menu(
    id: &'static str,
    icon: Lucide,
    label: String,
    options: Vec<(String, String)>,
    current: String,
    on_pick: fn(&mut KartaroApp, String, &mut Window, &mut Context<KartaroApp>),
    cx: &mut Context<KartaroApp>,
) -> AnyElement {
    let weak = cx.entity().downgrade();
    Button::new(id)
        .child(
            h_flex()
                .gap_2()
                .child(Icon::new(icon).xsmall())
                .child(label)
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        )
        .outline()
        .small()
        .dropdown_menu(move |menu, _, _| {
            let mut menu = menu.scrollable(true).max_h(px(320.));
            for (label, value) in options.clone() {
                let weak = weak.clone();
                let item = PopupMenuItem::new(label).checked(value == current);
                menu = menu.item(item.on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| on_pick(this, value.clone(), window, cx));
                }));
            }
            menu
        })
        .into_any_element()
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

impl KartaroApp {
    /// "Approve" of a card: a card with a branch opens the merge dialog, another card goes to Done.
    pub(super) fn approve(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(task) = self.svc.task(reference) else { return };
        // Read the branch again: the board can be older than the database.
        let branch = self.svc.review_branches().ok().and_then(|mut list| list.remove(&task.id));
        if branch.is_none() {
            return self.approve_task(reference, window, cx);
        }
        if self.prepare_dialog(PendingDiscard::Merge(reference.to_string()), window, cx) {
            self.open_merge(reference, window, cx);
        }
    }

    pub(super) fn open_merge(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(task) = self.svc.task(reference) else { return };
        let Some(card) = self.svc.review_branches().ok().and_then(|mut list| list.remove(&task.id)) else { return };
        let project = task.project.clone();
        let Ok(Some(repo)) = self.svc.repo_path(&project) else {
            return self.error("The repository folder does not exist.", cx);
        };
        let prefs = self.svc.merge_prefs(&project).unwrap_or_default();
        let wf = self.svc.workflow(&project).unwrap_or_default();
        let targets = merge::targets(&repo);
        let current = merge::current_branch(&repo);
        let target = Some(prefs.target)
            .filter(|t| targets.contains(t))
            .or_else(|| current.clone().filter(|t| targets.contains(t)))
            .or_else(|| targets.first().cloned())
            .unwrap_or_default();
        let base = if wf.base_branch.is_empty() { current } else { Some(wf.base_branch.clone()) };
        let message = format!("{} ({reference})", task.title);
        let message = cx.new(|cx| InputState::new(window, cx).default_value(message));
        let spec = DialogSpec {
            width: MERGE_W,
            title: |_, _, _| div().child("Approve and merge").into_any_element(),
            body: |app, _, cx| app.render_merge(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        self.merge_form = Some(MergeForm {
            reference: reference.to_string(),
            repo,
            card,
            targets,
            target,
            kind: prefs.kind,
            message,
            delete_branch: true,
            base: base.filter(|_| wf.concurrency == Concurrency::Worktree),
            changes_rule: wf.rule(RuleKind::Changes).enabled,
            preview: None,
            busy: false,
            seq: 0,
        });
        self.preview_merge(cx);
    }

    /// Calculates the merge on a background thread.
    fn preview_merge(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.merge_form else { return };
        form.seq += 1;
        form.preview = None;
        cx.notify();
        let (seq, reference) = (form.seq, form.reference.clone());
        if let Err(e) = self.svc.can_merge(&reference) {
            form.preview = Some(Err(e.to_string()));
            return;
        }
        let (repo, card, target) = (form.repo.clone(), form.card.clone(), form.target.clone());
        let work = cx.background_executor().spawn(async move { check(&repo, &card, &target) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.merge_form.as_mut().filter(|f| f.seq == seq && f.reference == reference) {
                    form.preview = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Merges on a background thread, then moves the card to Done.
    fn run_merge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.merge_form.as_mut().filter(|f| !f.busy) else { return };
        let reference = form.reference.clone();
        if let Err(e) = self.svc.can_merge(&reference) {
            return self.error(e.to_string(), cx);
        }
        form.busy = true;
        cx.notify();
        let (repo, card, target, kind) = (form.repo.clone(), form.card.clone(), form.target.clone(), form.kind);
        let (message, delete) = (form.message.read(cx).value().to_string(), form.delete_branch);
        let work = cx.background_executor().spawn(async move {
            check(&repo, &card, &target)?;
            merge::merge(&repo, &card.branch, &target, kind, &message).map_err(|e| e.to_string())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| this.finish_merge(&reference, result, delete, window, cx));
        })
        .detach();
    }

    fn finish_merge(
        &mut self,
        reference: &str,
        result: Result<Merged, String>,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The user can close the dialog during the merge. The card must go to Done all the same.
        let open = self.merge_form.as_ref().is_some_and(|f| f.reference == reference);
        let saved = match result {
            Ok(merged) => {
                let saved =
                    self.write(cx, |svc| svc.finish_merge(&Actor::Human, reference, &merged, delete).map(|_| ()));
                if saved {
                    self.notice(format!("Merged {reference} into {}", merged.target), cx);
                }
                saved
            }
            Err(e) => {
                self.error(e, cx);
                false
            }
        };
        if saved {
            if open {
                window.close_dialog(cx);
            }
            if self.review_count() == Some(0) {
                self.celebrate(cx);
            }
        } else if open {
            if let Some(form) = &mut self.merge_form {
                form.busy = false;
            }
            self.preview_merge(cx);
        }
    }

    /// Sends the card back to Todo with a comment about the conflict.
    fn send_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.merge_form else { return };
        let Some(Ok(p)) = &form.preview else { return };
        let reference = form.reference.clone();
        let comment = Some(merge::conflict_comment(&form.target, &p.conflicts));
        let up = TaskUpdate { status: Some(Status::Todo), comment, ..Default::default() };
        if self.move_task_with(&reference, up, cx) {
            window.close_dialog(cx);
        }
    }

    fn render_merge(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(form) = &self.merge_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let small = |text: String| div().text_xs().text_color(muted).child(text);

        let options = form.targets.iter().map(|b| (b.clone(), b.clone())).collect();
        let target = option_menu(
            "merge-target",
            Lucide::GitBranch,
            form.target.clone(),
            options,
            form.target.clone(),
            |this, target, _, cx| {
                if let Some(form) = this.merge_form.as_mut().filter(|f| !f.busy) {
                    form.target = target;
                    this.preview_merge(cx);
                }
            },
            cx,
        );
        let branches = h_flex()
            .gap_2()
            .flex_wrap()
            .child(div().text_sm().font_family(cx.theme().mono_font_family.clone()).child(form.card.branch.clone()))
            .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
            .child(target);

        let kinds = [("Merge commit", MergeKind::Merge), ("Squash", MergeKind::Squash)];
        let kind = h_flex().gap_1p5().children(kinds.into_iter().enumerate().map(|(i, (label, kind))| {
            let picked = form.kind == kind;
            Button::new(("merge-kind", i))
                .label(label)
                .small()
                .when(picked, |b| b.primary())
                .when(!picked, |b| b.outline())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(form) = &mut this.merge_form {
                        form.kind = kind;
                        cx.notify();
                    }
                }))
        }));
        let kind_text = match form.kind {
            MergeKind::Merge => "Keeps the commits of the branch and adds a merge commit.",
            MergeKind::Squash => "Puts all the changes in one commit.",
        };

        let line = |icon: Icon, color: gpui::Hsla, text: SharedString| {
            h_flex()
                .gap_2()
                .items_start()
                .child(icon.small().flex_none().text_color(color))
                .child(div().flex_1().min_w_0().text_sm().child(text))
        };
        let green = theme::hex(theme::GREEN);
        let mut summary = v_flex().gap_1().p_3().rounded(cx.theme().radius).bg(cx.theme().muted.opacity(0.5));
        let mut ready = false;
        let mut conflict = false;
        match &form.preview {
            None => summary = summary.child(line(Lucide::Clock.into(), muted, "Calculating the merge…".into())),
            Some(Err(e)) => summary = summary.child(line(IconName::TriangleAlert.into(), danger, e.clone().into())),
            Some(Ok(p)) if !p.conflicts.is_empty() => {
                conflict = true;
                let text = format!("Conflict with {} in {}", form.target, count(p.conflicts.len(), "file"));
                summary = summary.child(line(IconName::TriangleAlert.into(), danger, text.into()));
                for file in p.conflicts.iter().take(CONFLICTS_SHOWN) {
                    summary = summary.child(small(file.clone()).pl_6().truncate());
                }
                if p.conflicts.len() > CONFLICTS_SHOWN {
                    let more = p.conflicts.len() - CONFLICTS_SHOWN;
                    summary = summary.child(small(format!("and {more} more")).pl_6());
                }
                let next = if form.changes_rule {
                    "Nothing changed. The card can go back to Todo, and the workflow starts the agent."
                } else {
                    "Nothing changed. The card can go back to Todo, but the stage \"Changes\" is off: no agent starts."
                };
                summary = summary.child(small(next.into()).pl_6().pt_1());
            }
            Some(Ok(p)) if p.merged => {
                ready = true;
                let text = format!("{} already has all the code of this branch.", form.target);
                summary = summary.child(line(IconName::CircleCheck.into(), green, text.into()));
            }
            Some(Ok(p)) => {
                ready = true;
                let text = format!(
                    "No conflict. {}, {}, +{} −{}",
                    count(p.commits, "commit"),
                    count(p.files, "file"),
                    p.added,
                    p.removed
                );
                summary = summary.child(line(IconName::CircleCheck.into(), green, text.into()));
            }
        }
        let other_base = form.base.as_ref().filter(|b| **b != form.target).map(|base| {
            let text = format!("New worktrees start at {base}. The cards that wait for this one do not start yet.");
            line(IconName::TriangleAlert.into(), theme::question_color(), text.into())
        });

        let delete = Checkbox::new("merge-delete").label("Delete the branch").checked(form.delete_branch).on_click(
            cx.listener(|this, on: &bool, _, cx| {
                if let Some(form) = &mut this.merge_form {
                    form.delete_branch = *on;
                    cx.notify();
                }
            }),
        );

        let busy = form.busy;
        let reference = form.reference.clone();
        let only = Button::new("approve-only")
            .label("Approve without merge")
            .ghost()
            .small()
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| this.approve_task(&reference, window, cx)));
        let main = if conflict {
            Button::new("merge-fix")
                .label("Ask the agent to fix")
                .primary()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.send_conflict(window, cx)))
        } else {
            Button::new("merge-run")
                .label(if busy { "Merging…" } else { "Approve and merge" })
                .icon(Lucide::GitMerge)
                .primary()
                .small()
                .disabled(!ready || busy)
                .on_click(cx.listener(|this, _, window, cx| this.run_merge(window, cx)))
        };
        let cancel = Button::new("merge-cancel")
            .label("Cancel")
            .outline()
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx)));
        let title = self.svc.task(&form.reference).map(|t| t.title).unwrap_or_default();

        v_flex()
            .gap_4()
            .py_1()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(format!("{} {title}", form.reference)),
            )
            .child(branches)
            .child(summary)
            .children(other_base)
            .child(v_flex().gap_1p5().child(section_label("Type", cx)).child(kind).child(small(kind_text.into())))
            .child(
                v_flex().gap_1p5().child(section_label("Commit message", cx)).child(Input::new(&form.message).small()),
            )
            .child(delete)
            .child(h_flex().gap_2().child(only).child(div().flex_1()).child(cancel).child(main))
            .into_any_element()
    }

    /// Reads the merge again when the open card changed. A reload calls it.
    pub(super) fn reload_merge(&mut self, cx: &mut Context<Self>) {
        // An agent can start or stop while the dialog is open.
        let Some(form) = self.merge_form.as_ref().filter(|f| !f.busy) else { return };
        let blocked = self.svc.can_merge(&form.reference).is_err();
        if blocked != matches!(form.preview, Some(Err(_))) {
            self.preview_merge(cx);
        }
    }
}

/// The preview, or why the branch cannot merge now.
fn check(repo: &std::path::Path, card: &CardBranch, target: &str) -> Result<Preview, String> {
    if card.folder.as_ref().is_some_and(|f| f.is_dir() && merge::has_changes(f)) {
        return Err("The worktree has changes with no commit. Commit or delete them first.".into());
    }
    merge::preview(repo, &card.branch, target).map_err(|e| e.to_string())
}
