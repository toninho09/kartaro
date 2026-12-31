//! The plans of the agents (P-35).

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::config::Config;
use kartaro_core::plan::{Change, can_wait, prompt, remove_item, stages, swap_items};
use kartaro_core::plan_graph::PlanGraph;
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
fn a_plan_prompt_uses_the_instructions_of_the_project() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "Add a login", AgentChoice::of("claude")).unwrap();
    let without = prompt(PromptKind::Plan.builtin(), &plan, "");
    assert!(!without.contains("Instructions of the project"), "{without}");
    assert!(without.ends_with("call remember."), "{without}");
    s.set_project_instructions(&Actor::Human, "api", "Run make check.").unwrap();
    let instructions = s.project("api").unwrap().instructions;
    let with = prompt(PromptKind::Plan.builtin(), &plan, &instructions);
    assert!(with.ends_with("\n\nInstructions of the project:\nRun make check."), "{with}");
    assert!(with.contains("Add a login") && with.contains(&format!("plan {}", plan.id)));
}

#[test]
fn a_draft_becomes_cards_only_after_the_approval() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", " Add a login ", AgentChoice::of("claude")).unwrap();
    assert_eq!((plan.state, plan.goal.as_str(), plan.revision), (PlanState::Planning, "Add a login", 0));
    let text = prompt(PromptKind::Plan.builtin(), &plan, "");
    assert!(text.contains("Add a login") && text.contains(&format!("plan {}", plan.id)));

    // The first card waits for a later card.
    let mut items = vec![item("Form", &[2]), item("Schema", &[]), item("Test", &[1, 2])];
    items[1].steps = vec!["Write it".into(), "  ".into()];
    items[1].tags = vec!["DB".into()];
    items[1].priority = Some(1);
    let ready = s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    assert_eq!((ready.state, ready.revision, ready.items.len()), (PlanState::Ready, 1, 3));
    assert_eq!(s.project("api").unwrap().open_tasks, 0);
    // A new draft replaces the draft.
    assert_eq!(s.propose_plan(&agent(), plan.id, None, &items).unwrap().revision, 2);

    assert!(s.approve_plan(&agent(), plan.id, "", &items, Status::Todo, false).is_err());
    assert!(s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Doing, false).is_err());
    let tasks = s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    assert_eq!(tasks.iter().map(|t| t.reference.as_str()).collect::<Vec<_>>(), ["api#1", "api#2", "api#3"]);
    assert_eq!(tasks[1].steps.len(), 1);
    assert_eq!(s.next_task("claude", tasks[0].project_id, "").unwrap().unwrap().reference, "api#2");
    assert!(s.next_task("claude", tasks[0].project_id, "").unwrap().is_none());

    // The plan is closed.
    assert!(s.open_plans().unwrap().is_empty());
    assert!(s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).is_err());
    assert!(s.propose_plan(&agent(), plan.id, None, &items).is_err());
}

#[test]
fn a_listed_card_has_its_plan() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "Add login", AgentChoice::of("claude")).unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "by hand".into(), ..Default::default() }).unwrap();
    let items = [item("a", &[]), item("b", &[1])];
    s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let cards = s.list_tasks(None, "", None).unwrap();
    let plans: Vec<_> = cards.iter().map(|t| (t.title.as_str(), t.plan)).collect();
    assert_eq!(plans.len(), 3);
    assert!(plans.iter().all(|(title, p)| *p == (*title != "by hand").then_some(plan.id)), "{plans:?}");
}

#[test]
fn a_bad_draft_changes_nothing() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap();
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
        let e = s.propose_plan(&agent(), plan.id, None, &items).unwrap_err().to_string();
        assert!(e.contains(text), "{e}");
    }
    assert_eq!(s.plan(plan.id).unwrap().state, PlanState::Planning);
    // A bad change of the human creates no card.
    s.propose_plan(&agent(), plan.id, None, &[item("a", &[])]).unwrap();
    assert!(s.approve_plan(&Actor::Human, plan.id, "", &[item("a", &[]), item("", &[])], Status::Todo, false).is_err());
    assert_eq!(s.project("api").unwrap().open_tasks, 0);
}

#[test]
fn a_plan_can_fail_restart_and_end() {
    let mut s = setup();
    assert!(s.start_plan(&agent(), "api", "x", AgentChoice::of("claude")).is_err());
    assert!(s.start_plan(&Actor::Human, "api", " ", AgentChoice::of("claude")).is_err());
    assert!(s.start_plan(&Actor::Human, "api", &"x".repeat(17 * 1024), AgentChoice::of("claude")).is_err());
    let id = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap().id;
    assert!(s.retry_plan(&Actor::Human, id).is_err());
    s.fail_plan(id, "the terminal closed").unwrap();
    let plan = s.plan(id).unwrap();
    assert_eq!((plan.state, plan.reason.as_str()), (PlanState::Failed, "the terminal closed"));
    assert!(s.propose_plan(&agent(), id, None, &[item("a", &[])]).is_err());
    assert_eq!(s.retry_plan(&Actor::Human, id).unwrap().state, PlanState::Planning);
    s.propose_plan(&agent(), id, None, &[item("a", &[])]).unwrap();
    // The end of the terminal does not remove a draft.
    s.fail_plan(id, "the terminal closed").unwrap();
    assert_eq!(s.open_plans().unwrap()[0].state, PlanState::Ready);
    assert!(s.discard_plan(&agent(), id).is_err());
    s.discard_plan(&Actor::Human, id).unwrap();
    assert_eq!(s.plan(id).unwrap().state, PlanState::Discarded);
    assert!(s.plan(99).is_err());

    s.archive_project("api", true).unwrap();
    assert!(s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).is_err());
}

#[test]
fn dependencies_follow_the_cards() {
    let mut items = draft(vec![item("a", &[]), item("b", &[1]), item("c", &[1, 2])]).items;
    swap_items(&mut items, 0, 1);
    assert_eq!((items[0].item.title.as_str(), &items[0].item.waits_on[..]), ("b", &[2][..]));
    assert_eq!(items[2].item.waits_on, [2, 1]);
    remove_item(&mut items, 0);
    assert_eq!(items, draft(vec![item("a", &[]), item("c", &[1])]).items);
    remove_item(&mut items, 9);
    swap_items(&mut items, 0, 9);
    assert_eq!(items.len(), 2);
}

/// A draft with no origins.
fn draft(items: Vec<PlanItem>) -> Draft {
    let items = items.into_iter().map(|item| DraftItem { item, ..Default::default() }).collect();
    Draft { items, ..Default::default() }
}

#[test]
fn stages_follow_the_dependencies() {
    // 1 → 2 and 3 → 4. Card 5 is alone.
    let mut d = draft(vec![item("a", &[]), item("b", &[1]), item("c", &[1]), item("d", &[2, 3]), item("e", &[])]);
    assert_eq!(stages(&d.items), [1, 2, 2, 3, 1]);
    assert!(!can_wait(&d.items, 0, 3) && !can_wait(&d.items, 0, 0) && can_wait(&d.items, 4, 3));
    // A card that is left out holds no card.
    d.items[0].skip = true;
    assert_eq!(stages(&d.items), [1, 1, 1, 2, 1]);
    d.items[1].skip = true;
    assert_eq!(d.selected(), [item("c", &[]), item("d", &[1]), item("e", &[])]);
    // Later cards first, and a cycle.
    let chain: Vec<_> = (1..=50).map(|n| item("x", if n < 50 { vec![n + 1] } else { vec![] }.as_slice())).collect();
    assert_eq!(stages(&draft(chain).items)[0], 50);
    assert_eq!(stages(&draft(vec![item("a", &[2]), item("b", &[1]), item("c", &[])]).items), [0, 0, 1]);
}

#[test]
fn the_graph_uses_the_current_dependencies_of_the_cards() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap();
    let items = [item("a", &[]), item("b", &[]), item("c", &[])];
    s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    let tasks = s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let refs: Vec<String> = tasks.iter().map(|t| t.reference.clone()).collect();
    // The dependencies change after the approval.
    s.update_task(&Actor::Human, &refs[1], TaskUpdate { waits_on: Some(vec![refs[0].clone()]), ..Default::default() })
        .unwrap();
    s.update_task(
        &Actor::Human,
        &refs[2],
        TaskUpdate { waits_on: Some(vec![refs[0].clone(), refs[1].clone()]), ..Default::default() },
    )
    .unwrap();
    // A card outside the plan makes no node and no line.
    let outside =
        s.create_task(&Actor::Human, "api", NewTask { title: "outside".into(), ..Default::default() }).unwrap();
    s.update_task(
        &Actor::Human,
        &refs[0],
        TaskUpdate { waits_on: Some(vec![outside.reference]), ..Default::default() },
    )
    .unwrap();
    let project = s.project("api").unwrap().id;
    let progress = s.project_plans(project).unwrap().into_iter().find(|p| p.plan.id == plan.id).unwrap();
    let graph = PlanGraph::from_progress(&progress);
    assert_eq!(graph.columns, [Some(1), Some(2), Some(3)]);
    assert_eq!(graph.lines, [(0, 1), (1, 2)]);
    assert_eq!(graph.chain(2), (vec![0, 1], vec![]));

    // A deleted card has no node. The indexes still point to the cards of the plan.
    s.delete_task(&Actor::Human, &refs[1]).unwrap();
    let progress = s.project_plans(project).unwrap().into_iter().find(|p| p.plan.id == plan.id).unwrap();
    let graph = PlanGraph::from_progress(&progress);
    assert_eq!(graph.columns, [Some(1), None, Some(2)]);
    assert_eq!(graph.lines, [(0, 2)]);
    assert_eq!(graph.chain(2), (vec![0], vec![]));
}

