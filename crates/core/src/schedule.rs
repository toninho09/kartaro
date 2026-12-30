//! The schedules of a project (P-47): the types, and the times when a schedule starts.
//! `service_schedule.rs` has the rules.
//! Doc: docs/business-rules/projects/general.md

pub use jiff::civil::{Date, DateTime, Time, Weekday};
pub use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::config::RunMode;
use crate::workflow::AgentChoice;

/// A cron expression with no time in this number of days is an error.
const SEARCH_DAYS: usize = 5 * 366;
/// The values of `Timing::Every`, in hours.
const HOURS_RANGE: std::ops::RangeInclusive<i64> = 1..=8760;
const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// When a schedule starts. The times are in the time zone of the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Timing {
    /// One time, in unix seconds.
    Once(i64),
    /// On these days of the week. 0 = Sunday.
    Weekly { days: Vec<u8>, hour: u8, minute: u8 },
    /// At `start`, in unix seconds, and then each number of hours.
    Every { hours: i64, start: i64 },
    /// Five fields: minute, hour, day of the month, month, day of the week.
    Cron(String),
}

impl Timing {
    pub fn check(&self) -> Result<(), Error> {
        let invalid = |text: &str| Err(Error::Invalid(text.into()));
        match self {
            Timing::Once(_) => Ok(()),
            Timing::Weekly { days, .. } if days.is_empty() => invalid("select a day of the week"),
            Timing::Weekly { days, hour, minute } => {
                if *hour > 23 || *minute > 59 || days.iter().any(|d| *d > 6) {
                    return invalid("the time must be 00:00 to 23:59");
                }
                Ok(())
            }
            Timing::Every { hours, .. } if !HOURS_RANGE.contains(hours) => {
                invalid("the interval must be 1 to 8760 hours")
            }
            Timing::Every { .. } => Ok(()),
            Timing::Cron(text) => Cron::parse(text).map(|_| ()),
        }
    }

    /// The first start after `after`. `None`: there is no start.
    pub fn next(&self, after: i64, tz: &TimeZone) -> Option<i64> {
        match self {
            Timing::Once(at) => Some(*at).filter(|at| *at > after),
            Timing::Every { start, .. } if *start > after => Some(*start),
            Timing::Every { hours, start } => {
                let step = hours * 3600;
                Some(start + ((after - start) / step + 1) * step)
            }
            Timing::Weekly { .. } | Timing::Cron(_) => self.cron()?.next(after, tz),
        }
    }

    /// The days of the week and the cron expression as one type.
    fn cron(&self) -> Option<Cron> {
        match self {
            Timing::Weekly { days, hour, minute } => Some(Cron {
                minutes: 1 << minute,
                hours: 1 << hour,
                days: u64::MAX,
                months: u64::MAX,
                weekdays: days.iter().fold(0, |set, d| set | 1 << d),
                any_day: true,
                any_weekday: false,
            }),
            Timing::Cron(text) => Cron::parse(text).ok(),
            Timing::Once(_) | Timing::Every { .. } => None,
        }
    }

    /// For example `Mon, Fri at 09:00`.
    pub fn text(&self, tz: &TimeZone) -> String {
        match self {
            Timing::Once(at) => format!("Once at {}", local_text(*at, tz)),
            Timing::Every { hours, start } => {
                let every = if *hours == 1 { "Every hour".into() } else { format!("Every {hours} hours") };
                format!("{every} from {}", local_text(*start, tz))
            }
            Timing::Weekly { days, hour, minute } => {
                let all = (0..7).all(|d| days.contains(&d));
                // The week starts on Monday.
                let names = (1..=7).map(|d| d % 7).filter(|d| days.contains(d)).map(|d| DAY_NAMES[usize::from(d)]);
                let names = if all { "Every day".into() } else { names.collect::<Vec<_>>().join(", ") };
                format!("{names} at {hour:02}:{minute:02}")
            }
            Timing::Cron(text) => format!("Cron {text}"),
        }
    }
}

/// A cron expression. Each field is a set of bits.
struct Cron {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    /// The field starts with `*`, so it does not limit the days.
    any_day: bool,
    any_weekday: bool,
}

impl Cron {
    fn parse(text: &str) -> Result<Self, Error> {
        let fields: Vec<&str> = text.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields[..] else {
            return Err(Error::Invalid("a cron expression has 5 fields: minute hour day month weekday".into()));
        };
        let mut weekdays = field(weekday, 0, 7)?;
        // 7 is Sunday too.
        if weekdays & (1 << 7) != 0 {
            weekdays |= 1;
        }
        Ok(Self {
            minutes: field(minute, 0, 59)?,
            hours: field(hour, 0, 23)?,
            days: field(day, 1, 31)?,
            months: field(month, 1, 12)?,
            weekdays,
            any_day: day.starts_with('*'),
            any_weekday: weekday.starts_with('*'),
        })
    }

