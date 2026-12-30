//! The revert dialog of a card in done (P-77) and of a merged plan (P-94).
//! Doc: docs/gui/task-dialog/other.md

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::{self, OrLog};
use kartaro_core::revert::{self, Preview, Reverted};
use kartaro_core::{Actor, CardRevert, PlanRevert, RevertSource, Service};

use super::dialogs::{DialogSpec, PendingDiscard};
use super::merge::{PLAN_TITLE_CHARS, count};
use super::{KartaroApp, section_label};
use crate::theme;

const REVERT_W: f32 = 520.;
/// The conflict files that the dialog shows.
const CONFLICTS_SHOWN: usize = 8;

/// What a revert undoes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RevertOf {
    /// The last merge of a card.
    Card(CardRevert),
    /// All the merges of the plan of the ID.
    Plan(i64, PlanRevert),
}

impl RevertOf {
    fn target(&self) -> &str {
        match self {
            Self::Card(c) => &c.target,
            Self::Plan(_, p) => &p.target,
        }
    }

    fn branches(&self) -> &[String] {
        match self {
            Self::Card(c) => std::slice::from_ref(&c.branch),
            Self::Plan(_, p) => &p.branches,
        }
    }

    /// The commits to revert, newest first.
    fn commits(&self) -> &[String] {
        match self {
            Self::Card(c) => std::slice::from_ref(&c.commit),
            Self::Plan(_, p) => &p.commits,
        }
    }

    fn dependents(&self) -> &[String] {
        match self {
            Self::Card(c) => &c.dependents,
            Self::Plan(_, p) => &p.dependents,
        }
    }

    fn source(&self, name: &str) -> RevertSource {
        match self {
            Self::Card(_) => RevertSource::Card(name.to_string()),
            Self::Plan(id, _) => RevertSource::Plan(*id),
        }
    }

    /// The same revert with the data of now. An error when its merges changed.
    fn read_again(&self, svc: &Service, name: &str) -> Result<Self, String> {
        let (now, same) = match self {
            Self::Card(old) => {
                let new = svc.can_revert(name).map_err(|e| e.to_string())?;
                let same = new.merge_id == old.merge_id;
                (Self::Card(new), same)
            }
            Self::Plan(id, old) => {
                let new = svc.can_revert_plan(*id).map_err(|e| e.to_string())?;
                let same = new.merge_ids == old.merge_ids;
                (Self::Plan(*id, new), same)
            }
        };
        if same { Ok(now) } else { Err(format!("the merges of {name} changed; try again")) }
    }
}

/// What the dialog needs at its start.
struct RevertStart {
    of: RevertOf,
    /// `api#12` or `plan #14`.
    name: String,
    title: String,
    repo: PathBuf,
    checks: bool,
    message: String,
}

/// The state of the revert dialog.
pub(super) struct RevertForm {
    /// The number of its dialog. The preview of an old dialog does not go in a new form.
    seq: u64,
    /// `api#12` or `plan #14`.
    name: String,
    title: String,
    repo: PathBuf,
    of: RevertOf,
    message: Entity<TextareaState>,
    pub(super) reason: Entity<TextareaState>,
    /// The text that Kartaro put in `message`.
    first_message: SharedString,
    /// The project has a check command. A revert does not run it.
    checks: bool,
    /// `None` while git calculates.
    preview: Option<Result<Preview, String>>,
}

/// The git part of a revert. The rename is after the commit, so both can run again after a crash.
fn run_git(repo: &Path, of: &RevertOf, name: &str, message: &str) -> Result<Reverted, kartaro_core::Error> {
    for branch in of.branches() {
        revert::check_closed(repo, branch, name)?;
    }
    let done = revert::revert(repo, of.commits(), of.target(), message)?;
    if let Some(newest) = of.commits().first() {
        for branch in of.branches() {
            revert::set_aside(repo, branch, newest)?;
        }
    }
    Ok(done)
}

