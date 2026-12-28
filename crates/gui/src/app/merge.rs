//! The merge dialog of a card in review (P-34, G-108) and of a plan with one agent (P-73).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, ScrollHandle, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::merge::{KINDS, MergeChoice, MergeOf, MergeStart, MergeState, Targets, fix_plan};
use kartaro_app::summary::{Line, Mark, Summary};
use kartaro_core::check::CheckOutcome;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::merge::{MergeKind, Preview};
use kartaro_core::merge_check::Outcome;
use kartaro_core::{Actor, MergeOrder, RequestOf, Status, TaskUpdate, db};

use super::dialogs::{DialogSpec, PendingDiscard};
use super::{KartaroApp, section_label};
use crate::theme;
use crate::theme::px;

const MERGE_W: f32 = 520.;

/// The state of the merge dialog.
pub(super) struct MergeForm {
    start: MergeStart,
    /// Empty while git reads the branches.
    targets: Targets,
    target: String,
    kind: MergeKind,
    pub(super) message: Entity<InputState>,
    /// The text that Kartaro put in `message`.
    first_message: SharedString,
    delete_branch: bool,
    /// `None` while git calculates.
    preview: Option<Result<Preview, String>>,
    /// The check of the merged code failed.
    failed: Option<CheckOutcome>,
    /// The output of the check. The error is most often at its end.
    output: ScrollHandle,
    /// Ends the check. Each open of the dialog and each run has its own, so the result of an old open
    /// or run does not go in the form.
    stop: Arc<AtomicBool>,
    started: Instant,
    /// The merge is in progress.
    busy: bool,
    /// The number of the last calculation. An older result is not shown.
    seq: u64,
}

/// The state of the git work in a dialog. `output` scrolls the output of a failed check.
pub(super) fn summary_box(summary: &Summary, output: Option<&ScrollHandle>, cx: &gpui::App) -> AnyElement {
    let lines = summary.lines.iter().map(|line| summary_line(line, output, cx));
    let shade = cx.theme().muted.opacity(0.5);
    v_flex().gap_1().p_3().rounded(cx.theme().radius).bg(shade).children(lines).into_any_element()
}