#[test]
fn the_changes_of_the_human_stay_and_go_to_the_agent() {
    let dir = std::env::temp_dir().join(format!("kartaro-plan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("kartaro.db");
    let mut s = Service::open(&db).unwrap();
    s.create_project("api", "API").unwrap();
    let id = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap().id;
    let empty = Draft::default();
    assert!(s.save_draft(&Actor::Human, id, Some(&empty)).is_err(), "no draft yet");
    let first = [item("a", &[]), item("b", &[1]), item("c", &[])];
    let mut wrong = first.to_vec();
    wrong[0].was = Some(1);
    let e = s.propose_plan(&agent(), id, None, &wrong).unwrap_err().to_string();
    assert!(e.contains("task 1: position 1 is not in the last draft"), "{e}");
    let plan = s.propose_plan(&agent(), id, None, &first).unwrap();
    assert_eq!(plan.changes(), (vec![Change::Same; 3], vec![]));

    // The human adds a card with no title yet, leaves one out and writes a comment.
    let mut mine = plan.draft();
    mine.items.push(DraftItem::default());
    mine.items[2].skip = true;
    mine.items[1].comment = "Split it".into();
    mine.notes = "Small cards".into();
    assert_eq!(mine.comments(), 2);
    assert!(s.save_draft(&agent(), id, Some(&mine)).is_err());
    s.save_draft(&Actor::Human, id, Some(&mine)).unwrap();
    drop(s);
    let mut s = Service::open(&db).unwrap();
    // The service gives a number to the card that the human added.
    mine.items[3].item.id = 4;
    assert_eq!(s.plan(id).unwrap().draft(), mine);
    let mut bad = mine.clone();
    bad.items[0].item.waits_on = vec![9];
    assert!(s.save_draft(&Actor::Human, id, Some(&bad)).is_err());
    bad = mine.clone();
    bad.notes = "x".repeat(17 * 1024);
    assert!(s.save_draft(&Actor::Human, id, Some(&bad)).is_err());
    bad = draft(vec![item("a", &[]); 51]);
    assert!(s.save_draft(&Actor::Human, id, Some(&bad)).is_err());

    mine.items[3].item.title = "Mine".into();
    let plan = s.ask_plan_changes(&Actor::Human, id, &mine).unwrap();
    assert_eq!(plan.base()[3].title, "Mine");
    // The comments leave the draft of the human. The agent gets them.
    assert_eq!((plan.draft(), plan.draft().comments()), (mine.without_comments(), 0));
    assert_eq!(plan.asked.as_ref(), Some(&mine));
    assert!(!plan.has_news(&plan.draft()));
    // A second request before the answer keeps the comments of the first one.
    let mut again = plan.draft();
    again.items[1].comment = "And test it".into();
    assert!(plan.has_news(&again));
    let plan = s.ask_plan_changes(&Actor::Human, id, &again).unwrap();
    let asked = plan.asked.clone().unwrap();
    assert_eq!((asked.items[1].comment.as_str(), asked.notes.as_str()), ("Split it\nAnd test it", "Small cards"));
    assert_eq!(asked.comment_on(&plan.draft().items[1]), "Split it\nAnd test it");

    // The new draft replaces the changes. The card that is out stays out.
    let mut second = vec![item("new", &[]), item("a", &[]), item("b2", &[2]), item("c", &[]), item("Mine", &[1])];
    second[2].was = Some(2);
    let plan = s.propose_plan(&agent(), id, None, &second).unwrap();
    use Change::*;
    assert_eq!(plan.changes(), (vec![New, Same, Changed(1), Same, Changed(3)], vec![]));
    assert!(plan.asked.is_none());
    let now = plan.draft();
    assert_eq!((now.revision, now.comments()), (2, 0));
    assert_eq!(now.items.iter().map(|d| d.skip).collect::<Vec<_>>(), [false, false, false, true, false]);

    // A change after the request stays when the agent sends the next draft.
    let plan = s.ask_plan_changes(&Actor::Human, id, &now).unwrap();
    let mut later = plan.draft();
    later.items[0].item.title = "Later".into();
    s.save_draft(&Actor::Human, id, Some(&later)).unwrap();
    let plan = s.propose_plan(&agent(), id, None, &[item("a", &[])]).unwrap();
    assert_eq!((plan.draft(), plan.revision), (later, 3));
    assert_eq!(plan.changes().1, [0, 2, 3, 4]);
    let plan = s.save_draft(&Actor::Human, id, None).unwrap();
    assert_eq!(plan.draft(), plan.agent_draft());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_card_knows_its_plan() {
    let mut s = setup();
    let id = s.start_plan(&Actor::Human, "api", "Add a login", AgentChoice::of("claude")).unwrap().id;
    let e = s.propose_plan(&agent(), id, Some(&"x".repeat(16 * 1024 + 1)), &[item("a", &[])]).unwrap_err().to_string();
    assert!(e.contains("summary is larger"), "{e}");
    let items = [item("a", &[]), item("b", &[1])];
    assert_eq!(s.propose_plan(&agent(), id, Some(" Use JWT "), &items).unwrap().draft().summary, "Use JWT");
    // The agent gets the text of the human. A draft with no summary keeps it.
    let mut mine = s.plan(id).unwrap().draft();
    mine.summary = "x".repeat(16 * 1024 + 1);
    assert!(s.save_draft(&Actor::Human, id, Some(&mine)).is_err());
    mine.summary = "Use cookies".into();
    assert!(s.plan(id).unwrap().has_news(&mine));
    s.ask_plan_changes(&Actor::Human, id, &mine).unwrap();
    let plan = s.propose_plan(&agent(), id, None, &items).unwrap();
    assert_eq!((plan.summary.as_str(), plan.edits), ("Use cookies", None));

    // The human leaves the first card out. The plan keeps what the human approved.
    let mut mine = s.plan(id).unwrap().draft();
    mine.items[0].skip = true;
    s.save_draft(&Actor::Human, id, Some(&mine)).unwrap();
    s.approve_plan(&Actor::Human, id, "Use tokens", &mine.selected(), Status::Todo, false).unwrap();
    let plan = s.plan(id).unwrap();
    assert_eq!(
        (plan.items, plan.edits, plan.summary.as_str()),
        (vec![PlanItem { id: 2, ..item("b", &[]) }], None, "Use tokens")
    );
    let context = s.task_detail("api#1").unwrap().plan.unwrap();
    let expected = PlanContext {
        id,
        goal: "Add a login".into(),
        summary: "Use tokens".into(),
        branch: None,
        shared_branch: false,
        plan_review: false,
        position: 1,
        total: 1,
    };
    assert_eq!(context, expected);
    s.create_task(&Actor::Human, "api", NewTask { title: "alone".into(), ..Default::default() }).unwrap();
    assert_eq!(s.task_detail("api#2").unwrap().plan, None);
}

#[test]
fn the_progress_comes_from_the_cards() {
    let mut s = setup();
    s.create_project("web", "Web").unwrap();
    let project = s.project("api").unwrap().id;
    let gone = s.start_plan(&Actor::Human, "api", "gone", AgentChoice::of("claude")).unwrap();
    s.discard_plan(&Actor::Human, gone.id).unwrap();
    s.start_plan(&Actor::Human, "web", "other", AgentChoice::of("claude")).unwrap();
    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap();
    let list = s.project_plans(project).unwrap();
    assert_eq!((list.len(), list[0].plan.id, list[0].cards.len(), list[0].finished()), (1, plan.id, 0, false));

    let items = [item("a", &[]), item("b", &[1]), item("c", &[])];
    s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    let tasks = s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let done = |s: &mut Service, reference: &str, status| {
        s.update_task(&Actor::Human, reference, TaskUpdate { status: Some(status), ..Default::default() }).unwrap();
    };
    done(&mut s, &tasks[0].reference, Status::Done);
    let p = s.project_plans(project).unwrap().remove(0);
    assert_eq!((p.done(), p.finished()), ((1, 3), false));
    assert_eq!(p.cards[1].as_ref().unwrap().title, "b");

    // A deleted card does not count. An archived card is finished.
    s.delete_task(&Actor::Human, &tasks[2].reference).unwrap();
    done(&mut s, &tasks[1].reference, Status::Archived);
    let p = s.project_plans(project).unwrap().remove(0);
    assert!(p.cards[2].is_none());
    assert_eq!((p.done(), p.finished()), ((2, 2), true));

    // A plan with no card left is not in the list.
    for t in &tasks[..2] {
        s.delete_task(&Actor::Human, &t.reference).unwrap();
    }
    assert!(s.project_plans(project).unwrap().is_empty());
}

#[test]
fn a_plan_continues_its_conversation() {
    use kartaro_core::config::RunMode;
    use kartaro_core::session::{self, Stores};
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    let id = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("pi")).unwrap().id;
    let dir = std::env::temp_dir().join(format!("kartaro-plan-session-{}", std::process::id()));
    let mut stores = Stores::from_env();
    stores.pi = dir.clone();
    let owner = SessionOwner::Plan(id);
    let prepare = |s: &mut Service, resume| {
        session::prepare(s, owner, "pi", "pi {prompt}", RunMode::Kartaro, std::path::Path::new("/"), resume, None)
    };
    assert!(prepare(&mut s, true).is_err());
    let command = prepare(&mut s, false).unwrap();
    let open = s.unfinished_sessions().unwrap().remove(0);
    assert_eq!(open.owner, owner);
    std::fs::create_dir_all(dir.join("--api--")).unwrap();
    std::fs::write(dir.join(format!("--api--/1_{}.jsonl", open.session)), "").unwrap();
    session::finish(&mut s, &stores, &open, None).unwrap();
    s.fail_plan(id, "stopped").unwrap();
    assert!(s.plan(id).unwrap().can_continue);
    assert_eq!(prepare(&mut s, true).unwrap(), command);
    // The process runs again.
    assert!(!s.plan(id).unwrap().can_continue);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saves a conversation of `owner` with a cost, as Pi reports it.
fn spend(s: &mut Service, dir: &std::path::Path, owner: SessionOwner, cost: f64) {
    use kartaro_core::session::{self, Stores};
    let mode = kartaro_core::config::RunMode::Kartaro;
    session::prepare(s, owner, "pi", "pi {prompt}", mode, std::path::Path::new("/"), false, None).unwrap();
    let open = s.last_session(owner).unwrap().unwrap();
    let mut stores = Stores::from_env();
    stores.pi = dir.to_path_buf();
    std::fs::create_dir_all(dir.join("--api--")).unwrap();
    let line = format!(r#"{{"message":{{"usage":{{"input":8,"output":3,"cost":{{"total":{cost}}}}}}}}}"#);
    std::fs::write(dir.join(format!("--api--/1_{}.jsonl", open.session)), line).unwrap();
    session::finish(s, &stores, &open, None).unwrap();
}

#[test]
fn the_costs_of_a_project() {
    use kartaro_core::schedule::{local_date, local_zone};
    let dir = std::env::temp_dir().join(format!("kartaro-costs-{}", std::process::id()));
    let mut s = Service::open_in_memory().unwrap();
    for key in ["api", "web"] {
        s.create_project(key, key).unwrap();
    }
    let new = |title: &str| NewTask { title: title.into(), ..Default::default() };
    let cheap = s.create_task(&Actor::Human, "api", new("cheap")).unwrap();
    let dear = s.create_task(&Actor::Human, "api", new("dear")).unwrap();
    let other = s.create_task(&Actor::Human, "web", new("other")).unwrap();
    let plan = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("pi")).unwrap().id;
    let tz = local_zone();
    assert_eq!(s.project_costs("api", None, &tz).unwrap(), ProjectCosts::default());
    spend(&mut s, &dir, SessionOwner::Task(cheap.id), 0.25);
    spend(&mut s, &dir, SessionOwner::Task(dear.id), 0.5);
    spend(&mut s, &dir, SessionOwner::Task(dear.id), 0.5);
    spend(&mut s, &dir, SessionOwner::Plan(plan), 2.);
    spend(&mut s, &dir, SessionOwner::Task(other.id), 8.);

    let costs = s.project_costs("api", None, &tz).unwrap();
    assert_eq!((costs.total.cost, costs.total.sessions), (Some(3.25), 4));
    let kinds: Vec<_> = costs.kinds.iter().map(|(k, s)| (k.label(), s.cost)).collect();
    assert_eq!(kinds, [("Plans", Some(2.)), ("Run agent", Some(1.25))]);
    let cards: Vec<_> = costs.cards.iter().map(|c| (c.reference.as_str(), c.title.as_str(), c.spent.cost)).collect();
    assert_eq!(cards, [("api#2", "dear", Some(1.)), ("api#1", "cheap", Some(0.25))]);
    assert_eq!((costs.plans[0].id, costs.plans[0].goal.as_str(), costs.plans[0].spent.cost), (plan, "Goal", Some(2.)));
    assert_eq!((costs.agents.len(), costs.agents[0].cards), (1, 2));
    assert_eq!(costs.days.iter().map(|(_, s)| s.sessions).sum::<i64>(), 4);
    assert!(costs.days.last().unwrap().0 <= local_date(now(), &tz));
    assert_eq!(s.project_costs("api", Some(now() + 60), &tz).unwrap(), ProjectCosts::default());
    assert!(s.project_costs("none", None, &tz).is_err());
    assert_eq!(s.card_costs().unwrap()[&dear.id], costs.cards[0].spent);
    assert_eq!(s.task_detail("api#2").unwrap().total_spent, costs.cards[0].spent);

    // The cost stays in the project after the card goes away.
    s.delete_task(&Actor::Human, "api#2").unwrap();
    let after = s.project_costs("api", None, &tz).unwrap();
    assert_eq!((after.total, after.cards.len()), (costs.total, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cost_of_a_plan_includes_its_planner() {
    let dir = std::env::temp_dir().join(format!("kartaro-plan-spent-{}", std::process::id()));
    let mut s = setup();
    let id = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("pi")).unwrap().id;
    let items = [item("a", &[])];
    s.propose_plan(&agent(), id, None, &items).unwrap();
    spend(&mut s, &dir, SessionOwner::Plan(id), 2.);
    let tasks = s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    spend(&mut s, &dir, SessionOwner::Task(tasks[0].id), 0.5);
    let progress = s.project_plans(tasks[0].project_id).unwrap().remove(0);
    assert_eq!((progress.plan.id, progress.spent.cost, progress.spent.sessions), (id, Some(2.5), 2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn only_the_human_sets_the_plan_budget() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("pi")).unwrap();
    assert_eq!((plan.cost_limit_cents, plan.token_limit), (None, None));
    let items = [item("a", &[])];
    s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    assert!(matches!(s.set_plan_budget(&agent(), plan.id, Some(50), None), Err(Error::Forbidden(_))));
    assert!(matches!(s.set_plan_budget(&Actor::Human, plan.id, Some(-1), None), Err(Error::Invalid(_))));
    let saved = s.set_plan_budget(&Actor::Human, plan.id, Some(50), Some(100)).unwrap();
    assert_eq!((saved.cost_limit_cents, saved.token_limit), (Some(50), Some(100)));
    s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let approved = s.plan(plan.id).unwrap();
    assert_eq!((approved.cost_limit_cents, approved.token_limit), (Some(50), Some(100)));
    let cleared = s.set_plan_budget(&Actor::Human, plan.id, None, None).unwrap();
    assert_eq!((cleared.cost_limit_cents, cleared.token_limit), (None, None));
}

#[test]
fn approval_saves_the_budget_with_the_cards() {
    let mut s = setup();
    let id = s.start_plan(&Actor::Human, "api", "Goal", AgentChoice::of("pi")).unwrap().id;
    let items = [item("a", &[])];
    s.propose_plan(&agent(), id, None, &items).unwrap();
    s.set_plan_budget(&Actor::Human, id, Some(50), None).unwrap();

    let mut invalid = items.clone();
    invalid[0].member = Some(-1);
    assert!(
        s.approve_plan_with_budget(&Actor::Human, id, "", &invalid, (Status::Todo, false), Some((None, Some(100))))
            .is_err()
    );
    let ready = s.plan(id).unwrap();
    assert_eq!((ready.state, ready.cost_limit_cents, ready.token_limit), (PlanState::Ready, Some(50), None));

    s.approve_plan_with_budget(&Actor::Human, id, "", &items, (Status::Todo, false), Some((None, Some(100)))).unwrap();
    let approved = s.plan(id).unwrap();
    assert_eq!(
        (approved.state, approved.cost_limit_cents, approved.token_limit),
        (PlanState::Approved, None, Some(100))
    );
}

#[test]
fn a_new_card_goes_in_an_approved_plan() {
    let mut s = setup();
    let id = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap().id;
    let items = [item("a", &[])];
    s.propose_plan(&agent(), id, None, &items).unwrap();
    assert_eq!(s.add_plan_card(&Actor::Human, id, "b", "").unwrap_err().to_string(), format!("plan {id} is ready"));
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, true).unwrap();
    assert!(s.plan(id).unwrap().same_agent);
    assert!(s.add_plan_card(&agent(), id, "b", "").is_err());
    let task = s.add_plan_card(&Actor::Human, id, "b", "text").unwrap();
    assert_eq!((task.status, task.description.as_str()), (Status::Todo, "text"));
    let context = s.task_detail(&task.reference).unwrap().plan.unwrap();
    assert_eq!((context.position, context.total, context.branch), (2, 2, None));
    let progress = s.project_plans(task.project_id).unwrap().remove(0);
    assert_eq!(progress.cards.iter().flatten().count(), 2);
    assert_eq!(progress.merge, None);
}

#[test]
fn the_human_archives_and_unarchives_an_approved_plan() {
    let mut s = setup();
    let project = s.project("api").unwrap().id;
    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap();
    let items = [item("todo", &[]), item("doing", &[]), item("done", &[]), item("archived", &[])];
    s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    let cards = s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let other = s.create_task(&Actor::Human, "api", NewTask { title: "other".into(), ..Default::default() }).unwrap();
    for (card, status) in cards[1..].iter().zip([Status::Doing, Status::Done, Status::Archived]) {
        let up = TaskUpdate { status: Some(status), ..Default::default() };
        s.update_task(&Actor::Human, &card.reference, up).unwrap();
    }
    let statuses = |s: &Service| -> Vec<Status> {
        cards.iter().map(|c| s.task_detail(&c.reference).unwrap().task.status).collect()
    };

    assert!(matches!(s.archive_plan(&agent(), plan.id), Err(Error::Forbidden(_))));
    assert!(matches!(s.unarchive_plan(&Actor::Human, plan.id), Err(Error::Invalid(_))));
    s.archive_plan(&Actor::Human, plan.id).unwrap();
    assert_eq!(statuses(&s), [Status::Archived; 4]);
    assert_eq!(s.task_detail(&other.reference).unwrap().task.status, other.status);
    let list = s.project_plans(project).unwrap();
    assert_eq!((list.len(), list[0].plan.archived, list[0].plan.state), (1, true, PlanState::Approved));
    assert!(matches!(s.archive_plan(&Actor::Human, plan.id), Err(Error::Invalid(_))));
    let refused = s.add_plan_card(&Actor::Human, plan.id, "new", "").unwrap_err();
    assert_eq!(refused.to_string(), format!("plan {} is archived", plan.id));

    assert!(matches!(s.unarchive_plan(&agent(), plan.id), Err(Error::Forbidden(_))));
    s.unarchive_plan(&Actor::Human, plan.id).unwrap();
    assert!(!s.plan(plan.id).unwrap().archived);
    assert_eq!(statuses(&s), [Status::Archived; 4]);
}

#[test]
fn a_plan_that_is_not_approved_has_no_archive() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap();
    s.propose_plan(&agent(), plan.id, None, &[item("a", &[])]).unwrap();
    assert!(matches!(s.archive_plan(&Actor::Human, plan.id), Err(Error::Invalid(_))));
    s.discard_plan(&Actor::Human, plan.id).unwrap();
    assert!(matches!(s.archive_plan(&Actor::Human, plan.id), Err(Error::Invalid(_))));
    assert!(!s.plan(plan.id).unwrap().archived);
}

#[test]
fn the_search_finds_a_plan_by_number_and_text() {
    let mut s = setup();
    let project = s.project("api").unwrap().id;
    let plan = s.start_plan(&Actor::Human, "api", "Add a Login", AgentChoice::of("claude")).unwrap();
    let items = [item("Session table", &[])];
    s.propose_plan(&agent(), plan.id, Some("Use cookies"), &items).unwrap();
    let id = plan.id;
    let found = |s: &Service, query: &str| s.project_plans(project).unwrap()[0].matches(query);

    // A draft has no card: the title of the item counts.
    assert!(found(&s, "session"));
    let cards = s.approve_plan(&Actor::Human, id, "Use cookies", &items, Status::Todo, false).unwrap();
    let up = TaskUpdate { title: Some("Token store".into()), ..Default::default() };
    s.update_task(&Actor::Human, &cards[0].reference, up).unwrap();
    for query in ["", "  ", &id.to_string(), &format!("#{id}"), "LOGIN", "cookies", " token ", "store add cookies"] {
        assert!(found(&s, query), "{query}");
    }
    for query in [&format!("#{}", id + 1), "session", "login missing"] {
        assert!(!found(&s, query), "{query}");
    }
}

/// A plan with one card for each title. The human approved it.
fn approved(s: &mut Service, titles: &[&str]) -> (i64, Vec<Task>) {
    let id = s.start_plan(&Actor::Human, "api", titles[0], AgentChoice::of("claude")).unwrap().id;
    (id, approve(s, id, titles))
}

fn approve(s: &mut Service, id: i64, titles: &[&str]) -> Vec<Task> {
    let items: Vec<PlanItem> = titles.iter().map(|t| item(t, &[])).collect();
    s.propose_plan(&agent(), id, None, &items).unwrap();
    s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap()
}

fn set_status(s: &mut Service, reference: &str, status: Status) {
    s.update_task(&Actor::Human, reference, TaskUpdate { status: Some(status), ..Default::default() }).unwrap();
}

#[test]
fn a_plan_waits_until_the_other_plans_finish() {
    let mut s = setup();
    let project = s.project("api").unwrap().id;
    let draft = s.start_plan(&Actor::Human, "api", "first", AgentChoice::of("claude")).unwrap().id;
    let (other, other_cards) = approved(&mut s, &["other"]);
    let next = s.start_plan(&Actor::Human, "api", "next", AgentChoice::of("claude")).unwrap().id;
    assert!(matches!(s.set_plan_waits(&agent(), next, &[draft]), Err(Error::Forbidden(_))));
    // The selection of a draft holds its cards from their start.
    let plan = s.set_plan_waits(&Actor::Human, next, &[other, draft, draft]).unwrap();
    assert_eq!(plan.waits_on, [PlanWait { id: draft, open: true }, PlanWait { id: other, open: true }]);
    assert_eq!(plan.held_by(), Some(format!("#{draft}, #{other}")));
    let card = approve(&mut s, next, &["b"]).remove(0);
    assert!(card.waiting);
    assert_eq!(card.waits_on_plans, [draft, other]);

    set_status(&mut s, &other_cards[0].reference, Status::Done);
    assert_eq!(s.linked_tasks(other_cards[0].id).unwrap(), [card.id]);
    assert_eq!(s.task(&card.reference).unwrap().waits_on_plans, [draft]);
    assert!(s.next_task("claude", project, "").unwrap().is_none());
    // A write that also changes `waits_on` keeps the rule.
    let up = TaskUpdate { status: Some(Status::Doing), waits_on: Some(vec![]), ..Default::default() };
    let error = s.update_task(&agent(), &card.reference, up).unwrap_err().to_string();
    assert_eq!(error, format!("{} waits on plan #{draft}", card.reference));

    let first = approve(&mut s, draft, &["a", "deleted"]);
    set_status(&mut s, &first[0].reference, Status::Done);
    assert_eq!(s.list_tasks(Some(project), "is:waiting", None).unwrap().len(), 1);
    s.delete_task(&Actor::Human, &first[1].reference).unwrap();
    assert!(!s.task(&card.reference).unwrap().waiting);
    assert_eq!(s.plan(next).unwrap().held_by(), None);
    // A new card in the finished plan holds the other plan again. The archive frees it.
    s.add_plan_card(&Actor::Human, draft, "fix", "").unwrap();
    assert!(s.task(&card.reference).unwrap().waiting);
    s.archive_plan(&Actor::Human, draft).unwrap();
    assert_eq!(s.next_task("claude", project, "").unwrap().unwrap().reference, card.reference);
}

#[test]
fn a_discarded_plan_holds_no_plan() {
    let mut s = setup();
    let draft = s.start_plan(&Actor::Human, "api", "a", AgentChoice::of("claude")).unwrap().id;
    let (next, cards) = approved(&mut s, &["b"]);
    s.set_plan_waits(&Actor::Human, next, &[draft]).unwrap();
    assert!(s.task(&cards[0].reference).unwrap().waiting);
    s.discard_plan(&Actor::Human, draft).unwrap();
    assert!(!s.task(&cards[0].reference).unwrap().waiting);
    assert!(s.plan(next).unwrap().waits_on.is_empty());
    let mut error = |id, waits: &[i64]| s.set_plan_waits(&Actor::Human, id, waits).unwrap_err().to_string();
    assert_eq!(error(next, &[draft]), format!("plan {draft} is discarded"));
    assert_eq!(error(draft, &[next]), format!("plan {draft} is discarded"));
    assert_eq!(error(next, &[next]), "a plan cannot wait on itself");
    assert_eq!(error(next, &[99]), "no plan 99");
    s.create_project("web", "Web").unwrap();
    let web = s.start_plan(&Actor::Human, "web", "w", AgentChoice::of("claude")).unwrap().id;
    let text = s.set_plan_waits(&Actor::Human, next, &[web]).unwrap_err().to_string();
    assert_eq!(text, format!("plan {web} is in another project"));
    s.archive_plan(&Actor::Human, next).unwrap();
    let text = s.set_plan_waits(&Actor::Human, next, &[]).unwrap_err().to_string();
    assert_eq!(text, format!("plan {next} is archived"));
}

#[test]
fn plans_and_cards_cannot_wait_in_a_cycle() {
    let mut s = setup();
    let (a, a_cards) = approved(&mut s, &["a"]);
    let (b, b_cards) = approved(&mut s, &["b"]);
    let c = s.start_plan(&Actor::Human, "api", "c", AgentChoice::of("claude")).unwrap().id;
    s.set_plan_waits(&Actor::Human, b, &[a]).unwrap();
    s.set_plan_waits(&Actor::Human, c, &[b]).unwrap();
    let mut error = |id, wait| s.set_plan_waits(&Actor::Human, id, &[wait]).unwrap_err().to_string();
    assert_eq!(error(a, b), format!("plan {b} already waits on plan {a}"));
    assert_eq!(error(a, c), format!("plan {c} already waits on plan {a}"));

    // A card of the first plan cannot wait on a card of the plan that waits for it.
    let (first, second) = (a_cards[0].reference.clone(), b_cards[0].reference.clone());
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    let text = s.update_task(&Actor::Human, &first, waits(&second)).unwrap_err().to_string();
    assert_eq!(text, format!("plan {a} already waits on {first}"));
    // Also when the card waits first and the plan is selected later.
    s.set_plan_waits(&Actor::Human, b, &[]).unwrap();
    s.update_task(&Actor::Human, &first, waits(&second)).unwrap();
    let text = s.set_plan_waits(&Actor::Human, b, &[a]).unwrap_err().to_string();
    assert_eq!(text, format!("plan {a} already waits on plan {b}"));
    s.set_plan_waits(&Actor::Human, a, &[b]).unwrap();
    // A task out of the plans can wait on both.
    let new = NewTask { title: "x".into(), waits_on: vec![first, second], ..Default::default() };
    s.create_task(&Actor::Human, "api", new).unwrap();
}

fn setup_file(name: &str) -> (Service, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("kartaro-plan-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Service::open(&dir.join("kartaro.db")).unwrap();
    s.create_project("api", "API").unwrap();
    s.set_workflow(&Actor::Human, "api", Workflow { concurrency: Concurrency::Worktree, ..Default::default() })
        .unwrap();
    (s, dir)
}

fn shared_plan(s: &mut Service, titles: &[&str]) -> (i64, Vec<Task>) {
    approved(s, titles)
}

fn insert_plan_merge(dir: &std::path::Path, plan: i64, card: &Task, at: i64) {
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute(
            "INSERT INTO merges (task_id, branch, branch_commit, target, merge_commit, kind, delete_branch, created_at) \
             VALUES (?1, ?2, 'c', 'main', 'm', 'merge', 0, ?3)",
            rusqlite::params![card.id, format!("kartaro/api-plan{plan}"), at],
        )
        .unwrap();
}

#[test]
fn a_dependency_on_a_shared_plan_waits_on_all_its_cards() {
    let (mut s, _dir) = setup_file("shared-expand");
    let (plan, cards) = shared_plan(&mut s, &["a", "b"]);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    // X -> A (plan, A and B), B -> X.
    let x_done = s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    assert!(x_done.waiting);
    let err = s.update_task(&Actor::Human, &cards[1].reference, waits(&x.reference)).unwrap_err();
    let text = err.to_string();
    assert!(text.contains(&x.reference) && text.contains(&cards[1].reference), "{text}");
    assert!(text.contains(&format!("plan {plan}")), "{text}");
    assert!(s.task(&cards[1].reference).unwrap().waits_on.is_empty());

    // An ordinary cycle through two cards outside the plan keeps the old error.
    let y = s.create_task(&Actor::Human, "api", NewTask { title: "y".into(), ..Default::default() }).unwrap();
    s.update_task(&Actor::Human, &y.reference, waits(&x.reference)).unwrap();
    let err = s.update_task(&Actor::Human, &x.reference, waits(&y.reference)).unwrap_err().to_string();
    assert_eq!(err, format!("{} already waits on {}", y.reference, x.reference));

    // X -> A (plan), Y -> X, B -> Y: two cards outside the plan and the plan.
    let err = s.update_task(&Actor::Human, &cards[1].reference, waits(&y.reference)).unwrap_err().to_string();
    assert!(err.contains(&x.reference) && err.contains(&y.reference), "{err}");
    assert!(err.contains(&cards[1].reference) && err.contains(&format!("plan {plan}")), "{err}");
    assert!(s.task(&cards[1].reference).unwrap().waits_on.is_empty());
}

#[test]
fn a_subtask_of_a_shared_plan_cannot_wait_on_its_cards() {
    let (mut s, _dir) = setup_file("shared-parent");
    let (plan, cards) = shared_plan(&mut s, &["a", "b"]);
    let err = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask {
                title: "sub".into(),
                parent: Some(cards[0].reference.clone()),
                waits_on: vec![cards[1].reference.clone()],
                ..Default::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains(&cards[0].reference) && err.contains(&format!("plan {plan}")), "{err}");
    assert_eq!(s.list_tasks(None, "", None).unwrap().len(), 2);

    // The same cycle when an update sets the parent.
    let z = s.create_task(&Actor::Human, "api", NewTask { title: "z".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &z.reference, waits(&cards[1].reference)).unwrap();
    let err = s
        .update_task(
            &Actor::Human,
            &z.reference,
            TaskUpdate { parent: Some(Some(cards[0].reference.clone())), ..Default::default() },
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains(&cards[0].reference) && err.contains(&format!("plan {plan}")), "{err}");
    let after = s.task(&z.reference).unwrap();
    assert_eq!((after.parent, after.waits_on.len()), (None, 1));
}

#[test]
fn a_plain_subtask_parent_cycle_keeps_the_old_error() {
    let (mut s, _dir) = setup_file("parent-old");
    let (_, cards) = shared_plan(&mut s, &["a", "b"]);
    let waits = |refs: &[&str]| TaskUpdate {
        waits_on: Some(refs.iter().map(|r| (*r).to_string()).collect()),
        ..Default::default()
    };
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let y = s.create_task(&Actor::Human, "api", NewTask { title: "y".into(), ..Default::default() }).unwrap();
    s.update_task(&Actor::Human, &x.reference, waits(&[&cards[0].reference, &y.reference])).unwrap();
    let err = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask {
                title: "sub".into(),
                parent: Some(y.reference.clone()),
                waits_on: vec![x.reference.clone()],
                ..Default::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert_eq!(err, format!("{} already waits on api#5", y.reference));
}

#[test]
fn a_cycle_between_two_shared_plans_names_both() {
    let (mut s, _dir) = setup_file("shared-two");
    let (p, a) = shared_plan(&mut s, &["a"]);
    let (q, b) = shared_plan(&mut s, &["b"]);
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &a[0].reference, waits(&b[0].reference)).unwrap();
    let err = s.update_task(&Actor::Human, &b[0].reference, waits(&a[0].reference)).unwrap_err().to_string();
    assert!(err.contains(&a[0].reference) && err.contains(&b[0].reference), "{err}");
    assert!(err.contains(&format!("plan {p}")), "{err}");
    assert!(err.contains(&format!("plan {q}")), "{err}");
}

#[test]
fn a_plan_wait_between_shared_plans_cannot_close_a_cycle() {
    let (mut s, _dir) = setup_file("shared-plan-wait");
    let (p, a) = shared_plan(&mut s, &["a"]);
    let (q, b) = shared_plan(&mut s, &["b"]);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &b[0].reference, waits(&x.reference)).unwrap();
    s.update_task(&Actor::Human, &x.reference, waits(&a[0].reference)).unwrap();
    let err = s.set_plan_waits(&Actor::Human, p, &[q]).unwrap_err().to_string();
    assert!(err.contains(&format!("plan {q} already waits on plan {p}")), "{err}");
    assert!(err.contains(&format!("plan {p}, plan {q}")), "{err}");
    assert!(err.contains(&b[0].reference) && err.contains(&x.reference) && err.contains(&a[0].reference), "{err}");
    assert!(s.plan(p).unwrap().waits_on.is_empty());
}

#[test]
fn a_cycle_through_a_plan_wait_of_a_shared_plan_names_the_plan() {
    let (mut s, _dir) = setup_file("shared-plan-wait-cycle");
    let (p, a) = shared_plan(&mut s, &["a"]);
    let (q, c) = shared_plan(&mut s, &["c"]);
    s.set_plan_waits(&Actor::Human, p, &[q]).unwrap();
    let t = s.create_task(&Actor::Human, "api", NewTask { title: "t".into(), ..Default::default() }).unwrap();
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &c[0].reference, waits(&x.reference)).unwrap();
    s.update_task(&Actor::Human, &x.reference, waits(&t.reference)).unwrap();
    let err = s.update_task(&Actor::Human, &t.reference, waits(&a[0].reference)).unwrap_err().to_string();
    assert!(err.contains(&format!("plan {p}, plan {q}")), "{err}");
    assert!(
        err.contains(&a[0].reference)
            && err.contains(&c[0].reference)
            && err.contains(&x.reference)
            && err.contains(&t.reference),
        "{err}"
    );
    assert!(s.task(&t.reference).unwrap().waits_on.is_empty());
}

#[test]
fn archiving_a_done_card_with_a_latent_cycle_is_accepted() {
    let (mut s, dir) = setup_file("shared-archive-done");
    let (plan, cards) = shared_plan(&mut s, &["a", "b", "t"]);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &cards[2].reference, waits(&x.reference)).unwrap();
    for card in &cards {
        set_status(&mut s, &card.reference, Status::Done);
    }
    let done_at = cards.iter().map(|c| s.task(&c.reference).unwrap().status_at).max().unwrap();
    insert_plan_merge(&dir, plan, &cards[0], done_at + 1);
    s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    s.update_task(&Actor::Human, &cards[1].reference, TaskUpdate { status: Some(Status::Todo), ..Default::default() })
        .unwrap();
    // The archived card leaves the plan list. The latent path through the plan is not a cycle.
    let archived = s
        .update_task(
            &Actor::Human,
            &cards[2].reference,
            TaskUpdate { status: Some(Status::Archived), ..Default::default() },
        )
        .unwrap();
    assert_eq!(archived.status, Status::Archived);
    assert_eq!(s.task(&cards[1].reference).unwrap().status, Status::Todo);
    assert_eq!(s.task(&x.reference).unwrap().waits_on.len(), 1);
}

#[test]
fn an_approval_that_closes_a_cycle_creates_no_cards() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap();
    s.propose_plan(&agent(), plan.id, None, &[item("ok", &[])]).unwrap();
    let cyclic = [item("a", &[2]), item("b", &[1])];
    let err = s.approve_plan(&Actor::Human, plan.id, "", &cyclic, Status::Todo, false).unwrap_err();
    assert!(err.to_string().contains("cycle"), "{err}");
    assert!(s.list_tasks(None, "", None).unwrap().is_empty());
    assert_eq!(s.plan(plan.id).unwrap().state, PlanState::Ready);
}

#[test]
fn a_plan_in_the_base_branch_does_not_wait_until_new_work() {
    let (mut s, dir) = setup_file("shared-base");
    let (plan, cards) = shared_plan(&mut s, &["a", "b"]);
    set_status(&mut s, &cards[0].reference, Status::Done);
    set_status(&mut s, &cards[1].reference, Status::Done);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    let done_at = [0, 1].map(|i| s.task(&cards[i].reference).unwrap().status_at).into_iter().max().unwrap();
    insert_plan_merge(&dir, plan, &cards[0], done_at + 1);
    // The plan is in the base branch with no new work: the dependency does not close a cycle.
    s.update_task(&Actor::Human, &cards[1].reference, waits(&x.reference)).unwrap();
    // Reopening a card makes new work: the plan counts again and the cycle is refused.
    let err = s
        .update_task(
            &Actor::Human,
            &cards[1].reference,
            TaskUpdate { status: Some(Status::Todo), ..Default::default() },
        )
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains(&format!("plan {plan}")), "{text}");
    assert_eq!(s.task(&cards[1].reference).unwrap().status, Status::Done);
}

#[test]
fn reopening_an_archived_card_of_a_shared_plan_cannot_close_a_cycle() {
    let (mut s, dir) = setup_file("shared-reopen-archived");
    let (plan, cards) = shared_plan(&mut s, &["a", "c"]);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &cards[1].reference, waits(&x.reference)).unwrap();
    set_status(&mut s, &cards[1].reference, Status::Archived);
    set_status(&mut s, &cards[0].reference, Status::Done);
    let done_at = s.task(&cards[0].reference).unwrap().status_at;
    insert_plan_merge(&dir, plan, &cards[0], done_at + 1);
    s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    // The plan is in the base branch. A reopen makes new work and includes the reopened card.
    let err = s
        .update_task(
            &Actor::Human,
            &cards[1].reference,
            TaskUpdate { status: Some(Status::Todo), ..Default::default() },
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains(&cards[1].reference) && err.contains(&x.reference), "{err}");
    assert!(err.contains(&format!("plan {plan}")), "{err}");
    assert_eq!(s.task(&cards[1].reference).unwrap().status, Status::Archived);
    assert_eq!(s.task(&x.reference).unwrap().waits_on.len(), 1);
}

