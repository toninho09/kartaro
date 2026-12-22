//! The "Agents" view (G-110): each agent at work in all the projects, the runs that need the
//! human, the cards in the queue and the last ended runs.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, SharedString, div};
use gpui_component::button::Button;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::{Run, RunState, Task, age, db, dispatch, lease_expired, now};

use super::terminals::TerminalState;
use super::workflow::{run_icon, run_text};
use super::{KartaroApp, Scope, count_pill, owner_chip, tooltip_text};
use crate::theme;
use crate::theme::px;

/// The time between two reads of the last output lines.
const OUTPUT: Duration = Duration::from_secs(1);
/// The number of ended runs in "Recent".
const RECENT: usize = 20;
/// The most cards of agents that Kartaro did not start.
const EXTERNAL: usize = 50;

/// The data of the view. A reload fills it while the view is open. `at_work` is always correct,
/// because the sidebar shows its count.
#[derive(Default)]
pub(super) struct AgentsView {
    /// The cards in Doing with an agent: the task ID and the reference.
    at_work: Vec<(i64, String)>,
    /// The cards in Doing of the agents that Kartaro did not start.
    external: Vec<Task>,
    recent: Vec<Run>,
    /// The reference and the title of the cards that wait for the workflow, with the reason.
    queue: Vec<(Task, String)>,
    titles: HashMap<String, String>,
    output: HashMap<Source, String>,
}

/// Where the last output line comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Run(i64),
    Terminal(u64),
}

/// One row of the view.
struct Row {
    id: SharedString,
    icon: AnyElement,
    agent: String,
    reference: Option<String>,
    title: String,
    project: String,
    /// What the agent does, for example `review`.
    label: String,
    time: String,
    /// The last output line, or the reason of a failure.
    detail: Option<String>,
    danger: bool,
    actions: Vec<AnyElement>,
}

