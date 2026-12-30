use std::path::Path;

use super::*;
use crate::{Answer, Question};

fn agent() -> Actor {
    Actor::Agent("claude".into())
}

fn item(title: &str) -> PlanItem {
    PlanItem { title: title.into(), ..Default::default() }
}

/// A plan with a review of `rounds` rounds and its first draft.
fn reviewed(rounds: i64) -> (Service, i64) {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    let plan = s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
    let settings = DraftReviewSettings { reviewer: CardReviewers { project: Some(vec![0]), members: vec![] }, rounds };
    s.set_draft_review(&Actor::Human, plan, Some(&settings)).unwrap();
    s.propose_plan(&agent(), plan, None, &[item("a"), item("b")]).unwrap();
    (s, plan)
}

/// Claims the next round and starts its agent, as the dispatcher does.
fn start(s: &mut Service) -> (DraftReview, i64) {
    let review = s.claim_draft_review("api").unwrap().unwrap();
    let owner = match review.verdict {
        None => SessionOwner::DraftReview(review.plan),
        Some(_) => SessionOwner::Plan(review.plan),
    };
    s.open_session(owner, "claude", None, "talk", Path::new("/tmp")).unwrap();
    let session = s.last_session(owner).unwrap().unwrap();
    s.start_draft_review(&review, &session).unwrap();
    (review, session.id)
}

fn changes(s: &mut Service, plan: i64) {
    let card = s.plan(plan).unwrap().items[0].id;
    let points = [CardPoint { card, comment: "Too large".into() }];
    s.review_plan(&agent(), plan, Verdict::Changes, "Split it", &points).unwrap();
}

#[test]
fn the_loop_stops_at_approve_and_keeps_the_card_ids() {
    let (mut s, plan) = reviewed(2);
    let ids: Vec<i64> = s.plan(plan).unwrap().items.iter().map(|i| i.id).collect();
    assert!(ids.iter().all(|id| *id > 0));
    assert!(s.approve_plan(&Actor::Human, plan, "", &[item("a")], Status::Todo, false).is_err());

    start(&mut s);
    changes(&mut s, plan);
    start(&mut s);
    let remove = PlanOp { card: Some(ids[1]), remove: true, ..Default::default() };
    let add = PlanOp { title: Some("c".into()), ..Default::default() };
    let reply = [CardPoint { card: ids[0], comment: "It is one change".into() }];
    let draft = s.revise_draft(&agent(), plan, &[remove, add], &reply, None).unwrap();
    assert_eq!(draft.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["a", "c"]);
    assert_eq!(draft.items[0].id, ids[0]);
    assert!(!ids.contains(&draft.items[1].id));

    start(&mut s);
    s.review_plan(&agent(), plan, Verdict::Approve, "", &[]).unwrap();
    assert!(!s.draft_review_running(plan).unwrap());
    assert!(s.claim_draft_review("api").unwrap().is_none());
    assert_eq!(s.draft_reviews(plan).unwrap()[0].replies, reply);
}

#[test]
fn the_last_round_ends_the_loop_with_changes() {
    let (mut s, plan) = reviewed(1);
    start(&mut s);
    changes(&mut s, plan);
    assert!(!s.draft_review_running(plan).unwrap());
}

#[test]
fn the_human_stops_the_loop_and_asks_for_one_review() {
    let (mut s, plan) = reviewed(2);
    s.stop_draft_review(&Actor::Human, plan).unwrap();
    assert!(!s.draft_review_running(plan).unwrap());

    s.request_draft_review(&Actor::Human, plan, None).unwrap();
    start(&mut s);
    changes(&mut s, plan);
    // One review only: the comments wait for the human.
    assert!(!s.draft_review_running(plan).unwrap());
    let draft = s.plan(plan).unwrap().draft();
    assert!(draft.notes.contains("Split it"), "{}", draft.notes);
    assert!(draft.items[0].comment.contains("Too large"));
}

