//! The tab "Costs" of a project (P-52, G-123): the use of all its agents.
//! Doc: docs/gui/agents/views.md

use super::widgets::{PARTIAL_COST, cost_label};
use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, relative};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::journal::OrLog;
use kartaro_core::schedule::{Date, add_days, add_months, local_date, local_zone};
use kartaro_core::{AgentQuality, PlanState, ProjectCosts, Spent, now, usage};

use super::plan::PlanTab;
use super::{KartaroApp, Scope, tooltip_text};
use crate::theme;
use crate::theme::px;

/// The time ranges: the label and the number of days. `None`: all the time.
pub(super) const RANGES: [(&str, Option<i64>); 3] = [("7 days", Some(7)), ("30 days", Some(30)), ("All", None)];

pub(super) struct CostsView {
    /// The project whose tab is open.
    open: Option<i64>,
    /// The index in `RANGES`.
    range: usize,
    costs: ProjectCosts,
    quality: Vec<AgentQuality>,
    /// The quality of the cards with this tag only. Empty = all the cards.
    tag: String,
    /// The tags of the project.
    tags: Vec<String>,
    /// The columns of the chart: the day or the month, and its use.
    bars: Vec<(String, Spent)>,
}

impl Default for CostsView {
    fn default() -> Self {
        Self {
            open: None,
            range: 1,
            costs: ProjectCosts::default(),
            quality: Vec::new(),
            tag: String::new(),
            tags: Vec::new(),
            bars: Vec::new(),
        }
    }
}

/// The height of the cost chart.
const CHART_H: f32 = 110.;

/// One column for each day of the last `days` days, or for each month from the first use.
fn bars(used: &[(Date, Spent)], days: Option<i64>, today: Date) -> Vec<(String, Spent)> {
    let sum = |same: &dyn Fn(Date) -> bool| {
        used.iter().filter(|(d, _)| same(*d)).fold(Spent::default(), |mut all, (_, s)| {
            all.add(s);
            all
        })
    };
    let Some((first, _)) = used.first() else { return Vec::new() };
    match days {
        Some(days) => (1 - days..=0)
            .map(|n| add_days(today, n))
            .map(|day| (day.strftime("%b %-d").to_string(), sum(&|d| d == day)))
            .collect(),
        None => (0..)
            .map(|n| add_months(*first, n))
            .take_while(|month| *month <= today)
            .map(|month| {
                let same = |d: Date| d.first_of_month() == month;
                (month.strftime("%b %Y").to_string(), sum(&same))
            })
            .collect(),
    }
}

impl KartaroApp {
    pub(super) fn costs_open(&self) -> bool {
        self.costs.open.is_some_and(|id| self.scope == Some(Scope::Project(id)))
    }

    pub(super) fn show_costs(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.project().map(|p| p.id) else { return };
        self.show_own_board(cx);
        self.plans_view = None;
        self.leave_schedules();
        self.leave_chats();
        self.leave_team();
        self.costs.open = Some(project);
        self.costs.tag.clear();
        // The board and its selection are not on the screen.
        self.selection.clear();
        self.reload_costs();
        cx.notify();
    }

    pub(super) fn leave_costs(&mut self) {
        self.costs.open = None;
    }

    /// Reads the costs while the tab is open.
    pub(super) fn reload_costs(&mut self) {
        if !self.costs_open() {
            return;
        }
        let Some(key) = self.project().map(|p| p.key.clone()) else { return };
        let (tz, now, days) = (local_zone(), now(), RANGES[self.costs.range].1);
        let since = days.map(|days| usage::since_days(days, now, &tz));
        self.costs.costs = self.svc.project_costs(&key, since, &tz).or_log("read.project_costs").unwrap_or_default();
        let tag = Some(self.costs.tag.as_str()).filter(|t| !t.is_empty());
        self.costs.quality = self.svc.project_quality(&key, since, tag).or_log("read.quality").unwrap_or_default();
        let project = self.project().map(|p| p.id);
        self.costs.tags = self.svc.tags(project).or_log("read.tags").unwrap_or_default();
        self.costs.bars = bars(&self.costs.costs.days, days, local_date(now, &tz));
    }

