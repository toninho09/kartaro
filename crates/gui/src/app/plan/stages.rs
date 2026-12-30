//! The stages of a plan (G-113): one column for each stage. The cards of a stage do not wait for
//! each other, so agents can work on them at the same time.
//! Doc: docs/gui/agents/plan-draft.md

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::Plan;
use kartaro_core::plan::Change;

use super::super::board::pill;
use super::super::{KartaroApp, count_pill, priority_bars};
use super::page::{PlanTab, badge};
use crate::theme;
use crate::theme::px;

pub(super) const STAGE_W: f32 = 236.;
/// The number of tags that a card shows.
const TAGS: usize = 3;

impl KartaroApp {
    pub(super) fn render_plan_stages(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.plan_page else { return div().into_any_element() };
        let grid = page.grid();
        let muted = cx.theme().muted_foreground;
        let column_bg = cx.theme().muted.opacity(0.5);
        let radius = cx.theme().radius_lg;
        let mut columns = Vec::new();
        for (stage, rows) in grid.iter().enumerate() {
            let when = if stage == 0 { "Starts first".to_string() } else { format!("After stage {stage}") };
            let list = v_flex()
                .id(("plan-stage-list", stage))
                .flex_1()
                .min_h_0()
                .gap_2()
                .px_2()
                .pb_2()
                .overflow_y_scroll()
                .when_some(page.scrolls.get(stage), |d, scroll| d.track_scroll(scroll))
                .children(rows.iter().map(|i| self.render_plan_card(plan, *i, cx)))
                .when(stage == 0, |d| {
                    d.child(
                        Button::new("plan-add")
                            .label("Add a card")
                            .icon(IconName::Plus)
                            .ghost()
                            .small()
                            .flex_none()
                            .on_click(cx.listener(|this, _, window, cx| this.add_plan_card(window, cx))),
                    )
                });
            columns.push(
                v_flex()
                    .flex_none()
                    .w(px(STAGE_W))
                    .h_full()
                    .rounded(radius)
                    .bg(column_bg)
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .child(
                                div().text_sm().font_weight(FontWeight::SEMIBOLD).child(format!("Stage {}", stage + 1)),
                            )
                            .child(count_pill(rows.len(), muted, cx))
                            .child(div().flex_1())
                            .child(div().text_xs().text_color(muted).child(when)),
                    )
                    .child(list),
            );
        }
        h_flex()
            .id("plan-stages")
            .flex_1()
            .min_w_0()
            .h_full()
            .items_start()
            .gap_3()
            .p_3()
            .overflow_x_scroll()
            .track_scroll(&page.columns_scroll)
            .children(columns)
            .when(grid.is_empty(), |d| {
                d.child(
                    Button::new("plan-add-first")
                        .label("Add a card")
                        .icon(IconName::Plus)
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.add_plan_card(window, cx))),
                )
            })
            .into_any_element()
    }

    fn render_plan_card(&self, plan: &Plan, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some((page, d)) = self.plan_page.as_ref().and_then(|p| p.draft.items.get(i).map(|d| (p, d))) else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let (muted, border, background, radius) =
            (theme.muted_foreground, theme.border, theme.background, theme.radius);
        let accent = theme::hex(theme::ACCENT);
        let green = theme::hex(theme::GREEN);
        let question = theme::question_color();
        let selected = page.selected == i;
        // The selected card shows what comes before it and after it.
        let relation = page.draft.items.get(page.selected).and_then(|s| {
            if s.item.waits_on.contains(&(i + 1)) {
                Some("Needed first")
            } else if d.item.waits_on.contains(&(page.selected + 1)) {
                Some("Waits for it")
            } else {
                None
            }
        });
        let mut badges = Vec::new();
        if let Some(text) = relation {
            badges.push(badge(text, accent, cx));
        }
        match page.change_of(plan, i) {
            Some(Change::New) => badges.push(badge("New", green, cx)),
            Some(Change::Changed(_)) => badges.push(badge("Changed", question, cx)),
            _ => {}
        }
        if !page.review.comments_on(page.draft.revision, d.item.id).is_empty() {
            badges.push(badge("Reviewer", theme.warning, cx));
        }
        if d.origin.is_none() {
            badges.push(badge("Yours", muted, cx));
        } else if page.draft.edited(plan, i) {
            badges.push(badge("Edited", muted, cx));
        }
        if d.item.description.trim().is_empty() {
            badges.push(badge("No description", muted, cx));
        }
        // An archived member does not get the card (P-135).
        let member = d.item.member.map(|id| {
            let name = self.active_member(Some(id)).map_or("No member", |m| m.name.as_str());
            pill(name.to_string().into(), muted, cx).max_w(px(96.))
        });
        let title = if d.item.title.trim().is_empty() {
            "No title".to_string()
        } else {
            crate::app::widgets::plain_title(&d.item.title)
        };
        let steps = d.item.steps.len();
        let tags = d.item.tags.iter().take(TAGS).map(|t| pill(t.clone().into(), theme::tag_color(t), cx));
        v_flex()
            .id(("plan-card", i))
            .flex_none()
            .w_full()
            .gap_1p5()
            .p_2p5()
            .rounded(radius)
            .border_1()
            .border_color(match (selected, relation) {
                (true, _) => accent,
                (_, Some(_)) => accent.opacity(0.45),
                _ => border,
            })
            .bg(background)
            .shadow(theme::card_shadow(cx))
            .cursor_pointer()
            .when(d.skip, |s| s.opacity(0.5))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_plan_card(i, window, cx);
                this.select_plan_tab(PlanTab::Card, window, cx);
            }))
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(Checkbox::new(("plan-pick", i)).checked(!d.skip).tooltip("Create this card").on_click(
                        cx.listener(move |this, checked: &bool, _, cx| {
                            let skip = !*checked;
                            cx.stop_propagation();
                            this.change_plan_item(cx, i, |d| d.skip = skip);
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .text_ellipsis()
                            .when(d.skip, |s| s.line_through())
                            .child(title),
                    )
                    .child(div().flex_none().text_xs().text_color(muted).child((i + 1).to_string())),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .min_w_0()
                    .overflow_hidden()
                    .children(member)
                    .children(d.item.priority.map(|p| priority_bars(p, cx)))
                    .children(tags)
                    .when(steps > 0, |s| {
                        s.child(
                            h_flex()
                                .flex_none()
                                .gap_0p5()
                                .text_xs()
                                .text_color(muted)
                                .child(Icon::new(Lucide::ListChecks).xsmall())
                                .child(steps.to_string()),
                        )
                    })
                    .when(!d.comment.trim().is_empty(), |s| {
                        s.child(Icon::new(Lucide::MessageSquare).xsmall().text_color(question))
                    }),
            )
            .when(!badges.is_empty(), |s| s.child(h_flex().gap_1().flex_wrap().children(badges)))
            .into_any_element()
    }
}