#[test]
fn reopening_a_card_with_a_subtask_cannot_close_a_cycle() {
    let (mut s, dir) = setup_file("shared-reopen-subtask");
    let (plan, cards) = shared_plan(&mut s, &["a"]);
    set_status(&mut s, &cards[0].reference, Status::Done);
    let done_at = s.task(&cards[0].reference).unwrap().status_at;
    insert_plan_merge(&dir, plan, &cards[0], done_at + 1);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    let sub = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask {
                title: "sub".into(),
                parent: Some(cards[0].reference.clone()),
                waits_on: vec![x.reference.clone()],
                ..Default::default()
            },
        )
        .unwrap();
    // A card waits on its subtask: a reopen makes new work and closes the cycle.
    let err = s
        .update_task(
            &Actor::Human,
            &cards[0].reference,
            TaskUpdate { status: Some(Status::Todo), ..Default::default() },
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains(&cards[0].reference) && err.contains(&sub.reference), "{err}");
    assert!(err.contains(&x.reference) && err.contains(&format!("plan {plan}")), "{err}");
    assert_eq!(s.task(&cards[0].reference).unwrap().status, Status::Done);
}

#[test]
fn adding_a_card_to_a_plan_cannot_close_a_cycle() {
    let (mut s, dir) = setup_file("shared-add-card");
    let (plan, cards) = shared_plan(&mut s, &["a"]);
    set_status(&mut s, &cards[0].reference, Status::Done);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    let done_at = s.task(&cards[0].reference).unwrap().status_at;
    insert_plan_merge(&dir, plan, &cards[0], done_at + 1);
    let (other, other_cards) = approved(&mut s, &["b"]);
    s.update_task(&Actor::Human, &other_cards[0].reference, waits(&x.reference)).unwrap();
    s.set_plan_waits(&Actor::Human, plan, &[other]).unwrap();
    // The plan is in the base branch, so its waits do nothing. A new card makes new work, and the
    // card inherits the plan wait: the write closes a cycle and creates no card.
    let err = s.add_plan_card(&Actor::Human, plan, "fix", "").unwrap_err();
    assert!(err.to_string().contains("cycle") || err.to_string().contains("waits on"), "{err}");
    assert_eq!(s.plan(plan).unwrap().items.len(), 1);
    assert_eq!(s.list_tasks(None, "", None).unwrap().len(), 3);
}

