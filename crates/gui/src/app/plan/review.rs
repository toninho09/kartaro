//! The review of a draft by an agent on the page of a plan: its state, its comments and the questions of
//! the planner and of the reviewer.
//! Doc: docs/gui/agents/plan-draft.md

use std::collections::HashSet;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::timeline::time_label;
use kartaro_core::{
    Actor, CardPoint, CardReviewers, Draft, DraftReview, DraftReviewState, Plan, PlanState, SessionOwner, TalkQuestion,
    Verdict, now,
};

use super::super::reviewer_picker::{ReviewerPicker, ReviewersPicked, single, summary};
use super::super::{KartaroApp, question::AnswerForm, section_label};
use super::page::{PlanTab, badge, note};
use crate::app::conversation::Step;
use crate::terminal::TerminalSession;
use crate::theme;
use crate::theme::px;

/// The steps of the agent in the tab "Review".
const STEPS: usize = 12;

/// A round that waits for more seconds than this waits for a usage limit.
const LONG_WAIT: i64 = 30;

/// An open question of an agent of the plan.
struct Asked {
    /// `true`: a question in the conversation of the agent. `false`: a question with `ask_human`. Each kind
    /// has its own IDs.
    talk: bool,
    id: i64,
    /// The reviewer asks, not the planner.
    reviewer: bool,
    ask: TalkQuestion,
}

/// The review state of the open plan page.
pub(in crate::app) struct ReviewPanel {
    /// The rounds, oldest first.
    reviews: Vec<DraftReview>,
    /// The number of rounds of the loop.
    rounds: Option<i64>,
    /// The planner works, also with no terminal and no conversation to show.
    pub(super) planner_runs: bool,
    /// The loop that shows the time and the steps each second runs.
    ticking: bool,
    asked: Vec<Asked>,
    /// One form for each open question, in the order of `asked`.
    forms: Vec<((bool, i64), Entity<AnswerForm>)>,
    /// The reviewer for "Review draft". `None`: the reviewer of the plan.
    reviewer: Option<CardReviewers>,
    picker: Entity<ReviewerPicker>,
    /// The comments that the human does not send to the planner: the review and the position in it.
    left_out: HashSet<(i64, usize)>,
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
        Self {
            reviews: Vec::new(),
            rounds: None,
            planner_runs: false,
            ticking: false,
            asked: Vec::new(),
            forms: Vec::new(),
            reviewer: None,
            picker,
            left_out: HashSet::new(),
        }
    }

    /// The conversation of the agent that works on the review now.
    pub(in crate::app) fn working_session(&self) -> Option<i64> {
        let last = self.reviews.last()?;
        matches!(last.state, DraftReviewState::Reviewing | DraftReviewState::Revising).then_some(last.session)?
    }

    /// `true` while an agent reviews or changes the draft. The human only reads it then.
    pub(super) fn running(&self) -> bool {
        self.reviews.last().is_some_and(|r| r.state.active())
    }

    /// The comments of the reviewer about the card `card` of the draft `revision`.
    pub(super) fn comments_on(&self, revision: i64, card: i64) -> Vec<&CardPoint> {
        points_on(&self.reviews, revision, card)
    }

    /// The label of the tab, with the number of comments on the draft `revision`.
    pub(super) fn tab_label(&self, revision: i64) -> String {
        match verdict(&self.reviews).filter(|r| r.revision == revision).map_or(0, comment_count) {
            0 => "Review".into(),
            n => format!("Review ({n})"),
        }
    }
}

/// The last round with a verdict.
fn verdict(reviews: &[DraftReview]) -> Option<&DraftReview> {
    reviews.iter().rev().find(|r| r.verdict.is_some())
}

/// The comments of an older draft do not count: the planner can have changed the card.
fn points_on(reviews: &[DraftReview], revision: i64, card: i64) -> Vec<&CardPoint> {
    let review = verdict(reviews).filter(|r| r.revision == revision);
    review.map_or(Vec::new(), |r| r.points.iter().filter(|p| p.card == card).collect())
}