impl KartaroApp {
    /// Starts the loop that reads the last output lines while the view is open.
    pub(super) fn start_agent_output(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(OUTPUT).await;
                let Ok(sources) = this.update(cx, |this, cx| this.output_sources(cx)) else { break };
                let Some((runs, mut output)) = sources else { continue };
                let home = db::home_dir();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        runs.into_iter()
                            .filter_map(|id| Some((Source::Run(id), dispatch::last_output(&home, id)?)))
                            .collect::<Vec<_>>()
                    })
                    .await;
                output.extend(read);
                let updated = this.update(cx, |this, cx| {
                    this.agents_view.output = output;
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
    fn output_sources(&self, cx: &gpui::App) -> Option<(Vec<i64>, HashMap<Source, String>)> {
        if self.scope != Some(Scope::Agents) || self.terminal_open.is_some() || self.plan_page.is_some() {
            return None;
        }
        let runs = self.board_runs.values().filter(|r| r.headless).map(|r| r.id).collect();
        let lines = self
            .terminals
            .iter()
            .map(|t| t.read(cx))
            .filter(|t| t.project.is_some())
            .filter_map(|t| Some((Source::Terminal(t.id), t.last_line()?)))
            .collect();
        Some((runs, lines))
    }

    /// Reads the data of the view. `reload_counts` calls it after the runs.
    pub(super) fn reload_agents(&mut self) {
        self.agents_view.at_work = self.svc.agents_at_work().unwrap_or_default();
        if self.scope != Some(Scope::Agents) {
            return;
        }
        let own: HashSet<i64> = self.board_runs.keys().copied().collect();
        self.agents_view.recent = self.svc.recent_runs(RECENT + own.len()).unwrap_or_default();
        self.agents_view.recent.retain(|r| self.board_runs.get(&r.task_id).is_none_or(|b| b.id != r.id));
        self.agents_view.recent.truncate(RECENT);
        let task = |id: i64| self.svc.task_by_id(id).ok().flatten();
        let external = self.agents_view.at_work.iter().filter(|(id, _)| !own.contains(id));
        self.agents_view.external = external.take(EXTERNAL).filter_map(|(id, _)| task(*id)).collect();
        let mut queue: Vec<_> =
            self.run_waiting.iter().filter_map(|(id, reason)| Some((task(*id)?, reason.clone()))).collect();
        queue.sort_by(|(a, _), (b, _)| {
            (&a.project, a.effective_priority(), a.number).cmp(&(&b.project, b.effective_priority(), b.number))
        });
        self.agents_view.queue = queue;
        let runs = self.board_runs.values().chain(&self.agents_view.recent);
        self.agents_view.titles =
            runs.filter_map(|r| task(r.task_id).map(|t| (r.reference.clone(), t.title))).collect();
    }

    /// The number of agents at work, and `true` when a run failed.
    pub(super) fn agents_count(&self, cx: &gpui::App) -> (usize, bool) {
        let working = |r: &&Run| r.state.active() && r.state != RunState::Waiting;
        let mut cards: HashSet<&str> = self.board_runs.values().filter(working).map(|r| r.reference.as_str()).collect();
        let waits = |id: &i64| self.board_runs.get(id).is_some_and(|r| !working(&r));
        cards.extend(self.agents_view.at_work.iter().filter(|(id, _)| !waits(id)).map(|(_, r)| r.as_str()));
        let mut projects = 0;
        for t in self.terminals.iter().map(|t| t.read(cx)).filter(|t| t.running() && t.project.is_some()) {
            match &t.reference {
                Some(r) => {
                    if !self.board_runs.values().any(|run| &run.reference == r) {
                        cards.insert(r);
                    }
                }
                None => projects += 1,
            }
        }
        (cards.len() + projects, self.board_runs.values().any(|r| r.state == RunState::Failed))
    }

    pub(super) fn render_agents(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = now();
        let mut attention = Vec::new();
        let mut working = Vec::new();
        let mut shown: HashSet<String> = HashSet::new();
        let mut runs: Vec<&Run> = self.board_runs.values().collect();
        runs.sort_by_key(|r| std::cmp::Reverse(r.id));
        for run in runs {
            shown.insert(run.reference.clone());
            let needs_human = matches!(run.state, RunState::Failed | RunState::Waiting);
            let row = self.run_row(run, now, cx);
            if needs_human { attention.push(row) } else { working.push(row) }
        }
        // The terminals of "Run agent" with no run of the workflow.
        for t in &self.terminals {
            let s = t.read(cx);
            let Some(project) = s.project.clone().filter(|_| s.running()) else { continue };
            if s.reference.as_ref().is_some_and(|r| shown.contains(r)) {
                continue;
            }
            let state = self.terminal_state(s, cx);
            let needs_human = matches!(state, TerminalState::Asks | TerminalState::Bell);
            let (id, reference) = (s.id, s.reference.clone());
            let agent = s.title.split(' ').next().unwrap_or_default().to_string();
            shown.extend(reference.clone());
            let title = reference.as_ref().and_then(|r| self.svc.task(r).ok()).map(|t| t.title).unwrap_or_default();
            let row = Row {
                id: format!("agent-terminal-{id}").into(),
                icon: super::terminals::state_icon(state, ("agent-terminal-state", id), cx),
                agent,
                reference,
                title,
                project,
                label: "terminal".into(),
                time: String::new(),
                detail: self.agents_view.output.get(&Source::Terminal(id)).cloned(),
                danger: false,
                actions: vec![self.terminal_button(id, cx)],
            };
            if needs_human { attention.push(row) } else { working.push(row) }
        }
        for t in self.agents_view.external.iter().filter(|t| !shown.contains(&t.reference)) {
            let expired = t.lease_at.filter(|l| lease_expired(*l, now));
            working.push(Row {
                id: format!("agent-task-{}", t.id).into(),
                icon: run_icon(RunState::Running, cx).into_any_element(),
                agent: t.owner.clone().unwrap_or_default(),
                reference: Some(t.reference.clone()),
                title: t.title.clone(),
                project: t.project.clone(),
                label: "external".into(),
                time: age(t.status_at, now),
                detail: match expired {
                    Some(lease) => Some(format!("No signal for {}", age(lease, now))),
                    None => super::board::progress_text(t),
                },
                danger: false,
                actions: Vec::new(),
            });
        }
        let queue: Vec<Row> = self
            .agents_view
            .queue
            .iter()
            .map(|(t, reason)| Row {
                id: format!("agent-queue-{}", t.id).into(),
                icon: run_icon(RunState::Queued, cx).into_any_element(),
                agent: String::new(),
                reference: Some(t.reference.clone()),
                title: t.title.clone(),
                project: t.project.clone(),
                label: String::new(),
                time: String::new(),
                detail: Some(reason.clone()),
                danger: false,
                actions: Vec::new(),
            })
            .collect();
        let recent: Vec<Row> = self.agents_view.recent.iter().map(|r| self.run_row(r, now, cx)).collect();
        let muted = cx.theme().muted_foreground;
        if attention.is_empty() && working.is_empty() && queue.is_empty() && recent.is_empty() {
            return v_flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .gap_2()
                .child(Icon::new(IconName::Bot).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("No agent is at work"))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Use \"Run agent\" on a card, or turn on the workflow in the settings of a project."),
                )
                .into_any_element();
        }
        let sections = [
            ("Needs attention", attention, cx.theme().danger),
            ("Working", working, theme::hex(theme::ACCENT)),
            ("Queue", queue, muted),
            ("Recent", recent, muted),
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
                group = group.child(agent_row(row, i < last, cx));
            }
            let header = h_flex()
                .gap_2()
                .px_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
                .child(count_pill(count, color));
            list = list.child(v_flex().flex_none().gap_2().child(header).child(group));
        }
        h_flex().flex_1().h_full().min_h_0().justify_center().child(list).into_any_element()
    }

    fn run_row(&self, run: &Run, now: i64, cx: &mut Context<Self>) -> Row {
        let terminal = self
            .terminals
            .iter()
            .map(|t| t.read(cx))
            .rfind(|t| t.reference.as_ref() == Some(&run.reference) && run.state.active() && !run.headless)
            .map(|t| t.id);
        let output = || {
            let source = terminal.map_or(Source::Run(run.id), Source::Terminal);
            self.agents_view.output.get(&source).cloned()
        };
        let mut actions = Vec::new();
        if run.state == RunState::Waiting {
            let reference = run.reference.clone();
            actions.push(
                Button::new(("run-answer", run.id as u64))
                    .label("Answer")
                    .outline()
                    .xsmall()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let _ = this.open_reference(&reference, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        actions.extend(terminal.map(|id| self.terminal_button(id, cx)));
        let current = self.board_runs.get(&run.task_id).is_some_and(|r| r.id == run.id);
        actions.extend(self.run_buttons(run, current, cx));
        let time = match run.ended_at {
            Some(end) => format!("{} ago", age(end, now)),
            None => age(run.started_at, now),
        };
        Row {
            id: format!("agent-run-{}", run.id).into(),
            icon: div()
                .id(("agent-run-state", run.id as u64))
                .tooltip(tooltip_text(run_text(run)))
                .child(run_icon(run.state, cx))
                .into_any_element(),
            agent: run.agent.clone(),
            reference: Some(run.reference.clone()),
            title: self.agents_view.titles.get(&run.reference).cloned().unwrap_or_default(),
            project: run.project.clone(),
            label: match run.verdict {
                Some(verdict) => format!("{}: {}", run.rule.as_str(), verdict.as_str()),
                None => run.rule.as_str().to_string(),
            },
            time,
            detail: if run.reason.is_empty() { output() } else { Some(run.reason.clone()) },
            danger: run.state == RunState::Failed,
            actions,
        }
    }

    fn terminal_button(&self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        Button::new(("agent-terminal", id))
            .icon(Lucide::SquareTerminal)
            .label("Terminal")
            .outline()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| this.show_terminal(id, window, cx)))
            .into_any_element()
    }
}

fn agent_row(row: Row, border: bool, cx: &mut Context<KartaroApp>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
    let name = if row.title.is_empty() { row.project.clone() } else { row.title };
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
    let detail_color = if row.danger { theme.danger } else { muted };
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
                .children(row.detail.map(|text| {
                    div()
                        .id(SharedString::from(format!("{}-detail", row.id)))
                        .truncate()
                        .text_xs()
                        .text_color(detail_color)
                        .tooltip(tooltip_text(text.clone()))
                        .child(text)
                })),
        )
        .when(!row.label.is_empty(), |d| d.child(div().flex_none().text_xs().text_color(muted).child(row.label)))
        .when(!row.agent.is_empty(), |d| {
            d.child(div().flex_none().child(owner_chip(&row.agent, SharedString::from(format!("{}-agent", row.id)))))
        })
        .when(!row.time.is_empty(), |d| {
            d.child(div().flex_none().w(px(56.)).text_right().text_xs().text_color(muted).child(row.time))
        })
        .child(h_flex().flex_none().gap_1().children(row.actions))
}