    fn matches(&self, date: Date) -> bool {
        let day = has(self.days, date.day());
        let weekday = has(self.weekdays, date.weekday().to_sunday_zero_offset());
        // With a limit in both fields, one match is sufficient. This is the rule of cron.
        let found = if self.any_day || self.any_weekday { day && weekday } else { day || weekday };
        has(self.months, date.month()) && found
    }

    /// The starts of one day, in order. A local time that does not exist moves forward. A local time
    /// that occurs two times counts one time.
    fn on(&self, date: Date, tz: &TimeZone) -> Vec<i64> {
        if !self.matches(date) {
            return Vec::new();
        }
        let hours = (0..24).filter(|h| has(self.hours, *h));
        let times = hours.flat_map(|h| (0..60).filter(|m| has(self.minutes, *m)).map(move |m| (h, m)));
        let mut starts: Vec<i64> = times
            .filter_map(|(h, m)| {
                let zoned = date.to_datetime(Time::new(h, m, 0, 0).ok()?).to_zoned_datetime(tz.clone()).ok()?;
                Some(zoned.timestamp().as_second())
            })
            .collect();
        // A time that moved forward can be equal to a later one, or after it.
        starts.sort_unstable();
        starts.dedup();
        starts
    }

    fn next(&self, after: i64, tz: &TimeZone) -> Option<i64> {
        let mut date = local_date(after, tz);
        for _ in 0..SEARCH_DAYS {
            if let Some(at) = self.on(date, tz).into_iter().find(|at| *at > after) {
                return Some(at);
            }
            date = date.checked_add(1.day()).ok()?;
        }
        None
    }
}

fn has(set: u64, value: i8) -> bool {
    set & (1 << value) != 0
}

/// One field of a cron expression: `*`, `5`, `1-5`, `*/15`, `1-30/2`, or a list of them.
fn field(text: &str, min: u32, max: u32) -> Result<u64, Error> {
    let bad = || Error::Invalid(format!("'{text}' is not a cron field from {min} to {max}"));
    let number = |s: &str| s.parse::<u32>().ok().filter(|n| (min..=max).contains(n)).ok_or_else(bad);
    let mut set = 0;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, Some(step.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(bad)?)),
            None => (part, None),
        };
        let (from, to) = match range.split_once('-') {
            _ if range == "*" => (min, max),
            Some((from, to)) => (number(from)?, number(to)?),
            // `5/10` goes to the end of the field.
            None => (number(range)?, if step.is_some() { max } else { number(range)? }),
        };
        if from > to {
            return Err(bad());
        }
        for n in (from..=to).step_by(step.unwrap_or(1)) {
            set |= 1 << n;
        }
    }
    Ok(set)
}

/// The time zone of the machine.
pub fn local_zone() -> TimeZone {
    TimeZone::system()
}

/// The day of a time.
pub fn local_date(ts: i64, tz: &TimeZone) -> Date {
    Timestamp::from_second(ts).unwrap_or_default().to_zoned_datetime(tz.clone()).date()
}

/// The hour of a time, 0 to 23.
pub fn local_hour(ts: i64, tz: &TimeZone) -> i8 {
    Timestamp::from_second(ts).unwrap_or_default().to_zoned_datetime(tz.clone()).hour()
}

/// The start of an hour of a day. An hour that does not exist moves forward.
pub fn hour_start(date: Date, hour: i8, tz: &TimeZone) -> i64 {
    let zoned = date.at(hour.clamp(0, 23), 0, 0, 0).to_zoned_datetime(tz.clone());
    zoned.map_or(0, |z| z.timestamp().as_second())
}

/// The day `days` after `date`.
pub fn add_days(date: Date, days: i64) -> Date {
    date.saturating_add(days.days())
}

/// The first day of the month `months` after the month of `date`.
pub fn add_months(date: Date, months: i64) -> Date {
    date.first_of_month().saturating_add(months.months())
}

/// The week of `date`, from Monday.
pub fn week_days(date: Date) -> Vec<Date> {
    let monday = add_days(date, -i64::from(date.weekday().to_monday_zero_offset()));
    (0..7).map(|d| add_days(monday, d)).collect()
}