#[test]
fn a_plan_without_a_shared_branch_keeps_the_old_dependency_rule() {
    let mut s = setup();
    let (_, cards) = approved(&mut s, &["a", "b"]);
    let x = s.create_task(&Actor::Human, "api", NewTask { title: "x".into(), ..Default::default() }).unwrap();
    let waits = |on: &str| TaskUpdate { waits_on: Some(vec![on.into()]), ..Default::default() };
    s.update_task(&Actor::Human, &x.reference, waits(&cards[0].reference)).unwrap();
    // Without the shared branch, X waits only A, not B.
    s.update_task(&Actor::Human, &cards[1].reference, waits(&x.reference)).unwrap();
}

#[test]
fn a_plan_is_finished_when_a_card_is_done_and_none_is_open() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["a", "b"]);
    set_status(&mut s, &cards[0].reference, Status::Archived);
    assert!(s.finished_plans().unwrap().is_empty());
    set_status(&mut s, &cards[1].reference, Status::Archived);
    assert!(s.finished_plans().unwrap().is_empty(), "no card is done");
    set_status(&mut s, &cards[1].reference, Status::Done);
    let mut plan = FinishedPlan { id, project: "api".into(), goal: "a".into(), cards: 2, archived: false };
    assert_eq!(s.finished_plans().unwrap(), [plan.clone()]);
    s.archive_project("api", true).unwrap();
    plan.archived = true;
    assert_eq!(s.finished_plans().unwrap(), [plan]);
}

