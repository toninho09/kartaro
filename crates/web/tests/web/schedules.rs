//! The schedules and the costs of a project.

use kartaro_core::config::RunMode;
use kartaro_core::schedule::{local_date, local_text, local_zone};
use kartaro_core::{Schedule, ScheduleAction, Timing, now};

use super::*;
use crate::agents::with_agent;

/// The fields of the dialog of a schedule that makes a card.
fn card_fields<'a>(id: &'a str, name: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("project", "api"),
        ("id", id),
        ("name", name),
        ("action", "card"),
        ("title", "Update <b>deps</b>"),
        ("description", "All of them"),
        ("tags", "deps, chore"),
        ("priority", "P1"),
        ("column", "backlog"),
        ("agent", ""),
        ("when", "weekly"),
        ("day1", "true"),
        ("day5", "true"),
        ("time", "09:30"),
        ("catch_up", "true"),
    ]
}

/// The same fields with other values.
fn with<'a>(fields: &[(&'a str, &'a str)], other: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let kept = fields.iter().filter(|(name, _)| !other.iter().any(|(own, _)| own == name));
    kept.chain(other).copied().collect()
}

fn schedules(b: &Bench) -> Vec<Schedule> {
    b.s.schedules("api").unwrap()
}

#[tokio::test]
async fn a_schedule_starts_changes_and_goes_away() {
    let b = Bench::login("schedule").await;
    let page = b.get("/p/api?view=schedules").await.text;
    assert!(page.contains("No schedules") && page.contains("/layer/schedule?project=api"), "{page}");
    let dialog = b.get("/layer/schedule?project=api").await.text;
    assert!(dialog.contains("New schedule") && !dialog.contains("/layer/schedule-delete"), "{dialog}");

    let name = format!("Weekly {SCRIPT}");
    let fields = card_fields("0", &name);
    b.done("/do/schedule", &fields).await;
    let [s] = &schedules(&b)[..] else { panic!("no schedule") };
    assert_eq!((s.draft.name.as_str(), s.enabled), (name.as_str(), true));
    assert_eq!(s.draft.timing, Timing::Weekly { days: vec![1, 5], hour: 9, minute: 30 });
    assert!(s.draft.catch_up && !s.draft.overlap);
    let ScheduleAction::Card(card) = &s.draft.action else { panic!("no card") };
    assert_eq!((card.title.as_str(), card.priority, card.backlog), ("Update <b>deps</b>", Some(1), true));
    assert_eq!(card.tags, ["deps", "chore"]);

    let id = s.id.to_string();
    let page = b.get("/p/api?view=schedules").await.text;
    assert!(page.contains("Weekly &lt;script&gt;") && page.contains("aria-checked=\"true\""), "{page}");
    let dialog = b.get(&format!("/layer/schedule?project=api&id={id}")).await.text;
    assert!(dialog.contains("Update &lt;b&gt;deps") && dialog.contains("/layer/schedule-delete"), "{dialog}");
    assert!(dialog.contains("value=\"09:30\""), "{dialog}");

    // Each kind of time.
    let interval = [("when", "every"), ("hours", "6"), ("from", "2030-01-02T10:00")];
    b.done("/do/schedule", &with(&card_fields(&id, "Weekly"), &interval)).await;
    assert!(matches!(schedules(&b)[0].draft.timing, Timing::Every { hours: 6, .. }));
    b.done("/do/schedule", &with(&card_fields(&id, "Weekly"), &[("when", "once"), ("at", "2030-01-02T10:00")])).await;
    let Timing::Once(at) = schedules(&b)[0].draft.timing else { panic!("not one time") };
    assert_eq!(local_text(at, &local_zone()), "2030-01-02 10:00");
    b.done("/do/schedule", &with(&card_fields(&id, "Weekly"), &[("when", "cron"), ("cron", "0 9 1 * *")])).await;
    assert_eq!(schedules(&b)[0].draft.timing, Timing::Cron("0 9 1 * *".into()));
    for (other, error) in [
        (vec![("when", "once"), ("at", "soon")], "select a date"),
        (vec![("time", "")], "select a time"),
        (
            vec![("when", "every"), ("hours", "-1"), ("from", "2030-01-02T10:00")],
            "the interval must be 1 to 8760 hours",
        ),
    ] {
        assert_eq!(b.refused("/do/schedule", &with(&card_fields(&id, "Weekly"), &other)).await, error);
    }
    assert_eq!(schedules(&b)[0].draft.timing, Timing::Cron("0 9 1 * *".into()));

    b.done("/do/schedule-on", &[("id", &id), ("on", "false")]).await;
    assert!(!schedules(&b)[0].enabled);
    assert!(b.get("/p/api?view=schedules").await.text.contains("aria-checked=\"false\""));
    let ask = b.get(&format!("/layer/schedule-delete?project=api&id={id}")).await.text;
    assert!(ask.contains("Delete “Weekly”?"), "{ask}");
    b.done("/do/schedule-delete", &[("id", &id)]).await;
    assert!(schedules(&b).is_empty());
    assert_eq!(b.get(&format!("/layer/schedule?project=api&id={id}")).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_schedule_runs_only_an_agent_of_the_settings() {
    let mut b = Bench::login("schedule-agent").await;
    with_agent(&mut b).await;
    let fields =
        with(&card_fields("0", ""), &[("action", "agent"), ("prompt", "Look for old code"), ("name", "Old code")]);
    let error = b.refused("/do/schedule", &with(&fields, &[("agent", "rm")])).await;
    assert!(error.contains("rm"), "{error}");
    assert!(schedules(&b).is_empty());
    b.done("/do/schedule", &with(&fields, &[("agent", "fake"), ("mode", "headless")])).await;
    let ScheduleAction::Agent { choice, mode, prompt } = schedules(&b)[0].draft.action.clone() else {
        panic!("no agent")
    };
    assert_eq!((choice.agent.as_str(), mode, prompt.as_str()), ("fake", Some(RunMode::Headless), "Look for old code"));
    let part = b.get("/layer/schedule-agent?project=api&id=0&agent=fake").await.text;
    assert!(part.contains("Default") && !part.contains("<dialog"), "{part}");
}

#[tokio::test]
async fn the_calendar_shows_the_starts_of_a_day() {
    let mut b = Bench::login("schedule-calendar").await;
    // More schedules than a day of the month shows.
    for i in 0..6 {
        let name = format!("Daily {i}");
        let days: Vec<_> = ["day0", "day2", "day3", "day4", "day6"].map(|day| (day, "true")).into();
        b.done("/do/schedule", &with(&card_fields("0", &name), &days)).await;
    }
    let id = schedules(&b)[0].id;
    b.s.run_schedule_now(&Actor::Human, id).unwrap();
    // A day of the next month has only starts that come.
    let day = "2030-05-15";
    let month = b.get(&format!("/p/api?view=schedules&tab=month&day={day}")).await.text;
    assert!(month.contains("May 2030") && month.contains("09:30 Daily 0"), "{month}");
    assert!(
        month.contains("<span>+3</span>") && month.contains("/layer/schedule-day?project=api&amp;day=2030-05-15"),
        "{month}"
    );
    let week = b.get(&format!("/p/api?view=schedules&tab=week&day={day}")).await.text;
    assert!(week.contains("09:30 Daily 5") && week.contains("data-first"), "{week}");
    let all = b.get(&format!("/layer/schedule-day?project=api&day={day}")).await.text;
    assert!((0..6).all(|i| all.contains(&format!("Daily {i}"))) && all.contains("New schedule"), "{all}");
    assert_eq!(b.get("/layer/schedule-day?project=api&day=soon").await.status, StatusCode::UNPROCESSABLE_ENTITY);

    // The run of today shows in the list, in its history and in the calendar.
    let list = b.get(&format!("/p/api?view=schedules&open={id}")).await.text;
    assert!(list.contains("Hide history") && list.contains(&local_date(now(), &local_zone()).to_string()), "{list}");
    let next = b.get("/layer/schedule-next?when=weekly&day1=true&time=09%3A30").await.text;
    assert!(next.contains("09:30"), "{next}");
    assert_eq!(b.get("/layer/schedule-next?when=weekly&day1=true&time=").await.text, "");
}

#[tokio::test]
async fn the_costs_show_the_work_of_the_agents() {
    let mut b = Bench::login("costs").await;
    let page = b.get("/p/api?view=costs").await.text;
    assert!(page.contains("No agent ran in this time"), "{page}");
    b.card(&format!("Login {SCRIPT}"));
    let card = b.s.task("api#1").unwrap().id;
    let session = |at: i64, cost: &str| {
        format!(
            "INSERT INTO agent_sessions (project_id, kind, task_id, agent, session, folder, created_at, started_at, \
             ended_at, input, output, cost) VALUES (1, 'task', {}, 'claude', '', '/', {at}, {at}, {at} + 60, 2000, 5, {cost})",
            card
        )
    };
    b.sql(&session(now() - 60, "1.5"));
    b.sql(&session(now() - 20 * 86_400, "3"));
    let page = b.get("/p/api?view=costs").await.text;
    for text in
        ["$4.50", "By source", "By agent", "Cards with the highest cost", "Login &lt;script&gt;", "/p/api/1?view=costs"]
    {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert!(page.contains("<rect class=\"bar\"") && !page.contains("style="), "{page}");
    let week = b.get("/p/api?view=costs&tab=week").await.text;
    assert!(week.contains("$1.50") && !week.contains("$4.50"), "{week}");
    assert!(b.get("/p/api?view=costs&tab=all").await.text.contains("$4.50"));
    // A tag with no approved card.
    let tag = b.get("/p/api?view=costs&q=ux").await.text;
    assert!(tag.contains("No approved card with this tag") && tag.contains("name=\"view\" value=\"costs\""), "{tag}");
}
