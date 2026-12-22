//! The plans of the agents (P-35).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::plan::{prompt, remove_item, swap_items};
use kartaro_core::prompts::PromptKind;
use kartaro_core::*;

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s
}

fn item(title: &str, waits_on: &[usize]) -> PlanItem {
    PlanItem { title: title.into(), waits_on: waits_on.to_vec(), ..Default::default() }
}

fn agent() -> Actor {
    Actor::Agent("claude".into())
}

#[test]
fn a_draft_becomes_cards_only_after_the_approval() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", " Add a login ", "claude").unwrap();
    assert_eq!((plan.state, plan.goal.as_str(), plan.revision), (PlanState::Planning, "Add a login", 0));
    let text = prompt(PromptKind::Plan.builtin(), &plan);
    assert!(text.contains("Add a login") && text.contains(&format!("plan {}", plan.id)));

    // The first card waits for a later card.
    let mut items = vec![item("Form", &[2]), item("Schema", &[]), item("Test", &[1, 2])];
    items[1].steps = vec!["Write it".into(), "  ".into()];
    items[1].tags = vec!["DB".into()];
    items[1].priority = Some(1);
    let ready = s.propose_plan(&agent(), plan.id, &items).unwrap();
    assert_eq!((ready.state, ready.revision, ready.items.len()), (PlanState::Ready, 1, 3));
    assert_eq!(s.project("api").unwrap().open_tasks, 0);
    // A new draft replaces the draft.
    assert_eq!(s.propose_plan(&agent(), plan.id, &items).unwrap().revision, 2);

    assert!(s.approve_plan(&agent(), plan.id, &items, Status::Todo).is_err());
    assert!(s.approve_plan(&Actor::Human, plan.id, &items, Status::Doing).is_err());
    let tasks = s.approve_plan(&Actor::Human, plan.id, &items, Status::Todo).unwrap();
    assert_eq!(tasks.iter().map(|t| t.reference.as_str()).collect::<Vec<_>>(), ["api#1", "api#2", "api#3"]);
    assert_eq!(tasks[1].steps.len(), 1);
    assert_eq!(s.next_task("claude", tasks[0].project_id, "").unwrap().unwrap().reference, "api#2");
    assert!(s.next_task("claude", tasks[0].project_id, "").unwrap().is_none());

    // The plan is closed.
    assert!(s.open_plans().unwrap().is_empty());
    assert!(s.approve_plan(&Actor::Human, plan.id, &items, Status::Todo).is_err());
    assert!(s.propose_plan(&agent(), plan.id, &items).is_err());
}

#[test]
fn a_bad_draft_changes_nothing() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "x", "claude").unwrap();
    let bad = [
        (vec![], "1 to 50"),
        (vec![item("a", &[]); 51], "1 to 50"),
        (vec![item("a", &[]), item(" ", &[])], "task 2: title cannot be empty"),
        (vec![item("a", &[0])], "task 1: waits_on 0"),
        (vec![item("a", &[2])], "task 1: waits_on 2"),
        (vec![item("a", &[1])], "cycle: 1"),
        (vec![item("a", &[]), item("b", &[3]), item("c", &[2])], "cycle: 2, 3"),
    ];
    for (items, text) in bad {
        let e = s.propose_plan(&agent(), plan.id, &items).unwrap_err().to_string();
        assert!(e.contains(text), "{e}");
    }
    assert_eq!(s.plan(plan.id).unwrap().state, PlanState::Planning);
    // A bad change of the human creates no card.
    s.propose_plan(&agent(), plan.id, &[item("a", &[])]).unwrap();
    assert!(s.approve_plan(&Actor::Human, plan.id, &[item("a", &[]), item("", &[])], Status::Todo).is_err());
    assert_eq!(s.project("api").unwrap().open_tasks, 0);
}

#[test]
fn a_plan_can_fail_restart_and_end() {
    let mut s = setup();
    assert!(s.start_plan(&agent(), "api", "x", "claude").is_err());
    assert!(s.start_plan(&Actor::Human, "api", " ", "claude").is_err());
    assert!(s.start_plan(&Actor::Human, "api", &"x".repeat(17 * 1024), "claude").is_err());
    let id = s.start_plan(&Actor::Human, "api", "x", "claude").unwrap().id;
    assert!(s.retry_plan(&Actor::Human, id).is_err());
    s.fail_plan(id, "the terminal closed").unwrap();
    let plan = s.plan(id).unwrap();
    assert_eq!((plan.state, plan.reason.as_str()), (PlanState::Failed, "the terminal closed"));
    assert!(s.propose_plan(&agent(), id, &[item("a", &[])]).is_err());
    assert_eq!(s.retry_plan(&Actor::Human, id).unwrap().state, PlanState::Planning);
    s.propose_plan(&agent(), id, &[item("a", &[])]).unwrap();
    // The end of the terminal does not remove a draft.
    s.fail_plan(id, "the terminal closed").unwrap();
    assert_eq!(s.open_plans().unwrap()[0].state, PlanState::Ready);
    assert!(s.discard_plan(&agent(), id).is_err());
    s.discard_plan(&Actor::Human, id).unwrap();
    assert_eq!(s.plan(id).unwrap().state, PlanState::Discarded);
    assert!(s.plan(99).is_err());

    s.archive_project("api", true).unwrap();
    assert!(s.start_plan(&Actor::Human, "api", "x", "claude").is_err());
}

#[test]
fn dependencies_follow_the_cards() {
    let mut items = vec![item("a", &[]), item("b", &[1]), item("c", &[1, 2])];
    swap_items(&mut items, 0, 1);
    assert_eq!((items[0].title.as_str(), &items[0].waits_on[..]), ("b", &[2][..]));
    assert_eq!(items[2].waits_on, [2, 1]);
    remove_item(&mut items, 0);
    assert_eq!(items, [item("a", &[]), item("c", &[1])]);
    remove_item(&mut items, 9);
    swap_items(&mut items, 0, 9);
    assert_eq!(items.len(), 2);
}