/// The weeks that have a day of the month of `date`, with all their days.
pub fn month_days(date: Date) -> Vec<Date> {
    let last = date.last_of_month();
    let mut days = week_days(date.first_of_month());
    while days.last().is_some_and(|d| *d < last) {
        days.extend(week_days(add_days(days[days.len() - 1], 1)));
    }
    days
}

/// For example `2026-12-22 09:00`.
pub fn local_text(ts: i64, tz: &TimeZone) -> String {
    match Timestamp::from_second(ts) {
        Ok(at) => at.to_zoned_datetime(tz.clone()).strftime("%Y-%m-%d %H:%M").to_string(),
        Err(_) => String::new(),
    }
}

/// The date and the time of the clock.
pub fn civil(ts: i64, tz: &TimeZone) -> DateTime {
    Timestamp::from_second(ts).unwrap_or_default().to_zoned_datetime(tz.clone()).datetime()
}

/// The time of a date and a time of the clock. A time that does not exist moves forward.
pub fn from_civil(at: DateTime, tz: &TimeZone) -> Result<i64, Error> {
    let zoned = at.to_zoned_datetime(tz.clone());
    Ok(zoned.map_err(|_| Error::Invalid(format!("{at} is not a time")))?.timestamp().as_second())
}

/// The card that a schedule creates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardTemplate {
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub priority: Option<u8>,
    /// `false`: the card goes to `todo`.
    pub backlog: bool,
    /// An empty agent: the workflow selects it.
    pub choice: AgentChoice,
}

/// What a schedule does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleAction {
    Card(CardTemplate),
    /// An agent with no card and no terminal. An empty agent: the default agent.
    Agent {
        choice: AgentChoice,
        prompt: String,
        /// `None`: a conversation when it is the default of the agent, else headless (P-80).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<RunMode>,
    },
}

impl ScheduleAction {
    /// The choice of the agent: of the card or of the agent.
    pub fn choice(&self) -> &AgentChoice {
        match self {
            Self::Card(card) => &card.choice,
            Self::Agent { choice, .. } => choice,
        }
    }

    pub(crate) fn choice_mut(&mut self) -> &mut AgentChoice {
        match self {
            Self::Card(card) => &mut card.choice,
            Self::Agent { choice, .. } => choice,
        }
    }
}

/// The values of a schedule that the human writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleDraft {
    pub name: String,
    pub action: ScheduleAction,
    pub timing: Timing,
    /// A start that Kartaro missed occurs later, one time.
    pub catch_up: bool,
    /// The schedule starts also when its last card or agent is not finished.
    pub overlap: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    pub id: i64,
    pub project: String,
    pub enabled: bool,
    /// `None`: no start comes.
    pub next_at: Option<i64>,
    pub draft: ScheduleDraft,
}

impl Schedule {
    /// The starts that come from `from` to `to`, without `to`.
    pub fn starts(&self, from: i64, to: i64, tz: &TimeZone) -> Vec<i64> {
        let Some(next) = self.next_at.filter(|at| self.enabled && *at < to) else { return Vec::new() };
        let from = from.max(next);
        match &self.draft.timing {
            Timing::Once(_) => (next >= from).then_some(next).into_iter().collect(),
            Timing::Every { hours, .. } => {
                let step = hours.max(&1) * 3600;
                let first = next + (from - next + step - 1) / step * step;
                (first..to).step_by(step as usize).collect()
            }
            timing => {
                let Some(cron) = timing.cron() else { return Vec::new() };
                let mut starts = Vec::new();
                let (mut date, last) = (local_date(from, tz), local_date(to, tz));
                while date <= last {
                    starts.extend(cron.on(date, tz).into_iter().filter(|at| (from..to).contains(at)));
                    date = add_days(date, 1);
                }
                starts
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleState {
    /// The agent waits for a slot.
    Queued,
    Starting,
    Running,
    /// The card exists, or the agent ended with no error.
    Done,
    Failed,
    Cancelled,
    Skipped,
}

impl ScheduleState {
    const ALL: [Self; 7] =
        [Self::Queued, Self::Starting, Self::Running, Self::Done, Self::Failed, Self::Cancelled, Self::Skipped];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Skipped => "skipped",
        }
    }

    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        let found = Self::ALL.into_iter().find(|s| s.as_str() == text);
        found.ok_or_else(|| Error::Invalid(format!("unknown state '{text}' of a schedule")))
    }

    pub fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Starting | Self::Running)
    }
}

