//! The costs of a project (P-52): the columns of the chart and the texts.

use kartaro_core::Spent;
use kartaro_core::schedule::{Date, add_days, add_months};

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
    fn the_facts_have_only_the_known_time() {
        let mut spent = Spent { sessions: 1, ..Default::default() };
        assert_eq!(facts(&spent), "tokens not reported · 1 conversation");
        spent.add(&Spent { secs: Some(90), input: 5, output: 7, sessions: 1, with_tokens: 1, ..Default::default() });
        assert_eq!(facts(&spent), "1m · 5+ in · 7+ out · 0+ cache · 2 conversations");
    }
}