fn summary_line(line: &Line, output: Option<&ScrollHandle>, cx: &gpui::App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let state = |icon: Icon, color: gpui::Hsla, text: String| {
        h_flex()
            .gap_2()
            .items_start()
            .child(icon.small().flex_none().text_color(color))
            .child(div().flex_1().min_w_0().text_sm().child(text))
            .into_any_element()
    };
    let small = |text: &String| div().text_xs().text_color(muted).child(text.clone()).pl_6();
    match line {
        Line::State(mark, text) => {
            let (icon, color): (Icon, _) = match mark {
                Mark::Wait => (Lucide::Clock.into(), muted),
                Mark::Good => (IconName::CircleCheck.into(), theme::hex(theme::GREEN)),
                Mark::Bad => (IconName::TriangleAlert.into(), cx.theme().danger),
                Mark::Warning => (IconName::TriangleAlert.into(), theme::question_color()),
                Mark::OtherCard { real: true } => (Lucide::GitCompare.into(), theme::question_color()),
                Mark::OtherCard { real: false } => (Lucide::GitCompare.into(), muted),
            };
            state(icon, color, text.clone())
        }
        Line::Working(text, secs) => state(Lucide::Clock.into(), muted, format!("{text} {secs} s")),
        Line::File(text) => small(text).truncate().into_any_element(),
        Line::Detail(text) => small(text).into_any_element(),
        Line::Next(text) => small(text).pt_1().into_any_element(),
        Line::Output(text) => div()
            .id("git-output")
            .max_h(px(220.))
            .overflow_y_scroll()
            .when_some(output, |d, output| d.track_scroll(output))
            .p_2()
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .child(SharedString::from(text.clone()))
            .into_any_element(),
    }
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

impl KartaroApp {
    /// "Approve" of a card: a card with a branch opens the merge dialog, another card goes to Done.
    pub(super) fn approve(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = journal::found("read.task", self.svc.task(reference)) else { return };
        // Read the branch again: the board can be older than the database.
        let branch =
            self.svc.review_branches().or_log("read.review_branches").and_then(|mut list| list.remove(&task.id));
        if branch.is_none() {
            // The approval closes the task dialog, so edited fields ask first.
            if window.has_active_dialog(cx) && self.has_unsaved_changes(cx) {
                return self.open_discard(PendingDiscard::Approve(reference.to_string()), window, cx);
            }
            return self.approve_task(reference, window, cx);
        }
        if self.prepare_dialog(PendingDiscard::Merge(reference.to_string()), window, cx) {
            self.open_merge(reference, window, cx);
        }
    }

    pub(super) fn open_merge(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = journal::found("read.task", self.svc.task(reference)) else { return };
        if self.request_name(&task.project).is_some() {
            return self.open_request(RequestOf::Card(task.id), window, cx);
        }
        match MergeStart::card(&self.svc, reference) {
            Ok(Some(start)) => self.open_merge_form(start, window, cx),
            Ok(None) => {}
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// Opens the dialog for the branch of a plan whose cards are all finished (P-73).
    pub(super) fn open_plan_merge(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.svc.plan(id).map(|p| p.project).unwrap_or_default();
        if self.request_name(&project).is_some() {
            return self.open_request(RequestOf::Plan(id), window, cx);
        }
        match MergeStart::plan(&self.svc, id) {
            Ok(start) => self.open_merge_form(start, window, cx),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    fn open_merge_form(&mut self, start: MergeStart, window: &mut Window, cx: &mut Context<Self>) {
        let message = cx.new(|cx| InputState::new(window, cx).default_value(start.message.clone()));
        let spec = DialogSpec {
            width: MERGE_W,
            title: match start.of {
                MergeOf::Card(_) => |_, _, _| div().child("Approve and merge").into_any_element(),
                MergeOf::Plan(_) => |_, _, _| div().child("Merge the plan").into_any_element(),
            },
            body: |app, _, cx| app.render_merge(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        // Another open of the dialog makes another `stop`, thus an old result does not go in a new form.
        let stop = Arc::<AtomicBool>::default();
        self.merge_form = Some(MergeForm {
            start: start.clone(),
            targets: Targets::default(),
            target: String::new(),
            kind: start.prefs.kind,
            first_message: message.read(cx).value(),
            message,
            delete_branch: true,
            preview: None,
            failed: None,
            output: ScrollHandle::new(),
            stop: stop.clone(),
            started: Instant::now(),
            busy: false,
            seq: 0,
        });
        let work = cx.background_executor().spawn(async move { start.targets() });
        cx.spawn(async move |this, cx| {
            let targets = work.await;
            let _ = this.update(cx, |this, cx| {
                let Some(form) = this.merge_form.as_mut().filter(|f| Arc::ptr_eq(&f.stop, &stop)) else { return };
                form.target = targets.first.clone();
                form.targets = targets;
                this.preview_merge(cx);
            });
        })
        .detach();
    }

    /// Calculates the merge on a background thread.
    fn preview_merge(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.merge_form else { return };
        form.seq += 1;
        form.preview = None;
        form.failed = None;
        cx.notify();
        let (seq, stop) = (form.seq, form.stop.clone());
        if let Err(e) = form.start.allowed(&self.svc) {
            form.preview = Some(Err(e.to_string()));
            return;
        }
        let (start, target) = (form.start.clone(), form.target.clone());
        let work = cx.background_executor().spawn(async move { start.preview(&target).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.merge_form.as_mut().filter(|f| f.seq == seq && Arc::ptr_eq(&f.stop, &stop)) {
                    form.preview = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Checks and merges on a background thread, then moves the card to Done. `force` merges after a
    /// failed check.
    fn run_merge(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.merge_form.as_mut().filter(|f| !f.busy) else { return };
        let choice = MergeChoice {
            target: form.target.clone(),
            kind: form.kind,
            message: form.message.read(cx).value().to_string(),
            force,
        };
        let request = match form.start.request(&self.svc, &db::home_dir(), choice) {
            Ok(request) => request,
            Err(e) => return self.error(e.to_string(), cx),
        };
        form.start.checks = request.check.is_some();
        form.busy = true;
        self.git_work += 1;
        form.failed = None;
        form.stop = Arc::default();
        form.started = Instant::now();
        cx.notify();
        let (start, run, delete) = (form.start.clone(), form.stop.clone(), form.delete_branch);
        let (merge, stop) = (start.clone(), run.clone());
        let work = cx
            .background_executor()
            .spawn(async move { merge.run(&request, &db::default_db_path(), &stop).map_err(|e| e.to_string()) });
        // Shows the seconds of the check.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let busy = this.update(cx, |this, cx| {
                    cx.notify();
                    this.merge_form.as_ref().is_some_and(|f| f.busy)
                });
                if !busy.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.git_work -= 1;
                this.finish_merge(&start, &run, result, delete, window, cx)
            });
        })
        .detach();
    }

    fn finish_merge(
        &mut self,
        start: &MergeStart,
        run: &Arc<AtomicBool>,
        result: Result<Outcome, String>,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reference = &start.reference;
        // The user can close the dialog during the merge. The card must go to Done all the same.
        let open = self.merge_form.as_ref().is_some_and(|f| f.start.reference == *reference);
        // A dialog that opened again for the same card does not show the result of the old run.
        let own = self.merge_form.as_ref().is_some_and(|f| Arc::ptr_eq(&f.stop, run));
        let saved = match result {
            Ok(Outcome::Failed(outcome)) => {
                match self.merge_form.as_mut().filter(|_| own) {
                    Some(form) => {
                        form.busy = false;
                        form.failed = Some(outcome);
                        form.output.scroll_to_bottom();
                        cx.notify();
                    }
                    None => self.error(format!("{reference} did not merge: {}", outcome.summary()), cx),
                }
                return;
            }
            Ok(Outcome::Stopped) => {
                self.notice(format!("Stopped the check. {reference} did not merge."), cx);
                false
            }
            Ok(Outcome::Merged(merged)) => {
                let saved = self.write(cx, |svc| start.finish(svc, &merged, delete));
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
            if matches!(start.of, MergeOf::Card(_)) && self.review_count() == Some(0) {
                self.celebrate(cx);
            }
        } else if own {
            if let Some(form) = &mut self.merge_form {
                form.busy = false;
            }
            self.preview_merge(cx);
        }
    }

    /// Adds the card to the merge queue (P-67) and closes the dialog.
    fn queue_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.merge_form else { return };
        let Some(Ok(preview)) = &form.preview else { return };
        let order = MergeOrder {
            target: form.target.clone(),
            kind: form.kind,
            message: form.message.read(cx).value().to_string(),
            delete_branch: form.delete_branch,
            branch_commit: preview.branch_commit.clone(),
        };
        let reference = form.start.reference.clone();
        if self.write(cx, |svc| svc.queue_merge(&Actor::Human, &reference, &order)) {
            self.notice(format!("Added {reference} to the merge queue"), cx);
            window.close_dialog(cx);
        }
    }

    /// Sends the card back to Todo with a comment about the conflict or the failed check. A plan gets a
    /// new card for its agent (P-73).
    fn send_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.merge_form else { return };
        let conflicts = match &form.preview {
            Some(Ok(p)) => p.conflicts.as_slice(),
            _ if form.failed.is_some() => &[],
            _ => return,
        };
        let comment = form.start.problem(&form.target, form.failed.as_ref(), conflicts);
        if let MergeOf::Plan(id) = form.start.of {
            let target = form.target.clone();
            match self.try_write(cx, |svc| fix_plan(svc, id, &target, &comment)) {
                Ok(task) => {
                    window.close_dialog(cx);
                    self.notice(format!("Created {}", task.reference), cx);
                }
                Err(e) => self.error(e.to_string(), cx),
            }
            return;
        }
        let (reference, comment) = (form.start.reference.clone(), Some(comment));
        let up = TaskUpdate { status: Some(Status::Todo), comment, ..Default::default() };
        if self.move_task_with(&reference, up, cx) {
            window.close_dialog(cx);
        }
    }

    /// `true` when the user changed the commit message.
    pub(super) fn merge_has_changes(&self, cx: &gpui::App) -> bool {
        self.merge_form.as_ref().is_some_and(|f| f.message.read(cx).value() != f.first_message)
    }

    fn render_merge(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(form) = &self.merge_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let small = |text: String| div().text_xs().text_color(muted).child(text);

        let options = form.targets.all.iter().map(|b| (b.clone(), b.clone())).collect();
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
            .child(
                div().text_sm().font_family(cx.theme().mono_font_family.clone()).child(form.start.card.branch.clone()),
            )
            .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
            .child(target);

        let kind = h_flex().gap_1p5().children(KINDS.into_iter().enumerate().map(|(i, (kind, label, _))| {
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
        let kind_text = KINDS.iter().find(|(kind, ..)| *kind == form.kind).map_or("", |(_, _, text)| *text);

        let is_plan = matches!(form.start.of, MergeOf::Plan(_));
        // The other card gets the conflict after this merge (P-59).
        let conflicts = match form.start.of {
            MergeOf::Card(id) => self.flow.conflicts.get(&id).map_or(&[][..], Vec::as_slice),
            MergeOf::Plan(_) => &[],
        };
        let state = MergeState {
            targets: &form.targets,
            target: &form.target,
            preview: form.preview.as_ref(),
            failed: form.failed.as_ref(),
            busy: form.busy.then(|| form.started.elapsed().as_secs()),
            conflicts,
        };
        let state = form.start.summary(&state);
        let (ready, conflict) = (state.ready, state.conflict);
        let summary = summary_box(&state, Some(&form.output), cx);
        let other_base = form.targets.other_base(&form.target);
        let other_base = other_base.map(|text| summary_line(&Line::State(Mark::Warning, text), None, cx));

        let delete = Checkbox::new("merge-delete").label("Delete the branch").checked(form.delete_branch).on_click(
            cx.listener(|this, on: &bool, _, cx| {
                if let Some(form) = &mut this.merge_form {
                    form.delete_branch = *on;
                    cx.notify();
                }
            }),
        );

        let busy = form.busy;
        let reference = form.start.reference.clone();
        let only = Button::new("approve-only")
            .label("Approve without merge")
            .ghost()
            .small()
            .disabled(busy)
            .on_click(cx.listener(move |this, _, window, cx| this.approve_task(&reference, window, cx)));
        let failed = form.failed.is_some();
        let main = if conflict || failed {
            Button::new("merge-fix")
                .label("Ask the agent to fix")
                .primary()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.send_conflict(window, cx)))
        } else {
            Button::new("merge-run")
                .label(match (busy, form.start.checks) {
                    (true, true) => "Checking…",
                    (true, false) => "Merging…",
                    _ if is_plan => "Merge plan",
                    _ => "Approve and merge",
                })
                .icon(Lucide::GitMerge)
                .primary()
                .small()
                .disabled(!ready || busy)
                .on_click(cx.listener(|this, _, window, cx| this.run_merge(false, window, cx)))
        };
        let queue = (!is_plan && !conflict && !failed && !busy).then(|| {
            Button::new("merge-queue")
                .label("Add to queue")
                .tooltip("Kartaro merges it after the cards before it")
                .outline()
                .small()
                .disabled(!ready)
                .on_click(cx.listener(|this, _, window, cx| this.queue_card(window, cx)))
        });
        let anyway = failed.then(|| {
            Button::new("merge-anyway")
                .label("Merge anyway")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.run_merge(true, window, cx)))
        });
        let stop = (busy && form.start.checks).then(|| {
            Button::new("merge-stop").label("Stop the check").outline().small().on_click(cx.listener(
                |this, _, _, _| {
                    if let Some(form) = &this.merge_form {
                        form.stop.store(true, Ordering::Relaxed);
                    }
                },
            ))
        });
        let cancel = Button::new("merge-cancel")
            .label(if form.busy { "Close" } else { "Cancel" })
            .outline()
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx)));

        v_flex()
            .gap_4()
            .py_1()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(format!("{} {}", form.start.reference, form.start.title)),
            )
            .child(branches)
            .child(summary)
            .children(other_base)
            .child(v_flex().gap_1p5().child(section_label("Type", cx)).child(kind).child(small(kind_text.into())))
            .child(
                v_flex().gap_1p5().child(section_label("Commit message", cx)).child(Input::new(&form.message).small()),
            )
            .child(delete)
            .child(
                h_flex()
                    .gap_2()
                    .when(!failed && !is_plan, |d| d.child(only))
                    .child(div().flex_1())
                    .child(cancel)
                    .children(stop)
                    .children(anyway)
                    .children(queue)
                    .child(main),
            )
            .into_any_element()
    }

    /// Reads the merge again when the open card changed. A reload calls it.
    pub(super) fn reload_merge(&mut self, cx: &mut Context<Self>) {
        // An agent can start or stop while the dialog is open.
        let Some(form) = self.merge_form.as_ref().filter(|f| !f.busy) else { return };
        let blocked = form.start.allowed(&self.svc).is_err();
        if blocked != matches!(form.preview, Some(Err(_))) {
            self.preview_merge(cx);
        }
    }
}