fn comment_count(review: &DraftReview) -> usize {
    review.points.len() + usize::from(!review.comment.trim().is_empty())
}

fn comments_text(count: usize) -> String {
    if count == 1 { "1 comment".into() } else { format!("{count} comments") }
}

/// `true` when the comment of the human has the text of the reviewer.
fn is_used(comment: &str, text: &str) -> bool {
    comment.contains(text.trim())
}

/// Adds the text of the reviewer after the text of the human.
fn add_text(comment: &mut String, text: &str) {
    if is_used(comment, text) {
        return;
    }
    let old = comment.trim_end();
    *comment = if old.is_empty() { text.trim().into() } else { format!("{old}\n\n{}", text.trim()) };
}

/// The comments of a review for the planner: the position in the review, the card and the text. The position 0
/// is the comment on the whole plan. A comment on a removed card, or one that the planner has, is not here.
fn to_send<'a>(review: &'a DraftReview, draft: &Draft, asked: Option<&Draft>) -> Vec<(usize, Option<i64>, &'a str)> {
    // The planner can have changed the card already.
    if review.revision != draft.revision {
        return Vec::new();
    }
    let general = std::iter::once((None, review.comment.as_str()));
    let points = review.points.iter().map(|p| (Some(p.card), p.comment.as_str()));
    let on = |draft: &Draft, card: Option<i64>| match card {
        None => Some(draft.notes.clone()),
        Some(card) => draft.items.iter().find(|d| d.item.id == card).map(|d| d.comment.clone()),
    };
    let sent = |card, text: &str| asked.and_then(|a| on(a, card)).is_some_and(|c| is_used(&c, text));
    let all = general.chain(points).enumerate().map(|(n, (card, text))| (n, card, text));
    all.filter(|(_, card, text)| !text.trim().is_empty() && on(draft, *card).is_some() && !sent(*card, text)).collect()
}

/// The draft with the comments of the reviewer after those of the human.
fn with_comments(draft: &Draft, comments: &[(usize, Option<i64>, &str)]) -> Draft {
    let mut draft = draft.clone();
    for (_, card, text) in comments {
        match card {
            None => add_text(&mut draft.notes, text),
            Some(card) => {
                if let Some(d) = draft.items.iter_mut().find(|d| d.item.id == *card) {
                    add_text(&mut d.comment, text);
                }
            }
        }
    }
    draft
}

/// The time of a work, for example `45s` or `3m 05s`.
fn work_time(secs: i64) -> String {
    match secs.max(0) {
        s @ 0..60 => format!("{s}s"),
        s => format!("{}m {:02}s", s / 60, s % 60),
    }
}

/// The round, what the agent does and its time. `asker`: an agent asks the human, `true` for the reviewer.
fn state_text(review: &DraftReview, rounds: Option<i64>, asker: Option<bool>, now: i64) -> String {
    let round = match rounds {
        // The human can lower the number of rounds while the loop runs.
        Some(rounds) => format!("Review round {} of {}", review.round, rounds.max(review.round)),
        None => "Review".into(),
    };
    let planner =
        matches!(review.state, DraftReviewState::Revise | DraftReviewState::Revising) || review.verdict.is_some();
    let agent = if planner { "planner" } else { "reviewer" };
    let what = match (asker, review.state) {
        (Some(true), _) => "the reviewer waits for your answer".into(),
        (Some(false), _) => "the planner waits for your answer".into(),
        (None, DraftReviewState::Queued | DraftReviewState::Revise) if review.resume_at > now + LONG_WAIT => {
            format!("the {agent} waits for its usage limit until {}", time_label(review.resume_at))
        }
        (None, DraftReviewState::Reviewing) => "the reviewer reads the draft".into(),
        (None, DraftReviewState::Revising) => "the planner answers the comments".into(),
        _ => format!("the {agent} starts"),
    };
    let works = matches!(review.state, DraftReviewState::Reviewing | DraftReviewState::Revising);
    let time = if works { format!(" · {}", work_time(now - review.started_at)) } else { String::new() };
    format!("{round}: {what}{time}")
}

