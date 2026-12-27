//! The reviewers of one card (P-142): a button with a menu of check boxes, first the reviewers of the
//! project, then the members of the team. Each change sends `ReviewersPicked`. The core decides which
//! reviewers a choice gives (`Workflow::card_reviewers`).

use gpui::prelude::*;
use gpui::{AnyElement, Context, Entity, EventEmitter, WeakEntity, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::popover::Popover;
use gpui_component::{ActiveTheme, Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_app::reviewers::{Row, rows, summary, toggle};
use kartaro_core::{CardReviewers, Member, Workflow};

use super::KartaroApp;
use crate::theme::px;

/// The human chose the reviewers of a card. `None`: the card follows the project.
pub(super) struct ReviewersPicked(pub Option<CardReviewers>);

pub(super) struct ReviewerPicker {
    app: WeakEntity<KartaroApp>,
    project: String,
    workflow: Workflow,
    choice: Option<CardReviewers>,
    open: bool,
}

impl EventEmitter<ReviewersPicked> for ReviewerPicker {}

impl ReviewerPicker {
    pub(super) fn new(cx: &mut Context<KartaroApp>) -> Entity<Self> {
        let app = cx.weak_entity();
        cx.new(|_| Self { app, project: String::new(), workflow: Workflow::default(), choice: None, open: false })
    }

    /// Shows the choice of a card of the project. The caller reads the workflow: a render runs no SQL.
    pub(super) fn sync(&mut self, project: &str, workflow: &Workflow, choice: Option<&CardReviewers>) {
        // The menu of one card does not stay open on a different project.
        if self.project != project {
            self.open = false;
            self.project = project.to_string();
        }
        self.workflow = workflow.clone();
        self.choice = choice.cloned();
    }

    fn team(&self, cx: &gpui::App) -> Vec<Member> {
        let Some(app) = self.app.upgrade() else { return Vec::new() };
        app.read(cx).team_of(&self.project).into_iter().cloned().collect()
    }

    fn choose(&mut self, choice: Option<CardReviewers>, cx: &mut Context<Self>) {
        self.choice = choice.clone();
        cx.emit(ReviewersPicked(choice));
        cx.notify();
    }

    fn render_row(&self, row: Row, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = row.id;
        let label = match &row.reviews_as {
            Some(reviewer) => format!("{} · reviews as {reviewer}", row.label),
            None => row.label,
        };
        div().px_2().py_1().child(
            Checkbox::new(("reviewer", id as u64))
                .label(label)
                .checked(row.checked)
                .disabled(row.reviews_as.is_some())
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    let team = this.team(cx);
                    let next = toggle(&this.workflow, &team, this.choice.as_ref(), id, *on);
                    this.choose(Some(next), cx);
                })),
        )
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let team = self.team(cx);
        let (project, members) = rows(&self.workflow, &team, self.choice.as_ref());
        let muted = cx.theme().muted_foreground;
        let title = |text: &'static str| div().px_2().pt_2().text_xs().text_color(muted).child(text);
        let follows = self.workflow.choice_names(self.choice.as_ref(), &team).is_none();
        let default = Button::new("reviewers-default")
            .ghost()
            .small()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().flex_1().child("Project default"))
                    .when(follows, |d| d.child(Icon::new(IconName::Check).xsmall())),
            )
            .on_click(cx.listener(|this, _, _, cx| this.choose(None, cx)));
        let mut list = v_flex().id("reviewer-rows").max_h(px(320.)).overflow_y_scroll().child(title("Project"));
        for row in project {
            list = list.child(self.render_row(row, cx));
        }
        if !members.is_empty() {
            list = list.child(title("Team"));
            for row in members {
                list = list.child(self.render_row(row, cx));
            }
        }
        v_flex().w(px(280.)).gap_1().child(default).child(list).into_any_element()
    }
}

impl Render for ReviewerPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, note) = summary(&self.workflow, &self.team(cx), self.choice.as_ref());
        let trigger = Button::new("reviewers").outline().small().child(
            h_flex()
                .gap_1p5()
                .min_w_0()
                .child(Icon::new(Lucide::Users).xsmall())
                .child(div().max_w(px(230.)).truncate().child(label))
                .child(Icon::new(IconName::ChevronDown).xsmall()),
        );
        let (weak, menu) = (cx.weak_entity(), cx.weak_entity());
        let button = Popover::new("reviewer-menu")
            .p_1()
            .open(self.open)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open = *open;
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, _, cx| {
                menu.update(cx, |this, cx| this.render_menu(cx)).unwrap_or_else(|_| div().into_any_element())
            });
        let muted = cx.theme().muted_foreground;
        v_flex()
            .w_full()
            .gap_1()
            .child(h_flex().child(button))
            .children(note.map(|text| div().text_xs().text_color(muted).child(text)))
    }
}
