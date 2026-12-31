//! The calendar of the schedules of a project, by month and by week.
//! Doc: docs/gui/agents/views.md

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, ScrollHandle, SharedString, Window, div, relative};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit_assets::IconName as Lucide;
use kartaro_core::schedule::{
    Date, add_days, add_months, hour_start, local_date, local_hour, local_text, local_zone, month_days, week_days,
};
use kartaro_core::{Schedule, ScheduleRun, ScheduleState, now};

use super::state_icon;
use crate::app::KartaroApp;
use crate::app::detail::segment;
use crate::app::dialogs::DialogSpec;
use crate::app::tooltip_text;
use crate::theme;
use crate::theme::px;

const DAY_W: f32 = 440.;
const HOURS_W: f32 = 52.;
const HOUR_H: f32 = 44.;
const ENTRY_H: f32 = 20.;
const ENTRY_GAP: f32 = 2.;
/// The number of the day and the padding of a day of the month.
const DAY_HEAD: f32 = 30.;
/// The title bar, the header, the toolbar, the names of the days and the note.
const ABOVE_MONTH: f32 = 140.;
/// The week opens at this hour.
const FIRST_HOUR: usize = 8;
/// The hour of a new schedule from a day of the month.
const NEW_HOUR: i8 = 9;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(in crate::app) enum View {
    #[default]
    List,
    Month,
    Week,
}

/// The starts of one schedule in one day or one hour.
#[derive(Clone, PartialEq, Debug)]
struct Entry {
    schedule: i64,
    name: String,
    /// The first start.
    at: i64,
    count: usize,
    /// The worst result of the starts that occurred. `None`: they did not occur yet.
    state: Option<ScheduleState>,
    /// The CLI and the member. For past starts, those of the run that gives the state.
    agent: String,
    member: Option<i64>,
}

#[derive(Default)]
pub(super) struct Calendar {
    view: View,
    /// A day of the month or of the week. `None` = today.
    anchor: Option<Date>,
    days: Vec<Date>,
    /// The entries of each day (month) or of each hour of each day (week).
    slots: Vec<Vec<Entry>>,
    scroll: ScrollHandle,
    /// The day of the dialog.
    dialog_day: Option<Date>,
}

/// A larger number is a worse result.
fn rank(state: ScheduleState) -> u8 {
    match state {
        ScheduleState::Failed => 4,
        ScheduleState::Skipped => 3,
        ScheduleState::Cancelled => 2,
        ScheduleState::Queued | ScheduleState::Starting | ScheduleState::Running => 1,
        ScheduleState::Done => 0,
    }
}

/// Groups the starts from `from` to `to` by schedule and slot. `slot` gives the slot of a time.
fn group(
    list: &[(Schedule, Vec<ScheduleRun>)],
    (from, to): (i64, i64),
    count: usize,
    slot: impl Fn(i64) -> Option<usize>,
) -> Vec<Vec<Entry>> {
    let mut slots: Vec<Vec<Entry>> = vec![Vec::new(); count];
    let tz = local_zone();
    for (s, runs) in list {
        let past = runs.iter().rev().filter(|r| (from..to).contains(&r.created_at));
        let past = past.map(|r| (r.created_at, Some(r.state), &r.choice));
        let next = s.starts(from, to, &tz).into_iter().map(|at| (at, None, s.draft.action.choice()));
        for (at, state, choice) in past.chain(next) {
            let Some(entries) = slot(at).and_then(|i| slots.get_mut(i)) else { continue };
            // The entries of this schedule are the last ones of the slot.
            match entries.iter_mut().rev().find(|e| e.schedule == s.id && e.state.is_some() == state.is_some()) {
                Some(e) => {
                    e.count += 1;
                    e.at = e.at.min(at);
                    if state.is_some_and(|new| e.state.is_none_or(|old| rank(new) >= rank(old))) {
                        (e.state, e.agent, e.member) = (state, choice.agent.clone(), choice.member);
                    }
                }
                None => entries.push(Entry {
                    schedule: s.id,
                    name: s.draft.name.clone(),
                    at,
                    count: 1,
                    state,
                    agent: choice.agent.clone(),
                    member: choice.member,
                }),
            }
        }
    }
    for entries in &mut slots {
        entries.sort_by_key(|e| e.at);
    }
    slots
}

/// The entries of one day, by hour.
fn day_entries(list: &[(Schedule, Vec<ScheduleRun>)], day: Date) -> Vec<Entry> {
    let tz = local_zone();
    let range = (hour_start(day, 0, &tz), hour_start(add_days(day, 1), 0, &tz));
    group(list, range, 24, |at| usize::try_from(local_hour(at, &tz)).ok()).into_iter().flatten().collect()
}