impl KartaroApp {
    /// Reads the rounds and the open questions of the plan on the screen. The renders run no SQL.
    pub(super) fn load_plan_review(&mut self) {
        let Some(page) = &mut self.plan_page else { return };
        let id = page.id;
        page.review.reviews = self.svc.draft_reviews(id).or_log("read.draft_reviews").unwrap_or_default();
        page.review.rounds = self.svc.draft_review_rounds(id).or_log("read.draft_review");
        page.review.planner_runs = self
            .svc
            .last_session(SessionOwner::Plan(id))
            .or_log("read.last_session")
            .flatten()
            .is_some_and(|s| s.running);
        let planner = self.svc.open_plan_question(id).or_log("read.plan_question").flatten();
        let planner =
            planner.map(|q| Asked { talk: false, id: q.id, reviewer: false, ask: TalkQuestion::new(q.questions) });
        let talks = self.svc.plan_talk_questions(id).or_log("read.plan_talk_questions").unwrap_or_default();
        let talks = talks.into_iter().filter_map(|(owner, request)| {
            let reviewer = matches!(owner, SessionOwner::DraftReview(_));
            Some(Asked { talk: true, id: request.id, reviewer, ask: request.question()? })
        });
        page.review.asked = planner.into_iter().chain(talks).collect();
    }

