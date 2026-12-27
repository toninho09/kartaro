//! The revert dialog of a card in done (P-77) and of a merged plan (P-94).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::revert::Preview;

use super::dialogs::{DialogSpec, PendingDiscard};
use super::{KartaroApp, section_label};
use crate::theme;
use kartaro_app::revert::{RevertOf, RevertStart, archived_text};
use kartaro_app::text::count;

const REVERT_W: f32 = 520.;
/// The conflict files that the dialog shows.
const CONFLICTS_SHOWN: usize = 8;

/// The state of the revert dialog.
pub(super) struct RevertForm {
    /// The number of its dialog. The preview of an old dialog does not go in a new form.
    seq: u64,
    start: RevertStart,
    message: Entity<TextareaState>,
    pub(super) reason: Entity<TextareaState>,
    /// The text that Kartaro put in `message`.
    first_message: SharedString,
    /// `None` while git calculates.
    preview: Option<Result<Preview, String>>,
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

    pub(super) fn open_revert(&mut self, reference: &str, window: &mut Window, cx: &mut Context<Self>) {
        match RevertStart::card(&self.svc, reference) {
            Ok(start) => self.open_revert_form(start, window, cx),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    /// "Revert plan…" of the page of a plan (P-94).
    pub(super) fn open_plan_revert(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        match RevertStart::plan(&self.svc, id) {
            Ok(start) => self.open_revert_form(start, window, cx),
            Err(e) => self.error(e.to_string(), cx),
        }
    }

    fn open_revert_form(&mut self, start: RevertStart, window: &mut Window, cx: &mut Context<Self>) {
        let message = start.message.clone();
        let message = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).default_value(message));
        let reason = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6).placeholder("Why do you revert it?"));
        let spec = DialogSpec {
            width: REVERT_W,
            title: |app, _, _| {
                let name = app.revert_form.as_ref().map(|f| f.start.name.as_str()).unwrap_or_default();
                div().child(SharedString::from(format!("Revert {name}"))).into_any_element()
            },
            body: |app, _, cx| app.render_revert(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        let seq = self.dialog_seq;
        let first_message = message.read(cx).value();
        self.revert_form =
            Some(RevertForm { seq, start: start.clone(), first_message, message, reason, preview: None });
        let work = cx.background_executor().spawn(async move { start.preview().map_err(|e| e.to_string()) });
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
        let name = form.start.name.clone();
        if self.reverting.contains(&name) {
            return;
        }
        let start = match form.start.read_again(&self.svc) {
            Ok(start) => start,
            Err(e) => return self.error(e.to_string(), cx),
        };
        let message = form.message.read(cx).value().to_string();
        let reason = form.reason.read(cx).value().to_string();
        self.reverting.insert(name.clone());
        self.git_work += 1;
        cx.notify();
        let git = start.clone();
        let work = cx.background_executor().spawn(async move { git.run(&message).map_err(|e| e.to_string()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.git_work -= 1;
                this.reverting.remove(&name);
                let saved = match result {
                    Ok(done) => {
                        let saved = this.write(cx, |svc| start.finish(svc, &done, reason));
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
                if saved && this.revert_form.as_ref().is_some_and(|f| f.start.name == name) {
                    window.close_dialog(cx);
                }
                cx.notify();
            });
        })
        .detach();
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
            .children(form.start.of.commits().iter().map(|c| c.chars().take(7).collect::<String>()))
            .child(Icon::new(IconName::ArrowRight).xsmall().text_color(muted))
            .child(form.start.of.target().to_string());

        let mut summary = v_flex().gap_1().p_3().rounded(cx.theme().radius).bg(cx.theme().muted.opacity(0.5));
        let mut ready = false;
        match &form.preview {
            None => summary = summary.child(line(Lucide::Clock.into(), muted, "Calculating the revert…".into())),
            Some(Err(e)) => summary = summary.child(line(IconName::TriangleAlert.into(), danger, e.clone())),
            Some(Ok(p)) if !p.conflicts.is_empty() => {
                let text = format!("Conflict with {} in {}", form.start.of.target(), count(p.conflicts.len(), "file"));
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
                    let what = if matches!(form.start.of, RevertOf::Card(_)) { "card moves" } else { "cards move" };
                    format!("The code is already gone from {}. No new commit: only the {what}.", form.start.of.target())
                } else {
                    format!("No conflict. {}, +{} −{}", count(p.files, "file"), p.added, p.removed)
                };
                summary = summary.child(line(IconName::CircleCheck.into(), theme::hex(theme::GREEN), text));
            }
        }
        if !form.start.of.dependents().is_empty() {
            let what = if matches!(form.start.of, RevertOf::Card(_)) { "These cards" } else { "These cards and plans" };
            let text =
                format!("{what} can need the code, and they do not change: {}.", form.start.of.dependents().join(", "));
            summary = summary.child(line(IconName::TriangleAlert.into(), warning, text));
        }
        if let RevertOf::Card(card) = &form.start.of
            && card.older > 0
        {
            let text = "Only the last merge is reverted. The code of the older merges stays.";
            summary = summary.child(line(IconName::TriangleAlert.into(), warning, text.into()));
        }

        if let RevertOf::Plan(_, plan) = &form.start.of
            && let Some(text) = archived_text(plan)
        {
            summary = summary.child(line(IconName::TriangleAlert.into(), warning, text));
        }

        let cards = match &form.start.of {
            RevertOf::Card(_) => "The card goes to Backlog.".to_string(),
            RevertOf::Plan(_, plan) => format!("All the cards of the plan ({}) go to Backlog.", plan.cards),
        };
        let push = if form.start.checks {
            "Kartaro does not push, and the check command does not run."
        } else {
            "Kartaro does not push."
        };
        let after = format!("{cards} {push}");
        let busy = self.reverting.contains(&form.start.name);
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
        let run = Button::new("revert-run")
            .label(if busy { "Reverting…" } else { "Revert" })
            .primary()
            .small()
            .disabled(!ready || busy)
            .on_click(cx.listener(|this, _, window, cx| this.run_revert(window, cx)));

        v_flex()
            .gap_4()
            .py_1()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(format!("{} {}", form.start.name, form.start.title)),
            )
            .child(target)
            .child(summary)
            .child(message)
            .child(reason)
            .child(div().text_xs().text_color(muted).child(after))
            .child(h_flex().gap_2().child(div().flex_1()).child(cancel).child(run))
            .into_any_element()
    }
}