/// What the revert of a plan does with its archived parts. `None`: the plan has none.
fn archived_text(plan: &PlanRevert) -> Option<String> {
    let cards =
        (plan.archived_cards > 0).then(|| format!("Archived cards that also go to Backlog: {}.", plan.archived_cards));
    let back = plan.archived.then(|| "The plan is archived, and it comes back.".to_string());
    let parts: Vec<String> = cards.into_iter().chain(back).collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl KartaroApp {
    /// Reads if the card of the task dialog can be reverted. An error only hides the button.
    pub(super) fn read_revertable(&mut self) {
        self.revertable = self.detail.as_ref().is_some_and(|d| self.svc.can_revert(&d.task.reference).is_ok());
    }

    /// "Revert…" of the task dialog. Edited fields ask first.
    pub(super) fn revert_card(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.prepare_dialog(PendingDiscard::Revert(reference.to_string()), window, cx) {
            self.open_revert(reference, window, cx);
        }
    }

    // decisions (G-147)
    pub(super) fn open_revert(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = journal::found("read.task", self.svc.task(reference)) else { return };
        let card = match self.svc.can_revert(reference) {
            Ok(card) => card,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let Some(Some(repo)) = self.svc.repo_path(&task.project).or_log("read.repo_path") else {
            return self.error("The repository folder does not exist.", cx);
        };
        let checks = self
            .svc
            .check_for_merge(reference)
            .or_log("read.check_for_merge")
            .is_some_and(|(check, _)| check.is_some());
        let message = revert::message(&task.title, reference, std::slice::from_ref(&card.commit));
        let (of, name) = (RevertOf::Card(card), reference.to_string());
        self.open_revert_form(RevertStart { of, name, title: task.title, repo, checks, message }, window, cx);
    }

    /// "Revert plan…" of the page of a plan (P-94).
    // decisions (G-166)
    pub(super) fn open_plan_revert(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let (plan, revert) = match self.svc.plan(id).and_then(|plan| Ok((plan, self.svc.can_revert_plan(id)?))) {
            Ok(found) => found,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let Some(Some(repo)) = self.svc.repo_path(&plan.project).or_log("read.repo_path") else {
            return self.error("The repository folder does not exist.", cx);
        };
        let checks =
            self.svc.check_for_plan_merge(id).or_log("read.check_for_merge").is_some_and(|(check, _)| check.is_some());
        let title: String = plan.goal.lines().next().unwrap_or_default().chars().take(PLAN_TITLE_CHARS).collect();
        let message = revert::message(&title, revert.branch.trim_start_matches("kartaro/"), &revert.commits);
        let (of, name) = (RevertOf::Plan(id, revert), format!("plan #{id}"));
        self.open_revert_form(RevertStart { of, name, title, repo, checks, message }, window, cx);
    }

    fn open_revert_form(&mut self, start: RevertStart, window: &mut Window, cx: &mut Context<Self>) {
        let RevertStart { of, name, title, repo, checks, message } = start;
        let message = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).default_value(message));
        let reason = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6).placeholder("Why do you revert it?"));
        let spec = DialogSpec {
            width: REVERT_W,
            title: |app, _, _| {
                let name = app.revert_form.as_ref().map(|f| f.name.as_str()).unwrap_or_default();
                div().child(SharedString::from(format!("Revert {name}"))).into_any_element()
            },
            body: |app, _, cx| app.render_revert(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let seq = self.dialog_seq;
        let first_message = message.read(cx).value();
        let (folder, commits, target) = (repo.clone(), of.commits().to_vec(), of.target().to_string());
        self.revert_form =
            Some(RevertForm { seq, name, title, repo, of, first_message, message, reason, checks, preview: None });
        let work = cx
            .background_executor()
            .spawn(async move { revert::preview(&folder, &commits, &target).map_err(|e| e.to_string()) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.revert_form.as_mut().filter(|f| f.seq == seq) {
                    form.preview = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reverts on a background thread, then moves the cards to Backlog. A close of the dialog does
    /// not stop it.
    fn run_revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.revert_form else { return };
        let name = form.name.clone();
        if self.reverting.contains(&name) {
            return;
        }
        // The cards can change while the dialog is open.
        let of = match form.of.read_again(&self.svc, &name) {
            Ok(of) => of,
            Err(e) => return self.error(e, cx),
        };
        let repo = form.repo.clone();
        let message = form.message.read(cx).value().to_string();
        let reason = form.reason.read(cx).value().to_string();
        self.reverting.insert(name.clone());
        self.git_work += 1;
        cx.notify();
        let (git_of, git_name) = (of.clone(), name.clone());
        let work = cx
            .background_executor()
            .spawn(async move { run_git(&repo, &git_of, &git_name, &message).map_err(|e| e.to_string()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.git_work -= 1;
                this.reverting.remove(&name);
                let saved = match result {
                    Ok(done) => {
                        let saved = this.write(cx, |svc| match &of {
                            RevertOf::Card(card) => {
                                svc.finish_revert(&Actor::Human, &name, card.merge_id, &done, Some(reason)).map(|_| ())
                            }
                            RevertOf::Plan(id, plan) => {
                                svc.finish_plan_revert(&Actor::Human, *id, &plan.merge_ids, &done, Some(reason))
                            }
                        });
                        if saved {
                            this.notice(format!("Reverted {name} in {}", done.target), cx);
                        }
                        saved
                    }
                    Err(e) => {
                        this.error(e, cx);
                        false
                    }
                };
                if saved && this.revert_form.as_ref().is_some_and(|f| f.name == name) {
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes a card whose agent reverts and resolves the conflicts (P-d20261230-3).
    fn send_revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.revert_form else { return };
        let Some(Ok(preview)) = &form.preview else { return };
        let conflicts = preview.conflicts.clone();
        let name = form.name.clone();
        // The cards can change while the dialog is open.
        let of = match form.of.read_again(&self.svc, &name) {
            Ok(of) => of.source(&name),
            Err(e) => return self.error(e, cx),
        };
        let reason = form.reason.read(cx).value().to_string();
        let mut card = None;
        if self.write(cx, |svc| {
            card = Some(svc.create_revert_card(&Actor::Human, &of, &conflicts, &reason)?.reference);
            Ok(())
        }) && let Some(card) = card
        {
            self.notice(format!("{card} reverts {name}"), cx);
            window.close_dialog(cx);
        }
        cx.notify();
    }

    /// `true` when the user changed the commit message or gave a reason.
    pub(super) fn revert_has_changes(&self, cx: &gpui::App) -> bool {
        self.revert_form.as_ref().is_some_and(|f| {
            f.message.read(cx).value() != f.first_message || !f.reason.read(cx).value().trim().is_empty()
        })
    }

    fn render_revert(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.discard.is_some() {
            return self.render_discard(cx);
        }
        let Some(form) = &self.revert_form else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let danger = cx.theme().danger;
        let warning = theme::question_color();
        let mono = cx.theme().mono_font_family.clone();
        let small = |text: String| div().text_xs().text_color(muted).child(text);
        let line = |icon: Icon, color: gpui::Hsla, text: String| {
            h_flex()
                .gap_2()
                .items_start()
                .child(icon.small().flex_none().text_color(color))
                .child(div().flex_1().min_w_0().text_sm().child(text))
        };

        let target = h_flex()
            .gap_2()
            .flex_wrap()
            .text_sm()
            .font_family(mono)
            .children(form.of.commits().iter().map(|c| c.chars().take(7).collect::<String>()))
            .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
            .child(form.of.target().to_string());

        let mut summary = v_flex().gap_1().p_3().rounded(cx.theme().radius).bg(cx.theme().muted.opacity(0.5));
        let mut ready = false;
        let mut conflict = false;
        match &form.preview {
            None => summary = summary.child(line(Lucide::Clock.into(), muted, "Calculating the revert…".into())),
            Some(Err(e)) => summary = summary.child(line(IconName::TriangleAlert.into(), danger, e.clone())),
            Some(Ok(p)) if !p.conflicts.is_empty() => {
                conflict = true;
                let text = format!("Conflict with {} in {}", form.of.target(), count(p.conflicts.len(), "file"));
                summary = summary.child(line(IconName::TriangleAlert.into(), danger, text));
                for file in p.conflicts.iter().take(CONFLICTS_SHOWN) {
                    summary = summary.child(small(file.clone()).pl_6().truncate());
                }
                if p.conflicts.len() > CONFLICTS_SHOWN {
                    let more = p.conflicts.len() - CONFLICTS_SHOWN;
                    summary = summary.child(small(format!("and {more} more")).pl_6());
                }
                summary = summary.child(small("Nothing changed.".into()).pl_6().pt_1());
            }
            Some(Ok(p)) => {
                ready = true;
                let text = if p.reverted {
                    let what = if matches!(form.of, RevertOf::Card(_)) { "card moves" } else { "cards move" };
                    format!("The code is already gone from {}. No new commit: only the {what}.", form.of.target())
                } else {
                    format!("No conflict. {}, +{} −{}", count(p.files, "file"), p.added, p.removed)
                };
                summary = summary.child(line(IconName::CircleCheck.into(), theme::hex(theme::GREEN), text));
            }
        }
        if !form.of.dependents().is_empty() {
            let what = if matches!(form.of, RevertOf::Card(_)) { "These cards" } else { "These cards and plans" };
            let text =
                format!("{what} can need the code, and they do not change: {}.", form.of.dependents().join(", "));
            summary = summary.child(line(IconName::TriangleAlert.into(), warning, text));
        }
        if let RevertOf::Card(card) = &form.of
            && card.older > 0
        {
            let text = "Only the last merge is reverted. The code of the older merges stays.";
            summary = summary.child(line(IconName::TriangleAlert.into(), warning, text.into()));
        }

        if let RevertOf::Plan(_, plan) = &form.of
            && let Some(text) = archived_text(plan)
        {
            summary = summary.child(line(IconName::TriangleAlert.into(), warning, text));
        }

        let cards = match &form.of {
            RevertOf::Card(_) => "The card goes to Backlog.".to_string(),
            RevertOf::Plan(_, plan) => format!("All the cards of the plan ({}) go to Backlog.", plan.cards),
        };
        let push = if form.checks {
            "Kartaro does not push, and the check command does not run."
        } else {
            "Kartaro does not push."
        };
        let after = if conflict {
            let what = "An agent reverts the code and resolves the conflict in a new card.";
            format!("{what} After the merge of that card: {cards} {push}")
        } else {
            format!("{cards} {push}")
        };
        let busy = self.reverting.contains(&form.name);
        let field = |label: &'static str, state: &Entity<TextareaState>, cx: &mut Context<Self>| {
            v_flex().gap_1p5().child(section_label(label, cx)).child(Textarea::new(state))
        };
        let message = field("Commit message", &form.message, cx);
        let reason = field("Reason (optional)", &form.reason, cx);
        let cancel = Button::new("revert-cancel")
            .label(if busy { "Close" } else { "Cancel" })
            .outline()
            .small()
            .on_click(cx.listener(|this, _, window, cx| this.try_close_dialog(window, cx)));
        let run = if conflict {
            Button::new("revert-send")
                .label("Send to agent")
                .primary()
                .small()
                .disabled(busy)
                .on_click(cx.listener(|this, _, window, cx| this.send_revert(window, cx)))
        } else {
            Button::new("revert-run")
                .label(if busy { "Reverting…" } else { "Revert" })
                .primary()
                .small()
                .disabled(!ready || busy)
                .on_click(cx.listener(|this, _, window, cx| this.run_revert(window, cx)))
        };

        v_flex()
            .gap_4()
            .py_1()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(format!("{} {}", form.name, form.title)),
            )
            .child(target)
            .child(summary)
            // The agent writes its own message.
            .when(!conflict, |d| d.child(message))
            .child(reason)
            .child(div().text_xs().text_color(muted).child(after))
            .child(h_flex().gap_2().child(div().flex_1()).child(cancel).child(run))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("git");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn an_open_branch_changes_nothing_and_a_closed_one_reverts() {
        let dir = std::env::temp_dir().join(format!("kartaro-gui-revert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("folder");
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "user.email", "a@b.c"]);
        git(&dir, &["config", "user.name", "a"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&dir, &["checkout", "-q", "-b", "work"]);
        std::fs::write(dir.join("a"), "a").expect("write");
        git(&dir, &["add", "a"]);
        git(&dir, &["commit", "-q", "-m", "a"]);
        git(&dir, &["checkout", "-q", "main"]);
        git(&dir, &["merge", "-q", "--no-ff", "-m", "merge", "work"]);
        let start = git(&dir, &["rev-parse", "main"]);
        let card = RevertOf::Card(CardRevert {
            merge_id: 1,
            branch: "work".into(),
            target: "main".into(),
            commit: start.clone(),
            older: 0,
            dependents: Vec::new(),
        });
        git(&dir, &["checkout", "-q", "work"]);
        assert!(run_git(&dir, &card, "api#1", "revert").is_err());
        assert_eq!(git(&dir, &["rev-parse", "main"]), start);
        git(&dir, &["checkout", "-q", "main"]);
        let done = run_git(&dir, &card, "api#1", "revert").expect("revert");
        assert_eq!(git(&dir, &["rev-parse", "main"]), done.commit);
        assert!(!dir.join("a").exists());
        assert_eq!(git(&dir, &["branch", "--list", "work"]), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_text_of_the_archived_parts() {
        let mut plan = PlanRevert {
            merge_ids: vec![1],
            branch: "b".into(),
            branches: vec!["b".into()],
            target: "main".into(),
            commits: vec!["c".into()],
            cards: 2,
            archived_cards: 0,
            archived: false,
            dependents: Vec::new(),
        };
        assert_eq!(archived_text(&plan), None);
        plan.archived_cards = 2;
        plan.archived = true;
        let text = "Archived cards that also go to Backlog: 2. The plan is archived, and it comes back.";
        assert_eq!(archived_text(&plan).as_deref(), Some(text));
    }
}