#[test]
fn an_agent_that_ends_fails_the_round_and_a_limit_waits() {
    let (mut s, plan) = reviewed(2);
    let (_, session) = start(&mut s);
    s.end_draft_review_agent(session, "limit", Some(i64::MAX)).unwrap();
    assert!(s.draft_review_running(plan).unwrap());
    assert!(s.claim_draft_review("api").unwrap().is_none());

    let (mut s, plan) = reviewed(2);
    let (_, session) = start(&mut s);
    s.end_draft_review_agent(session, "it stopped", None).unwrap();
    let last = s.draft_reviews(plan).unwrap().pop().unwrap();
    assert_eq!((last.state, last.error.as_str()), (DraftReviewState::Failed, "it stopped"));
}

#[test]
fn a_question_of_the_planner_pauses_the_loop() {
    let (mut s, plan) = reviewed(2);
    let question = Question { question: "Which one?".into(), ..Default::default() };
    s.ask_plan_question("claude", plan, &[question]).unwrap();
    assert!(s.claim_draft_review("api").unwrap().is_none());
    s.answer_plan(plan, &[Answer { selected: vec![], other: Some("The first".into()) }]).unwrap();
    assert!(s.claim_draft_review("api").unwrap().is_some());
}

#[test]
fn a_discarded_plan_cancels_the_loop() {
    let (mut s, plan) = reviewed(2);
    s.discard_plan(&Actor::Human, plan).unwrap();
    assert!(!s.draft_review_running(plan).unwrap());
}

#[test]
fn one_review_of_an_old_draft_numbers_its_cards() {
    let (mut s, plan) = reviewed(2);
    s.stop_draft_review(&Actor::Human, plan).unwrap();
    s.conn.execute("UPDATE plans SET items = json_remove(items, '$[0].id', '$[1].id')", []).unwrap();
    assert_eq!(s.plan(plan).unwrap().items[0].id, 0);
    s.request_draft_review(&Actor::Human, plan, None).unwrap();
    let ids: Vec<i64> = s.plan(plan).unwrap().items.iter().map(|i| i.id).collect();
    assert_eq!(ids, [1, 2]);
}

#[test]
fn the_planner_changes_cards_and_their_order() {
    let (mut s, plan) = reviewed(2);
    let ids: Vec<i64> = s.plan(plan).unwrap().items.iter().map(|i| i.id).collect();
    start(&mut s);
    changes(&mut s, plan);
    start(&mut s);
    let change = PlanOp {
        card: Some(ids[1]),
        title: Some("b2".into()),
        description: Some("More".into()),
        tags: Some(vec!["db".into()]),
        steps: Some(vec![]),
        waits_on: Some(vec![ids[0]]),
        waits_on_new: vec![1],
        ..Default::default()
    };
    let add = PlanOp { title: Some("c".into()), ..Default::default() };
    let unknown = PlanOp { card: Some(99), ..Default::default() };
    assert!(s.revise_draft(&agent(), plan, &[unknown], &[], None).is_err());
    let lost = PlanOp { waits_on: Some(vec![99]), card: Some(ids[1]), ..Default::default() };
    assert!(s.revise_draft(&agent(), plan, &[lost], &[], None).is_err());
    let no_new = PlanOp { waits_on_new: vec![2], card: Some(ids[1]), ..Default::default() };
    assert!(s.revise_draft(&agent(), plan, &[no_new], &[], None).is_err());

    let draft = s.revise_draft(&agent(), plan, &[change, add], &[], Some("Small")).unwrap();
    let b = &draft.items[1];
    assert_eq!((b.title.as_str(), b.description.as_str(), b.waits_on.as_slice()), ("b2", "More", &[1, 3][..]));
    assert_eq!(draft.summary, "Small");
}

