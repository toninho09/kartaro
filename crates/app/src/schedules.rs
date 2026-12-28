//! The schedules of a project: their texts, the calendar by month and by week, and a new schedule (P-47, G-118, G-119).

use kartaro_core::config::RunMode;
use kartaro_core::schedule::{
    Date, TimeZone, add_days, add_months, civil, hour_start, local_date, local_hour, local_text, local_zone,
    month_days, week_days,
};
use kartaro_core::{CardTemplate, Schedule, ScheduleAction, ScheduleDraft, ScheduleRun, ScheduleState, Timing};

use crate::marks::Names;

/// The runs that the history of a schedule shows.
pub const HISTORY: usize = 10;
/// The hour of a new schedule from a day of the month.
const NEW_HOUR: i8 = 9;

/// The title and the text of a page with no schedule.
pub const NOTHING: (&str, &str) = ("No schedules yet", "A schedule creates a card or runs an agent at set times.");
pub const DELETE_NOTE: &str = "Its history goes away. Its cards stay. You cannot undo this.";
pub const AGENT_NOTE: &str = "The agent works in the folder of the project, and it has no card. It uses a slot of the \
                              workflow. {project_instructions} in the prompt adds the instructions of the project.";
pub const CATCH_UP: &str = "Start late, one time, when Kartaro was closed at the set time";
pub const OVERLAP: &str = "Start also when the last card or agent is not finished";

/// The days of a week. Monday is the first day, and 0 = Sunday.
pub const DAYS: [(u8, &str); 7] = [(1, "Mon"), (2, "Tue"), (3, "Wed"), (4, "Thu"), (5, "Fri"), (6, "Sat"), (0, "Sun")];

/// How the agent of a schedule works. A schedule opens no terminal.
pub const MODES: [(&str, Option<RunMode>); 3] =
    [("Default", None), ("Conversation", Some(RunMode::Acp)), ("Headless", Some(RunMode::Headless))];

/// When the schedules start.
pub fn note(paused: bool) -> &'static str {
    if paused {
        "The project is paused: the schedules create cards, but start no agents."
    } else {
        "The schedules start while the Kartaro window, `kartaro work` or `kartaro serve` runs."
    }
}

/// The result of a run.
pub fn run_text(run: &ScheduleRun) -> String {
    let text = match &run.reference {
        Some(reference) => format!("created {reference}"),
        None => run.state.as_str().to_string(),
    };
    if run.reason.is_empty() { text } else { format!("{text}: {}", run.reason) }
}

/// The time, the next start and the action of a schedule.
pub fn summary(s: &Schedule, names: &Names, tz: &TimeZone) -> String {
    let action = match &s.draft.action {
        ScheduleAction::Card(card) => match names.member_and_cli(&card.choice.agent, card.choice.member) {
            Some((name, cli)) => format!("Card: {} · {name} · {cli}", card.title),
            None => format!("Card: {}", card.title),
        },
        ScheduleAction::Agent { choice, .. } if choice.member.is_some() => {
            format!("Agent: {}", names.agent(&choice.agent, choice.member))
        }
        ScheduleAction::Agent { choice, .. } if choice.agent.is_empty() => "Agent: the default agent".into(),
        ScheduleAction::Agent { choice, .. } => format!("Agent: {}", choice.text()),
    };
    let next = match s.next_at {
        Some(at) if !matches!(s.draft.timing, Timing::Once(_)) => format!(" · next {}", local_text(at, tz)),
        _ => String::new(),
    };
    format!("{}{next} · {action}", s.draft.timing.text(tz))
}

/// The next 3 starts. `None`: the values are not correct, or no start comes.
pub fn next_starts(timing: &Timing, now: i64, tz: &TimeZone) -> Option<String> {
    timing.check().ok()?;
    let starts = std::iter::successors(timing.next(now, tz), |at| timing.next(*at, tz));
    let starts: Vec<String> = starts.take(3).map(|at| civil(at, tz).strftime("%a, %b %-d %H:%M").to_string()).collect();
    (!starts.is_empty()).then(|| format!("Next: {}", starts.join(" · ")))
}

