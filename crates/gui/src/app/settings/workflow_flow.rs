//! The diagram of the page Workflow: the columns, and in Todo and Review the stages that start
//! an agent. The diagram has a fixed size, so each part has a fixed place. `px` applies the zoom.
//! Doc: docs/gui/settings/project.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Hsla, div};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{RuleKind, RunState, Status};

use crate::app::KartaroApp;
use crate::theme;
use crate::theme::px;

/// The size of the diagram: 4 columns with 3 arrows, and the way back below them.
const WIDTH: f32 = 2. * WIDE + DOING_W + DONE_W + 3. * ARROW_W;
const HEIGHT: f32 = COLUMN_H + 40.;
/// The width of the columns Todo and Review. They have the agents.
const WIDE: f32 = 172.;
const DOING_W: f32 = 88.;
const DONE_W: f32 = 72.;
const ARROW_W: f32 = 20.;
const COLUMN_H: f32 = 212.;
const STAGE_H: f32 = 54.;

pub(super) fn stage_name(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Work => "Author",
        RuleKind::Changes => "Changes",
        RuleKind::Review => "Reviewer",
    }
}

pub(super) fn stage_icon(kind: RuleKind) -> Lucide {
    match kind {
        RuleKind::Work => Lucide::Play,
        RuleKind::Changes => Lucide::Undo2,
        RuleKind::Review => Lucide::ScanSearch,
    }
}

/// A column of the board: its icon and name, then its content.
fn column(status: Status, left: f32, width: f32, cx: &gpui::App) -> gpui::Div {
    let color = theme::status_color(status, cx);
    let t = cx.theme();
    v_flex()
        .absolute()
        .left(px(left))
        .top_0()
        .w(px(width))
        .h(px(COLUMN_H))
        .p_2()
        .gap_1()
        .rounded(t.radius_lg)
        .border_1()
        .border_color(color.opacity(0.3))
        .bg(color.opacity(0.08))
        .child(
            h_flex()
                .gap_1p5()
                .pb_1()
                .child(theme::status_icon(status, cx).xsmall())
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(status.label())),
        )
}

/// An arrow to the next column.
fn arrow(left: f32, color: Hsla) -> AnyElement {
    h_flex()
        .absolute()
        .left(px(left))
        .top(px(COLUMN_H / 2. - 7.))
        .w(px(ARROW_W))
        .h(px(14.))
        .px(px(2.))
        .child(div().flex_1().h(px(2.)).bg(color))
        .child(Icon::new(IconName::ChevronRight).size(px(12.)).ml(px(-7.)).text_color(color))
        .into_any_element()
}

impl KartaroApp {
    /// The number of the agents of a stage that work now.
    fn stage_runs(&self, key: &str, kind: RuleKind) -> usize {
        let working = |s| matches!(s, RunState::Starting | RunState::Running | RunState::Waiting);
        self.all_runs().filter(|r| r.project == key && r.rule == kind && working(r.state)).count()
    }

    /// A stage: its name, its agent and its switch. A click shows its options.
    fn stage(&self, key: &str, kind: RuleKind, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let i = kind as usize;
        let rule = self.workflow_form.saved.rule(kind);
        let selected = self.workflow_form.selected == kind;
        let accent = theme::hex(theme::ACCENT);
        let (muted_fg, background, radius, shadow) = {
            let t = cx.theme();
            (t.muted_foreground, t.background, t.radius_lg, theme::card_shadow(cx))
        };
        let on = rule.enabled;
        // The author works in Doing. That column shows its number.
        let running = if kind == RuleKind::Review { self.stage_runs(key, kind) } else { 0 };
        let mode = super::workflow::mode_name(rule.mode);
        let own_agent = self.workflow_form.saved.agent_rule(kind) == kind;
        let others = self.workflow_form.saved.extra_reviewers.len();
        let agent = match own_agent {
            _ if kind == RuleKind::Review && others > 0 => format!("{} reviewers", others + 1),
            true => self.choice_label(&rule.choice),
            false => "Same as Author".into(),
        };
        let toggle = Switch::new(("stage-on", i))
            .xsmall()
            .checked(on)
            .on_click(cx.listener(move |this, on: &bool, _, cx| this.toggle_rule(kind, *on, cx)));
        let state = if running > 0 {
            running_mark(running, cx)
        } else {
            h_flex().text_color(muted_fg).child(if on { mode } else { "Off" })
        };
        v_flex()
            .id(("stage", i))
            .relative()
            .w_full()
            .h(px(STAGE_H))
            .flex_none()
            .justify_between()
            .px_2()
            .py_1p5()
            .rounded(radius)
            .border_1()
            .cursor_pointer()
            .bg(background)
            .border_color(if on || selected { accent } else { muted_fg.opacity(0.45) })
            .when(!on, |d| d.border_dashed())
            .shadow(if selected { theme::focus_glow(accent) } else { shadow })
            .when(on, |d| d.child(div().absolute().inset_0().rounded(radius).bg(accent.opacity(0.08))))
            .child(
                h_flex()
                    .gap_1p5()
                    .child(Icon::new(stage_icon(kind)).xsmall().text_color(if on { accent } else { muted_fg }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(stage_name(kind)),
                    )
                    .child(toggle),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .min_w_0()
                    .text_xs()
                    .when(!on, |d| d.text_color(muted_fg))
                    .child(div().min_w_0().truncate().child(agent))
                    .child(state.flex_none()),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select_stage(kind, cx)))
    }