/// The time of a new schedule from a click on `day`. `None`: the day is in the past.
fn new_time(day: Date, now: i64) -> Option<i64> {
    let tz = local_zone();
    let today = local_date(now, &tz);
    let at = hour_start(day, NEW_HOUR, &tz);
    if day < today {
        None
    } else if at > now {
        Some(at)
    } else {
        let hour = local_hour(now, &tz);
        Some(if hour == 23 { hour_start(add_days(day, 1), 0, &tz) } else { hour_start(day, hour + 1, &tz) })
    }
}

pub(in crate::app) fn clock(at: i64) -> String {
    local_text(at, &local_zone()).split_off(11)
}

fn entry_text(e: &Entry) -> String {
    if e.count == 1 { format!("{} {}", clock(e.at), e.name) } else { format!("{}× {}", e.count, e.name) }
}

impl KartaroApp {
    pub(in crate::app) fn set_schedule_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.schedules.calendar.view = view;
        if view == View::Week {
            self.schedules.calendar.scroll.scroll_to_top_of_item(FIRST_HOUR);
        }
        self.fill_calendar();
        cx.notify();
    }

    /// Moves the calendar by months or weeks. 0 = today.
    fn move_calendar(&mut self, by: i64, cx: &mut Context<Self>) {
        let calendar = &mut self.schedules.calendar;
        let day = calendar.anchor.unwrap_or_else(|| local_date(now(), &local_zone()));
        calendar.anchor = match calendar.view {
            _ if by == 0 => None,
            View::Week => Some(add_days(day, 7 * by)),
            _ => Some(add_months(day, by)),
        };
        self.fill_calendar();
        cx.notify();
    }

    /// Calculates the entries. The render only reads them.
    pub(super) fn fill_calendar(&mut self) {
        let tz = local_zone();
        let calendar = &mut self.schedules.calendar;
        let anchor = calendar.anchor.unwrap_or_else(|| local_date(now(), &tz));
        let week = calendar.view == View::Week;
        let days = match calendar.view {
            View::List => return,
            View::Month => month_days(anchor),
            View::Week => week_days(anchor),
        };
        let range = (hour_start(days[0], 0, &tz), hour_start(add_days(days[days.len() - 1], 1), 0, &tz));
        let count = if week { days.len() * 24 } else { days.len() };
        calendar.slots = group(&self.schedules.list, range, count, |at| {
            let day = days.binary_search(&local_date(at, &tz)).ok()?;
            if week { Some(day * 24 + usize::try_from(local_hour(at, &tz)).ok()?) } else { Some(day) }
        });
        calendar.days = days;
    }

    /// The current time and the current day move while the calendar shows. `true`: it shows.
    pub(in crate::app) fn tick_calendar(&mut self) -> bool {
        let shows = self.schedules_open() && self.schedules.calendar.view != View::List;
        if shows {
            self.fill_calendar();
        }
        shows
    }

    /// The choice of the view, and the period of the calendar.
    pub(super) fn render_schedule_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let calendar = &self.schedules.calendar;
        let views = [
            ("schedules-list", "List", View::List),
            ("schedules-month", "Month", View::Month),
            ("schedules-week", "Week", View::Week),
        ]
        .map(|(id, label, view)| {
            segment(id, label, calendar.view == view, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.set_schedule_view(view, cx)))
        });
        let title = match (calendar.view, calendar.days.first(), calendar.days.last()) {
            (View::Month, Some(first), _) => {
                // The last day of the first week is always in the month.
                add_days(*first, 6).strftime("%B %Y").to_string()
            }
            (View::Week, Some(first), Some(last)) => {
                format!("{} – {}", first.strftime("%b %-d"), last.strftime("%b %-d, %Y"))
            }
            _ => String::new(),
        };
        let theme = cx.theme();
        let (track, radius, border) = (theme.muted, theme.radius, theme.border);
        let arrow = |id: &'static str, icon, tooltip: &'static str, by: i64| {
            Button::new(id)
                .icon(Icon::new(icon))
                .ghost()
                .small()
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, _, cx| this.move_calendar(by, cx)))
        };
        h_flex()
            .flex_none()
            .w_full()
            .px_4()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(border)
            .child(h_flex().flex_none().p(px(2.)).rounded(radius).bg(track).children(views))
            .when(calendar.view != View::List, |d| {
                d.child(arrow("calendar-back", Lucide::ChevronLeft, "Earlier", -1))
                    .child(
                        Button::new("calendar-today")
                            .label("Today")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.move_calendar(0, cx))),
                    )
                    .child(arrow("calendar-next", Lucide::ChevronRight, "Later", 1))
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
            })
            .into_any_element()
    }

    /// The calendar. `None`: the list shows.
    pub(super) fn render_calendar(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let grid = match self.schedules.calendar.view {
            View::List => return None,
            View::Month => self.render_month(window, cx),
            View::Week => self.render_week(cx),
        };
        let muted = cx.theme().muted_foreground;
        let note = div().flex_none().px_4().py_1p5().text_xs().text_color(muted).child(self.schedule_note());
        Some(v_flex().size_full().child(grid).child(note).into_any_element())
    }

    /// One entry. A click opens its schedule. `ix` makes the ID unique.
    fn render_entry(&self, e: &Entry, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let (id, color, base) = (e.schedule, theme::tag_color(&e.name), cx.theme().background);
        let result = e.state.map_or("next", ScheduleState::as_str);
        let mut tip = if e.count == 1 {
            format!("{} at {} · {result}", e.name, clock(e.at))
        } else {
            format!("{}: {} starts, the first at {} · {result}", e.name, e.count, clock(e.at))
        };
        let mut text = entry_text(e);
        if let Some(crate::app::members::MemberLabel { name, cli, .. }) = self.member_label(&e.agent, e.member) {
            text += &format!(" · {name}");
            tip += &format!(" · {name} · {cli}");
        }
        h_flex()
            .id(SharedString::from(format!("entry-{ix}-{id}-{}", e.state.is_some())))
            .flex_none()
            .w_full()
            .h(px(ENTRY_H))
            .px_1p5()
            .gap_1()
            .rounded(px(4.))
            .border_1()
            .border_color(color.opacity(if e.state.is_some() { 0. } else { 0.6 }))
            // The fill is opaque: the line of the current time goes behind the text.
            .bg(if e.state.is_some() { base.blend(color.opacity(0.18)) } else { base })
            .hover(move |d| d.bg(base.blend(color.opacity(0.3))))
            .cursor_pointer()
            .text_xs()
            .children(e.state.map(|state| state_icon(state, cx)))
            .child(div().min_w_0().truncate().child(text))
            .tooltip(tooltip_text(tip))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The day below the entry makes a new schedule.
                cx.stop_propagation();
                this.open_schedule(Some(id), None, window, cx);
            }))
            .into_any_element()
    }

    fn render_month(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let calendar = &self.schedules.calendar;
        let (now, tz) = (now(), local_zone());
        let today = local_date(now, &tz);
        let Some(month) = calendar.days.get(6).map(|d| d.month()) else { return div().into_any_element() };
        let weeks = calendar.days.len() / 7;
        let height = f32::from(window.viewport_size().height) / theme::zoom() - ABOVE_MONTH;
        let fit = ((height / weeks as f32 - DAY_HEAD) / (ENTRY_H + ENTRY_GAP)).max(1.) as usize;
        let border = cx.theme().border;
        let mut rows = Vec::new();
        for week in 0..weeks {
            let mut cells = Vec::new();
            for ix in week * 7..week * 7 + 7 {
                let (day, entries) = (calendar.days[ix], &calendar.slots[ix]);
                let shown = if entries.len() > fit { fit - 1 } else { entries.len() };
                let items: Vec<AnyElement> = entries[..shown].iter().map(|e| self.render_entry(e, ix, cx)).collect();
                let more = entries.len() - shown;
                let muted = cx.theme().muted_foreground;
                let hover = cx.theme().muted.opacity(0.5);
                let more = (more > 0).then(|| {
                    div()
                        .id(("calendar-more", ix))
                        .flex_none()
                        .h(px(ENTRY_H))
                        .px_1p5()
                        .rounded(px(4.))
                        .text_xs()
                        .text_color(muted)
                        .cursor_pointer()
                        .hover(move |d| d.bg(border))
                        .child(format!("+{more}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_calendar_day(day, window, cx);
                        }))
                });
                let new = new_time(day, now);
                cells.push(
                    v_flex()
                        .id(("calendar-day", ix))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .p_1()
                        .gap(px(ENTRY_GAP))
                        .border_b_1()
                        .border_color(border)
                        .when(ix % 7 > 0, |d| d.border_l_1())
                        .child(day_number(day, day == today, cx))
                        .when(day.month() != month, |d| d.opacity(0.45))
                        .children(items)
                        .children(more)
                        .when_some(new, |d, at| {
                            d.hover(move |d| d.bg(hover)).on_click(
                                cx.listener(move |this, _, window, cx| this.open_schedule(None, Some(at), window, cx)),
                            )
                        }),
                );
            }
            rows.push(div().flex().flex_1().min_h_0().w_full().children(cells));
        }
        let muted = cx.theme().muted_foreground;
        let names = calendar.days[..7].iter().map(|d| {
            div().flex_1().min_w_0().px_2().py_1().text_xs().text_color(muted).child(d.strftime("%a").to_string())
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(h_flex().flex_none().w_full().border_b_1().border_color(border).children(names))
            .children(rows)
            .into_any_element()
    }

    fn render_week(&self, cx: &mut Context<Self>) -> AnyElement {
        let calendar = &self.schedules.calendar;
        let (now, tz) = (now(), local_zone());
        let (today, this_hour) = (local_date(now, &tz), local_hour(now, &tz));
        let (border, muted, line) = (cx.theme().border, cx.theme().muted_foreground, cx.theme().danger);
        let hover = cx.theme().muted.opacity(0.5);
        let mut rows = Vec::new();
        for hour in 0..24_i8 {
            let mut cells = Vec::new();
            for (d, day) in calendar.days.iter().enumerate() {
                let ix = d * 24 + hour as usize;
                let items: Vec<AnyElement> = calendar.slots[ix].iter().map(|e| self.render_entry(e, ix, cx)).collect();
                let start = hour_start(*day, hour, &tz);
                let current = *day == today && hour == this_hour;
                cells.push(
                    v_flex()
                        .id(("calendar-hour", ix))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .p(px(2.))
                        .gap(px(ENTRY_GAP))
                        .border_l_1()
                        .border_color(border)
                        .when(current, |d| {
                            let part = (now - start) as f32 / 3600.;
                            d.child(div().absolute().left_0().right_0().top(relative(part)).h(px(2.)).bg(line))
                        })
                        .children(items)
                        .when(start > now, |d| {
                            d.hover(move |d| d.bg(hover)).on_click(cx.listener(move |this, _, window, cx| {
                                this.open_schedule(None, Some(start), window, cx);
                            }))
                        }),
                );
            }
            rows.push(
                div()
                    .flex()
                    .flex_none()
                    .w_full()
                    .min_h(px(HOUR_H))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex_none()
                            .w(px(HOURS_W))
                            .px_2()
                            .py_1()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{hour:02}:00")),
                    )
                    .children(cells),
            );
        }
        let names = calendar.days.iter().map(|d| {
            h_flex()
                .flex_1()
                .min_w_0()
                .px_2()
                .py_1()
                .gap_1()
                .text_xs()
                .text_color(muted)
                .child(d.strftime("%a").to_string())
                .child(day_number(*d, *d == today, cx))
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .border_b_1()
                    .border_color(border)
                    .child(div().flex_none().w(px(HOURS_W)))
                    .children(names),
            )
            .child(
                v_flex()
                    .id("calendar-hours")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&calendar.scroll)
                    .children(rows),
            )
            .into_any_element()
    }

    /// Opens the dialog with all the starts of a day.
    fn open_calendar_day(&mut self, day: Date, window: &mut Window, cx: &mut Context<Self>) {
        let spec = DialogSpec {
            width: DAY_W,
            title: |app, _, _| {
                let day = app.schedules.calendar.dialog_day;
                div().child(day.map(|d| d.strftime("%A, %B %-d").to_string()).unwrap_or_default()).into_any_element()
            },
            body: |app, _, cx| app.render_calendar_day(cx),
            footer: None,
        };
        self.open_dialog(spec, window, cx);
        self.schedules.calendar.dialog_day = Some(day);
        cx.notify();
    }

    fn render_calendar_day(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(day) = self.schedules.calendar.dialog_day else { return div().into_any_element() };
        let muted = cx.theme().muted_foreground;
        let rows: Vec<AnyElement> = day_entries(&self.schedules.list, day)
            .iter()
            .enumerate()
            .map(|(ix, e)| {
                let result = e.state.map_or("next", ScheduleState::as_str);
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(div().flex_none().w(px(40.)).text_xs().text_color(muted).child(clock(e.at)))
                    .child(div().flex_1().min_w_0().child(self.render_entry(e, ix, cx)))
                    .child(div().flex_none().w(px(60.)).text_xs().text_color(muted).child(result))
                    .into_any_element()
            })
            .collect();
        v_flex().w_full().gap_1().children(rows).into_any_element()
    }
}

