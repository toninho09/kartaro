//! The activity center: the bell in the header and the panel of agent activity (G-44).
//! Doc: docs/gui/system/windows-notifications.md

use gpui::prelude::*;
use gpui::{ClickEvent, Context, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Sizable, h_flex, v_flex};
use kartaro_core::{ActivityItem, Status, age, now};

use super::{KartaroApp, avatar};
use crate::theme;
use crate::theme::px;

/// The filter of the activity panel.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ActivityFilter {
    /// All activity of the agents.
    #[default]
    All,
    /// Only tasks in `awaiting_human` or `review`.
    NeedsAction,
}

/// `true` for an item of a card that waits for the human.
fn needs_action(a: &ActivityItem) -> bool {
    matches!(a.status, Status::AwaitingHuman | Status::Review)
}

impl KartaroApp {
    /// The number of items that wait for the human, newer than the last bell opening (G-44). An open panel shows
    /// all the items, so they are read.
    pub(super) fn unread_activity(&self) -> usize {
        if self.activity_open {
            return 0;
        }
        self.activity.iter().filter(|a| needs_action(a) && self.is_new_activity(a)).count()
    }

    /// `true` when the user did not open the bell of the project after this item (G-159).
    fn is_new_activity(&self, a: &ActivityItem) -> bool {
        self.config.gui.activity_seen(&a.project).is_none_or(|seen| a.created_at > seen)
    }

    /// Marks the activity of the project, or of all the projects, as read.
    fn see_activity(&mut self, cx: &mut Context<Self>) {
        let key = self.project().map(|p| p.key.clone());
        self.config.gui.see_activity(key.as_deref(), now());
        self.save_config(cx);
    }

    /// Opens or closes the activity panel. The open and the close mark all items as read, so the
    /// items that come with the panel open are read too.
    pub(super) fn toggle_activity(&mut self, cx: &mut Context<Self>) {
        if self.activity_open {
            self.close_activity(cx);
            return;
        }
        self.activity_open = true;
        self.activity_filter = ActivityFilter::All;
        self.see_activity(cx);
        cx.notify();
    }

    /// Closes the activity panel and marks all items as read: the bell, a click on an item
    /// and a click outside the panel call this.
    pub(super) fn close_activity(&mut self, cx: &mut Context<Self>) {
        self.activity_open = false;
        self.see_activity(cx);
        cx.notify();
    }

    /// The panel under the bell: the last 100 items of the agents, newest first (G-44).
    pub(super) fn render_activity_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let now_ts = now();
        let filter = self.activity_filter;
        let items: Vec<_> = self
            .activity
            .iter()
            .filter(|a| match filter {
                ActivityFilter::All => true,
                ActivityFilter::NeedsAction => needs_action(a),
            })
            .collect();
        let all_active = filter == ActivityFilter::All;
        let needs_active = filter == ActivityFilter::NeedsAction;

        let mut list = v_flex().id("activity-list").max_h(px(380.)).overflow_y_scroll().gap_0p5();
        if items.is_empty() {
            list = list.child(div().p_2().text_sm().text_color(theme.muted_foreground).child("No activity yet"));
        }
        let accent = theme::hex(theme::ACCENT);
        for (i, item) in items.into_iter().enumerate() {
            let reference = item.reference.clone();
            let unread = self.is_new_activity(item);
            list = list.child(
                h_flex()
                    .id(("activity-item", i))
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1p5()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .text_sm()
                    .hover(|d| d.bg(theme.accent))
                    // The author avatar, the status of the task and the line (G-78).
                    .child(avatar(&item.author, 22., cx))
                    .child(theme::status_icon(item.status, cx).xsmall())
                    .child(
                        div().flex_1().min_w_0().truncate().child(
                            kartaro_core::ActivityItem {
                                author: theme::agent_display(&item.author).to_string(),
                                ..item.clone()
                            }
                            .text(),
                        ),
                    )
                    // The age has its own place, so a long line does not cut it.
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} ago", age(item.created_at, now_ts))),
                    )
                    .when(unread, |d| d.child(div().size(px(6.)).flex_none().rounded_full().bg(accent)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_activity(cx);
                        let reference = reference.clone();
                        let _ = this.open_reference(&reference, window, cx);
                    })),
            );
        }

        v_flex()
            .id("activity-panel")
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(46.))
            .right(px(10.))
            .w(px(380.))
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::lifted_shadow(cx))
            .p_2()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(Button::new("activity-all").label("All").small().when(!all_active, |b| b.ghost()).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.activity_filter = ActivityFilter::All;
                            cx.notify();
                        }),
                    ))
                    .child(
                        Button::new("activity-needs-action")
                            .label("Needs action")
                            .small()
                            .when(!needs_active, |b| b.ghost())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.activity_filter = ActivityFilter::NeedsAction;
                                cx.notify();
                            })),
                    ),
            )
            .child(list)
    }
}
