//! The pull request or the merge request of a card or a plan (P-92, G-164): the dialog that opens it, its
//! mark on the card and its section in the task dialog.
//! Doc: docs/gui/task-dialog/other.md

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::check::CheckOutcome;
use kartaro_core::config::NotificationKind;
use kartaro_core::forge::{CiState, Client, ForgeKind, ForgeSettings, NewRequest, RequestState, ReviewState};
use kartaro_core::journal::OrLog;
use kartaro_core::merge::{self, MergeKind, Preview};
use kartaro_core::request::{self, OpenRequest, Opened};
use kartaro_core::{Actor, CardRequest, PlanReviewState, RequestOf, RequestStart, db, dispatch, merge_check};

use super::dialogs::DialogSpec;
use super::merge::{count, option_menu};
use super::{KartaroApp, section_label, tooltip_text};
use crate::theme;
use crate::theme::px;

const REQUEST_W: f32 = 600.;

/// The state of the dialog.
pub(super) struct RequestForm {
    /// Each open of the dialog has its own mark, thus an old result does not go in a new form.
    mark: Arc<()>,
    /// Stops the check. Each send has its own flag.
    stop: Arc<AtomicBool>,
    of: RequestOf,
    project: String,
    reference: String,
    start: RequestStart,
    repo: PathBuf,
    pub(super) title: Entity<InputState>,
    body: Entity<TextareaState>,
    /// The title and the text that Kartaro put in the fields.
    first: [SharedString; 2],
    targets: Vec<String>,
    target: String,
    /// The default branch of the server. Only a merge into it closes the issues.
    default_branch: Option<String>,
    draft: bool,
    squash: bool,
    /// The code merges only with a merge commit (P-d20261231).
    merge_commit: bool,
    /// `None` while git calculates.
    preview: Option<Result<Preview, String>>,
    failed: Option<CheckOutcome>,
    busy: bool,
    /// The state of the final review of the plan (P-154).
    plan_review: Option<PlanReviewState>,
    /// `true` when the plan has a final review: one shared branch and many agents.
    plan_final_review: bool,
}

impl RequestForm {
    /// The server already has the last commit.
    fn pushed(&self) -> bool {
        match (&self.start.open, &self.preview) {
            (Some(q), Some(Ok(p))) => q.pushed == p.branch_commit,
            _ => false,
        }
    }
}

/// `!12` on GitLab, `#12` on GitHub.
fn number(q: &CardRequest, short: &str) -> String {
    format!("{short} {}{}", if short == "MR" { "!" } else { "#" }, q.number)
}

enum Sent {
    Opened(Opened),
    Failed(CheckOutcome),
    Stopped,
}