    /// Who asks the human about the open plan `id`, for "Waiting for me".
    pub(super) fn plan_asker(&self, id: i64) -> Option<&'static str> {
        let talks = self.svc.plan_talk_questions(id).or_log("read.plan_talk_questions").unwrap_or_default();
        if talks.iter().any(|(owner, _)| matches!(owner, SessionOwner::DraftReview(_))) {
            return Some("The reviewer asks a question.");
        }
        let planner = self.svc.open_plan_question(id).or_log("read.plan_question").flatten();
        (!talks.is_empty() || planner.is_some()).then_some("The planner asks a question.")
    }

    /// Makes the forms of the new questions. A render calls it, because a form needs the window.
    /// Draws the time and the steps of the agent each second while a review runs.
    fn tick_review(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.plan_page.as_mut().map(|p| &mut p.review) else { return };
        if panel.ticking || !panel.running() {
            return;
        }
        panel.ticking = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let on = this.update(cx, |this, cx| {
                    let Some(panel) = this.plan_page.as_mut().map(|p| &mut p.review) else { return false };
                    panel.ticking = panel.running();
                    cx.notify();
                    panel.ticking
                });
                if !on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The steps of the agent that works on the review. Empty for an agent with no ACP.
    fn review_steps(&self, cx: &gpui::App) -> Vec<Step> {
        let session = self.plan_page.as_ref().and_then(|p| p.review.working_session());
        let talk = session.and_then(|id| self.talks.iter().map(|t| t.read(cx)).find(|t| t.session.id == id));
        talk.map(|t| t.steps()).unwrap_or_default()
    }

    /// What the agent of the review does now: the round, the time and the last steps.
    fn render_review_work(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = &self.plan_page.as_ref()?.review;
        let last = panel.reviews.last().filter(|r| r.state.active())?;
        let (muted, border, radius) = (cx.theme().muted_foreground, cx.theme().border, cx.theme().radius);
        let session = panel.working_session();
        let steps = self.review_steps(cx);
        let hidden = steps.len().saturating_sub(STEPS);
        let rows = steps.iter().skip(hidden).map(|s| {
            let icon = match s.done {
                None => Icon::new(Lucide::MessageSquare).text_color(muted),
                Some(_) if s.failed => Icon::new(IconName::Close).text_color(cx.theme().danger),
                Some(true) => Icon::new(Lucide::Check).text_color(theme::hex(theme::GREEN)),
                Some(false) => Icon::new(Lucide::LoaderCircle).text_color(theme::hex(theme::ACCENT)),
            };
            h_flex()
                .gap_2()
                .text_xs()
                .child(icon.xsmall())
                .child(div().flex_1().min_w_0().truncate().child(s.text.clone()))
        });
        // Only an agent with ACP has a conversation to show.
        let talks = self.talks.iter().any(|t| Some(t.read(cx).session.id) == session);
        let empty = steps.is_empty().then_some(match session {
            None => "The agent did not start yet.",
            Some(_) if talks => "The agent starts…",
            Some(_) => "This agent does not show its steps. The result shows here at the end.",
        });
        let quiet = |text: String| div().text_xs().text_color(muted).child(text);
        let open = session.filter(|_| talks).map(|session| {
            Button::new("plan-open-review-agent").label("Open the conversation").ghost().xsmall().on_click(cx.listener(
                move |this, _, window, cx| match this.talk_of_session(session, cx) {
                    Some(id) => this.show_terminal(id, window, cx),
                    None => this.error("The agent has no conversation to show", cx),
                },
            ))
        });
        let block = v_flex()
            .gap_1p5()
            .p_3()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(state_text(
                last,
                panel.rounds,
                panel.asked.first().map(|q| q.reviewer),
                now(),
            )))
            .children((hidden > 0).then(|| quiet(format!("{hidden} earlier steps"))))
            .children(rows)
            .children(empty.map(|t| quiet(t.into())));
        let head = h_flex().gap_2().child(div().flex_1().child(section_label("Now", cx))).children(open);
        Some(v_flex().gap_2().child(head).child(block).into_any_element())
    }

    pub(super) fn sync_review_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tick_review(cx);
        let app = cx.weak_entity();
        let Some(page) = &mut self.plan_page else { return };
        let (plan, panel) = (page.id, &mut page.review);
        let mut old = std::mem::take(&mut panel.forms);
        for q in &panel.asked {
            let key = (q.talk, q.id);
            let form = match old.iter().position(|(k, _)| *k == key) {
                Some(at) => old.swap_remove(at).1,
                None => {
                    let (app, ask) = (app.clone(), q.ask.clone());
                    cx.new(|cx| match q.talk {
                        true => AnswerForm::for_talk(app, q.id, ask, window, cx),
                        false => AnswerForm::for_plan(app, plan, q.id, ask.questions, window, cx),
                    })
                }
            };
            panel.forms.push((key, form));
        }
    }

    fn request_plan_review(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.save_plan_page(cx) {
            return;
        }
        let reviewer = self.plan_page.as_ref().and_then(|p| p.review.reviewer.clone());
        if self.write(cx, |svc| svc.request_draft_review(&Actor::Human, id, reviewer.as_ref())) {
            // The dispatcher starts the planner again with no terminal.
            let of_plan = |t: &Entity<TerminalSession>| Some(t.read(cx)).filter(|t| t.plan == Some(id)).map(|t| t.id);
            let terminals: Vec<u64> = self.terminals.iter().filter_map(of_plan).collect();
            for terminal in terminals {
                self.stop_terminal(terminal, cx);
            }
            if let Some(page) = &mut self.plan_page {
                page.tab = PlanTab::Review;
            }
            self.sync_terminal_visible(cx);
        }
    }

    /// The conversation of the reviewer, when it has one.
    fn show_reviewer(&mut self, plan: i64, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.svc.last_session(SessionOwner::DraftReview(plan)).or_log("read.last_session").flatten();
        match session.and_then(|s| self.talk_of_session(s.id, cx)) {
            Some(id) => self.show_terminal(id, window, cx),
            None => self.error("The reviewer has no conversation to show", cx),
        }
    }

    /// Sends the selected comments of the reviewer to the planner, with the changes of the human.
    fn send_review_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.plan_page else { return };
        let Some(review) = verdict(&page.review.reviews) else { return };
        let asked = self.plans.iter().find(|p| p.id == page.id).and_then(|p| p.asked.as_ref());
        let mut comments = to_send(review, &page.draft, asked);
        comments.retain(|(n, ..)| !page.review.left_out.contains(&(review.id, *n)));
        let draft = with_comments(&page.draft, &comments);
        self.send_plan_changes(draft, window, cx);
    }

    /// The check box of a comment of the last review.
    fn send_box(&self, review: i64, n: usize, cx: &mut Context<Self>) -> Option<Checkbox> {
        let page = self.plan_page.as_ref()?;
        let key = (review, n);
        Some(
            Checkbox::new(("plan-send-comment", n))
                .label("Send to the planner")
                .xsmall()
                .checked(!page.review.left_out.contains(&key))
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    let Some(page) = &mut this.plan_page else { return };
                    if *on {
                        page.review.left_out.remove(&key);
                    } else {
                        page.review.left_out.insert(key);
                    }
                    cx.notify();
                })),
        )
    }

    /// The questions and the state of the review, above the stages.
    pub(super) fn render_plan_review(&self, plan: &Plan, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(page) = &self.plan_page else { return Vec::new() };
        let panel = &page.review;
        let id = plan.id;
        let (accent, warning) = (theme::hex(theme::ACCENT), cx.theme().warning);
        let question = theme::question_color();
        let mut notes = Vec::new();
        for (q, (_, form)) in panel.asked.iter().zip(&panel.forms) {
            // The conversation is the page while the agent makes the plan. It has this form.
            if q.talk && !q.reviewer && plan.state == PlanState::Planning {
                continue;
            }
            let who = if q.reviewer { "The reviewer has a question" } else { "The planner has a question" };
            let title = h_flex()
                .gap_2()
                .child(Icon::new(Lucide::CircleQuestionMark).small().text_color(question))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(who));
            let block = v_flex()
                .id(("plan-question", notes.len()))
                .flex_none()
                .max_h(px(360.))
                .overflow_y_scroll()
                .px_4()
                .py_3()
                .gap_1()
                .bg(question.opacity(0.08))
                .border_b_1()
                .border_color(question.opacity(0.4))
                .child(title)
                .child(form.clone());
            notes.push(block.into_any_element());
        }
        let Some(last) = panel.reviews.last() else { return notes };
        let see = Button::new("plan-see-review")
            .label("See the review")
            .outline()
            .xsmall()
            .on_click(cx.listener(|this, _, window, cx| this.select_plan_tab(PlanTab::Review, window, cx)));
        let done = verdict(&panel.reviews);
        if last.state.active() {
            let stop = Button::new("plan-stop-review").label("Stop review").outline().xsmall().on_click(cx.listener(
                move |this, _, _, cx| {
                    this.write(cx, |svc| svc.stop_draft_review(&Actor::Human, id));
                },
            ));
            let step = self.review_steps(cx).pop().map(|s| s.text);
            let follow = (page.tab != PlanTab::Review).then(|| see.label("Follow"));
            let row = h_flex()
                .flex_none()
                .gap_2()
                .px_4()
                .py_1p5()
                .bg(accent.opacity(0.1))
                .child(Icon::new(Lucide::LoaderCircle).small().text_color(accent))
                .child(div().flex_none().text_sm().child(state_text(
                    last,
                    panel.rounds,
                    panel.asked.first().map(|q| q.reviewer),
                    now(),
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .children(step),
                )
                .children(follow)
                .child(stop);
            notes.push(row.into_any_element());
        } else if last.state == DraftReviewState::Failed {
            let text = format!("The review stopped: {}", last.error);
            notes.push(note(IconName::TriangleAlert, warning, text, done.map(|_| see)));
        } else if let Some(review) = done.filter(|r| r.revision == page.draft.revision) {
            let count = comment_count(review);
            let (icon, color, text) = match review.verdict {
                Some(Verdict::Changes) => (Lucide::MessageSquare, warning, "The reviewer asks for changes"),
                _ => (Lucide::Check, theme::hex(theme::GREEN), "The reviewer approved this draft"),
            };
            let text = if count == 0 { format!("{text}.") } else { format!("{text}: {}.", comments_text(count)) };
            notes.push(note(icon, color, text, Some(see)));
        }
        notes
    }

    /// The tab "Review" of the panel.
    pub(super) fn render_plan_review_tab(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let panel = &page.review;
        let muted = cx.theme().muted_foreground;
        let last = verdict(&panel.reviews);
        let id = plan.id;
        let mut content = v_flex().gap_4();
        if let Some(work) = self.render_review_work(cx) {
            content = content.child(work).child(
                div().text_xs().text_color(muted).child("You can read the draft now, and change it after the review."),
            );
        } else {
            let text = "An agent reads the draft and comments on the cards. The planner answers and changes the draft, until the \
                        reviewer approves it or the last round ends.";
            panel.picker.update(cx, |p, _| p.sync(&plan.project, &page.workflow, panel.reviewer.as_ref()));
            content = content.child(
                v_flex()
                    .gap_2()
                    .when(last.is_none(), |d| d.child(div().text_sm().text_color(muted).child(text)))
                    .child(section_label("Reviewer", cx))
                    .child(h_flex().flex_wrap().gap_2().child(panel.picker.clone()).children(self.review_button(
                        "plan-tab-review-draft",
                        plan,
                        cx,
                    ))),
            );
        }
        let Some(last) = last else { return content.into_any_element() };
        let see = Button::new("plan-see-reviewer")
            .label("Show the reviewer")
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| this.show_reviewer(id, window, cx)));
        // The human only reads during a review.
        let open = if panel.running() { Vec::new() } else { to_send(last, &page.draft, plan.asked.as_ref()) };
        let count = open.iter().filter(|(n, ..)| !panel.left_out.contains(&(last.id, *n))).count();
        let send = (!open.is_empty()).then(|| {
            Button::new("plan-send-comments")
                .label(format!("Send to the planner ({count})"))
                .icon(Icon::new(Lucide::Send))
                .primary()
                .small()
                .disabled(count == 0)
                .tooltip("The planner starts now. Your own comments and changes go with these comments")
                .on_click(cx.listener(|this, _, window, cx| this.send_review_comments(window, cx)))
        });
        let open: Vec<usize> = open.iter().map(|(n, ..)| *n).collect();
        content = content
            .child(h_flex().gap_2().child(div().flex_1().child(section_label("Last review", cx))).child(see))
            .child(self.render_review_round(plan, last, Some(&open), cx))
            .children(send.map(|b| h_flex().child(b)));
        let earlier: Vec<_> = panel.reviews.iter().rev().filter(|r| r.verdict.is_some() && r.id != last.id).collect();
        if !earlier.is_empty() {
            content = content.child(section_label("Earlier reviews", cx));
            for review in earlier {
                content = content.child(self.render_review_round(plan, review, None, cx));
            }
        }
        content.into_any_element()
    }

    /// One round: the reviewer, the verdict, the comments and the replies of the planner. `open`: only for
    /// the last review, the positions of the comments that the human can send.
    fn render_review_round(
        &self,
        plan: &Plan,
        review: &DraftReview,
        open: Option<&[usize]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let last = open.is_some();
        let can_send = |n: usize| open.is_some_and(|open| open.contains(&n));
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let (muted, border, radius) = (cx.theme().muted_foreground, cx.theme().border, cx.theme().radius);
        let team: Vec<_> = self.team_of(&plan.project).into_iter().cloned().collect();
        let (label, color) = match review.verdict {
            Some(Verdict::Changes) => ("Changes requested", cx.theme().warning),
            _ => ("Approved", theme::hex(theme::GREEN)),
        };
        let facts = [
            summary(&page.workflow, &team, Some(&review.reviewer)).0,
            format!("Round {}", review.round),
            format!("Draft {}", review.revision),
        ];
        let head = h_flex()
            .flex_wrap()
            .gap_2()
            .child(badge(label, color, cx))
            .child(div().text_xs().text_color(muted).child(facts.join(" · ")));
        let mut block = v_flex().gap_2().child(head);
        let key = |kind: &str, n: usize| gpui::SharedString::from(format!("review-{}-{kind}-{n}", review.id));
        let text = |id: gpui::SharedString, text: &str, small: bool| {
            let body = crate::app::detail::markdown(id, text.to_string()).selectable(true);
            div().map(|d| if small { d.text_xs() } else { d.text_sm() }).child(body)
        };
        if !review.comment.trim().is_empty() {
            let check = can_send(0).then(|| self.send_box(review.id, 0, cx)).flatten();
            block = block.child(text(key("comment", 0), &review.comment, !last)).children(check);
        }
        let mut cards: Vec<i64> = review.points.iter().chain(&review.replies).map(|p| p.card).collect();
        let mut seen = HashSet::new();
        cards.retain(|card| seen.insert(*card));
        for card in cards {
            let at = page.draft.items.iter().position(|d| d.item.id == card);
            let title = match at {
                Some(i) => {
                    format!("{}. {}", i + 1, crate::app::widgets::plain_title(&page.draft.items[i].item.title))
                }
                None => format!("Removed card {card}"),
            };
            let title = div()
                .id(key("card", card as usize))
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .when(at.is_none(), |d| d.text_color(muted))
                .child(title)
                .when_some(at, |d, i| {
                    d.cursor_pointer().hover(|d| d.underline()).on_click(cx.listener(move |this, _, window, cx| {
                        this.select_plan_card(i, window, cx);
                        this.select_plan_tab(PlanTab::Card, window, cx);
                    }))
                });
            let mut one = v_flex().gap_1p5().p_2p5().rounded(radius).border_1().border_color(border).child(title);
            for (n, point) in review.points.iter().enumerate().filter(|(_, p)| p.card == card) {
                let check = can_send(n + 1).then(|| self.send_box(review.id, n + 1, cx)).flatten();
                one = one.child(text(key("point", n), &point.comment, !last)).children(check);
            }
            for (n, reply) in review.replies.iter().enumerate().filter(|(_, p)| p.card == card) {
                one = one.child(
                    v_flex()
                        .pl_2()
                        .border_l_2()
                        .border_color(border)
                        .child(div().text_xs().text_color(muted).child("The planner replied"))
                        .child(text(key("reply", n), &reply.comment, !last)),
                );
            }
            block = block.child(one);
        }
        block.into_any_element()
    }

    /// The comments of the reviewer on the card `card`, for the tab "Card".
    pub(super) fn render_card_review(&self, card: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page = self.plan_page.as_ref()?;
        let points = page.review.comments_on(page.draft.revision, card);
        if points.is_empty() {
            return None;
        }
        let warning = cx.theme().warning;
        let see = Button::new("card-see-review")
            .label("See the review")
            .ghost()
            .xsmall()
            .on_click(cx.listener(|this, _, window, cx| this.select_plan_tab(PlanTab::Review, window, cx)));
        let head = h_flex().child(div().flex_1().child(section_label("Comment of the reviewer", cx))).child(see);
        let mut block = v_flex().gap_1p5().child(head);
        for (n, point) in points.into_iter().enumerate() {
            block = block.child(
                v_flex()
                    .gap_1p5()
                    .p_2()
                    .border_l_2()
                    .border_color(warning)
                    .bg(warning.opacity(0.08))
                    .text_sm()
                    .child(crate::app::detail::markdown(("card-point", n), point.comment.clone()).selectable(true)),
            );
        }
        Some(block.into_any_element())
    }

    /// "Review draft", in the footer and in the tab "Review". It does not show during a review.
    pub(super) fn review_button(&self, id: &'static str, plan: &Plan, cx: &mut Context<Self>) -> Option<Button> {
        let panel = &self.plan_page.as_ref()?.review;
        if panel.running() {
            return None;
        }
        let plan = plan.id;
        Some(
            Button::new(id)
                .label(if verdict(&panel.reviews).is_some() { "Review again" } else { "Review draft" })
                .icon(Icon::new(Lucide::ScanSearch))
                .outline()
                .small()
                .tooltip("An agent reads the draft, and the planner answers its comments")
                .on_click(cx.listener(move |this, _, _, cx| this.request_plan_review(plan, cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::{DraftItem, PlanItem};

    use super::*;

    fn review(id: i64, revision: i64, verdict: Option<Verdict>) -> DraftReview {
        DraftReview {
            id,
            plan: 1,
            revision,
            round: 1,
            reviewer: CardReviewers::default(),
            state: DraftReviewState::Done,
            verdict,
            comment: "Split it".into(),
            points: vec![CardPoint { card: 7, comment: "Too large".into() }],
            replies: Vec::new(),
            error: String::new(),
            session: None,
            started_at: 0,
            resume_at: 0,
            change: None,
        }
    }

    #[test]
    fn a_used_comment_comes_after_the_text_of_the_human_one_time() {
        let mut comment = String::new();
        add_text(&mut comment, " Too large\n");
        assert_eq!(comment, "Too large");
        let mut comment = "Keep the name.\n".to_string();
        assert!(!is_used(&comment, "Too large"));
        add_text(&mut comment, "Too large");
        add_text(&mut comment, "Too large");
        assert_eq!(comment, "Keep the name.\n\nToo large");
        assert!(is_used(&comment, "Too large\n"));
    }

    #[test]
    fn the_state_tells_the_agent_the_time_and_the_reason_of_a_wait() {
        let mut r = review(1, 1, None);
        (r.state, r.started_at) = (DraftReviewState::Reviewing, 1000);
        assert_eq!(state_text(&r, Some(2), None, 1065), "Review round 1 of 2: the reviewer reads the draft · 1m 05s");
        assert!(state_text(&r, Some(2), Some(true), 1065).contains("waits for your answer"));
        r.state = DraftReviewState::Queued;
        assert_eq!(state_text(&r, Some(2), None, 1065), "Review round 1 of 2: the reviewer starts");
        r.resume_at = 5000;
        assert!(state_text(&r, Some(2), None, 1065).contains("the reviewer waits for its usage limit until"));
        (r.state, r.verdict, r.resume_at) = (DraftReviewState::Starting, Some(Verdict::Changes), 0);
        assert_eq!(state_text(&r, Some(2), None, 1065), "Review round 1 of 2: the planner starts");
    }

    #[test]
    fn the_comments_go_to_the_planner_one_time_with_those_of_the_human() {
        let card = |id| DraftItem { item: PlanItem { id, ..Default::default() }, ..Default::default() };
        let mut draft = Draft { revision: 2, items: vec![card(7)], ..Default::default() };
        draft.items[0].comment = "Mine".into();
        let mut r = review(1, 2, Some(Verdict::Changes));
        r.points.push(CardPoint { card: 9, comment: "On a removed card".into() });
        let open = to_send(&r, &draft, None);
        assert_eq!(open, [(0, None, "Split it"), (1, Some(7), "Too large")]);
        let sent = with_comments(&draft, &open);
        assert_eq!((sent.notes.as_str(), sent.items[0].comment.as_str()), ("Split it", "Mine\n\nToo large"));
        assert!(to_send(&r, &draft, Some(&sent)).is_empty(), "the planner has them");
        assert_eq!(to_send(&r, &draft, Some(&with_comments(&draft, &open[..1]))).len(), 1);
        draft.revision = 3;
        assert!(to_send(&r, &draft, None).is_empty(), "a new draft");
    }

    #[test]
    fn only_the_last_verdict_on_the_same_draft_comments_on_a_card() {
        let changes = Some(Verdict::Changes);
        let reviews = [review(1, 1, changes), review(2, 2, changes), review(3, 2, None)];
        assert_eq!(points_on(&reviews, 2, 7).len(), 1);
        assert!(points_on(&reviews, 2, 8).is_empty());
        assert!(points_on(&reviews, 3, 7).is_empty(), "a new draft");
        assert!(points_on(&reviews, 1, 7).is_empty(), "an old draft");
        assert_eq!(comment_count(&reviews[1]), 2);
    }
}