/// The values of a new schedule. `at`: it starts one time, at this time.
pub fn new_draft(at: Option<i64>) -> ScheduleDraft {
    ScheduleDraft {
        name: String::new(),
        action: ScheduleAction::Card(CardTemplate::default()),
        timing: at.map_or(Timing::Weekly { days: vec![1, 2, 3, 4, 5], hour: 9, minute: 0 }, Timing::Once),
        catch_up: true,
        overlap: false,
    }
}

/// The next full hour of the local time. Some zones are not at a full hour from UTC.
pub fn next_hour(now: i64, tz: &TimeZone) -> i64 {
    hour_start(local_date(now, tz), local_hour(now, tz), tz) + 3600
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum View {
    #[default]
    List,
    Month,
    Week,
}

impl View {
    pub const ALL: [(Self, &str); 3] = [(Self::List, "List"), (Self::Month, "Month"), (Self::Week, "Week")];

    /// The day that the calendar shows after a move by months or weeks.
    pub fn moved(self, day: Date, by: i64) -> Date {
        if self == Self::Week { add_days(day, 7 * by) } else { add_months(day, by) }
    }
}

/// The starts of one schedule in one day or one hour.
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub schedule: i64,
    pub name: String,
    /// The first start.
    pub at: i64,
    pub count: usize,
    /// The worst result of the starts that occurred. `None`: they did not occur yet.
    pub state: Option<ScheduleState>,
    /// The CLI and the member. For past starts, those of the run that gives the state.
    pub agent: String,
    pub member: Option<i64>,
}

impl Entry {
    /// The result, or `next`.
    pub fn result(&self) -> &'static str {
        self.state.map_or("next", ScheduleState::as_str)
    }

    /// The text of the entry and its tooltip.
    pub fn texts(&self, names: &Names) -> (String, String) {
        let mut text = entry_text(self);
        let mut tip = if self.count == 1 {
            format!("{} at {} · {}", self.name, clock(self.at), self.result())
        } else {
            format!("{}: {} starts, the first at {} · {}", self.name, self.count, clock(self.at), self.result())
        };
        if let Some((name, cli)) = names.member_and_cli(&self.agent, self.member) {
            text += &format!(" · {name}");
            tip += &format!(" · {name} · {cli}");
        }
        (text, tip)
    }
}

/// A month or a week with the starts of the schedules.
#[derive(Default)]
pub struct Calendar {
    pub days: Vec<Date>,
    /// The entries of each day (month) or of each hour of each day (week).
    pub slots: Vec<Vec<Entry>>,
}

impl Calendar {
    /// The month or the week of `anchor`. A list has no days.
    pub fn new(list: &[(Schedule, Vec<ScheduleRun>)], view: View, anchor: Date) -> Self {
        let tz = local_zone();
        let days = match view {
            View::List => return Self::default(),
            View::Month => month_days(anchor),
            View::Week => week_days(anchor),
        };
        let week = view == View::Week;
        let range = (hour_start(days[0], 0, &tz), hour_start(add_days(days[days.len() - 1], 1), 0, &tz));
        let count = if week { days.len() * 24 } else { days.len() };
        let slots = group(list, range, count, |at| {
            let day = days.binary_search(&local_date(at, &tz)).ok()?;
            if week { Some(day * 24 + usize::try_from(local_hour(at, &tz)).ok()?) } else { Some(day) }
        });
        Self { days, slots }
    }