impl KartaroApp {
    /// "PR" or "MR" when the project merges on its git server.
    pub(super) fn request_name(&self, project: &str) -> Option<&'static str> {
        self.request_projects.get(project).copied()
    }

    /// The label of "Approve" for a card.
    pub(super) fn approve_label(&self, project: &str, task_id: i64, plan_review: bool) -> SharedString {
        if plan_review || !self.review_branches.contains_key(&task_id) {
            return "Approve".into();
        }
        let task = self.svc.task_by_id(task_id).or_log("read.task").flatten();
        let shared = task.is_some_and(|task| {
            self.svc.shared_plan_branch_of(&task.reference).or_log("read.shared_plan_branch").flatten().is_some()
        });
        if shared {
            return "Approve and merge…".into();
        }
        let open = self.requests.get(&RequestOf::Card(task_id)).is_some_and(|q| q.state == RequestState::Open);
        match self.request_name(project) {
            Some(_) if open => "Push changes…".into(),
            Some(name) => format!("Approve and open {name}…").into(),
            None => "Approve and merge…".into(),
        }
    }

    /// Reads the requests that the board shows. A new problem sends a notification.
    pub(super) fn reload_requests(&mut self) {
        self.request_projects = self.svc.request_projects().or_log("read.request_projects").unwrap_or_default();
        self.requests = self.svc.requests().or_log("read.requests").unwrap_or_default();
        let bad = |q: &&CardRequest| q.new_problem() || q.state == RequestState::Closed;
        let keys = self.requests.values().filter(bad).map(|q| (q.id, format!("{}{}", q.state.as_str(), q.problems)));
        let new = self.alerts.requests.update(keys);
        for (id, _) in new {
            if let Some(q) = self.requests.values().find(|q| q.id == id) {
                self.notify_if(
                    NotificationKind::RequestProblem,
                    q.reference.clone(),
                    format!("{}: {}", q.url, q.text()),
                );
            }
        }
    }

    pub(super) fn open_request(&mut self, of: RequestOf, window: &mut Window, cx: &mut Context<Self>) {
        let start = match self.svc.can_request(of) {
            Ok(start) => start,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let found = match of {
            RequestOf::Card(id) => self.svc.task_by_id(id).map(|t| t.map(|t| (t.project, t.reference))),
            RequestOf::Plan(id) => self.svc.plan(id).map(|p| {
                // The name of the worktree of the plan: the lock of the check uses it.
                let name = format!("{}-plan{id}", p.project);
                Some((p.project, name))
            }),
        };
        let (project, reference) = match found {
            Ok(Some(found)) => found,
            Ok(None) => return self.error("The card does not exist anymore.", cx),
            Err(e) => return self.error(e.to_string(), cx),
        };
        let Some(Some(repo)) = self.svc.repo_path(&project).or_log("read.repo_path") else {
            return self.error("The repository folder does not exist.", cx);
        };
        let wf = self.svc.workflow(&project).or_log("read.workflow").unwrap_or_default();
        // A revert card or a merge card has one target. A squash loses the merge of a merge card.
        let fixed = match of {
            RequestOf::Card(_) => self.svc.card_target(&reference).or_log("read.card_target").flatten(),
            RequestOf::Plan(_) => None,
        };
        let merge_commit = fixed.as_ref().is_some_and(|f| f.merge_commit);
        let target = match of {
            RequestOf::Plan(id) => self.plan_target(id),
            RequestOf::Card(_) => fixed.as_ref().map(|f| f.branch.clone()),
        };
        let base = target.unwrap_or_else(|| wf.base_branch.clone());
        let title = cx.new(|cx| InputState::new(window, cx).default_value(start.title.clone()));
        let body = cx.new(|cx| TextareaState::new(window, cx).auto_grow(5, 12));
        let spec = DialogSpec {
            width: REQUEST_W,
            title: |app, _, _| {
                let form = app.request_form.as_ref();
                let name = form.map_or("PR", |f| f.start.settings.short_name());
                let text = match form {
                    Some(f) if f.start.open.is_some() => format!("Push changes to the {name}"),
                    _ => format!("Approve and open {name}"),
                };
                div().child(SharedString::from(text)).into_any_element()
            },
            body: |app, _, cx| app.render_request(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let mark = Arc::new(());
        let settings = start.settings.clone();
        let opened = start.open.as_ref().map(|q| q.target.clone());
        let (description, closes) = (start.description.clone(), start.closes.clone());
        let (plan_review, plan_final_review) = match of {
            RequestOf::Plan(id) => {
                let review = self.svc.plan_review_state(id).or_log("read.plan_review_state");
                let final_review = self.svc.plan(id).or_log("read.plan").is_some_and(|plan| {
                    if !plan.shared_branch || plan.same_agent {
                        return false;
                    }
                    let team = self.svc.team(&project).or_log("read.team").unwrap_or_default();
                    !wf.card_reviewers(plan.reviewers.as_ref(), &team).is_empty()
                });
                (review, final_review)
            }
            RequestOf::Card(_) => (None, false),
        };
        self.request_form = Some(RequestForm {
            mark: mark.clone(),
            stop: Arc::default(),
            of,
            project,
            reference,
            draft: settings.draft,
            squash: settings.squash && !merge_commit,
            merge_commit,
            start,
            repo: repo.clone(),
            first: [title.read(cx).value(), SharedString::default()],
            title,
            body,
            targets: Vec::new(),
            target: String::new(),
            default_branch: None,
            preview: None,
            failed: None,
            busy: false,
            plan_review,
            plan_final_review,
        });
        let work = cx.background_executor().spawn(async move {
            let targets = fixed.map_or_else(|| merge::targets(&repo), |fixed| vec![fixed.branch]);
            let default = request::default_branch(&repo, &settings.remote);
            let base = if base.is_empty() { default.clone().unwrap_or_default() } else { base };
            let target = opened.unwrap_or_else(|| merge::default_target(&targets, &base, merge::current_branch(&repo)));
            let template = request::template(&repo, settings.kind.unwrap_or(ForgeKind::GitHub), &target);
            let parts = [description.trim().to_string(), template, closes];
            let body = parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
            (targets, default, target, body)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (targets, default, target, text) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(form) = this.request_form.as_mut().filter(|f| Arc::ptr_eq(&f.mark, &mark)) else { return };
                form.targets = targets;
                form.default_branch = default;
                form.target = target;
                form.body.update(cx, |s, cx| s.set_value(text, window, cx));
                form.first[1] = form.body.read(cx).value();
                this.preview_request(cx);
            });
        })
        .detach();
    }

    /// Calculates the merge on a background thread.
    fn preview_request(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.request_form else { return };
        form.preview = None;
        form.failed = None;
        cx.notify();
        let (repo, card, target) = (form.repo.clone(), form.start.card.clone(), form.target.clone());
        let (mark, wanted) = (form.mark.clone(), target.clone());
        let work = cx
            .background_executor()
            .spawn(async move { merge::preview_card(&repo, &card, &target).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let form = this.request_form.as_mut();
                if let Some(form) = form.filter(|f| Arc::ptr_eq(&f.mark, &mark) && f.target == wanted) {
                    form.preview = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Runs the check, pushes and opens the request on a background thread. `force` skips a failed check. A
    /// close of the dialog does not stop it.
    fn send_request(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.request_form.as_mut().filter(|f| !f.busy) else { return };
        let (of, reference) = (form.of, form.reference.clone());
        let found = self.svc.can_request(of).and_then(|start| {
            let setup = (self.svc.setup_for(&form.project)?, self.svc.project_sandbox(&form.project)?);
            let p = self.svc.project(&form.project)?;
            let (check_mode, check_on_failure) = (p.check_mode, p.check_on_failure);
            Ok((start, self.svc.check_for_request(of)?, setup, check_mode, check_on_failure))
        });
        let (start, (check, passed), (setup, sandbox), check_mode, check_on_failure) = match found {
            Ok(found) => found,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let new = NewRequest {
            branch: start.branch.clone(),
            target: form.target.clone(),
            title: form.title.read(cx).value().trim().to_string(),
            body: form.body.read(cx).value().to_string(),
            draft: form.draft,
            squash: form.squash,
            delete_branch: start.settings.delete_branch,
        };
        if new.title.is_empty() {
            return self.error("Write a title.", cx);
        }
        let check = merge_check::Request {
            home: db::home_dir(),
            repo: form.repo.clone(),
            reference: reference.clone(),
            card: start.card.clone(),
            target: form.target.clone(),
            kind: if form.squash { MergeKind::Squash } else { MergeKind::Merge },
            message: new.title.clone(),
            check,
            check_mode,
            check_on_failure,
            setup,
            sandbox,
            passed,
            force,
            again: false,
        };
        form.busy = true;
        form.failed = None;
        self.git_work += 1;
        cx.notify();
        form.stop = Arc::default();
        let (mark, flag) = (form.mark.clone(), form.stop.clone());
        let (target, squash) = (form.target.clone(), form.squash);
        let order = OpenRequest { repo: form.repo.clone(), branch: start.card.branch, settings: start.settings, new };
        let work = cx.background_executor().spawn(async move {
            let outcome = match merge_check::only_check(&check, &|| flag.load(Ordering::Relaxed)) {
                Ok(Some(outcome)) => outcome,
                Ok(None) => return (Ok(Sent::Stopped), None),
                Err(e) => return (Err(e), None),
            };
            let ended = outcome.ran().then(|| outcome.clone());
            if !outcome.passed {
                return (Ok(Sent::Failed(outcome)), ended);
            }
            let client = match Client::new(&order.settings) {
                Ok(client) => client,
                Err(e) => return (Err(e), ended),
            };
            (request::open(&client, &order).map(Sent::Opened), ended)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (result, outcome) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.git_work -= 1;
                let own = this.request_form.as_mut().filter(|f| Arc::ptr_eq(&f.mark, &mark));
                let open = own.is_some();
                if let Some(form) = own {
                    form.busy = false;
                    if let Ok(Sent::Failed(outcome)) = &result {
                        form.failed = Some(outcome.clone());
                    }
                }
                if let Some(outcome) = &outcome {
                    this.write(cx, |svc| svc.record_merge_check(of, outcome));
                }
                match result {
                    Ok(Sent::Opened(opened)) => {
                        let saved = this.write(cx, |svc| svc.save_request(&Actor::Human, of, &target, squash, &opened));
                        if saved {
                            this.notice(format!("{reference} is on the server: {}", opened.url), cx);
                            if open {
                                window.close_dialog(cx);
                            }
                        }
                    }
                    Ok(Sent::Failed(outcome)) if !open => {
                        this.error(format!("{reference} was not pushed: {}", outcome.summary()), cx)
                    }
                    Ok(Sent::Failed(_)) => {}
                    Ok(Sent::Stopped) => this.notice(format!("Stopped the check. {reference} was not pushed."), cx),
                    Err(e) => this.error(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `true` when the user changed the title or the text.
    pub(super) fn request_has_changes(&self, cx: &gpui::App) -> bool {
        self.request_form.as_ref().is_some_and(|f| [f.title.read(cx).value(), f.body.read(cx).value()] != f.first)
    }

    fn render_request(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(form) = &self.request_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let mono = cx.theme().mono_font_family.clone();
        let name = form.start.settings.short_name();
        let line = |icon: Icon, color: gpui::Hsla, text: String| {
            h_flex()
                .gap_2()
                .items_start()
                .child(icon.small().flex_none().text_color(color))
                .child(div().flex_1().min_w_0().text_sm().child(text))
        };
        let target = if form.start.open.is_some() {
            div().text_sm().font_family(mono.clone()).child(form.target.clone()).into_any_element()
        } else {
            let options = form.targets.iter().map(|b| (b.clone(), b.clone())).collect();
            option_menu(
                "request-target",
                Lucide::GitBranch,
                form.target.clone(),
                options,
                form.target.clone(),
                |this, target, _, cx| {
                    if let Some(form) = this.request_form.as_mut().filter(|f| !f.busy) {
                        form.target = target;
                        this.preview_request(cx);
                    }
                },
                cx,
            )
        };
        let branches = h_flex()
            .gap_2()
            .flex_wrap()
            .child(div().text_sm().font_family(mono.clone()).child(form.start.branch.clone()))
            .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
            .child(target);

        let green = theme::hex(theme::GREEN);
        let mut summary = v_flex().gap_1().p_3().rounded(cx.theme().radius).bg(cx.theme().muted.opacity(0.5));
        let mut ready = false;
        match &form.preview {
            None => summary = summary.child(line(Lucide::Clock.into(), muted, "Calculating the changes…".into())),
            Some(Err(e)) => summary = summary.child(line(IconName::TriangleAlert.into(), danger, e.clone())),
            Some(Ok(_)) if form.pushed() => {
                let text =
                    format!("The server has this code already. The card goes to Done after the merge of the {name}.");
                summary = summary.child(line(IconName::CircleCheck.into(), green, text));
            }
            Some(Ok(p)) if p.merged => {
                let text = format!("{} already has all the code of this branch.", form.target);
                summary = summary.child(line(IconName::CircleCheck.into(), green, text));
            }
            Some(Ok(p)) => {
                // The server shows a conflict too, but the check needs the merged code.
                ready = p.conflicts.is_empty();
                let (icon, color, text) = if ready {
                    let (commits, files) = (count(p.commits, "commit"), count(p.files, "file"));
                    let text = format!("No conflict. {commits}, {files}, +{} −{}", p.added, p.removed);
                    (IconName::CircleCheck, green, text)
                } else {
                    let files = p.conflicts.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
                    (IconName::TriangleAlert, danger, format!("Conflict with {}: {files}", form.target))
                };
                summary = summary.child(line(icon.into(), color, text));
            }
        }
        if let Some(outcome) = &form.failed {
            let text = format!("The merged code fails: {}. Kartaro pushed nothing.", outcome.summary());
            summary = summary.child(line(IconName::TriangleAlert.into(), danger, text)).child(
                div()
                    .id("request-output")
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
                    .text_xs()
                    .font_family(mono)
                    .child(outcome.tail.clone()),
            );
        }
        let review_warning = (matches!(form.of, RequestOf::Plan(_))
            && form.plan_final_review
            && form.plan_review != Some(PlanReviewState::Approved))
        .then(|| {
            line(
                IconName::TriangleAlert.into(),
                theme::question_color(),
                "The final review of the plan is not approved. You can continue anyway.".into(),
            )
        });
        let other_target = form.default_branch.as_ref().is_some_and(|b| *b != form.target);
        if !form.start.closes.is_empty() && other_target {
            let text = format!("{} is not the default branch, so the merge can leave the issue open.", form.target);
            summary = summary.child(line(IconName::TriangleAlert.into(), theme::question_color(), text));
        }

        let busy = form.busy;
        let cancel = Button::new("request-cancel")
            .label(if busy { "Close" } else { "Cancel" })
            .outline()
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx)));
        let stop = busy.then(|| {
            Button::new("request-stop").label("Stop the check").outline().small().on_click(cx.listener(
                |this, _, _, _| {
                    if let Some(form) = &this.request_form {
                        form.stop.store(true, Ordering::Relaxed);
                    }
                },
            ))
        });
        let anyway = form.failed.is_some().then(|| {
            Button::new("request-anyway")
                .label("Push anyway")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.send_request(true, window, cx)))
        });
        let label = match (busy, form.start.open.is_some()) {
            (true, _) => "Working…".to_string(),
            (_, true) => "Push changes".into(),
            _ => format!("Approve and open {name}"),
        };
        let run = Button::new("request-run")
            .label(label)
            .icon(Lucide::GitPullRequest)
            .primary()
            .small()
            .disabled(!ready || busy)
            .on_click(cx.listener(|this, _, window, cx| this.send_request(false, window, cx)));

        let fields = form.start.open.is_none().then(|| {
            let toggle = |id: &'static str, label: &'static str, on: bool, set: fn(&mut RequestForm, bool)| {
                Checkbox::new(id).label(label).checked(on).on_click(cx.listener(move |this, on: &bool, _, cx| {
                    if let Some(form) = &mut this.request_form {
                        set(form, *on);
                        cx.notify();
                    }
                }))
            };
            let gitlab = form.start.settings.kind == Some(ForgeKind::GitLab);
            v_flex()
                .gap_4()
                .child(v_flex().gap_1p5().child(section_label("Title", cx)).child(Input::new(&form.title).small()))
                .child(v_flex().gap_1p5().child(section_label("Text", cx)).child(Textarea::new(&form.body)))
                .child(
                    h_flex()
                        .gap_4()
                        .child(toggle("request-draft", "Draft", form.draft, |f, on| f.draft = on))
                        // On GitHub, the person who merges selects it.
                        .when(gitlab && !form.merge_commit, |d| {
                            d.child(toggle("request-squash", "Squash the commits", form.squash, |f, on| f.squash = on))
                        }),
                )
        });
        v_flex()
            .gap_4()
            .py_1()
            .child(branches)
            .children(review_warning)
            .child(summary)
            .children(fields)
            .child(div().text_xs().text_color(muted).child(format!(
                "Kartaro pushes to {} on {}. People see the title, the text and the commits there.",
                form.start.settings.path, form.start.settings.host
            )))
            .child(h_flex().gap_2().child(div().flex_1()).child(cancel).children(stop).children(anyway).child(run))
            .into_any_element()
    }

    /// The request of a card, or of its plan.
    fn request_of(&self, task_id: i64, plan: Option<i64>) -> Option<&CardRequest> {
        self.requests
            .get(&RequestOf::Card(task_id))
            .or_else(|| plan.and_then(|id| self.requests.get(&RequestOf::Plan(id))))
    }

    /// The mark of a card with a request.
    pub(super) fn request_mark(&self, task_id: i64, cx: &gpui::App) -> Option<AnyElement> {
        let q = self.request_of(task_id, None)?;
        let name = if q.url.contains("/merge_requests/") { "MR" } else { "PR" };
        let bad = q.state == RequestState::Closed
            || (q.state == RequestState::Open
                && (q.conflict || q.ci == CiState::Failed || q.review == ReviewState::Changes));
        let color = match q.state {
            _ if bad => theme::question_color(),
            RequestState::Merged => theme::hex(theme::GREEN),
            _ if q.review == ReviewState::Approved => theme::hex(theme::GREEN),
            _ => cx.theme().muted_foreground,
        };
        let label = number(q, name);
        let mark = h_flex()
            .id(("card-request", task_id as u64))
            .flex_none()
            .gap_1()
            .text_xs()
            .text_color(color)
            .tooltip(tooltip_text(format!("{label}: {}", q.text())))
            .child(Icon::new(Lucide::GitPullRequest).xsmall())
            .child(label.trim_start_matches("MR ").trim_start_matches("PR ").to_string());
        Some(mark.into_any_element())
    }

    /// The request in the task dialog, with its actions.
    pub(super) fn request_section(
        &self,
        task_id: i64,
        plan: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let q = self.request_of(task_id, plan)?.clone();
        let short = if q.url.contains("/merge_requests/") { "MR" } else { "PR" };
        let name = if short == "MR" { "Merge request" } else { "Pull request" };
        let muted = cx.theme().muted_foreground;
        let (url, project) = (q.url.clone(), q.project.clone());
        let open = Button::new("request-open")
            .label("Open in the browser")
            .icon(Lucide::ExternalLink)
            .outline()
            .xsmall()
            .on_click(move |_, _, cx| cx.open_url(&url));
        let refresh = Button::new("request-refresh").label("Refresh").outline().xsmall().on_click(cx.listener(
            move |this, _, _, cx| {
                this.write(cx, |svc| svc.refresh_requests(&project));
            },
        ));
        let problem = q.state != RequestState::Merged
            && (q.conflict || q.ci == CiState::Failed || q.review == ReviewState::Changes);
        let sending = self.sending_requests.contains(&q.id);
        let item = q.clone();
        let send = problem.then(|| {
            Button::new("request-send")
                .label(if sending { "Sending…" } else { "Send to agent" })
                .icon(IconName::Bot)
                .outline()
                .xsmall()
                .disabled(sending)
                .on_click(cx.listener(move |this, _, _, cx| this.send_problems(item.clone(), cx)))
        });
        let error = (!q.error.is_empty())
            .then(|| div().text_xs().text_color(theme::question_color()).child(format!("No answer: {}", q.error)));
        let row = h_flex()
            .gap_2()
            .flex_wrap()
            .text_sm()
            .child(Icon::new(Lucide::GitPullRequest).xsmall().text_color(muted))
            .child(div().flex_1().min_w_0().child(format!("{} · {}", number(&q, short), q.text())))
            .children(send)
            .child(refresh)
            .child(open);
        Some(v_flex().gap_2().child(section_label(name, cx)).child(row).children(error).into_any_element())
    }

    /// Gets the comments and the logs, then sends the card back to its agent.
    fn send_problems(&mut self, q: CardRequest, cx: &mut Context<Self>) {
        let found = self.svc.forge(&q.project).and_then(|s| Ok((s, self.svc.repo_path(&q.project)?)));
        let (settings, repo) = match found {
            Ok(found) => found,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let settings = ForgeSettings { host: q.host.clone(), path: q.path.clone(), ..settings };
        self.sending_requests.insert(q.id);
        cx.notify();
        let (id, reference) = (q.id, q.reference.clone());
        let work = cx.background_executor().spawn(async move {
            let client = Client::new(&settings)?;
            let text = request::feedback(&client, &client.request(q.number)?, &q.target, false);
            if let (Some(_), Some(repo)) = (&text, repo) {
                dispatch::update_from_server(&repo, &q);
            }
            Ok::<_, kartaro_core::Error>(text)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.sending_requests.remove(&id);
                match result {
                    Ok(Some(text)) => {
                        if this.write(cx, |svc| svc.return_request(Some(&Actor::Human), id, &text)) {
                            this.notice(format!("Sent the problems of {reference} to the agent"), cx);
                        }
                    }
                    Ok(None) => this.notice("The server has no open problem now.", cx),
                    Err(e) => this.error(e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
