use std::path::Path;

use super::*;
use crate::PlanItem;
use PlanChangeRequestState::{Complete, Failed, Queued, Running, Starting};

fn agent() -> Actor {
    Actor::Agent("claude".into())
}

/// The project "api" with an approved plan.
fn approved() -> (Service, i64) {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    let plan = s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    s.propose_plan(&agent(), plan, None, &items).unwrap();
    s.approve_plan(&Actor::Human, plan, "", &items, Status::Todo, false).unwrap();
    (s, plan)
}

/// Queues a request and claims it, as the dispatcher does.
fn claimed(s: &mut Service, plan: i64) -> PlanChangeRequest {
    s.request_plan_change(&Actor::Human, plan, "Add a card").unwrap();
    s.claim_plan_change_request("api").unwrap().unwrap()
}

/// Opens a conversation of the planner. `acp`: Kartaro talks to it with ACP, and it waits for a message.
fn session(s: &mut Service, plan: i64, acp: bool) -> AgentSession {
    let owner = SessionOwner::Plan(plan);
    s.open_session(owner, "claude", None, "s", Path::new("/tmp")).unwrap();
    if acp {
        s.conn.execute("UPDATE agent_sessions SET acp = 1, turn = 'idle'", []).unwrap();
    }
    s.last_session(owner).unwrap().unwrap()
}

/// Sends a proposal of the planner.
fn propose(s: &mut Service, plan: i64) -> PlanChange {
    let card = PlanChangeCard { title: "b".into(), ..Default::default() };
    s.propose_plan_change(&agent(), plan, None, "One more card", &[PlanChangeOp::Create { card }]).unwrap()
}

fn latest(s: &Service, plan: i64) -> (PlanChangeRequestState, String) {
    let r = s.plan_change_request(plan).unwrap().unwrap();
    (r.state, r.error)
}

fn message(s: &Service) -> i64 {
    s.conn.query_row("SELECT MAX(message_id) FROM plan_change_requests", [], |r| r.get(0)).unwrap()
}

#[test]
fn the_end_of_a_process_completes_a_request_only_with_a_proposal() {
    let (mut s, plan) = approved();
    assert!(!s.plan_change_work().unwrap());
    for proposal in [false, true] {
        let request = claimed(&mut s, plan);
        assert_eq!(latest(&s, plan), (Starting, String::new()));
        assert!(s.plan_change_work().unwrap() && s.plan_change_in_progress(plan).unwrap());
        assert_eq!(s.claim_plan_change_request("api").unwrap(), None);
        let e = s.request_plan_change(&Actor::Human, plan, "Again").unwrap_err().to_string();
        assert_eq!(e, format!("plan {plan} already has an active change request"));

        let open = session(&mut s, plan, false);
        assert!(!s.plan_change_session(open.id).unwrap());
        s.start_plan_change_request(&request, &open).unwrap();
        assert_eq!(latest(&s, plan), (Running, String::new()));
        assert!(s.plan_change_session(open.id).unwrap());
        if proposal {
            propose(&mut s, plan);
        }
        s.save_session(open.id, "s", None, None, true).unwrap();
        let end = if proposal { (Complete, String::new()) } else { (Failed, NO_PROPOSAL.to_string()) };
        assert_eq!(latest(&s, plan), end);
        assert!(!s.plan_change_session(open.id).unwrap() && !s.plan_change_work().unwrap());
    }
}

#[test]
fn a_message_of_an_open_conversation_completes_the_request_and_keeps_its_use() {
    let (mut s, plan) = approved();
    let request = claimed(&mut s, plan);
    let open = session(&mut s, plan, true);
    s.start_plan_change_request(&request, &open).unwrap();
    let id = message(&s);
    assert!(s.is_plan_change_message(id).unwrap());
    // The process of the conversation continues, so the dispatcher does not wait for its end.
    assert!(!s.plan_change_session(open.id).unwrap());
    propose(&mut s, plan);
    let usage = Usage { input: 5, output: 7, cost: Some(0.5), ..Default::default() };
    s.finish_plan_change_message(id, Some((3, usage))).unwrap();
    assert_eq!(latest(&s, plan), (Complete, String::new()));
    assert!(!s.is_plan_change_message(id).unwrap());
    let saved: (i64, i64, i64, f64) = s
        .conn
        .query_row("SELECT work_secs, input, output, cost FROM plan_change_requests", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(saved, (3, 5, 7, 0.5));
    // A second end of the same message changes nothing.
    s.finish_plan_change_message(id, None).unwrap();
    assert_eq!(latest(&s, plan), (Complete, String::new()));
}

#[test]
fn a_request_does_not_start_in_a_wrong_conversation() {
    let (mut s, plan) = approved();
    let request = claimed(&mut s, plan);
    let open = session(&mut s, plan, true);
    let fails = |s: &mut Service, session: &AgentSession, text: &str| {
        let e = s.start_plan_change_request(&request, session).unwrap_err().to_string();
        assert_eq!(e, text);
        assert_eq!(latest(s, plan), (Starting, String::new()));
    };
    let other = AgentSession { owner: SessionOwner::Plan(plan + 1), ..open.clone() };
    fails(&mut s, &other, "the conversation does not belong to the planner");
    s.conn.execute("UPDATE agent_sessions SET turn = ''", []).unwrap();
    fails(&mut s, &open, "the planner conversation is closing");
    s.conn.execute("UPDATE agent_sessions SET ended_at = 1", []).unwrap();
    fails(&mut s, &open, "the conversation ended");
    // No failed start leaves a message for the agent.
    let messages: i64 = s.conn.query_row("SELECT COUNT(*) FROM acp_requests", [], |r| r.get(0)).unwrap();
    assert_eq!(messages, 0);

    s.fail_plan_change_request(request.id, "no agent").unwrap();
    assert_eq!(latest(&s, plan), (Failed, "no agent".into()));
    // A request that ended keeps its first error and does not start.
    s.fail_plan_change_request(request.id, "other").unwrap();
    assert_eq!(latest(&s, plan), (Failed, "no agent".into()));
    let headless = session(&mut s, plan, false);
    let e = s.start_plan_change_request(&request, &headless).unwrap_err().to_string();
    assert_eq!(e, "the plan change request is not starting");
}

#[test]
fn a_claim_of_a_stopped_dispatcher_expires() {
    let (mut s, plan) = approved();
    claimed(&mut s, plan);
    assert_eq!(s.claim_plan_change_request("api").unwrap(), None);
    assert_eq!(latest(&s, plan), (Starting, String::new()));
    s.conn.execute("UPDATE plan_change_requests SET claimed_at = claimed_at - 61", []).unwrap();
    assert_eq!(s.claim_plan_change_request("api").unwrap(), None);
    assert_eq!(latest(&s, plan), (Failed, "the dispatcher stopped before the agent started".into()));
    // The human can send a new request.
    assert_eq!(claimed(&mut s, plan).state, Queued);
}

#[test]
fn the_prompt_has_the_reason_of_the_last_refusal() {
    let (mut s, plan) = approved();
    let request = claimed(&mut s, plan);
    assert!(request.prompt().ends_with("Request: Add a card"), "{}", request.prompt());
    s.fail_plan_change_request(request.id, "no agent").unwrap();
    let change = propose(&mut s, plan);
    s.refuse_plan_change(&Actor::Human, plan, change.revision, "Too large").unwrap();
    let request = claimed(&mut s, plan);
    assert!(request.prompt().ends_with("The human refused the last proposal: Too large"), "{}", request.prompt());
}