#[test]
fn the_timelines_come_from_the_history_of_the_cards() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "Add login", AgentChoice::of("claude")).unwrap();
    s.create_task(&Actor::Human, "api", NewTask { title: "by hand".into(), ..Default::default() }).unwrap();
    let items = [item("a", &[]), item("b", &[])];
    s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    let tasks = s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let project = tasks[0].project_id;
    for status in [Status::Doing, Status::Review, Status::Done] {
        let update = TaskUpdate { status: Some(status), ..Default::default() };
        s.update_task(&Actor::Human, &tasks[0].reference, update).unwrap();
    }

    let lines = s.plan_timelines(project).unwrap();
    assert_eq!(lines.len(), 2, "a card with no plan has no timeline");
    let first = &lines[&tasks[0].id];
    assert_eq!(first.spans.iter().map(|s| s.status).collect::<Vec<_>>(), [Status::Doing, Status::Review]);
    assert!(first.delivered && first.finished && first.end.is_some());
    assert!(lines[&tasks[1].id].spans.is_empty());
    assert_eq!(kartaro_core::timeline::milestone(lines.values()), None);
}

#[test]
fn one_card_has_the_timeline_of_its_history() {
    let mut s = setup();
    let new = NewTask { title: "by hand".into(), ..Default::default() };
    let card = s.create_task(&Actor::Human, "api", new).unwrap();
    // A card that did not start has no phases.
    assert!(s.card_timeline(card.id).unwrap().spans.is_empty());

    // It comes back from the review one time.
    for status in [Status::Doing, Status::Review, Status::Doing, Status::Review, Status::Done] {
        set_status(&mut s, &card.reference, status);
    }
    let line = s.card_timeline(card.id).unwrap();
    let phases: Vec<_> = line.spans.iter().map(|s| s.status).collect();
    assert_eq!(phases, [Status::Doing, Status::Review, Status::Doing, Status::Review]);
    assert!(line.delivered && line.task_id == card.id && line.end.is_some());
    assert!(s.plan_timelines(card.project_id).unwrap().is_empty());

    // A card of a plan has the same timeline as on the chart of its plan.
    let (_, cards) = approved(&mut s, &["a", "b"]);
    set_status(&mut s, &cards[0].reference, Status::Doing);
    let lines = s.plan_timelines(cards[0].project_id).unwrap();
    for planned in &cards {
        assert_eq!(s.card_timeline(planned.id).unwrap(), lines[&planned.id]);
    }

    assert!(matches!(s.card_timeline(9999), Err(Error::NotFound(_))));
}