#[test]
fn bad_requests_are_refused() {
    let (mut s, plan) = reviewed(2);
    let one = CardReviewers { project: Some(vec![0]), members: vec![] };
    let none = CardReviewers { project: Some(vec![]), members: vec![] };
    let other = s.start_plan(&Actor::Human, "api", "Other", AgentChoice::of("claude")).unwrap().id;
    for settings in
        [DraftReviewSettings { reviewer: one.clone(), rounds: 0 }, DraftReviewSettings { reviewer: none, rounds: 1 }]
    {
        assert!(s.set_draft_review(&Actor::Human, other, Some(&settings)).is_err());
    }
    let settings = DraftReviewSettings { reviewer: one, rounds: 1 };
    assert!(s.set_draft_review(&Actor::Human, plan, Some(&settings)).is_err());
    assert!(s.request_draft_review(&Actor::Human, other, None).is_err());
    assert!(s.request_draft_review(&Actor::Human, plan, None).is_err());
    assert!(s.review_plan(&agent(), plan, Verdict::Approve, "", &[]).is_err());
    assert!(s.revise_draft(&agent(), plan, &[], &[], None).is_err());
    let (_, session) = start(&mut s);
    assert!(s.review_plan(&agent(), plan, Verdict::Changes, "", &[]).is_err());
    let lost = [CardPoint { card: 99, comment: "x".into() }];
    assert!(s.review_plan(&agent(), plan, Verdict::Changes, "x", &lost).is_err());
    let question = Question { question: "Which one?".into(), ..Default::default() };
    assert!(s.ask_plan_question("claude", plan, std::slice::from_ref(&question)).is_err());
    s.end_draft_review_agent(session, "stopped", None).unwrap();
    s.ask_plan_question("claude", plan, std::slice::from_ref(&question)).unwrap();
    assert!(s.ask_plan_question("claude", plan, &[question]).is_err());
    s.answer_plan(plan, &[Answer { selected: vec![], other: Some("A".into()) }]).unwrap();
    assert!(s.wait_for_plan_answer(plan, None).unwrap().is_some());
    assert!(s.wait_for_plan_answer(other, Some(std::time::Duration::ZERO)).is_err());
}

#[test]
fn a_new_plan_takes_the_review_of_the_project_and_a_round_can_wait() {
    let (mut s, plan) = reviewed(2);
    let mut wf = s.workflow("api").unwrap();
    wf.draft_review = true;
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
    let next = s.start_plan(&Actor::Human, "api", "Next", AgentChoice::of("claude")).unwrap().id;
    assert_eq!(s.draft_review_settings(next).unwrap().unwrap().rounds, 2);

    let review = s.claim_draft_review("api").unwrap().unwrap();
    s.delay_draft_review(review.id).unwrap();
    assert!(s.claim_draft_review("api").unwrap().is_none());
    assert!(s.draft_review_running(plan).unwrap() && review.state.active());
    s.conn.execute("UPDATE draft_reviews SET state = 'starting', claimed_at = 0", []).unwrap();
    s.claim_draft_review("api").unwrap();
    assert_eq!(s.draft_reviews(plan).unwrap()[0].state, DraftReviewState::Failed);
}

#[test]
fn one_review_keeps_the_changes_of_the_human() {
    let (mut s, plan) = reviewed(2);
    s.stop_draft_review(&Actor::Human, plan).unwrap();
    let mut mine = s.plan(plan).unwrap().draft();
    mine.items[1].comment = "Mine".into();
    s.save_draft(&Actor::Human, plan, Some(&mine)).unwrap();
    s.conn
        .execute(
            "UPDATE plans SET items = json_remove(items, '$[0].id', '$[1].id'),
             edits = json_remove(edits, '$.items[0].id', '$.items[1].id')",
            [],
        )
        .unwrap();
    s.request_draft_review(&Actor::Human, plan, None).unwrap();
    let draft = s.plan(plan).unwrap().draft();
    assert_eq!(draft.items.iter().map(|d| d.item.id).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(draft.items[1].comment, "Mine");
}
