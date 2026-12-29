//! The estimate of a draft plan (P-c146).

#![allow(clippy::unwrap_used)]

use std::path::Path;

use kartaro_core::config::RunMode;
use kartaro_core::session::{self, SessionOwner, Stores};
use kartaro_core::{Actor, AgentChoice, DraftEstimate, EstimateRange, NewTask, Service, Status};

fn spend(s: &mut Service, dir: &Path, owner: SessionOwner, input: i64, output: i64, cost: Option<f64>) {
    session::prepare(s, owner, "pi", "pi {prompt}", RunMode::Kartaro, Path::new("/"), false, None).unwrap();
    let open = s.last_session(owner).unwrap().unwrap();
    let mut stores = Stores::from_env();
    stores.pi = dir.to_path_buf();
    std::fs::create_dir_all(dir.join("--api--")).unwrap();
    let cost = cost.map(|c| format!(r#","cost":{{"total":{c}}}"#)).unwrap_or_default();
    let line = format!(r#"{{"message":{{"usage":{{"input":{input},"output":{output}{cost}}}}}}}"#);
    std::fs::write(dir.join(format!("--api--/1_{}.jsonl", open.session)), line).unwrap();
    session::finish(s, &stores, &open, None).unwrap();
}

fn done_card(s: &mut Service, key: &str) -> i64 {
    let new = NewTask { title: "card".into(), status: Some(Status::Done), ..Default::default() };
    s.create_task(&Actor::Human, key, new).unwrap().id
}

fn range(low: f64, median: f64, high: f64) -> EstimateRange {
    EstimateRange { low, median, high }
}

#[test]
fn an_estimate_needs_five_cards_with_data() {
    let dir = std::env::temp_dir().join(format!("kartaro-estimate-five-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    for i in 1..=4 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 10, 0, Some(i as f64));
    }
    assert_eq!(s.draft_estimate("api", 2).unwrap(), DraftEstimate::default());

    let id = done_card(&mut s, "api");
    spend(&mut s, &dir, SessionOwner::Task(id), 50, 0, Some(5.));
    assert_eq!(
        s.draft_estimate("api", 2).unwrap(),
        DraftEstimate { cost: Some(range(4., 6., 8.)), tokens: Some(range(40., 60., 80.)) }
    );

    // The planner does not enter the estimate.
    let plan = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("pi")).unwrap().id;
    spend(&mut s, &dir, SessionOwner::Plan(plan), 1000, 0, Some(100.));
    assert_eq!(
        s.draft_estimate("api", 2).unwrap(),
        DraftEstimate { cost: Some(range(4., 6., 8.)), tokens: Some(range(40., 60., 80.)) }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_estimate_of_an_even_number_of_cards() {
    let dir = std::env::temp_dir().join(format!("kartaro-estimate-even-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    for i in 1..=6 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 10, 0, Some(i as f64));
    }
    let estimate = s.draft_estimate("api", 3).unwrap();
    assert_eq!(estimate.cost, Some(range(6.75, 10.5, 14.25)));
    assert_eq!(estimate.tokens, Some(range(67.5, 105., 142.5)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_without_cost_counts_only_for_tokens() {
    let dir = std::env::temp_dir().join(format!("kartaro-estimate-tokens-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    for i in 1..=5 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 100, 0, Some(i as f64));
    }
    for i in 6..=7 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 100, 0, None);
    }
    let estimate = s.draft_estimate("api", 1).unwrap();
    assert_eq!(estimate.cost, Some(range(2., 3., 4.)));
    assert_eq!(estimate.tokens, Some(range(250., 400., 550.)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_estimate_uses_only_the_last_20_cards() {
    let dir = std::env::temp_dir().join(format!("kartaro-estimate-20-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    for i in 1..=25 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 10, 0, Some(i as f64));
    }
    // A done card with a conversation and no usage, and a done card with no conversation.
    let id = done_card(&mut s, "api");
    session::prepare(
        &mut s,
        SessionOwner::Task(id),
        "pi",
        "pi {prompt}",
        RunMode::Kartaro,
        Path::new("/"),
        false,
        None,
    )
    .unwrap();
    let open = s.last_session(SessionOwner::Task(id)).unwrap().unwrap();
    let mut stores = Stores::from_env();
    stores.pi = dir.to_path_buf();
    session::finish(&mut s, &stores, &open, None).unwrap();
    done_card(&mut s, "api");

    let estimate = s.draft_estimate("api", 1).unwrap();
    assert_eq!(estimate.cost, Some(range(10.75, 15.5, 20.25)));
    assert_eq!(estimate.tokens, Some(range(107.5, 155., 202.5)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_estimate_does_not_count_another_project() {
    let dir = std::env::temp_dir().join(format!("kartaro-estimate-project-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    for key in ["api", "web"] {
        s.create_project(key, key).unwrap();
    }
    for i in 1..=4 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 10, 0, Some(i as f64));
    }
    for i in 10..=14 {
        let id = done_card(&mut s, "web");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 10, 0, Some(i as f64));
    }
    assert_eq!(s.draft_estimate("api", 1).unwrap(), DraftEstimate::default());
    let web = s.draft_estimate("web", 1).unwrap();
    assert_eq!(web.cost, Some(range(11., 12., 13.)));
    assert_eq!(web.tokens, Some(range(110., 120., 130.)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_estimate_of_a_draft_with_zero_cards_is_zero() {
    let dir = std::env::temp_dir().join(format!("kartaro-estimate-zero-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    for i in 1..=5 {
        let id = done_card(&mut s, "api");
        spend(&mut s, &dir, SessionOwner::Task(id), i * 10, 0, Some(i as f64));
    }
    assert_eq!(
        s.draft_estimate("api", 0).unwrap(),
        DraftEstimate { cost: Some(range(0., 0., 0.)), tokens: Some(range(0., 0., 0.)) }
    );
    let _ = std::fs::remove_dir_all(&dir);
}
