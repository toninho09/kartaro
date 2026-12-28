//! The "Agents" view (G-110): each agent at work in all the projects, the runs that need the
//! human, the cards in the queue and the last ended runs.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{Actor, AgentUsage, Status, db, dispatch, now};

use super::terminals::TerminalState;
use super::{KartaroApp, Scope, count_pill, owner_chip, tooltip_text};
use crate::theme;
use crate::theme::px;
use kartaro_app::talks::TalkState;
use kartaro_app::work::{
    self, Action, AgentsData, Look, NO_USAGE, NOTHING, Output, RowIcon, TerminalAgent, USAGE_DAYS, USAGE_NOTE,
};

/// The time between two reads of the last output lines.
const OUTPUT: Duration = Duration::from_secs(1);

/// The data of the view. A reload fills it while the view is open. The count of the sidebar is always correct.
#[derive(Default)]
pub(super) struct AgentsView {
    data: AgentsData,
    output: Output,
    /// The last line of each terminal.
    lines: HashMap<u64, String>,
    /// Wakes the loop of the output when the view opens.
    wake: Option<async_channel::Sender<()>>,
    /// The index in `USAGE_DAYS`.
    usage_range: usize,
}

/// One row of the view.
pub(super) struct Row {
    pub(super) id: SharedString,
    pub(super) icon: AnyElement,
    pub(super) agent: String,
    /// The member of the team and the name of its CLI. With it, the row shows them in place of `agent`.
    pub(super) member: Option<(String, String)>,
    pub(super) reference: Option<String>,
    pub(super) title: String,
    pub(super) project: String,
    /// What the agent does, for example `review`.
    pub(super) label: String,
    pub(super) time: String,
    /// Shows before `detail`, on the same line.
    pub(super) mark: Option<AnyElement>,
    /// The last output line, or the reason of a failure.
    pub(super) detail: Option<String>,
    pub(super) danger: bool,
    pub(super) actions: Vec<AnyElement>,
}

/// The cards, the time, the tokens and the cost of each agent CLI.
pub(super) fn usage_rows(usage: &[AgentUsage], cx: &gpui::App) -> Vec<AnyElement> {
    let row = |(i, u): (usize, &AgentUsage)| {
        let tokens = div().text_xs().text_color(cx.theme().muted_foreground).child(u.spent.tokens_text());
        h_flex()
            .gap_3()
            .px_3()
            .py_2()
            .child(div().flex_none().w(px(120.)).child(owner_chip(&u.agent, ("usage-agent", i), cx)))
            .child(v_flex().flex_1().min_w_0().child(div().text_sm().child(work::usage_text(u))).child(tokens))
            .child(div().flex_none().text_sm().children(u.spent.cost_text()))
            .into_any_element()
    };
    usage.iter().enumerate().map(row).collect()
}

