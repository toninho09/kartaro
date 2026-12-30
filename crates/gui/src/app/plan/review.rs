//! The review of a draft by an agent on the page of a plan: its state, its comments and the questions of
//! the planner.
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, IconName, Sizable, h_flex, v_flex};
use kartaro_core::journal::OrLog;
use kartaro_core::{Actor, CardReviewers, DraftReview, DraftReviewState, Plan, PlanQuestion, SessionOwner, Verdict};

use super::super::reviewer_picker::{ReviewerPicker, ReviewersPicked, single};
use super::super::{KartaroApp, question::AnswerForm};
use super::page::note;
use crate::theme;

/// The review state of the open plan page.
pub(in crate::app) struct ReviewPanel {
    /// The rounds, oldest first.
    reviews: Vec<DraftReview>,
    /// The open question of the planner.
    asked: Option<PlanQuestion>,
    /// The form of the open question of the planner.
    question: Option<Entity<AnswerForm>>,
    /// The reviewer for "Review draft". `None`: the reviewer of the plan.
    reviewer: Option<CardReviewers>,
    picker: Entity<ReviewerPicker>,
}

impl ReviewPanel {
    pub(super) fn new(cx: &mut Context<KartaroApp>) -> Self {
        let picker = ReviewerPicker::new(cx, "draft-reviewer-page");
        cx.subscribe(&picker, |this, _, ReviewersPicked(choice), cx| {
            if let Some(page) = &mut this.plan_page {
                let panel = &mut page.review;
                panel.reviewer = choice.clone().map(|new| single(panel.reviewer.as_ref(), new));
                cx.notify();
            }
        })
        .detach();
        Self { reviews: Vec::new(), asked: None, question: None, reviewer: None, picker }
    }

    /// `true` while an agent reviews or changes the draft. The human only reads it then.
    pub(super) fn running(&self) -> bool {
        self.reviews.last().is_some_and(|r| r.state.active())
    }
}

impl KartaroApp {
    /// Reads the rounds and the open question of the plan on the screen. The renders run no SQL (G-67).
    pub(super) fn load_plan_review(&mut self) {
        let Some(page) = &mut self.plan_page else { return };
        page.review.reviews = self.svc.draft_reviews(page.id).or_log("read.draft_reviews").unwrap_or_default();
        page.review.asked = self.svc.open_plan_question(page.id).or_log("read.plan_question").flatten();
    }

    /// Makes the form of a new question. A render calls it, because the form needs the window.
    pub(super) fn sync_review_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = cx.weak_entity();
        let Some(page) = &mut self.plan_page else { return };
        let asked = page.review.asked.clone();
        if page.review.question.as_ref().map(|f| f.read(cx).id) != asked.as_ref().map(|q| q.id) {
            let id = page.id;
            page.review.question =
                asked.map(|q| cx.new(|cx| AnswerForm::for_plan(app, id, q.id, q.questions, window, cx)));
        }
    }

    fn request_plan_review(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.save_plan_page(cx) {
            return;
        }
        let reviewer = self.plan_page.as_ref().and_then(|p| p.review.reviewer.clone());
        self.write(cx, |svc| svc.request_draft_review(&Actor::Human, id, reviewer.as_ref()));
    }

    /// The conversation of the reviewer, when it has one.
    fn show_reviewer(&mut self, plan: i64, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.svc.last_session(SessionOwner::DraftReview(plan)).or_log("read.last_session").flatten();
        match session.and_then(|s| self.talk_of_session(s.id, cx)) {
            Some(id) => self.show_terminal(id, window, cx),
            None => self.error("The reviewer has no conversation to show", cx),
        }
    }

    /// The lines of the review: the state, the comments and the question.
    pub(super) fn render_plan_review(&self, plan: &Plan, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(page) = &self.plan_page else { return Vec::new() };
        let panel = &page.review;
        let id = plan.id;
        let (accent, warning) = (theme::hex(theme::ACCENT), cx.theme().warning);
        let mut notes = Vec::new();
        if let Some(form) = &panel.question {
            let block = v_flex()
                .flex_none()
                .px_4()
                .py_2()
                .gap_1()
                .child(div().text_sm().child("The planner has a question"))
                .child(form.clone());
            notes.push(block.into_any_element());
        }
        let Some(last) = panel.reviews.last() else { return notes };
        let see = Button::new("plan-see-reviewer")
            .label("Show the reviewer")
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| this.show_reviewer(id, window, cx)));
        if last.state.active() {
            let who = match last.state {
                DraftReviewState::Revise | DraftReviewState::Revising => "the planner answers",
                _ => "the reviewer reads the draft",
            };
            let stop = Button::new("plan-stop-review").label("Stop review").outline().xsmall().on_click(cx.listener(
                move |this, _, _, cx| {
                    this.write(cx, |svc| svc.stop_draft_review(&Actor::Human, id));
                },
            ));
            notes.push(note(IconName::Info, accent, format!("Review round {}: {who}.", last.round), Some(stop)));
        } else if last.state == DraftReviewState::Failed {
            notes.push(note(IconName::TriangleAlert, warning, format!("The review stopped: {}", last.error), None));
        }
        let Some(review) = panel.reviews.iter().rev().find(|r| r.verdict.is_some()) else { return notes };
        if review.verdict == Some(Verdict::Changes) && !last.state.active() {
            notes.push(note(IconName::TriangleAlert, warning, "The reviewer did not approve this draft.", Some(see)));
        } else {
            notes.push(note(IconName::Info, accent, "The comments of the reviewer:", Some(see)));
        }
        let card = |n: i64| {
            let item = page.draft.items.iter().enumerate().find(|(_, d)| d.item.id == n);
            item.map_or_else(|| format!("Removed card {n}"), |(i, d)| format!("{}. {}", i + 1, d.item.title))
        };
        let mut lines = vec![review.comment.clone()];
        lines.extend(review.points.iter().map(|p| format!("{}: {}", card(p.card), p.comment)));
        lines.extend(review.replies.iter().map(|p| format!("Planner, {}: {}", card(p.card), p.comment)));
        let list = v_flex()
            .id("plan-review-comments")
            .flex_none()
            .max_h(crate::theme::px(160.))
            .overflow_y_scroll()
            .px_4()
            .py_1p5()
            .gap_1()
            .text_xs()
            .children(lines.into_iter().filter(|l| !l.trim().is_empty()).map(|l| div().child(l)));
        notes.push(list.into_any_element());
        notes
    }

    /// "Review draft" and its reviewer.
    pub(super) fn render_review_request(&self, plan: &Plan, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page = self.plan_page.as_ref()?;
        let panel = &page.review;
        if panel.running() {
            return None;
        }
        let id = plan.id;
        panel.picker.update(cx, |p, _| p.sync(&plan.project, &page.workflow, panel.reviewer.as_ref()));
        let ask = Button::new("plan-review-draft")
            .label("Review draft")
            .outline()
            .small()
            .on_click(cx.listener(move |this, _, _, cx| this.request_plan_review(id, cx)));
        Some(h_flex().flex_none().gap_2().child(panel.picker.clone()).child(ask).into_any_element())
    }
}