    /// The columns Todo → Doing → Review → Done, with each agent in the column that starts it, and
    /// the way back from Review to Todo. An accent arrow is a move that needs no human.
    // The stages sit in the columns: a stage between two columns looked like a step after the column.
    pub(super) fn flow_diagram(&self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let wf = &self.workflow_form.saved;
        let accent = theme::hex(theme::ACCENT);
        let (border, muted, muted_fg, background, radius) = {
            let t = cx.theme();
            (t.border, t.muted, t.muted_foreground, t.background, t.radius_lg)
        };
        let line = |auto: bool| if auto { accent } else { muted_fg.opacity(0.5) };
        let small = |text: &'static str| div().text_xs().text_color(muted_fg).child(text);
        // The left side of each column.
        let doing = WIDE + ARROW_W;
        let review = doing + DOING_W + ARROW_W;
        let done = review + WIDE + ARROW_W;
        let author = wf.work.enabled || wf.changes.enabled;
        // The reviewer can move a card only when the project permits it (rule 19).
        let sends_back = wf.review.enabled && wf.changes.enabled && wf.review_rounds > 0;
        let finishes = wf.review.enabled && wf.auto_approve;
        let working = self.stage_runs(key, RuleKind::Work) + self.stage_runs(key, RuleKind::Changes);

        let back_text = match wf.review_rounds {
            _ if !sends_back => "You ask for changes".to_string(),
            n => format!("You or the Reviewer (up to {n}×)"),
        };
        let lane_w = review + 2.;
        let lane = div()
            .absolute()
            .left(px(WIDE / 2. - 1.))
            .top(px(COLUMN_H + 4.))
            .w(px(lane_w))
            .h(px(24.))
            .border_l_2()
            .border_r_2()
            .border_b_2()
            .rounded_b(px(10.))
            .border_color(line(sends_back));
        let head = Icon::new(IconName::ChevronUp)
            .absolute()
            .left(px(WIDE / 2. - 6.))
            .top(px(COLUMN_H))
            .size(px(12.))
            .text_color(line(sends_back));
        let back = h_flex()
            .absolute()
            .left(px(WIDE / 2.))
            .top(px(COLUMN_H + 16.))
            .w(px(lane_w))
            .h(px(22.))
            .justify_center()
            .child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(border)
                    .bg(background)
                    .text_xs()
                    .child(back_text),
            );

        let diagram = div()
            .relative()
            .flex_none()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .child(
                column(Status::Todo, 0., WIDE, cx)
                    .child(small("New card"))
                    .child(self.stage(key, RuleKind::Work, cx))
                    .child(small("Back from Review").pt_2())
                    .child(self.stage(key, RuleKind::Changes, cx)),
            )
            .child(arrow(WIDE, line(author)))
            .child(
                column(Status::Doing, doing, DOING_W, cx)
                    .child(small("The author works here."))
                    .when(working > 0, |d| d.child(running_mark(working, cx).pt_1().text_xs())),
            )
            .child(arrow(doing + DOING_W, line(author)))
            .child(
                column(Status::Review, review, WIDE, cx)
                    .child(small("Card to review"))
                    .child(self.stage(key, RuleKind::Review, cx))
                    .child(
                        small(if finishes && sends_back {
                            "Approves the card, or sends it back."
                        } else if sends_back {
                            "Comments here, or sends the card back."
                        } else {
                            "Comments here. The card stays in Review."
                        })
                        .pt_1(),
                    ),
            )
            .child(arrow(review + WIDE, line(finishes)))
            .child(column(Status::Done, done, DONE_W, cx).child(small(if finishes {
                "The Reviewer approves."
            } else {
                "You approve."
            })))
            .child(lane)
            .child(head)
            .child(back);
        h_flex()
            .justify_center()
            .py_3()
            .rounded(radius)
            .border_1()
            .border_color(border)
            .bg(muted.opacity(0.35))
            .child(diagram)
            .into_any_element()
    }
}

/// The number of the agents that work now.
fn running_mark(count: usize, cx: &gpui::App) -> gpui::Div {
    h_flex()
        .gap_1()
        .text_color(theme::text_color(theme::hex(theme::ACCENT), cx))
        .child(Icon::new(Lucide::LoaderCircle).size(px(11.)))
        .child(format!("{count} running"))
}