impl KartaroApp {
    /// Starts the loop that reads the last output lines while the view is open.
    pub(super) fn start_agent_output(&mut self, cx: &mut Context<Self>) {
        let (wake, opened) = async_channel::bounded(1);
        self.agents_view.wake = Some(wake);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(OUTPUT).await;
                let sources = this.update(cx, |this, cx| (this.output_sources(cx), this.scope == Some(Scope::Agents)));
                let Ok((sources, open)) = sources else { break };
                let Some((runs, lines)) = sources else {
                    // Without the view, the loop has no timer.
                    if !open && opened.recv().await.is_err() {
                        break;
                    }
                    continue;
                };
                let read = cx.background_executor().spawn(async move { Output::read(&db::home_dir(), &runs) });
                let output = read.await;
                let updated = this.update(cx, |this, cx| {
                    this.agents_view.output = output;
                    this.agents_view.lines = lines;
                    // The times of the rows change too.
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The headless runs to read, and the last lines of the terminals. `None` when the view is not open.
    fn output_sources(&self, cx: &gpui::App) -> Option<(Vec<i64>, HashMap<u64, String>)> {
        if self.scope != Some(Scope::Agents) || self.terminal_open.is_some() || self.plan_page.is_some() {
            return None;
        }
        let runs = self.runs.all().filter(|r| r.headless()).map(|r| r.id).collect();
        let lines = self
            .terminals
            .iter()
            .map(|t| t.read(cx))
            .filter(|t| t.project.is_some())
            .filter_map(|t| Some((t.id, t.last_line()?)))
            .collect();
        Some((runs, lines))
    }

    /// Reads the data of the view. `reload_counts` calls it after the runs.
    pub(super) fn reload_agents(&mut self) {
        if self.scope != Some(Scope::Agents) {
            return self.agents_view.data.read_count(&self.svc);
        }
        if let Some(wake) = &self.agents_view.wake {
            let _ = wake.try_send(());
        }
        let project = self.project().map(|p| (p.id, p.key.clone()));
        let project = project.as_ref().map(|(id, key)| (*id, key.as_str()));
        let range = self.agents_view.usage_range;
        self.agents_view.data.read(&self.svc, &self.runs, &self.flow, project, range, now());
    }

    fn look<'a>(&'a self, home: &'a Path, cx: &'a gpui::App) -> Look<'a> {
        let terminals = self.terminals.iter().map(|t| t.read(cx)).filter_map(|t| {
            let title = t.reference.as_ref().and_then(|r| self.terminal_tasks.get(r)).map(|t| t.2.clone());
            Some(TerminalAgent {
                id: t.id,
                running: t.running(),
                state: match self.terminal_state(t, cx) {
                    TerminalState::Exited(_) => TalkState::Ended,
                    TerminalState::Asks => TalkState::Asks,
                    TerminalState::Bell => TalkState::Waits,
                    TerminalState::Working => TalkState::Working,
                    TerminalState::Idle => TalkState::Idle,
                },
                agent: t.title.split(' ').next().unwrap_or_default().to_string(),
                member: t.member,
                reference: t.reference.clone(),
                title: title.unwrap_or_default(),
                project: t.project.clone()?,
                line: self.agents_view.lines.get(&t.id).cloned(),
            })
        });
        Look {
            names: self.names(),
            runs: &self.runs,
            flow: &self.flow,
            schedules: &self.schedules.runs,
            talks: self.talks.iter().map(|t| &t.read(cx).data).collect(),
            terminals: terminals.collect(),
            project: self.project().map(|p| p.key.as_str()),
            home,
            now: now(),
        }
    }

    /// The number of agents at work, and `true` when a run failed.
    pub(super) fn agents_count(&self, cx: &gpui::App) -> (usize, bool) {
        self.look(&db::home_dir(), cx).count(&self.agents_view.data)
    }

    pub(super) fn render_agents(&self, cx: &mut Context<Self>) -> AnyElement {
        let all = self.look(&db::home_dir(), cx).sections(&self.agents_view.data, &self.agents_view.output);
        let muted = cx.theme().muted_foreground;
        let usage = self.render_usage(cx);
        if usage.is_none() && all.is_empty() {
            return v_flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(IconName::Bot).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(NOTHING.0))
                .child(div().text_sm().text_color(muted).child(NOTHING.1))
                .into_any_element();
        }
        let sections = [
            ("Needs attention", all.attention, cx.theme().danger),
            ("Working", all.working, theme::status_color(Status::Doing, cx)),
            ("Queue", all.queue, muted),
            ("Recent", all.recent, muted),
        ];
        let mut list =
            v_flex().id("agents").w_full().max_w(px(860.)).h_full().min_h_0().gap_5().p_1().overflow_y_scroll();
        for (name, rows, color) in sections.into_iter().filter(|(_, rows, _)| !rows.is_empty()) {
            let count = rows.len();
            let last = count - 1;
            let mut group = v_flex()
                .rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().popover)
                .shadow(theme::card_shadow(cx))
                .overflow_hidden();
            for (i, row) in rows.into_iter().enumerate() {
                let row = self.agents_row(row, cx);
                group = group.child(agent_row(row, i < last, cx));
            }
            let header = h_flex()
                .gap_2()
                .px_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
                .child(count_pill(count, color, cx));
            list = list.child(v_flex().flex_none().gap_2().child(header).child(group));
        }
        list = list.children(usage);
        // `min_w_0` keeps the buttons of the rows inside a small window.
        h_flex().flex_1().min_w_0().h_full().min_h_0().justify_center().child(list).into_any_element()
    }

    /// The time, the tokens and the cost of each agent CLI (P-40). `None`: no agent ran in the longest range.
    fn render_usage(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = &self.agents_view;
        // With an empty short range, the user can still select the long one.
        if !view.data.has_usage {
            return None;
        }
        let ranges = h_flex().gap_1().children(USAGE_DAYS.iter().enumerate().map(|(i, days)| {
            let button = Button::new(("usage-range", i)).label(format!("{days} days")).xsmall();
            let button = if i == view.usage_range { button.outline() } else { button.ghost() };
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.agents_view.usage_range = i;
                this.reload_agents();
                cx.notify();
            }))
        }));
        let muted = cx.theme().muted_foreground;
        let header = h_flex()
            .gap_2()
            .px_1()
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Usage"))
            .child(div().flex_1())
            .child(ranges);
        let mut rows = usage_rows(&view.data.usage, cx);
        if rows.is_empty() {
            rows.push(div().px_3().py_2().text_sm().text_color(muted).child(NO_USAGE).into_any_element());
        }
        let group = super::costs::group(rows, cx);
        Some(
            v_flex()
                .flex_none()
                .gap_2()
                .child(header)
                .child(group)
                .child(div().px_1().text_xs().text_color(muted).child(USAGE_NOTE))
                .into_any_element(),
        )
    }

    fn agents_row(&self, row: work::Row, cx: &mut Context<Self>) -> Row {
        let id = SharedString::from(row.id);
        let icon = match row.icon {
            RowIcon::Mark(name, color) => theme::mark_icon((name, color), cx).xsmall().into_any_element(),
            RowIcon::State(state) => {
                let state = TerminalState::from(state);
                super::terminals::state_icon(state, SharedString::from(format!("{id}-state")), cx)
            }
        };
        let icon = match row.tip {
            Some(tip) => {
                let mark = div().id(SharedString::from(format!("{id}-tip"))).tooltip(tooltip_text(tip));
                mark.child(icon).into_any_element()
            }
            None => icon,
        };
        Row {
            id,
            icon,
            agent: row.agent,
            member: row.member,
            reference: row.reference,
            title: row.title,
            project: row.project,
            label: row.label,
            time: row.time,
            mark: None,
            detail: row.detail,
            danger: row.danger,
            actions: self.action_buttons(row.actions, cx),
        }
    }

    pub(super) fn action_buttons(&self, actions: Vec<Action>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        actions.into_iter().filter_map(|action| self.action_button(action, cx)).collect()
    }

    fn action_button(&self, action: Action, cx: &mut Context<Self>) -> Option<AnyElement> {
        let view = match action {
            Action::Terminal(id) => Some(id),
            Action::Talk(session) => {
                Some(self.talks.iter().map(|t| t.read(cx)).find(|t| t.data.session.id == session)?.id)
            }
            _ => None,
        };
        let button = Button::new(SharedString::from(format!("agent-{action:?}"))).xsmall();
        if let Some(id) = view {
            let show = cx.listener(move |this, _, window, cx| this.show_terminal(id, window, cx));
            let button = button.icon(Lucide::SquareTerminal).label("Terminal").outline();
            return Some(button.on_click(show).into_any_element());
        }
        let button = button.label(action.label()).map(|b| if action.quiet() { b.ghost() } else { b.outline() });
        let button = button.when_some(action.tip(), |b, tip| b.tooltip(tip));
        let run = cx.listener(move |this, _, window, cx| this.run_action(&action, window, cx));
        Some(button.on_click(run).into_any_element())
    }

    fn run_action(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        let home = db::home_dir();
        let process = |this: &Self, pid: u32| this.agents_view.output.headless.iter().find(|a| a.pid == pid).cloned();
        match *action {
            Action::Answer(ref reference) => _ = self.open_reference(reference, window, cx),
            Action::Terminal(id) => self.show_terminal(id, window, cx),
            Action::Talk(_) => {}
            Action::TalkOf(owner) => self.show_talk_of(owner, window, cx),
            Action::RunLog(id) => cx.open_with_system(&dispatch::log_path(&home, id)),
            Action::ScheduleLog(id) => cx.open_with_system(&dispatch::schedule_log_path(&home, id)),
            Action::ProcessLog(pid) => {
                if let Some(agent) = process(self, pid) {
                    cx.open_with_system(&agent.log());
                }
            }
            Action::StartNow(id) | Action::Continue(id) => {
                self.write(cx, |svc| svc.retry_run(&Actor::Human, id, false));
            }
            Action::Restart(id, _) => {
                self.write(cx, |svc| svc.retry_run(&Actor::Human, id, true));
            }
            Action::StopRun(id) => {
                if self.write(cx, |svc| svc.cancel_run(&Actor::Human, id)) {
                    cx.background_spawn(async move { dispatch::stop_orphan(&home, id) }).detach();
                }
            }
            Action::StopSchedule(id) => {
                if self.write(cx, |svc| svc.cancel_schedule_run(&Actor::Human, id)) {
                    cx.background_spawn(async move { dispatch::stop_schedule_orphan(&home, id) }).detach();
                }
            }
            Action::RunSchedule(id) => {
                self.write(cx, |svc| svc.run_schedule_now(&Actor::Human, id));
            }
            Action::StopProcess(pid) => {
                if let Some(agent) = process(self, pid) {
                    let grace = self.config.stop_grace();
                    self.notice(format!("Stopping {} on {}", agent.agent, agent.reference), cx);
                    cx.background_spawn(async move { agent.stop(grace) }).detach();
                }
            }
        }
    }
}