#[test]
fn the_roadmap_has_the_approved_plans_that_started_with_the_latest_start_first() {
    let mut s = setup();
    let approve = |s: &mut Service, goal: &str| {
        let plan = s.start_plan(&Actor::Human, "api", goal, AgentChoice::of("claude")).unwrap();
        let items = [item("a", &[])];
        s.propose_plan(&agent(), plan.id, None, &items).unwrap();
        (plan.id, s.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap().remove(0))
    };
    let (old, first) = approve(&mut s, "old");
    let (new, second) = approve(&mut s, "new");
    approve(&mut s, "not started");
    s.start_plan(&Actor::Human, "api", "draft", AgentChoice::of("claude")).unwrap();
    for card in [&first, &second] {
        let update = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
        s.update_task(&Actor::Human, &card.reference, update).unwrap();
    }
    s.archive_plan(&Actor::Human, old).unwrap();

    let plans = s.project_plans(first.project_id).unwrap();
    let lines = s.plan_timelines(first.project_id).unwrap();
    let rows = kartaro_core::timeline::roadmap(&plans, &lines);
    assert_eq!(rows.iter().map(|(p, _)| p.plan.id).collect::<Vec<_>>(), [new, old]);
    assert!(rows[0].1.to.is_none() && rows[1].0.plan.archived);
}

fn member(s: &mut Service, name: &str, use_for: &str) -> i64 {
    let choice = AgentChoice { model: "opus".into(), ..AgentChoice::of("claude") };
    let draft = MemberDraft {
        name: name.into(),
        use_for: use_for.into(),
        choice,
        guideline: "Secret guideline.".into(),
        ..Default::default()
    };
    s.create_member(&Actor::Human, "api", draft).unwrap()
}

fn suggested(title: &str, member: i64) -> PlanItem {
    PlanItem { member: Some(member), ..item(title, &[]) }
}

#[test]
fn the_instructions_of_a_plan_list_the_team() {
    let mut s = setup();
    let plan = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap();
    let without = prompt(PromptKind::Plan.builtin(), &plan, "");
    assert_eq!(s.plan_instructions(&plan).unwrap(), without);

    let ana = member(&mut s, "Ana", "database work");
    s.add_member_note(&Actor::Human, ana, "Secret note.").unwrap();
    let with = s.plan_instructions(&plan).unwrap();
    assert!(
        with.starts_with(&without) && with.ends_with("\n- Ana: database work (CLI: claude, model: opus)"),
        "{with}"
    );
    assert!(!with.contains("Secret"), "{with}");
    let changes = s.plan_prompt(&Default::default(), PromptKind::PlanChanges, &plan).unwrap();
    assert!(!changes.contains("Ana"), "{changes}");
    // A prompt that the user changed gets the list too.
    let mut config = kartaro_core::config::Config::default();
    config.prompts.insert(PromptKind::Plan.as_str().into(), "My plan {plan}".into());
    let own = s.plan_prompt(&config, PromptKind::Plan, &plan).unwrap();
    assert!(own.starts_with("My plan") && own.contains("- Ana"), "{own}");

    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(s.plan_instructions(&plan).unwrap(), without);
}

#[test]
fn a_plan_suggests_members_and_the_approval_keeps_them() {
    let mut s = setup();
    let ana = member(&mut s, "Ana", "");
    let bia = member(&mut s, "Bia", "");
    let plan = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap();
    assert_eq!(s.plan_member(plan.id, " ana ").unwrap(), ana);
    let error = s.plan_member(plan.id, "Zed").unwrap_err().to_string();
    assert!(error.contains("The members are: Ana, Bia"), "{error}");

    s.create_project("web", "Web").unwrap();
    let web = s.start_plan(&Actor::Human, "web", "goal", AgentChoice::of("claude")).unwrap();
    assert!(s.propose_plan(&agent(), web.id, None, &[suggested("a", ana)]).is_err());
    assert!(s.plan_member(web.id, "Ana").unwrap_err().to_string().contains("no team"));

    let items = vec![suggested("a", ana), suggested("b", bia), item("c", &[])];
    let ready = s.propose_plan(&agent(), plan.id, None, &items).unwrap();
    // The change of the member by the human is a change of the card.
    let mut draft = ready.agent_draft();
    assert!(!draft.edited(&ready, 0));
    draft.items[0].item.member = Some(bia);
    assert!(draft.edited(&ready, 0) && ready.has_news(&draft));

    s.archive_member(&Actor::Human, bia).unwrap();
    let approved = [suggested("a", ana), suggested("b", bia), item("c", &[])];
    let tasks = s.approve_plan(&Actor::Human, plan.id, "", &approved, Status::Todo, false).unwrap();
    let members: Vec<Option<i64>> = tasks.iter().map(|t| t.agent.as_ref().and_then(|a| a.member)).collect();
    assert_eq!(members, [Some(ana), None, None]);
    assert!(tasks[1].agent.is_none());
}

#[test]
fn a_member_makes_a_plan_with_its_preset() {
    let mut s = setup();
    let ana = member(&mut s, "Ana", "");
    let choice = AgentChoice { member: Some(ana), ..Default::default() };
    let plan = s.start_plan(&Actor::Human, "api", "goal", choice.clone()).unwrap();
    assert_eq!(
        (plan.choice.agent.as_str(), plan.choice.model.as_str(), plan.choice.member),
        ("claude", "opus", Some(ana))
    );
    s.create_project("web", "Web").unwrap();
    assert!(s.start_plan(&Actor::Human, "web", "goal", choice.clone()).is_err());
    s.archive_member(&Actor::Human, ana).unwrap();
    assert!(s.start_plan(&Actor::Human, "api", "goal", choice).is_err());
}