    /// The tab, in place of the board.
    pub(super) fn render_costs(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.costs_open() {
            return None;
        }
        let header = self.render_header(cx);
        let ranges = h_flex().gap_1().children(RANGES.iter().enumerate().map(|(i, (label, _))| {
            let button = Button::new(("costs-range", i)).label(*label).xsmall();
            let button = if i == self.costs.range { button.outline() } else { button.ghost() };
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.costs.range = i;
                this.reload_costs();
                cx.notify();
            }))
        }));
        let top = h_flex().flex_none().w_full().child(div().flex_1()).child(ranges);
        let list = v_flex().w_full().max_w(px(860.)).gap_5().child(top).children(self.cost_sections(cx));
        Some(
            v_flex()
                .id("costs")
                .key_context("Costs")
                .track_focus(&self.board_focus)
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header)
                .child(
                    div()
                        .id("costs-list")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .p_4()
                        .child(h_flex().w_full().justify_center().child(list)),
                )
                .into_any_element(),
        )
    }

    fn cost_sections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let costs = &self.costs.costs;
        let muted = cx.theme().muted_foreground;
        if costs.total.sessions == 0 {
            let empty = v_flex()
                .w_full()
                .py(px(120.))
                .items_center()
                .gap_3()
                .child(Icon::new(Lucide::Coins).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("No agent ran in this time"))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("The time, the tokens and the cost of the agents of the project show here."),
                );
            return vec![empty.into_any_element()];
        }
        let total = v_flex()
            .p_4()
            .gap_1()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(cost_label("total-cost", costs.total.cost_text()))
                    .when(costs.total.cost.is_none(), |d| d.child("Cost not reported")),
            )
            .child(div().text_sm().text_color(muted).child(facts(&costs.total)))
            .when(costs.total.cost.is_some(), |d| d.child(self.cost_chart(cx)));
        let kinds = costs.kinds.iter().map(|(kind, spent)| cost_row(kind.label().into(), spent, cx)).collect();
        let plans = costs
            .plans
            .iter()
            .map(|p| {
                let id = p.id;
                let goal = p.goal.lines().next().unwrap_or_default().to_string();
                let row = cost_row(goal, &p.spent, cx).id(("cost-plan", id as u64));
                // A discarded plan has no page.
                let Some(plan) = self.project_plans.iter().find(|p| p.plan.id == id) else {
                    return row.into_any_element();
                };
                let approved = plan.plan.state == PlanState::Approved;
                clickable(row, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if approved {
                            this.show_plans(Some(id), cx)
                        } else {
                            this.open_plan(id, PlanTab::Card, window, cx)
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        let cards = costs
            .cards
            .iter()
            .map(|c| {
                let reference = c.reference.clone();
                let row = cost_row(format!("{}  {}", c.reference, c.title), &c.spent, cx);
                clickable(row.id(SharedString::from(format!("cost-card-{reference}"))), cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let _ = this.open_reference(&reference, window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let kinds: Vec<_> = kinds;
        let kinds = kinds.into_iter().map(IntoElement::into_any_element).collect();
        let sections: [(&str, Vec<AnyElement>); 4] = [
            ("By source", kinds),
            ("By agent", super::agents::usage_rows(&costs.agents, cx)),
            ("By plan", plans),
            ("Cards with the highest cost", cards),
        ];
        let mut list = vec![group(vec![total.into_any_element()], cx)];
        for (name, rows) in sections.into_iter().filter(|(_, rows)| !rows.is_empty()) {
            let title = div().px_1().text_sm().font_weight(FontWeight::SEMIBOLD).child(name);
            list.push(v_flex().flex_none().gap_2().child(title).child(group(rows, cx)).into_any_element());
        }
        // After the total, the sources and the agents.
        let place = list.len().min(3);
        list.splice(place..place, self.quality_section(cx));
        let note = "The cost is what the CLI reports; with a subscription it is not a bill. + means that some numbers are missing. A plan includes its cards, so do not add the two lists. A conversation counts on the day of its start.";
        list.push(div().px_1().text_xs().text_color(muted).child(note).into_any_element());
        list
    }

    /// The quality of each agent and model (P-66). `None`: no approved card in this time.
    fn quality_section(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = &self.costs;
        if view.quality.is_empty() && view.tag.is_empty() {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let mut rows: Vec<_> = view
            .quality
            .iter()
            .map(|q| {
                let model = if q.model.is_empty() { "default model".to_string() } else { q.model.clone() };
                h_flex()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .truncate()
                                    .child(format!("{} · {model}", theme::agent_display(&q.agent))),
                            )
                            .child(div().text_xs().text_color(muted).truncate().child(q.text())),
                    )
                    .child(
                        v_flex()
                            .flex_none()
                            .items_end()
                            .children(q.card_cost().map(|c| div().text_sm().child(c)))
                            .children(q.hour_cost().map(|c| div().text_xs().text_color(muted).child(c))),
                    )
                    .into_any_element()
            })
            .collect();
        if rows.is_empty() {
            let text = "No approved card with this tag in this time";
            rows.push(div().px_3().py_2().text_sm().text_color(muted).child(text).into_any_element());
        }
        let all = "All tags".to_string();
        let label = if view.tag.is_empty() { all.clone() } else { view.tag.clone() };
        let options = std::iter::once((all, String::new())).chain(view.tags.iter().map(|t| (t.clone(), t.clone())));
        let menu = super::merge::option_menu(
            "quality-tag",
            Lucide::Tag,
            label,
            options.collect(),
            view.tag.clone(),
            |this, tag, _, cx| {
                this.costs.tag = tag;
                this.reload_costs();
                cx.notify();
            },
            cx,
        );
        let title = h_flex()
            .px_1()
            .justify_between()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Quality"))
            .child(menu);
        let note = "The cards that went from Review to Done. The approvals belong to the last author. The costs have only the runs of the agent and model of the row, with its reviews. Deleted cards do not count.";
        Some(
            v_flex()
                .flex_none()
                .gap_2()
                .child(title)
                .child(group(rows, cx))
                .child(div().px_1().text_xs().text_color(muted).child(note))
                .into_any_element(),
        )
    }

    /// The cost of each day or month.
    fn cost_chart(&self, cx: &gpui::App) -> AnyElement {
        let bars = &self.costs.bars;
        let max = bars.iter().filter_map(|(_, s)| s.cost).fold(0., f64::max).max(f64::MIN_POSITIVE);
        let muted = cx.theme().muted_foreground;
        let columns = bars.iter().map(|(label, spent)| {
            let height = (spent.cost.unwrap_or(0.) / max) as f32;
            let text = match (spent.sessions, spent.cost_text()) {
                (0, _) => "no agent".into(),
                (_, cost) => cost.unwrap_or_else(|| "cost not reported".into()),
            };
            (height, format!("{label}: {text}"))
        });
        let columns = chart_columns("cost-bar", columns, theme::hex(theme::ACCENT), cx);
        let ends = [bars.first(), bars.last().filter(|_| bars.len() > 1)];
        let labels = ends.into_iter().flatten().map(|(label, _)| div().child(label.clone()));
        // The largest cost and its half, with a line across the chart (G-133).
        let border = cx.theme().border;
        let line = |part: f32| div().absolute().left_0().right_0().top(relative(part)).h(px(1.)).bg(border);
        let scale = |part: f32, cost: f64| {
            div()
                .absolute()
                .right_0()
                .top(px(CHART_H * part - 8.))
                .text_xs()
                .text_color(muted)
                .child(format!("${cost:.2}"))
        };
        let known = max > f64::MIN_POSITIVE;
        h_flex()
            .pt_3()
            .items_start()
            .gap_2()
            .when(known, |d| {
                d.child(
                    div()
                        .relative()
                        .flex_none()
                        .w(px(52.))
                        .h(px(CHART_H))
                        .child(scale(0., max))
                        .child(scale(0.5, max / 2.)),
                )
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .relative()
                            .h(px(CHART_H))
                            .items_end()
                            .gap(px(2.))
                            .border_b_1()
                            .border_color(border)
                            .when(known, |d| d.child(line(0.)).child(line(0.5)))
                            .children(columns),
                    )
                    .child(h_flex().justify_between().text_xs().text_color(muted).children(labels)),
            )
            .into_any_element()
    }

    /// The cost of a card, small, with all the facts in the tooltip. `None`: no known cost.
    pub(super) fn card_cost(&self, task: i64, id: impl Into<SharedString>, cx: &gpui::App) -> Option<AnyElement> {
        let spent = self.card_costs.get(&task)?;
        let cost = div()
            .id(id.into())
            .flex_none()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .tooltip(tooltip_text({
                let partial = spent.cost_text()?.ends_with('+');
                let note = if partial { format!(" · {PARTIAL_COST}") } else { String::new() };
                format!("Agents: {}{note}", spent.text()?)
            }))
            .child(spent.cost_text()?);
        Some(cost.into_any_element())
    }
}

/// The columns of a chart: the part of the full height and the tooltip of each one.
pub(super) fn chart_columns(
    id: &str,
    columns: impl Iterator<Item = (f32, String)>,
    color: gpui::Hsla,
    cx: &gpui::App,
) -> Vec<AnyElement> {
    let hover = cx.theme().muted;
    let column = |(i, (height, text)): (usize, (f32, String))| {
        // The whole height of the column shows the tooltip.
        div()
            .id(SharedString::from(format!("{id}-{i}")))
            .flex_1()
            .min_w_0()
            .max_w(px(64.))
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .rounded_t(px(3.))
            .hover(move |d| d.bg(hover))
            .tooltip(tooltip_text(text))
            .child(
                div().w_full().h(relative(height)).when(height > 0., |d| d.min_h(px(2.))).rounded_t(px(3.)).bg(color),
            )
            .into_any_element()
    };
    columns.enumerate().map(column).collect()
}

/// The time, the tokens and the number of conversations.
fn facts(spent: &Spent) -> String {
    let count = format!("{} conversation{}", spent.sessions, if spent.sessions == 1 { "" } else { "s" });
    let facts = [spent.time_text(), Some(spent.tokens_text()), Some(count)];
    facts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

pub(super) fn cost_row(label: String, spent: &Spent, cx: &gpui::App) -> gpui::Div {
    h_flex()
        .gap_3()
        .px_3()
        .py_2()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().truncate().child(label.clone()))
                .child(div().text_xs().text_color(cx.theme().muted_foreground).truncate().child(facts(spent))),
        )
        .child(div().flex_none().text_sm().children(cost_label(format!("cost-row-{label}"), spent.cost_text())))
}

pub(super) fn clickable(row: gpui::Stateful<gpui::Div>, cx: &gpui::App) -> gpui::Stateful<gpui::Div> {
    let hover = cx.theme().muted;
    row.cursor_pointer().hover(move |d| d.bg(hover))
}

/// A box with a line between the rows.
pub(super) fn group(rows: Vec<AnyElement>, cx: &gpui::App) -> AnyElement {
    let theme = cx.theme();
    let border = theme.border;
    let rows = rows.into_iter().enumerate();
    v_flex()
        .flex_none()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(border)
        .bg(theme.popover)
        .shadow(theme::card_shadow(cx))
        .overflow_hidden()
        .children(rows.map(|(i, row)| div().when(i > 0, |d| d.border_t_1().border_color(border)).child(row)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chart_has_the_empty_days_and_months() {
        let date = |y, m, d| Date::new(y, m, d).unwrap();
        let one = Spent { cost: Some(1.), sessions: 1, ..Default::default() };
        let used = [(date(2026, 10, 31), one), (date(2026, 12, 1), one), (date(2026, 12, 2), one)];
        let days = bars(&used[1..], Some(3), date(2026, 12, 3));
        let text: Vec<_> = days.iter().map(|(l, s)| (l.as_str(), s.sessions)).collect();
        assert_eq!(text, [("Dec 1", 1), ("Dec 2", 1), ("Dec 3", 0)]);
        let months = bars(&used, None, date(2026, 12, 3));
        let text: Vec<_> = months.iter().map(|(l, s)| (l.as_str(), s.sessions)).collect();
        assert_eq!(text, [("Oct 2026", 1), ("Nov 2026", 0), ("Dec 2026", 2)]);
        assert!(bars(&[], None, date(2026, 12, 3)).is_empty());
    }
}
