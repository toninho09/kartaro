//! The header of the board, the toast and the celebration.
//! Doc: docs/gui/layout/window.md

use std::time::{Duration, Instant};

use gpui::FontWeight;
use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, SharedString, deferred, div, point};
use gpui_component::button::{Button, ButtonVariants, DropdownButton};
use gpui_component::input::Input;
use gpui_component::kbd::Kbd;
use gpui_component::menu::PopupMenuItem;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{Actor, Status};

use crate::theme;
use crate::theme::px;

use super::{KartaroApp, Scope, title_bar};

/// The time an information toast stays on the screen.
// decisions (G-12, G-d20261230-9)
pub(super) const TOAST: Duration = Duration::from_secs(6);
/// The time an error toast stays on the screen.
const ERROR_TOAST: Duration = Duration::from_secs(20);

impl KartaroApp {
    /// Shows an error toast. The toast closes after `ERROR_TOAST`.
    pub(super) fn error(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(text.into(), true, cx);
    }

    /// Shows a toast with an information icon, for example "Copied" (G-68). The toast closes after `TOAST`.
    pub(super) fn notice(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.toast(text.into(), false, cx);
    }

    /// Shows a toast. `error` is `true` for an error and `false` for information.
    pub(super) fn toast(&mut self, text: SharedString, error: bool, cx: &mut Context<Self>) {
        if error {
            kartaro_core::journal::error("board", "", &text);
        }
        self.message_id += 1;
        let id = self.message_id;
        self.message = Some((text, error));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(if error { ERROR_TOAST } else { TOAST }).await;
            let _ = this.update(cx, |this, cx| {
                if this.message_id == id {
                    this.message = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Starts the 1.5 s confetti after a human move that empties the review column (G-42).
    // decisions (G-52)
    pub(super) fn celebrate(&mut self, cx: &mut Context<Self>) {
        if !self.config.gui.celebrations {
            return;
        }
        let start = Instant::now();
        self.celebration_start = Some(start);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1600)).await;
            let _ = this.update(cx, |this, cx| {
                if this.celebration_start == Some(start) {
                    this.celebration_start = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The confetti overlay of the celebration (G-42).
    pub(super) fn render_celebration(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(start) = self.celebration_start else { return div().into_any_element() };
        let accent = theme::hex(theme::ACCENT);
        let colors = [accent, theme::hex(0x4cb782), theme::hex(0xeb5757), cx.theme().warning];
        div()
            .absolute()
            .inset_0()
            .child(gpui::canvas(
                move |bounds, _, _| bounds,
                move |_, bounds, window, _| {
                    let t = Instant::now().saturating_duration_since(start).as_secs_f32() / 1.5;
                    if t >= 1.0 {
                        return;
                    }
                    let w = bounds.size.width.as_f32();
                    let h = bounds.size.height.as_f32();
                    let ox = bounds.origin.x.as_f32();
                    let oy = bounds.origin.y.as_f32();
                    for i in 0..56u32 {
                        let seed = i.wrapping_mul(2_654_435_761);
                        let rx = (seed % 1000) as f32 / 1000.;
                        let delay = ((seed / 7) % 100) as f32 / 1000. * 0.25;
                        let progress = ((t - delay) / (1.0 - delay)).clamp(0.0, 1.0);
                        if progress <= 0.0 || progress >= 1.0 {
                            continue;
                        }
                        let sway = ((progress * std::f32::consts::TAU * 1.5) + i as f32).sin() * 24.0;
                        let x = ox + rx * w + sway;
                        let y = oy - 16.0 + progress * (h + 32.0);
                        let color = colors[i as usize % colors.len()];
                        window.paint_quad(gpui::fill(
                            Bounds::new(point(gpui::px(x), gpui::px(y)), gpui::size(px(6.0), px(10.0))),
                            color.opacity(1.0 - progress * 0.4),
                        ));
                    }
                    if t < 1.0 {
                        window.request_animation_frame();
                    }
                },
            ))
            .into_any_element()
    }

    // decisions (G-10, G-143)
    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // The title: the icon of the view in a tinted square, and its name (G-78). The sidebar has the project (G-159).
        let view_mark = |icon: Icon, color: gpui::Hsla| {
            div()
                .size(px(22.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(color.opacity(0.16))
                .child(icon.xsmall().text_color(color))
                .into_any_element()
        };
        let accent = theme::hex(theme::ACCENT);
        let (icon, color, title): (Icon, gpui::Hsla, SharedString) = match self.scope {
            Some(Scope::Project(_)) if self.plans_open() => (Lucide::ListOrdered.into(), accent, "Plans".into()),
            Some(Scope::Project(_)) if self.schedules_open() => (IconName::Calendar.into(), accent, "Schedules".into()),
            Some(Scope::Project(_)) if self.chats_open() => {
                (Lucide::MessageSquare.into(), accent, "Conversations".into())
            }
            Some(Scope::Project(_)) if self.costs_open() => (Lucide::Coins.into(), accent, "Costs".into()),
            Some(Scope::Project(_)) if self.team_open() => (Lucide::Users.into(), accent, "Team".into()),
            Some(Scope::Project(_)) => (Lucide::Kanban.into(), accent, "Board".into()),
            Some(Scope::Overview) => (Lucide::Layers.into(), accent, "Overview".into()),
            Some(Scope::Inbox) => (IconName::Inbox.into(), theme::question_color(), "Waiting for me".into()),
            Some(Scope::Review) => (IconName::Eye.into(), theme::status_color(Status::Review, cx), "To review".into()),
            Some(Scope::MyTasks) => (IconName::User.into(), accent, "My tasks".into()),
            Some(Scope::Agents) => (IconName::Bot.into(), accent, "Agents".into()),
            Some(Scope::Guide) => (Lucide::Rocket.into(), accent, "Getting started".into()),
            Some(Scope::View(i)) => {
                let name = self.config.gui.views.get(i).map(|v| v.name.clone()).unwrap_or_default();
                (Lucide::Bookmark.into(), accent, name.into())
            }
            None => (Lucide::Kanban.into(), cx.theme().muted_foreground, "No project".into()),
        };
        let mark = view_mark(icon, color);
        let (plans, schedules, costs) = (self.plans_open(), self.schedules_open(), self.costs_open());
        let (chats, team) = (self.chats_open(), self.team_open());
        let can_add = self.project().is_some();
        let selecting = !self.selection.is_empty();
        let query = self.search.read(cx).value().to_string();
        let terms = kartaro_core::filter::terms(&query);
        let count_color = cx.theme().muted_foreground;
        let filter_count: Option<AnyElement> = (!terms.is_empty()).then(|| {
            let filtered: usize = if matches!(self.scope, Some(Scope::Inbox)) {
                self.inbox.len()
            } else {
                // The Archived column shows only some of its cards.
                let archived = Status::Archived.index();
                let others: usize =
                    self.columns.iter().enumerate().filter(|(i, _)| *i != archived).map(|(_, c)| c.len()).sum();
                others + self.archived_total
            };
            let text = format!("{} of {} cards", format_number(filtered), format_number(self.filter_total));
            div().text_xs().text_color(count_color).child(text).into_any_element()
        });
        let suggestion_top = if terms.is_empty() { 34. } else { 64. };
        let empty_search = query.is_empty();
        let search_icon_color = cx.theme().muted_foreground;
        let bubble_border = cx.theme().title_bar;
        // In a small window or at a large zoom, the title and the filter get smaller (G-98). The bar of
        // `TitleBar` is not narrower than its content. An absolute row has no effect on that width.
        let row = h_flex()
            .absolute()
            .inset_0()
            // The controls never cover the window buttons.
            .overflow_hidden()
            .gap_2()
            .child(mark)
            .child(div().min_w_0().max_w(px(200.)).truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().flex_1())
            .when(plans, |d| {
                d.child(
                    Button::new("plans-new").icon(IconName::Plus).label("Plan with agent").primary().small().on_click(
                        cx.listener(|this, _, window, cx| this.run_cmd(super::palette::Cmd::Plan, window, cx)),
                    ),
                )
            })
            .when(schedules, |d| {
                d.child(
                    Button::new("schedules-new").icon(IconName::Plus).label("New schedule").primary().small().on_click(
                        cx.listener(|this, _, window, cx| this.run_cmd(super::palette::Cmd::NewSchedule, window, cx)),
                    ),
                )
            })
            .when(
                !selecting
                    && !plans
                    && !schedules
                    && !costs
                    && !chats
                    && !team
                    && !matches!(self.scope, Some(Scope::Overview | Scope::Agents | Scope::Guide)),
                |d| {
                    d.child(
                        div()
                            .relative()
                            .w(px(300.))
                            .min_w(px(90.))
                            .child(
                                Input::new(&self.search)
                                    .small()
                                    .rounded(px(8.))
                                    .prefix(Icon::new(IconName::Search).xsmall().text_color(search_icon_color))
                                    .when(empty_search, |i| i.suffix(Kbd::label("/")))
                                    .cleanable(true),
                            )
                            .children(
                                self.suggestions
                                    .as_ref()
                                    .map(|s| deferred(self.render_suggestions(s, suggestion_top, cx))),
                            ),
                    )
                    .children(filter_count)
                    .child(self.render_views_menu(cx))
                    .children(self.render_member_menu(cx))
                    // The feed has no columns, so it has no lanes.
                    .when(!matches!(self.scope, Some(Scope::Inbox | Scope::Review)), |d| {
                        d.child(self.render_group_menu(cx))
                    })
                    .when(
                        can_add && !matches!(self.scope, Some(Scope::Inbox | Scope::Review)),
                        |d| {
                            let weak = cx.entity().downgrade();
                            let plan = Button::new("plan-with-agent")
                                .icon(IconName::Bot)
                                .label(if self.narrow { "Plan" } else { "Plan with agent" })
                                .tooltip("Plan with agent")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.run_cmd(super::palette::Cmd::Plan, window, cx)
                                }));
                            // The arrow has the other ways to create cards (G-157).
                            d.child(
                                DropdownButton::new("plan-split")
                                    .button(plan)
                                    .primary()
                                    .small()
                                    .menu_accessibility_label("More ways to create cards")
                                    .dropdown_menu(move |menu, _, _| {
                                        let (card, merge) = (weak.clone(), weak.clone());
                                        menu.item(PopupMenuItem::new("New card").icon(IconName::Plus).on_click(
                                            move |_, window, cx| {
                                                let _ = card.update(cx, |this, cx| {
                                                    this.open_new_card(Status::Todo, None, window, cx)
                                                });
                                            },
                                        ))
                                        .item(
                                            PopupMenuItem::new("Merge branches…").icon(Lucide::GitMerge).on_click(
                                                move |_, window, cx| {
                                                    let _ = merge
                                                        .update(cx, |this, cx| this.open_merge_branches(window, cx));
                                                },
                                            ),
                                        )
                                    }),
                            )
                        },
                    )
                },
            )
            .when(selecting && !plans, |d| d.child(self.render_selection_bar(cx)))
            .children(self.project().map(|p| {
                let key = p.key.clone();
                let paused = p.paused;
                Button::new("pause-agents")
                    .icon(if paused { IconName::Play } else { IconName::Pause })
                    .when(!self.narrow, |b| b.label(if paused { "Paused" } else { "Pause" }))
                    .ghost()
                    .small()
                    .tooltip(if paused { "Resume agents" } else { "Pause agents" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let key = key.clone();
                        this.write(cx, |svc| svc.set_paused(&Actor::Human, &key, !paused));
                    }))
            }))
            .when(!self.narrow, |d| {
                d.child(
                    Button::new("commands")
                        .ghost()
                        .small()
                        .child(Kbd::label(crate::platform::PALETTE_KEY))
                        .tooltip("Command palette")
                        .on_click(cx.listener(|this, _, window, cx| this.open_palette("", window, cx))),
                )
            })
            .child({
                // The bell has a bubble with the count of unread activity (G-78).
                let unread = self.unread_activity();
                div()
                    .relative()
                    .child(
                        Button::new("activity")
                            .icon(IconName::Bell)
                            .ghost()
                            .small()
                            .tooltip("Activity")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_activity(cx))),
                    )
                    .when(unread > 0, |d| {
                        let accent = theme::hex(theme::ACCENT);
                        d.child(
                            div()
                                .absolute()
                                .top(px(-3.))
                                .right(px(-3.))
                                .min_w(px(15.))
                                .h(px(15.))
                                .px(px(3.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(accent)
                                .border_1()
                                .border_color(bubble_border)
                                .text_size(px(9.))
                                .line_height(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(gpui::white())
                                .child(if unread > 99 { "99+".to_string() } else { unread.to_string() }),
                        )
                    })
            });
        title_bar(div().relative().flex_1().h_full().child(row)).pl(px(14.)).pr(px(10.))
    }

    pub(super) fn render_toast(
        &self,
        message: (SharedString, bool),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (text, error) = message;
        // An error shows the warning icon. Information shows the info icon in the accent color (G-68).
        let (icon, color) = match error {
            true => (IconName::TriangleAlert, theme.danger),
            false => (IconName::Info, theme::hex(theme::ACCENT)),
        };
        // The icon is in a circle of its color (G-78).
        let icon = div()
            .size(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(color.opacity(0.16))
            .child(Icon::new(icon).small().text_color(color));
        // A dialog is deferred too: the toast has a higher priority, so it shows above the dialog.
        deferred(
            div().absolute().bottom(px(16.)).right(px(16.)).child(
                h_flex()
                    .max_w(px(440.))
                    .gap_2p5()
                    .pl_2()
                    .pr_1()
                    .py_2()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow(theme::lifted_shadow(cx))
                    .text_sm()
                    .child(icon)
                    .child(div().flex_1().child(text))
                    .child(Button::new("toast-close").icon(IconName::Close).ghost().xsmall().on_click(cx.listener(
                        |this, _, _, cx| {
                            this.message = None;
                            cx.notify();
                        },
                    ))),
            ),
        )
        .with_priority(100)
    }
}

/// Formats a count with `,` between thousands: `1234` → `1,234` (G-36).
pub(super) fn format_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_counts_with_commas() {
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1234), "1,234");
        assert_eq!(format_number(6009), "6,009");
        assert_eq!(format_number(1234567), "1,234,567");
    }
}