/// The number of a day. Today has a filled circle.
fn day_number(day: Date, today: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.))
        .rounded_full()
        .text_xs()
        .when(today, |d| d.bg(theme.primary).text_color(theme.primary_foreground).font_weight(FontWeight::SEMIBOLD))
        .child(day.day().to_string())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::{AgentChoice, CardTemplate, ScheduleAction, ScheduleDraft, Timing};

    const DAY: i64 = 86_400;

    fn schedule(timing: Timing, next_at: i64) -> Schedule {
        let action = ScheduleAction::Card(CardTemplate::default());
        let draft = ScheduleDraft { name: "Logs".into(), action, timing, catch_up: false, overlap: false };
        Schedule { id: 1, project: "api".into(), enabled: true, next_at: Some(next_at), draft }
    }

    fn run(state: ScheduleState, created_at: i64) -> ScheduleRun {
        ScheduleRun {
            id: created_at,
            schedule_id: 1,
            name: "Logs".into(),
            project: "api".into(),
            state,
            reason: String::new(),
            reference: None,
            choice: AgentChoice::default(),
            mode: None,
            prompt: String::new(),
            folder: None,
            created_at,
            started_at: None,
            ended_at: None,
        }
    }

    #[test]
    fn the_starts_of_a_slot_are_one_entry() {
        // The runs are newest first.
        let runs = vec![
            run(ScheduleState::Done, 5000),
            run(ScheduleState::Skipped, 4000),
            run(ScheduleState::Failed, 3000),
            run(ScheduleState::Done, 100),
        ];
        let list = [(schedule(Timing::Every { hours: 1, start: 0 }, 6000), runs)];
        let slot = |at: i64| usize::try_from(at / 7200).ok();
        let slots = group(&list, (1000, 4 * 7200), 4, slot);
        let short = |i: usize| slots[i].iter().map(|e| (e.at, e.count, e.state)).collect::<Vec<_>>();
        assert_eq!(short(0), [(3000, 3, Some(ScheduleState::Failed)), (6000, 1, None)]);
        assert_eq!(short(1), [(9600, 2, None)]);
        assert_eq!(entry_text(&slots[1][0]), "2× Logs");
        assert_eq!(entry_text(&slots[0][1]), format!("{} Logs", clock(6000)));
    }

    #[test]
    fn a_past_entry_has_the_member_of_the_run_that_gives_its_state() {
        let of = |state, at, member| {
            let choice = AgentChoice { member: Some(member), ..Default::default() };
            ScheduleRun { choice, ..run(state, at) }
        };
        // The runs are newest first. The schedule has no member now.
        let runs = vec![of(ScheduleState::Done, 5000, 1), of(ScheduleState::Failed, 3000, 2)];
        let list = [(schedule(Timing::Every { hours: 1, start: 0 }, 6000), runs)];
        let slots = group(&list, (1000, 7200), 1, |_| Some(0));
        assert_eq!(slots[0].iter().map(|e| e.member).collect::<Vec<_>>(), [Some(2), None]);
    }

    #[test]
    fn a_day_has_an_entry_for_each_hour() {
        let tz = local_zone();
        let day = local_date(1_800_000_000, &tz);
        let list = [(schedule(Timing::Cron("*/5 8-9 * * *".into()), 1_700_000_000), vec![])];
        let entries = day_entries(&list, day);
        assert_eq!(entries.iter().map(|e| e.count).collect::<Vec<_>>(), [12, 12]);
    }

    #[test]
    fn a_click_on_a_day_gives_a_time_in_the_future() {
        let tz = local_zone();
        let day = local_date(1_800_000_000, &tz);
        let at = |hour| hour_start(day, hour, &tz);
        assert_eq!(new_time(day, at(7)), Some(at(9)));
        assert_eq!(new_time(day, at(14) + 60), Some(at(15)));
        assert_eq!(new_time(day, at(23) + 60), Some(hour_start(add_days(day, 1), 0, &tz)));
        assert_eq!(new_time(day, at(9) + 2 * DAY), None);
    }

    #[test]
    #[ignore = "a measure, not a check"]
    fn the_time_of_a_full_month() {
        let tz = local_zone();
        let days = month_days(local_date(now(), &tz));
        let range = (hour_start(days[0], 0, &tz), hour_start(add_days(days[days.len() - 1], 1), 0, &tz));
        let mut list = vec![(schedule(Timing::Cron("* * * * *".into()), range.0), vec![])];
        list.extend((0..19).map(|_| (schedule(Timing::Cron("0 9 * * *".into()), range.0), vec![])));
        let start = std::time::Instant::now();
        let slots = group(&list, range, days.len(), |at| days.binary_search(&local_date(at, &tz)).ok());
        println!("{} days in {:?}", slots.len(), start.elapsed());
    }
}