pub(super) fn agent_row(row: Row, border: bool, cx: &mut Context<KartaroApp>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
    let name = if row.title.is_empty() { row.project.clone() } else { kartaro_app::text::plain_title(&row.title) };
    let mut title = div()
        .id(SharedString::from(format!("{}-title", row.id)))
        .min_w_0()
        .truncate()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .child(name);
    if let Some(reference) = row.reference.clone() {
        title = title
            .cursor_pointer()
            .hover(|d| d.text_color(theme.primary))
            .tooltip(tooltip_text("Open the card"))
            .on_click(cx.listener(move |this, _, window, cx| {
                let _ = this.open_reference(&reference, window, cx);
            }));
    }
    let detail_color = if row.danger { theme::text_color(theme.danger, cx) } else { muted };
    h_flex()
        .id(row.id.clone())
        .gap_3()
        .px_3()
        .py_2()
        .when(border, |d| d.border_b_1().border_color(theme.border))
        .child(div().flex_none().w(px(16.)).child(row.icon))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .children(
                            row.reference.map(|r| {
                                div().flex_none().text_xs().text_color(muted).font_family(mono.clone()).child(r)
                            }),
                        )
                        .child(title),
                )
                .when(row.mark.is_some() || row.detail.is_some(), |d| {
                    d.child(h_flex().gap_1().min_w_0().text_xs().children(row.mark).children(row.detail.map(|text| {
                        div()
                            .id(SharedString::from(format!("{}-detail", row.id)))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(detail_color)
                            .tooltip(tooltip_text(text.clone()))
                            .child(text)
                    })))
                }),
        )
        // Each cell has a fixed width, so the cells of all the rows are in line (G-133).
        .child(div().flex_none().w(px(96.)).truncate().text_right().text_xs().text_color(muted).child(row.label))
        .child(h_flex().flex_none().w(px(104.)).map(|d| {
            let id = SharedString::from(format!("{}-agent", row.id));
            match row.member {
                // The name of the member first, then the CLI as a smaller text.
                Some((name, cli)) => d.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .child(owner_chip(&name, id, cx))
                        .child(div().truncate().text_xs().text_color(muted).child(cli)),
                ),
                None if !row.agent.is_empty() => d.child(owner_chip(&row.agent, id, cx)),
                None => d,
            }
        }))
        .child(div().flex_none().w(px(56.)).text_right().text_xs().text_color(muted).child(row.time))
        .child(h_flex().flex_none().min_w(px(112.)).justify_end().gap_1().children(row.actions))
}
