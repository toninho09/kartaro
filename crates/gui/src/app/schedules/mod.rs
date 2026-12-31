//! The tab "Schedules" of a project, the dialog of a schedule, and its rows in "Agents".
//! `form` is the dialog. `calendar` shows the starts by month and by week.
//! Doc: docs/gui/agents/views.md

mod calendar;
mod date_field;
mod form;

pub(super) use calendar::clock;

use kartaro_core::alert::notice;
use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{AnyElement, Context, FontWeight, Window, div};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::switch::Switch;
use gpui_component::{ActiveTheme, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::config::{NotificationKind, RunMode};
use kartaro_core::journal::{self, OrLog};
use kartaro_core::schedule::{local_text, local_zone};
use kartaro_core::{
    Actor, RunState, Schedule, ScheduleAction, ScheduleRun, ScheduleState, SessionOwner, Timing, age, db, dispatch, now,
};

use crate::app::palette::Cmd;
use crate::app::workflow::run_icon;
use crate::app::{KartaroApp, Scope};
use crate::theme;
use crate::theme::px;

/// The runs that the history of a schedule shows.
const HISTORY: usize = 10;
pub(super) use calendar::View;
pub(super) use form::ScheduleForm;

/// The data of the schedules that the views show.
#[derive(Default)]
pub(super) struct SchedulesView {
    /// The project whose tab is open.
    open: Option<i64>,
    /// The schedules of the project of the board, with their runs, newest first.
    list: Vec<(Schedule, Vec<ScheduleRun>)>,
    /// The schedule whose history shows.
    history: Option<i64>,
    /// The agents at work and the failed agents of all the projects.
    pub(in crate::app) runs: Vec<ScheduleRun>,
    /// Why the queue of each run waits, by project.
    blocked: Vec<(String, String)>,
    /// The failed runs of the last reload. `None` before the first reload.
    failed: Option<HashSet<i64>>,
    calendar: calendar::Calendar,
}

pub(in crate::app) fn state_icon(state: ScheduleState, cx: &gpui::App) -> Icon {
    let state = match state {
        ScheduleState::Queued => RunState::Queued,
        ScheduleState::Starting | ScheduleState::Running => RunState::Running,
        ScheduleState::Done => RunState::Done,
        ScheduleState::Failed => RunState::Failed,
        ScheduleState::Cancelled => RunState::Cancelled,
        ScheduleState::Skipped => {
            return Icon::new(Lucide::CircleDashed).xsmall().text_color(cx.theme().muted_foreground);
        }
    };
    run_icon(state, cx)
}

fn run_text(run: &ScheduleRun) -> String {
    let text = match &run.reference {
        Some(reference) => format!("created {reference}"),
        None => run.state.as_str().to_string(),
    };
    if run.reason.is_empty() { text } else { format!("{text}: {}", run.reason) }
}

impl KartaroApp {
    pub(in crate::app) fn schedules_open(&self) -> bool {
        self.schedules.open.is_some_and(|id| self.scope == Some(Scope::Project(id)))
    }

    /// The number of schedules of the project that are on.
    pub(in crate::app) fn schedules_on(&self) -> usize {
        self.schedules.list.iter().filter(|(s, _)| s.enabled).count()
    }

    pub(in crate::app) fn show_schedules(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.project().map(|p| p.id) else { return };
        self.show_own_board(cx);
        self.plans_view = None;
        self.leave_costs();
        self.leave_chats();
        self.leave_team();
        self.schedules.open = Some(project);
        // The board and its selection are not on the screen.
        self.selection.clear();
        cx.notify();
    }

    /// Goes back to the board. `false`: the tab is not open.
    pub(in crate::app) fn leave_schedules(&mut self) -> bool {
        let open = self.schedules_open();
        self.schedules.open = None;
        open
    }

    /// Reads the schedules. An agent that failed sends a notification.
    pub(in crate::app) fn reload_schedules(&mut self) {
        let project = self.project().map(|p| p.key.clone());
        let list = project.and_then(|key| self.svc.schedules(&key).or_log("read.schedules")).unwrap_or_default();
        self.schedules.list = list
            .into_iter()
            .map(|s| {
                let runs = self.svc.schedule_runs(s.id).or_log("read.schedule_runs").unwrap_or_default();
                (s, runs)
            })
            .collect();
        self.fill_calendar();
        let Some(runs) = self.svc.open_schedule_runs().or_log("read.open_schedule_runs") else { return };
        let failed = |r: &&ScheduleRun| r.state == ScheduleState::Failed;
        let ids = runs.iter().filter(failed).map(|r| r.id).collect();
        if let Some(old) = self.schedules.failed.replace(ids) {
            for run in runs.iter().filter(failed).filter(|r| !old.contains(&r.id)) {
                let title = notice::schedule_failed_title(&run.name);
                self.notify_if(NotificationKind::ScheduleFailed, title, run.reason.clone());
            }
        }
        // An agent that ended with no error is not in the list anymore.
        for old in self.schedules.runs.iter().filter(|r| r.state.active() && !runs.iter().any(|n| n.id == r.id)) {
            let run = journal::found("read.schedule_run", self.svc.schedule_run(old.id));
            if let Some(run) = run.filter(|r| r.state == ScheduleState::Done) {
                let title = format!("The schedule {} finished", run.name);
                self.notify_if(
                    NotificationKind::ScheduleDone,
                    title,
                    format!("{} in {}", self.agent_name(&run.choice.agent, run.choice.member), run.project),
                );
            }
        }
        let mut waiting: Vec<String> =
            runs.iter().filter(|r| r.state == ScheduleState::Queued).map(|r| r.project.clone()).collect();
        waiting.dedup();
        self.schedules.blocked = waiting
            .into_iter()
            .filter_map(|key| Some((key.clone(), self.svc.schedule_blocked(&key).or_log("read.schedule_blocked")??)))
            .collect();
        self.schedules.runs = runs;
    }

    /// The reason of a run, or why it waits.
    pub(in crate::app) fn schedule_run_detail(&self, run: &ScheduleRun) -> Option<String> {
        if run.state == ScheduleState::Queued {
            return self.schedules.blocked.iter().find(|(key, _)| *key == run.project).map(|(_, text)| text.clone());
        }
        (!run.reason.is_empty()).then(|| run.reason.clone())
    }

    /// The "Log", "Stop" and "Run again" buttons of the agent of a schedule. `latest`: no newer run exists.
    pub(in crate::app) fn schedule_run_buttons(
        &self,
        run: &ScheduleRun,
        latest: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (id, schedule) = (run.id, run.schedule_id);
        let mut buttons = Vec::new();
        if run.started_at.is_some() && run.mode == Some(RunMode::Acp) {
            let button = Button::new(("schedule-talk", id as u64)).label("Conversation").ghost().xsmall();
            let show =
                cx.listener(move |this, _, window, cx| this.show_talk_of(SessionOwner::Schedule(id), window, cx));
            buttons.push(button.on_click(show).into_any_element());
        } else if run.started_at.is_some() && run.reference.is_none() {
            let log = dispatch::schedule_log_path(&db::home_dir(), id);
            let button = Button::new(("schedule-log", id as u64)).label("Log").ghost().xsmall();
            buttons.push(button.on_click(move |_, _, cx| cx.open_with_system(&log)).into_any_element());
        }
        if run.state.active() {
            let button = Button::new(("schedule-stop", id as u64)).label("Stop").outline().xsmall();
            let stop = cx.listener(move |this, _, _, cx| {
                if this.write(cx, |svc| svc.cancel_schedule_run(&Actor::Human, id)) {
                    cx.background_spawn(async move { dispatch::stop_schedule_orphan(&db::home_dir(), id) }).detach();
                }
            });
            buttons.push(button.on_click(stop).into_any_element());
        } else if latest && run.state == ScheduleState::Failed {
            let button = Button::new(("schedule-again", id as u64)).label("Run again").outline().xsmall();
            let again = cx.listener(move |this, _, _, cx| {
                this.write(cx, |svc| svc.run_schedule_now(&Actor::Human, schedule));
            });
            buttons.push(button.on_click(again).into_any_element());
        }
        buttons
    }

    /// The tab, in place of the board.
    pub(in crate::app) fn render_schedules(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.schedules_open() {
            return None;
        }
        let header = self.render_header(cx);
        let muted = cx.theme().muted_foreground;
        let toolbar = self.render_schedule_toolbar(cx);
        let body = if let Some(calendar) = self.render_calendar(window, cx) {
            calendar
        } else if self.schedules.list.is_empty() {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Icon::new(IconName::Calendar).large().text_color(muted))
                .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("No schedules yet"))
                .child(
                    div().text_sm().text_color(muted).child("A schedule creates a card or runs an agent at set times."),
                )
                .child(
                    Button::new("schedules-first")
                        .label("New schedule")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.run_cmd(Cmd::NewSchedule, window, cx))),
                )
                .into_any_element()
        } else {
            let note = self.schedule_note();
            let rows: Vec<AnyElement> =
                self.schedules.list.iter().map(|(s, runs)| self.render_schedule(s, runs, cx)).collect();
            let list = v_flex()
                .w_full()
                .max_w(px(860.))
                .gap_2()
                .children(rows)
                .child(div().px_1().text_xs().text_color(muted).child(note));
            div()
                .id("schedule-list")
                .size_full()
                .overflow_y_scroll()
                .p_4()
                .child(h_flex().w_full().justify_center().child(list))
                .into_any_element()
        };
        Some(
            v_flex()
                .id("schedules")
                .key_context("Schedules")
                .track_focus(&self.board_focus)
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header)
                .child(toolbar)
                .child(div().flex_1().min_h_0().w_full().child(body))
                .into_any_element(),
        )
    }

    /// The name of the member that the schedule `id` uses, and the name of its CLI.
    fn schedule_member(&self, id: i64) -> Option<crate::app::members::MemberLabel> {
        let (schedule, _) = self.schedules.list.iter().find(|(s, _)| s.id == id)?;
        let choice = schedule.draft.action.choice();
        self.member_label(&choice.agent, choice.member)
    }

    /// When the schedules start.
    fn schedule_note(&self) -> &'static str {
        if self.project().is_some_and(|p| p.paused) {
            "The project is paused: the schedules create cards, but start no agents."
        } else {
            "The schedules start while the Kartaro window or `kartaro work` runs."
        }
    }

    fn render_schedule(&self, s: &Schedule, runs: &[ScheduleRun], cx: &mut Context<Self>) -> AnyElement {
        let (id, tz, now) = (s.id, local_zone(), now());
        let muted = cx.theme().muted_foreground;
        let open = self.schedules.history == Some(id);
        let action = match &s.draft.action {
            ScheduleAction::Card(card) => match self.schedule_member(id) {
                Some(m) => format!("Card: {} · {} · {}", card.title, m.name, m.cli),
                None => format!("Card: {}", card.title),
            },
            ScheduleAction::Agent { choice, .. } if choice.member.is_some() => {
                format!("Agent: {}", self.agent_name(&choice.agent, choice.member))
            }
            ScheduleAction::Agent { choice, .. } if choice.agent.is_empty() => "Agent: the default agent".into(),
            ScheduleAction::Agent { choice, .. } => {
                format!("Agent: {}", choice.text().replacen(&choice.agent, &self.agent_label(&choice.agent), 1))
            }
        };
        let next = match s.next_at {
            Some(at) if !matches!(s.draft.timing, Timing::Once(_)) => format!(" · next {}", local_text(at, &tz)),
            _ => String::new(),
        };
        let last = runs.first().map(|run| {
            h_flex()
                .gap_1p5()
                .child(state_icon(run.state, cx))
                .child(div().min_w_0().truncate().child(run_text(run)))
                .child(div().flex_none().child(format!("{} ago", age(run.created_at, now))))
        });
        let history = open.then(|| {
            let rows: Vec<AnyElement> = runs
                .iter()
                .take(HISTORY)
                .enumerate()
                .map(|(i, run)| {
                    let reference = run.reference.clone();
                    let card = reference.map(|r| {
                        Button::new(("schedule-card", run.id as u64))
                            .label("Open")
                            .ghost()
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let _ = this.open_reference(&r, window, cx);
                            }))
                            .into_any_element()
                    });
                    h_flex()
                        .gap_2()
                        .min_h(px(24.))
                        .child(state_icon(run.state, cx))
                        .child(div().flex_none().text_color(muted).child(local_text(run.created_at, &tz)))
                        .child(div().flex_1().min_w_0().truncate().child(run_text(run)))
                        .children(card)
                        .children(self.schedule_run_buttons(run, i == 0, cx))
                        .into_any_element()
                })
                .collect();
            v_flex().pt_2().border_t_1().border_color(cx.theme().border).text_xs().children(rows)
        });
        let theme = cx.theme();
        v_flex()
            .id(("schedule", id as u64))
            .w_full()
            .flex_none()
            .gap_2()
            .px_4()
            .py_3()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow(theme::card_shadow(cx))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .when(!s.enabled, |d| d.opacity(0.6))
                            .child(
                                div().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(s.draft.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(format!("{}{next} · {action}", s.draft.timing.text(&tz))),
                            ),
                    )
                    .child(Button::new(("schedule-run", id as u64)).label("Run now").ghost().small().on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.write(cx, |svc| svc.run_schedule_now(&Actor::Human, id));
                        }),
                    ))
                    .child(Button::new(("schedule-edit", id as u64)).label("Edit").outline().small().on_click(
                        cx.listener(move |this, _, window, cx| this.open_schedule(Some(id), None, window, cx)),
                    ))
                    .child(Switch::new(("schedule-on", id as u64)).checked(s.enabled).on_click(cx.listener(
                        move |this, on: &bool, _, cx| {
                            let on = *on;
                            this.write(cx, |svc| svc.set_schedule_enabled(&Actor::Human, id, on, &local_zone()));
                        },
                    ))),
            )
            .children(last.map(|last| {
                h_flex().gap_2().text_xs().text_color(muted).child(div().flex_1().min_w_0().child(last)).child(
                    Button::new(("schedule-history", id as u64))
                        .label(if open { "Hide history" } else { "History" })
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.schedules.history = (!open).then_some(id);
                            cx.notify();
                        })),
                )
            }))
            .children(history)
            .into_any_element()
    }
}