fn named(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn a_plan_suggests_reviewers_and_the_approval_keeps_them() {
    let mut s = setup();
    let mut wf = s.workflow("api").unwrap();
    wf.extra_reviewers = vec![Reviewer { name: "Security".into(), ..Default::default() }];
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let ana = member(&mut s, "Ana", "");
    let twin = member(&mut s, "security", "");
    let plan = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap();
    let prompt = s.plan_instructions(&plan).unwrap();
    assert!(prompt.contains("is off): Reviewer, Security."), "{prompt}");

    let choose = |names: &[&str]| s.plan_reviewers(plan.id, &named(names)).unwrap();
    let all = choose(&["security", "REVIEWER", " ana "]);
    assert_eq!(all, CardReviewers { project: None, members: vec![ana] });
    // The reviewer of the project wins over the member with the same name.
    assert_eq!(choose(&["Security"]), CardReviewers { project: Some(vec![1]), members: Vec::new() });
    let nobody = choose(&[]);
    assert!(nobody.is_nobody());
    let error = s.plan_reviewers(plan.id, &named(&["Zed"])).unwrap_err().to_string();
    assert!(error.contains("The reviewers are: Reviewer, Security, Ana, security"), "{error}");

    let with = |title: &str, reviewers| PlanItem { reviewers, ..item(title, &[]) };
    let foreign = Some(CardReviewers { project: Some(vec![9]), members: Vec::new() });
    assert!(s.propose_plan(&agent(), plan.id, None, &[with("a", foreign)]).is_err());
    let items = [with("a", Some(all)), with("b", Some(nobody.clone())), with("c", None)];
    let ready = s.propose_plan(&agent(), plan.id, None, &items).unwrap();

    // The choice of the human is a change of the draft.
    let mut draft = ready.draft();
    let chosen = Some(CardReviewers { project: Some(Vec::new()), members: vec![ana, twin] });
    draft.items[2].item.reviewers = chosen.clone();
    let saved = s.save_draft(&Actor::Human, plan.id, Some(&draft)).unwrap();
    assert!(saved.draft().edited(&saved, 2) && !saved.draft().edited(&saved, 0));

    s.archive_member(&Actor::Human, ana).unwrap();
    let tasks = s.approve_plan(&Actor::Human, plan.id, "", &saved.draft().selected(), Status::Todo, false).unwrap();
    let choices: Vec<_> = tasks.into_iter().map(|t| t.reviewers).collect();
    assert_eq!(choices, [items[0].reviewers.clone(), Some(nobody), chosen]);
}

#[test]
fn plan_reviewers_keep_explicit_choices_and_follow_the_project() {
    let (mut s, dir) = setup_file("plan-reviewers");
    let mut wf = s.workflow("api").unwrap();
    wf.review.enabled = true;
    wf.review_name = "Reviewer".into();
    wf.extra_reviewers = vec![Reviewer { name: "Security".into(), ..Default::default() }];
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let plan = s.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap();
    assert_eq!(plan.reviewers, None);
    assert_eq!(s.plan_review_state(plan.id).unwrap(), PlanReviewState::NoReview);

    let choice = s.plan_reviewers(plan.id, &named(&["Reviewer", "Security"])).unwrap();
    let saved = s.set_plan_reviewers(&Actor::Human, plan.id, Some(&choice)).unwrap();
    assert_eq!(saved.reviewers, Some(choice.clone()));
    assert_eq!(s.plan(plan.id).unwrap().reviewers, Some(choice));

    let cleared = s.set_plan_reviewers(&Actor::Human, plan.id, None).unwrap();
    assert_eq!(cleared.reviewers, None);
    let nobody = s.plan_reviewers(plan.id, &[]).unwrap();
    assert!(nobody.is_nobody());
    assert_eq!(s.set_plan_reviewers(&Actor::Human, plan.id, Some(&nobody)).unwrap().reviewers, Some(nobody));

    assert!(matches!(s.set_plan_reviewers(&agent(), plan.id, None), Err(Error::Forbidden(_))));
    let foreign = CardReviewers { project: Some(vec![99]), members: Vec::new() };
    assert!(s.set_plan_reviewers(&Actor::Human, plan.id, Some(&foreign)).is_err());

    let many: Vec<i64> = (0..9)
        .map(|i| {
            let draft = MemberDraft { name: format!("M{i}"), choice: AgentChoice::of("claude"), ..Default::default() };
            s.create_member(&Actor::Human, "api", draft).unwrap()
        })
        .collect();
    let nine = CardReviewers { project: Some(Vec::new()), members: many };
    let error = s.set_plan_reviewers(&Actor::Human, plan.id, Some(&nine)).unwrap_err().to_string();
    assert!(error.contains("at most 8 reviewers"), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_plan_review_card_is_not_a_card_or_a_finished_card() {
    let (mut s, dir) = setup_file("plan-review-card");
    let (id, cards) = shared_plan(&mut s, &["a"]);
    set_status(&mut s, &cards[0].reference, Status::Done);
    let review =
        s.create_task(&Actor::Human, "api", NewTask { title: "Review the plan".into(), ..Default::default() }).unwrap();
    rusqlite::Connection::open(dir.join("kartaro.db"))
        .unwrap()
        .execute(
            "UPDATE tasks SET plan_id = ?1, plan_item = NULL, plan_review = 1 WHERE id = ?2",
            rusqlite::params![id, review.id],
        )
        .unwrap();
    let listed = s.finished_plans().unwrap();
    assert_eq!(listed, [FinishedPlan { id, project: "api".into(), goal: "a".into(), cards: 1, archived: false }]);
    let project = s.project("api").unwrap().id;
    let progress = s.project_plans(project).unwrap();
    assert_eq!(progress[0].cards.len(), 1);
    assert!(progress[0].cards[0].as_ref().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn approved_plans_returns_only_the_approved_plans_that_are_not_archived() {
    let mut s = setup();
    let (kept, _) = approved(&mut s, &["kept"]);
    let (archived, _) = approved(&mut s, &["archived"]);
    s.archive_plan(&Actor::Human, archived).unwrap();
    let draft = s.start_plan(&Actor::Human, "api", "draft", AgentChoice::of("claude")).unwrap().id;
    let ids: Vec<i64> = s.approved_plans().unwrap().iter().map(|p| p.id).collect();
    assert_eq!(ids, [kept]);
    assert!(!ids.contains(&draft));
    // A plan of an archived project does not show.
    s.archive_project("api", true).unwrap();
    assert!(s.approved_plans().unwrap().is_empty());
}

fn change_card(task: &Task, card: PlanChangeCard) -> PlanChangeOp {
    PlanChangeOp::Change { reference: task.reference.clone(), card }
}

fn remove_card(task: &Task) -> PlanChangeOp {
    PlanChangeOp::Remove { reference: task.reference.clone() }
}

fn create_card(title: &str) -> PlanChangeOp {
    PlanChangeOp::Create { card: PlanChangeCard { title: title.into(), ..Default::default() } }
}

#[test]
fn plan_change_applies_all_operations_and_keeps_positions() {
    let mut s = setup();
    let ana = member(&mut s, "Ana", "");
    let (id, cards) = approved(&mut s, &["Remove", "Change", "Keep"]);
    set_status(&mut s, &cards[1].reference, Status::Backlog);
    s.update_task(
        &Actor::Human,
        &cards[1].reference,
        TaskUpdate { waits_on: Some(vec![cards[0].reference.clone()]), ..Default::default() },
    )
    .unwrap();
    let reviewers = CardReviewers { project: Some(vec![]), members: vec![] };
    let ops = [
        remove_card(&cards[0]),
        change_card(
            &cards[1],
            PlanChangeCard {
                title: "Changed".into(),
                description: "New text".into(),
                steps: vec!["Check it".into()],
                tags: vec!["API".into()],
                priority: Some(0),
                waits_on: vec![PlanChangeDependency::New(1)],
                member: Some(ana),
                reviewers: Some(reviewers.clone()),
            },
        ),
        PlanChangeOp::Create {
            card: PlanChangeCard {
                title: "New".into(),
                waits_on: vec![PlanChangeDependency::Card(cards[2].reference.clone())],
                ..Default::default()
            },
        },
    ];
    let sent = s.propose_plan_change(&agent(), id, None, "Update the design", &ops).unwrap();
    assert_eq!(sent.before[&cards[0].reference].title, "Remove");
    assert_eq!(sent.before[&cards[1].reference].title, "Change");
    assert_eq!(s.plan_change(id).unwrap().unwrap(), sent);
    assert_eq!(s.task(&cards[0].reference).unwrap().status, Status::Todo);
    assert!(s.task("api#4").is_err());
    s.approve_plan_change(&Actor::Human, id, sent.revision, "Use this design").unwrap();
    let removed = s.task(&cards[0].reference).unwrap();
    assert_eq!((removed.status, removed.plan), (Status::Archived, None));
    let changed = s.task(&cards[1].reference).unwrap();
    assert_eq!(
        (changed.status, changed.title.as_str(), changed.description.as_str()),
        (Status::Backlog, "Changed", "New text")
    );
    assert_eq!(changed.steps, [Step { text: "Check it".into(), done: false }]);
    assert_eq!(changed.tags, ["api"]);
    assert_eq!(changed.priority, Some(0));
    assert_eq!(changed.waits_on, ["api#4"]);
    assert_eq!(changed.agent.unwrap().member, Some(ana));
    assert_eq!(changed.reviewers, Some(reviewers));
    assert_eq!(s.task("api#4").unwrap().waits_on, [cards[2].reference.clone()]);
    let plan = s.plan(id).unwrap();
    assert_eq!(plan.state, PlanState::Approved);
    assert_eq!(plan.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Changed", "Keep", "New"]);
    assert_eq!(plan.items[0].waits_on, [3]);
    assert_eq!(plan.items[2].waits_on, [2]);
    let detail = s.task_detail(&cards[2].reference).unwrap();
    assert_eq!(detail.plan.unwrap().position, 2);
    let answered = s.plan_change(id).unwrap().unwrap();
    assert_eq!(answered.state, PlanChangeState::Approved);
    assert_eq!(answered.comment, "Use this design");
}

#[test]
fn plan_ops_change_only_their_fields_and_keep_the_card_numbers() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["A", "B"]);
    let up = TaskUpdate {
        description: Some("Text".into()),
        priority: Some(Some(1)),
        waits_on: Some(vec![cards[0].reference.clone()]),
        ..Default::default()
    };
    s.update_task(&Actor::Human, &cards[1].reference, up).unwrap();
    let numbers: Vec<i64> = s.plan(id).unwrap().items.iter().map(|i| i.id).collect();
    let change = PlanOp { card: Some(numbers[1]), title: Some("B2".into()), ..Default::default() };
    let add = PlanOp { title: Some("C".into()), ..Default::default() };
    let sent = s.propose_plan_ops(&agent(), id, None, "Rename", &[change, add]).unwrap();
    s.approve_plan_change(&Actor::Human, id, sent.revision, "ok").unwrap();
    let b = s.task(&cards[1].reference).unwrap();
    assert_eq!((b.title.as_str(), b.description.as_str(), b.priority), ("B2", "Text", Some(1)));
    assert_eq!(b.waits_on, [cards[0].reference.clone()]);
    let after: Vec<i64> = s.plan(id).unwrap().items.iter().map(|i| i.id).collect();
    assert_eq!(after[..2], numbers[..]);
    assert!(!numbers.contains(&after[2]));

    // An empty value clears.
    let clear = PlanOp {
        card: Some(numbers[1]),
        description: Some(String::new()),
        priority: Some(None),
        waits_on: Some(vec![]),
        ..Default::default()
    };
    let sent = s.propose_plan_ops(&agent(), id, None, "Clear", &[clear]).unwrap();
    s.approve_plan_change(&Actor::Human, id, sent.revision, "ok").unwrap();
    let b = s.task(&cards[1].reference).unwrap();
    assert_eq!((b.description.as_str(), b.priority, b.waits_on.len()), ("", None, 0));

    let remove = PlanOp { card: Some(numbers[0]), remove: true, title: Some("x".into()), ..Default::default() };
    let unknown = PlanOp { card: Some(99), ..Default::default() };
    let lost =
        PlanOp { card: Some(numbers[0]), waits_on: Some(vec![PlanDep::New("new:9".into())]), ..Default::default() };
    let no_card = PlanOp { remove: true, ..Default::default() };
    let bad_key = PlanOp { key: Some("a".into()), title: Some("x".into()), ..Default::default() };
    for (op, text) in [
        (remove, "takes only the card"),
        (unknown, "no card 99"),
        (lost, "no new card new:9"),
        (no_card, "`remove` needs a card"),
        (bad_key, "must start with new:"),
    ] {
        let e = s.propose_plan_ops(&agent(), id, None, "Bad", &[op]).unwrap_err().to_string();
        assert!(e.contains(text), "{e}");
    }
}

#[test]
fn a_new_card_never_gets_the_number_of_a_removed_card() {
    let mut s = setup();
    let (id, _) = approved(&mut s, &["A", "B"]);
    let gone = s.plan(id).unwrap().items[1].id;
    let remove = PlanOp { card: Some(gone), remove: true, ..Default::default() };
    let add = PlanOp { title: Some("C".into()), ..Default::default() };
    for op in [remove, add] {
        let sent = s.propose_plan_ops(&agent(), id, None, "Change", &[op]).unwrap();
        s.approve_plan_change(&Actor::Human, id, sent.revision, "ok").unwrap();
    }
    assert_eq!(s.plan(id).unwrap().items[1].id, gone + 1);
    let old = PlanOp { card: Some(gone), title: Some("X".into()), ..Default::default() };
    let e = s.propose_plan_ops(&agent(), id, None, "Old", &[old]).unwrap_err().to_string();
    assert!(e.contains(&format!("no card {gone}")), "{e}");
}

#[test]
fn plan_change_holds_affected_cards_until_refusal() {
    let mut s = setup();
    s.link_repo("api", "https://example.com/example/api", Some(std::path::Path::new("/"))).unwrap();
    let mut wf = s.workflow("api").unwrap();
    wf.work.enabled = true;
    wf.work.choice = AgentChoice::of("claude");
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let (id, cards) = approved(&mut s, &["Remove", "Change", "Keep"]);
    let [a, b, c] = cards.as_slice() else { panic!("expected three cards") };
    let prior = s.run_candidates("api").unwrap();
    let ops = [remove_card(a), change_card(b, PlanChangeCard { title: "New title".into(), ..Default::default() })];
    let sent = s.propose_plan_change(&agent(), id, None, "Change it", &ops).unwrap();
    let candidates = s.run_candidates("api").unwrap();
    for card in [a, b] {
        let held = candidates.iter().find(|c| c.task_id == card.id).unwrap();
        assert!(held.held && held.blocked.as_deref().unwrap().contains("Change it"));
        let task = s.task(&card.reference).unwrap();
        assert!(task.waiting && task.plan_change_hold.unwrap().contains("Change it"));
    }
    assert!(s.claim_run(&prior[0], &Config::default()).unwrap().is_none());
    assert!(candidates.iter().find(|r| r.task_id == c.id).unwrap().blocked.is_none());
    let claimed = s.next_task("one", c.project_id, "").unwrap().unwrap();
    assert_eq!(claimed.id, c.id);
    assert!(s.next_task("one", c.project_id, "").unwrap().is_none());
    s.refuse_plan_change(&Actor::Human, id, sent.revision, "Keep this design").unwrap();
    let task = s.task(&a.reference).unwrap();
    assert!(!task.waiting && task.plan_change_hold.is_none());
    assert!(s.next_task("one", c.project_id, "").unwrap().is_some());
}

#[test]
fn plan_change_rejects_started_cards_even_after_they_return_to_todo() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["Started", "New"]);
    let started = s.next_task("worker", cards[0].project_id, "").unwrap().unwrap();
    let ops = [remove_card(&started)];
    for status in [Status::Review, Status::Todo] {
        set_status(&mut s, &started.reference, status);
        let err = s.propose_plan_change(&agent(), id, None, "Change it", &ops).unwrap_err();
        assert!(err.to_string().contains(&started.reference), "{err}");
    }
    assert!(s.plan_change(id).unwrap().is_none());
    let untouched = &cards[1].reference;
    set_status(&mut s, untouched, Status::Doing);
    set_status(&mut s, untouched, Status::Todo);
    assert!(s.propose_plan_change(&agent(), id, None, "Change it", &[remove_card(&cards[1])]).is_ok());
}

#[test]
fn plan_change_checks_the_final_dependencies_on_submit_and_approval() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["A", "B"]);
    let depend = |ref_: &str| PlanChangeCard {
        title: "Updated".into(),
        waits_on: vec![PlanChangeDependency::Card(ref_.into())],
        ..Default::default()
    };
    let ops =
        [change_card(&cards[0], depend(&cards[1].reference)), change_card(&cards[1], depend(&cards[0].reference))];
    let err = s.propose_plan_change(&agent(), id, None, "Cycle", &ops).unwrap_err().to_string();
    assert!(err.contains("cycle") || err.contains("already waits on"), "{err}");
    let external = s
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "External".into(), waits_on: vec![cards[0].reference.clone()], ..Default::default() },
        )
        .unwrap();
    let ops = [remove_card(&cards[0]), create_card("New")];
    let err = s.propose_plan_change(&agent(), id, None, "Remove A", &ops).unwrap_err().to_string();
    assert!(err.contains(&external.reference) && err.contains(&cards[0].reference), "{err}");
    assert!(s.task("api#4").is_err());
    set_status(&mut s, &external.reference, Status::Done);
    let sent = s.propose_plan_change(&agent(), id, None, "Remove A", &ops).unwrap();
    set_status(&mut s, &external.reference, Status::Todo);
    assert!(s.approve_plan_change(&Actor::Human, id, sent.revision, "OK").is_err());
    assert_eq!(s.plan_change(id).unwrap().unwrap().state, PlanChangeState::Pending);
    assert_eq!(s.task(&cards[0].reference).unwrap().status, Status::Todo);
    assert!(s.task("api#4").is_err());
}