    /// The name of the month or of the week.
    pub fn title(&self, view: View) -> String {
        match (view, self.days.first(), self.days.last()) {
            // The last day of the first week is always in the month.
            (View::Month, Some(first), _) => add_days(*first, 6).strftime("%B %Y").to_string(),
            (View::Week, Some(first), Some(last)) => {
                format!("{} – {}", first.strftime("%b %-d"), last.strftime("%b %-d, %Y"))
            }
            _ => String::new(),
        }
    }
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
pub fn day_entries(list: &[(Schedule, Vec<ScheduleRun>)], day: Date) -> Vec<Entry> {
    let tz = local_zone();
    let range = (hour_start(day, 0, &tz), hour_start(add_days(day, 1), 0, &tz));
    group(list, range, 24, |at| usize::try_from(local_hour(at, &tz)).ok()).into_iter().flatten().collect()
}

/// The time of a new schedule from a click on `day`. `None`: the day is in the past.
pub fn new_time(day: Date, now: i64) -> Option<i64> {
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

/// The local time `09:00`.
pub fn clock(at: i64) -> String {
    local_text(at, &local_zone()).split_off(11)
}

fn entry_text(e: &Entry) -> String {
    if e.count == 1 { format!("{} {}", clock(e.at), e.name) } else { format!("{}× {}", e.count, e.name) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::{AgentChoice, now};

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
    fn the_calendar_has_the_days_of_its_view() {
        let day = |y, m, d| Date::constant(y, m, d);
        let list =
            [(schedule(Timing::Cron("30 9 * * 1".into()), hour_start(day(2026, 12, 1), 0, &local_zone())), vec![])];
        let month = Calendar::new(&list, View::Month, day(2026, 12, 24));
        assert_eq!((month.days.len(), month.title(View::Month)), (35, "December 2026".into()));
        assert_eq!(month.slots[7].len(), 1);
        let week = Calendar::new(&list, View::Week, day(2026, 12, 24));
        assert_eq!((week.slots.len(), week.title(View::Week)), (7 * 24, "Dec 21 – Dec 27, 2026".into()));
        assert_eq!(week.slots[9].len(), 1);
        assert!(Calendar::new(&list, View::List, day(2026, 12, 24)).title(View::List).is_empty());
        assert_eq!(View::Week.moved(day(2026, 12, 24), 1), day(2026, 12, 31));
        assert_eq!(View::Month.moved(day(2026, 12, 24), -1), day(2026, 11, 1));
    }

    #[test]
    fn the_texts_tell_the_time_the_action_and_the_result() {
        let (config, tz) = (kartaro_core::config::Config::default(), local_zone());
        let names = Names { config: &config, members: &[] };
        let next = hour_start(Date::constant(2026, 12, 28), 9, &tz);
        let mut s = schedule(Timing::Weekly { days: vec![1], hour: 9, minute: 0 }, next);
        s.draft.action = ScheduleAction::Card(CardTemplate { title: "Read the logs".into(), ..Default::default() });
        assert_eq!(summary(&s, &names, &tz), "Mon at 09:00 · next 2026-12-28 09:00 · Card: Read the logs");
        assert_eq!(
            next_starts(&s.draft.timing, next - 60, &tz).unwrap(),
            "Next: Mon, Dec 28 09:00 · Mon, Jan 4 09:00 · Mon, Jan 11 09:00"
        );
        assert_eq!(next_starts(&Timing::Cron("x".into()), next, &tz), None);
        assert_eq!(next_starts(&Timing::Once(next), next, &tz), None);
        s.draft.timing = Timing::Once(next);
        for (choice, text) in [(AgentChoice::default(), "the default agent"), (AgentChoice::of("codex"), "codex")] {
            s.draft.action = ScheduleAction::Agent { choice, mode: None, prompt: "Look".into() };
            assert!(
                summary(&s, &names, &tz).ends_with(&format!("09:00 · Agent: {text}")),
                "{}",
                summary(&s, &names, &tz)
            );
        }

        let mut r = run(ScheduleState::Failed, next);
        r.reason = "no agent".into();
        assert_eq!(run_text(&r), "failed: no agent");
        r = ScheduleRun { reference: Some("api#3".into()), reason: String::new(), ..r };
        assert_eq!(run_text(&r), "created api#3");
        let slots = group(&[(s, vec![r])], (next - 60, next + 7200), 1, |_| Some(0));
        let (text, tip) = slots[0][0].texts(&names);
        assert_eq!((text.as_str(), tip.as_str()), ("09:00 Logs", "Logs at 09:00 · failed"));
        let two = Entry { count: 2, state: None, ..slots[0][0].clone() };
        assert_eq!(two.texts(&names).1, "Logs: 2 starts, the first at 09:00 · next");
        assert!(note(true).contains("paused") && note(false).contains("kartaro serve"));
        assert_eq!(next_hour(next + 60, &tz), next + 3600);
        assert!(matches!(new_draft(Some(next)).timing, Timing::Once(at) if at == next));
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
