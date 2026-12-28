//! The costs of a project (P-52): the columns of the chart and the texts.

use kartaro_core::schedule::{Date, add_days, add_months};
use kartaro_core::{AgentQuality, Spent};

/// The time ranges: the label and the number of days. `None`: all the time.
pub const RANGES: [(&str, Option<i64>); 3] = [("7 days", Some(7)), ("30 days", Some(30)), ("All", None)];
/// The range that shows first.
pub const FIRST_RANGE: usize = 1;

/// The title and the text of a page with no use.
pub const NOTHING: (&str, &str) =
    ("No agent ran in this time", "The time, the tokens and the cost of the agents of the project show here.");
pub const NO_COST: &str = "Cost not reported";
pub const NOTE: &str = "The cost is what the CLI reports; with a subscription it is not a bill. + means that some \
                        numbers are missing. A plan includes its cards, so do not add the two lists. A conversation \
                        counts on the day of its start.";
pub const QUALITY_NOTE: &str = "The cards that went from Review to Done. A card belongs to its last author. The cost \
                                has all its agents, with the reviewer. Deleted cards do not count.";
pub const NO_QUALITY: &str = "No approved card with this tag in this time";

/// The highest cost of the columns. `None`: no agent reported a cost.
pub fn highest(bars: &[(String, Spent)]) -> Option<f64> {
    bars.iter().filter_map(|(_, s)| s.cost).reduce(f64::max).filter(|max| *max > 0.)
}

/// The cost of one column.
pub fn bar_text(label: &str, spent: &Spent) -> String {
    let text = match (spent.sessions, spent.cost_text()) {
        (0, _) => "no agent".into(),
        (_, cost) => cost.unwrap_or_else(|| "cost not reported".into()),
    };
    format!("{label}: {text}")
}

/// The agent and the model of a row of the quality.
pub fn quality_label(q: &AgentQuality) -> String {
    format!("{} · {}", q.agent, if q.model.is_empty() { "default model" } else { &q.model })
}

/// One column for each day of the last `days` days, or for each month from the first use.
pub fn bars(used: &[(Date, Spent)], days: Option<i64>, today: Date) -> Vec<(String, Spent)> {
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

/// The time, the tokens and the number of conversations.
pub fn facts(spent: &Spent) -> String {
    let count = format!("{} conversation{}", spent.sessions, if spent.sessions == 1 { "" } else { "s" });
    let facts = [spent.time_text(), Some(spent.tokens_text()), Some(count)];
    facts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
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

    #[test]
    fn a_column_tells_its_cost() {
        let with = |sessions, cost: Option<f64>| Spent {
            sessions,
            cost,
            with_cost: cost.iter().len() as i64,
            ..Default::default()
        };
        let bars = [
            ("Dec 1".to_string(), with(1, Some(0.5))),
            ("Dec 2".into(), with(0, None)),
            ("Dec 3".into(), with(1, None)),
        ];
        assert_eq!(highest(&bars), Some(0.5));
        assert_eq!(highest(&bars[1..]), None);
        let texts: Vec<String> = bars.iter().map(|(label, spent)| bar_text(label, spent)).collect();
        assert_eq!(texts, ["Dec 1: $0.50", "Dec 2: no agent", "Dec 3: cost not reported"]);
    }

    #[test]
    fn the_facts_have_only_the_known_time() {
        let mut spent = Spent { sessions: 1, ..Default::default() };
        assert_eq!(facts(&spent), "tokens not reported · 1 conversation");
        spent.add(&Spent { secs: Some(90), input: 5, output: 7, sessions: 1, with_tokens: 1, ..Default::default() });
        assert_eq!(facts(&spent), "1m · 5+ in · 7+ out · 0+ cache · 2 conversations");
    }
}