#[test]
fn plan_change_cannot_overwrite_a_human_edit_or_start() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["A", "B"]);
    for task in &cards {
        let ops = [remove_card(task), create_card("New")];
        let sent = s.propose_plan_change(&agent(), id, None, "Change it", &ops).unwrap();
        if task.id == cards[0].id {
            s.update_task(
                &Actor::Human,
                &task.reference,
                TaskUpdate { description: Some("Human edit".into()), ..Default::default() },
            )
            .unwrap();
        } else {
            set_status(&mut s, &task.reference, Status::Doing);
        }
        let err = s.approve_plan_change(&Actor::Human, id, sent.revision, "OK").unwrap_err().to_string();
        assert!(err.contains(&task.reference), "{err}");
        assert!(s.task("api#3").is_err());
    }
}

#[test]
fn plan_change_checks_author_source_revision_and_human_decision() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["Source 1", "Source 2", "Target"]);
    let worker = Actor::agent("worker").unwrap();
    let source = |i: usize| Some(cards[i].reference.as_str());
    let ops = [remove_card(&cards[2])];
    let send = |s: &mut Service, actor: &Actor, source| s.propose_plan_change(actor, id, source, "Change it", &ops);
    assert!(send(&mut s, &Actor::Human, None).is_err());
    assert!(send(&mut s, &worker, None).is_err());
    assert!(send(&mut s, &worker, source(0)).is_err());
    for card in &cards[..2] {
        let claimed = s.next_task(worker.name(), card.project_id, "").unwrap().unwrap();
        assert_eq!(claimed.id, card.id);
    }
    assert!(send(&mut s, &agent(), source(0)).is_err());
    let first = send(&mut s, &worker, source(0)).unwrap();
    assert!(send(&mut s, &worker, source(1)).is_err());
    assert!(send(&mut s, &agent(), None).is_err());
    let second = send(&mut s, &worker, source(0)).unwrap();
    assert_eq!(second.revision, first.revision + 1);
    assert!(s.approve_plan_change(&Actor::Human, id, first.revision, "Old").is_err());
    assert!(s.approve_plan_change(&worker, id, second.revision, "No").is_err());
    assert!(s.refuse_plan_change(&worker, id, second.revision, "No").is_err());
    s.refuse_plan_change(&Actor::Human, id, second.revision, "Keep the target").unwrap();
    let err = send(&mut s, &worker, source(0)).unwrap_err().to_string();
    assert!(err.contains("Keep the target"), "{err}");
    assert!(send(&mut s, &worker, source(1)).is_ok());
    assert!(send(&mut s, &worker, source(0)).unwrap_err().to_string().contains("Keep the target"));
}

#[test]
fn a_human_request_after_refusal_releases_the_source_card() {
    use kartaro_core::PlanChangeRequestState;
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["Source", "Target"]);
    let worker = Actor::agent("worker").unwrap();
    let source = Some(cards[0].reference.as_str());
    s.next_task(worker.name(), cards[0].project_id, "").unwrap().unwrap();
    let send =
        |s: &mut Service| s.propose_plan_change(&worker, id, source, "Remove the target", &[remove_card(&cards[1])]);
    let proposal = send(&mut s).unwrap();
    s.refuse_plan_change(&Actor::Human, id, proposal.revision, "Keep the target").unwrap();
    assert!(send(&mut s).is_err());
    assert!(s.request_plan_change(&worker, id, "Try again").is_err());
    assert!(s.request_plan_change(&Actor::Human, id, " ").is_err());
    let request = s.request_plan_change(&Actor::Human, id, "Try a smaller change").unwrap();
    assert_eq!(request.refusal, "Keep the target");
    assert_eq!(request.state, PlanChangeRequestState::Queued);
    assert_eq!(s.plan_change_request(id).unwrap(), Some(request));
    assert!(s.request_plan_change(&Actor::Human, id, "Try again").is_err());
    assert!(send(&mut s).is_ok());
    assert_eq!(s.plan(id).unwrap().state, PlanState::Approved);
    assert_eq!(s.task(&cards[1].reference).unwrap().status, Status::Todo);
}

#[test]
fn plan_change_holds_the_merge_and_archive_cancels_it() {
    let (mut s, dir) = setup_file("change-merge");
    let (id, cards) = approved(&mut s, &["A"]);
    set_status(&mut s, &cards[0].reference, Status::Done);
    let db = rusqlite::Connection::open(dir.join("kartaro.db")).unwrap();
    db.execute(
        "INSERT INTO plan_merges (plan_id, target, kind, message, branch_commit, approved_by, created_at)
         VALUES (?1, 'main', 'merge', 'Merge the plan', 'abc', 'reviewer', 1)",
        [id],
    )
    .unwrap();
    let queued = || {
        db.query_row("SELECT EXISTS (SELECT 1 FROM plan_merges WHERE plan_id = ?1)", [id], |r| r.get::<_, bool>(0))
            .unwrap()
    };
    let ops = [create_card("New")];
    let sent = s.propose_plan_change(&agent(), id, None, "Do not merge yet", &ops).unwrap();
    assert!(s.can_merge_plan(id).unwrap_err().to_string().contains("pending change proposal"));
    s.refuse_plan_change(&Actor::Human, id, sent.revision, "Merge now").unwrap();
    assert!(s.can_merge_plan(id).unwrap_err().to_string().contains("has no branch"));
    assert!(queued());
    let sent = s.propose_plan_change(&agent(), id, None, "Change it", &ops).unwrap();
    s.approve_plan_change(&Actor::Human, id, sent.revision, "OK").unwrap();
    assert!(!queued());
    s.propose_plan_change(&agent(), id, None, "Another change", &ops).unwrap();
    s.archive_plan(&Actor::Human, id).unwrap();
    assert_eq!(s.plan_change(id).unwrap().unwrap().state, PlanChangeState::Cancelled);
    assert!(s.propose_plan_change(&agent(), id, None, "Change it", &ops).unwrap_err().to_string().contains("archived"));
    s.unarchive_plan(&Actor::Human, id).unwrap();
    assert_eq!(s.plan_change(id).unwrap().unwrap().state, PlanChangeState::Cancelled);
    drop(db);
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_delete_of_a_card_cancels_the_proposal_that_names_it() {
    let mut s = setup();
    let (id, cards) = approved(&mut s, &["a", "b"]);
    let ops = [PlanChangeOp::Remove { reference: cards[1].reference.clone() }];
    let sent = s.propose_plan_change(&agent(), id, None, "Drop b", &ops).unwrap();
    s.delete_task(&Actor::Human, &cards[1].reference).unwrap();
    let change = s.plan_change(id).unwrap().unwrap();
    assert_eq!(change.state, PlanChangeState::Cancelled);
    assert_eq!(change.comment, format!("{} was deleted", cards[1].reference));
    assert!(s.approve_plan_change(&Actor::Human, id, sent.revision, "").is_err());
}