/// One start of a schedule, also a skipped one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleRun {
    pub id: i64,
    pub schedule_id: i64,
    /// The name of the schedule.
    pub name: String,
    pub project: String,
    pub state: ScheduleState,
    pub reason: String,
    /// The card that the schedule created, for example `api#3`. `None` also after its deletion.
    pub reference: Option<String>,
    /// Empty for a card.
    pub choice: AgentChoice,
    pub prompt: String,
    /// The mode of the schedule. After the start, the mode of the agent.
    pub mode: Option<RunMode>,
    pub folder: Option<String>,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap()
    }

    /// The next `n` starts of a cron expression after `after`.
    fn starts(expression: &str, after: &str, tz: &TimeZone, n: usize) -> Vec<String> {
        let timing = Timing::Cron(expression.into());
        timing.check().unwrap();
        let mut at = parse_local(after, tz).unwrap();
        let mut found = Vec::new();
        for _ in 0..n {
            at = timing.next(at, tz).unwrap();
            found.push(local_text(at, tz));
        }
        found
    }

    #[test]
    fn cron_finds_the_next_times() {
        let utc = TimeZone::UTC;
        assert_eq!(starts("*/30 9 * * *", "2026-12-31 09:10", &utc, 2), ["2026-12-31 09:30", "2027-01-01 09:00"]);
        assert_eq!(starts("0 0 29 2 *", "2026-01-01 00:00", &utc, 1), ["2028-02-29 00:00"]);
        assert_eq!(starts("5/20 1,3 * * *", "2026-01-01 01:30", &utc, 2), ["2026-01-01 01:45", "2026-01-01 03:05"]);
        // Sunday is 0 and 7. 2026-12-27 is a Sunday.
        for sunday in ["0", "7", "5-7/2"] {
            let found = starts(&format!("0 8 * * {sunday}"), "2026-12-26 00:00", &utc, 1);
            assert_eq!(found, ["2026-12-27 08:00"], "{sunday}");
        }
        // The day of the month or the day of the week: Friday the 25th, then the 28th, a Monday.
        assert_eq!(starts("0 8 25 * 1", "2026-12-22 00:00", &utc, 2), ["2026-12-25 08:00", "2026-12-28 08:00"]);
        assert_eq!(starts("0 8 */2 * 1", "2026-12-22 00:00", &utc, 1), ["2027-01-11 08:00"]);
    }

    #[test]
    fn a_bad_cron_is_an_error() {
        for bad in ["", "* * * *", "60 * * * *", "* 24 * * *", "* * 0 * *", "* * * 13 *", "* * * * 8", "5-1 * * * *"] {
            assert!(Timing::Cron(bad.into()).check().is_err(), "{bad}");
        }
        for bad in ["*/0 * * * *", "a * * * *", "1, * * * *", "1-2-3 * * * *", "-1 * * * *"] {
            assert!(Timing::Cron(bad.into()).check().is_err(), "{bad}");
        }
        // The expression is correct, but the date does not exist.
        assert_eq!(Timing::Cron("0 0 31 2 *".into()).next(0, &TimeZone::UTC), None);
    }

    #[test]
    fn the_change_of_the_clock_keeps_one_start() {
        let tz = zone("America/New_York");
        // 02:30 does not exist on 2026-03-08.
        assert_eq!(starts("30 2 * * *", "2026-03-07 12:00", &tz, 2), ["2026-03-08 03:30", "2026-03-09 02:30"]);
        assert_eq!(starts("45 2,3 * * *", "2026-03-08 00:00", &tz, 2), ["2026-03-08 03:45", "2026-03-09 02:45"]);
        // 01:30 occurs two times on 2026-11-01.
        assert_eq!(starts("30 1 * * *", "2026-10-31 12:00", &tz, 2), ["2026-11-01 01:30", "2026-11-02 01:30"]);
    }

    #[test]
    fn the_other_timings() {
        let utc = TimeZone::UTC;
        let at = parse_local("2026-12-22 09:00", &utc).unwrap();
        assert_eq!(Timing::Once(at).next(at - 1, &utc), Some(at));
        assert_eq!(Timing::Once(at).next(at, &utc), None);
        // An interval counts from its start, not from the last start.
        let every = |hours, start| Timing::Every { hours, start };
        assert_eq!(every(6, at).next(at - 9 * 3600, &utc), Some(at));
        assert_eq!(every(6, at).next(at, &utc), Some(at + 6 * 3600));
        assert_eq!(every(6, at).next(at + 7 * 3600, &utc), Some(at + 12 * 3600));
        // 2026-12-22 is a Tuesday.
        let weekly = Timing::Weekly { days: vec![5, 2], hour: 9, minute: 0 };
        assert_eq!(weekly.next(at, &utc), parse_local("2026-12-25 09:00", &utc).ok());
        assert_eq!(weekly.text(&utc), "Tue, Fri at 09:00");
        assert_eq!(Timing::Weekly { days: (0..7).collect(), hour: 7, minute: 5 }.text(&utc), "Every day at 07:05");
        assert_eq!(Timing::Once(at).text(&utc), "Once at 2026-12-22 09:00");
        assert_eq!(
            (every(1, at).text(&utc), every(2, at).text(&utc)),
            ("Every hour from 2026-12-22 09:00".into(), "Every 2 hours from 2026-12-22 09:00".into())
        );
        assert_eq!(Timing::Cron("0 1 * * *".into()).text(&utc), "Cron 0 1 * * *");
        for bad in [
            every(0, at),
            every(8761, at),
            Timing::Weekly { days: vec![], hour: 1, minute: 0 },
            Timing::Weekly { days: vec![1], hour: 24, minute: 0 },
            Timing::Weekly { days: vec![7], hour: 1, minute: 0 },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
        assert_eq!(local_text(i64::MAX, &utc), "");
    }

    fn parse_local(text: &str, tz: &TimeZone) -> Result<i64, Error> {
        from_civil(DateTime::strptime("%Y-%m-%d %H:%M", text).unwrap(), tz)
    }

    fn schedule(timing: Timing, next_at: i64) -> Schedule {
        let action = ScheduleAction::Card(CardTemplate::default());
        let draft = ScheduleDraft { name: "a".into(), action, timing, catch_up: false, overlap: false };
        Schedule { id: 1, project: "api".into(), enabled: true, next_at: Some(next_at), draft }
    }

    #[test]
    fn the_starts_are_the_same_as_the_next_times() {
        let tz = zone("America/New_York");
        // The clocks change on 2026-03-08 and 2026-11-01.
        for month in ["2026-03-01 00:00", "2026-11-01 00:00"] {
            let from = parse_local(month, &tz).unwrap();
            let to = from + 14 * 86_400;
            for timing in [
                Timing::Every { hours: 5, start: from + 3600 },
                Timing::Cron("*/20 1-3 * * *".into()),
                Timing::Weekly { days: vec![0, 3], hour: 2, minute: 30 },
                Timing::Once(from + 100),
            ] {
                let next = timing.next(from, &tz).unwrap();
                let expected: Vec<i64> =
                    std::iter::successors(Some(next), |at| timing.next(*at, &tz)).take_while(|at| *at < to).collect();
                let s = schedule(timing, next);
                assert_eq!(s.starts(from, to, &tz), expected);
                // `from` is in the range, and `to` is not.
                let last = expected[expected.len() - 1];
                assert_eq!(s.starts(last, last + 1, &tz), [last]);
                assert!(!s.starts(from, last, &tz).contains(&last));
                assert!(Schedule { enabled: false, ..s }.starts(from, to, &tz).is_empty());
            }
        }
    }

    #[test]
    fn nothing_starts_before_the_next_time() {
        let next = parse_local("2026-12-23 09:00", &TimeZone::UTC).unwrap();
        let s = schedule(Timing::Cron("0 9 * * *".into()), next);
        assert_eq!(s.starts(next - 5 * 86_400, next + 86_400, &TimeZone::UTC), [next]);
        let once = schedule(Timing::Once(next), next);
        assert!(once.starts(next + 1, next + 86_400, &TimeZone::UTC).is_empty());
    }

    #[test]
    fn the_days_of_a_month_and_a_week() {
        let date = |text: &str| text.parse::<Date>().unwrap();
        for (month, first, last, weeks) in [
            ("2026-06-15", "2026-06-01", "2026-07-05", 5),
            ("2026-11-30", "2026-10-26", "2026-12-06", 6),
            ("2027-02-10", "2027-02-01", "2027-02-28", 4),
            ("2026-12-22", "2026-11-30", "2027-01-03", 5),
        ] {
            let days = month_days(date(month));
            assert_eq!((days[0], days[days.len() - 1], days.len()), (date(first), date(last), weeks * 7), "{month}");
        }
        let week = week_days(date("2027-01-01"));
        assert_eq!((week[0], week[6]), (date("2026-12-28"), date("2027-01-03")));
        assert_eq!(add_months(date("2026-12-31"), 2), date("2027-02-01"));
        assert_eq!(add_months(date("2026-01-31"), -1), date("2025-12-01"));
        let tz = zone("America/New_York");
        let at = hour_start(date("2026-03-08"), 2, &tz);
        assert_eq!((local_text(at, &tz).as_str(), local_hour(at, &tz)), ("2026-03-08 03:00", 3));
        assert_eq!(local_date(at, &tz), date("2026-03-08"));
    }
}
