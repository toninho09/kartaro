//! The rules of the reviewers of a workflow (P-122) and of the runs of the reviewers of a card (P-143).

#![allow(clippy::unwrap_used)]

use std::path::Path;

use kartaro_core::config::{Config, RunMode};
use kartaro_core::*;

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s
}

fn named(name: &str) -> Reviewer {
    Reviewer { name: name.into(), ..Default::default() }
}

fn save(s: &mut Service, wf: &Workflow) -> Result<Workflow, Error> {
    s.set_workflow(&Actor::Human, "api", wf.clone())?;
    s.workflow("api")
}

#[test]
fn a_new_reviewer_gets_an_id_and_since() {
    let mut s = setup();
    let first = Reviewer { id: 0, since: 5, prompt: " Check ".into(), ..named(" Security ") };
    let mut wf = Workflow { extra_reviewers: vec![first, named("Docs")], ..Default::default() };
    wf.review_name = " Code ".into();
    let mut saved = save(&mut s, &wf).unwrap();
    assert_eq!(saved.review_name, "Code");
    let [a, b] = saved.extra_reviewers.clone().try_into().unwrap();
    assert_eq!(
        (a.id, a.name.as_str(), a.prompt.as_str(), b.id, saved.last_reviewer_id),
        (1, "Security", "Check", 2, 2)
    );
    assert!(a.since > 5);

    // A saved reviewer keeps `since`, also when the request has a different value.
    saved.extra_reviewers[0].since = 1;
    saved.last_reviewer_id = 0;
    let again = save(&mut s, &saved).unwrap();
    assert_eq!((again.extra_reviewers[0].since, again.last_reviewer_id), (a.since, 2));
}

#[test]
fn a_removed_id_does_not_come_back() {
    let mut s = setup();
    let mut wf = save(&mut s, &Workflow { extra_reviewers: vec![named("a")], ..Default::default() }).unwrap();
    let removed = wf.extra_reviewers.pop().unwrap();
    let mut wf = save(&mut s, &wf).unwrap();
    wf.extra_reviewers = vec![removed];
    assert!(matches!(save(&mut s, &wf), Err(Error::Invalid(_))));
    wf.extra_reviewers = vec![named("a")];
    assert_eq!(save(&mut s, &wf).unwrap().extra_reviewers[0].id, 2);
}

#[test]
fn reviewers_that_are_not_valid_are_an_error() {
    let mut s = setup();
    let mut saved = save(&mut s, &Workflow { extra_reviewers: vec![named("a")], ..Default::default() }).unwrap();
    let twice = saved.extra_reviewers[0].clone();
    saved.extra_reviewers.push(Reviewer { name: "b".into(), ..twice });
    assert!(save(&mut s, &saved).unwrap_err().to_string().contains("ID 1"));

    let bad_agent = Reviewer { choice: AgentChoice { model: "a b".into(), ..Default::default() }, ..named("a") };
    let bad = [
        vec![named(" ")],
        vec![named("Docs"), named("docs")],
        vec![named("code")],
        vec![Reviewer { id: 9, ..named("a") }],
        vec![bad_agent],
        (0..MAX_REVIEWERS).map(|i| named(&i.to_string())).collect(),
    ];
    for extra_reviewers in bad {
        let wf = Workflow { review_name: "Code".into(), extra_reviewers, ..Default::default() };
        assert!(matches!(save(&mut s, &wf), Err(Error::Invalid(_))), "{:?}", wf.extra_reviewers);
    }
    let most = (1..MAX_REVIEWERS).map(|i| named(&i.to_string())).collect();
    let wf = Workflow { extra_reviewers: most, ..Default::default() };
    assert_eq!(save(&mut s, &wf).unwrap().reviewers().len(), MAX_REVIEWERS);
}

/// A project with all the steps on, one review round and the reviewers "first" and "Security".
fn project(change: impl FnOnce(&mut Workflow)) -> Service {
    let mut s = setup();
    s.link_repo("api", "path:/nowhere", Some(Path::new("/"))).unwrap();
    let rule = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let mut wf = Workflow { work: rule.clone(), changes: rule.clone(), review: rule, ..Default::default() };
    (wf.review_rounds, wf.max_runs) = (1, 20);
    wf.review.prompt = "Prompt of the first".into();
    wf.extra_reviewers = vec![Reviewer { mode: Some(RunMode::Headless), ..named("Security") }];
    change(&mut wf);
    save(&mut s, &wf).unwrap();
    s
}

fn change(s: &mut Service, edit: impl FnOnce(&mut Workflow)) {
    let mut wf = s.workflow("api").unwrap();
    edit(&mut wf);
    save(s, &wf).unwrap();
}

fn member(s: &mut Service, name: &str) -> i64 {
    let choice = AgentChoice::of("pi");
    let draft = MemberDraft { name: name.into(), choice, guideline: "Read all".into(), ..Default::default() };
    s.create_member(&Actor::Human, "api", draft).unwrap()
}

fn choice(project: &[i64], members: &[i64]) -> Option<CardReviewers> {
    Some(CardReviewers { project: Some(project.to_vec()), members: members.to_vec() })
}

fn choose(s: &mut Service, r: &str, to: Option<CardReviewers>) {
    s.update_task(&Actor::Human, r, TaskUpdate { reviewers: Some(to), ..Default::default() }).unwrap();
}

fn claim(s: &mut Service) -> Run {
    let c = s.run_candidates("api").unwrap().into_iter().find(|c| c.blocked.is_none()).expect("a card is ready");
    let run = s.claim_run(&c, &Config::default()).unwrap().unwrap();
    assert!(s.begin_run(run.id).unwrap());
    run
}

/// The author does the work of the next run.
fn write(s: &mut Service, r: &str) {
    claim(s);
    let author = Actor::Agent("claude".into());
    for status in [Status::Doing, Status::Review] {
        let code = (status == Status::Review).then_some(CodeChange::None);
        s.update_task(&author, r, TaskUpdate { status: Some(status), code, ..Default::default() }).unwrap();
    }
    s.settle_runs(|_| false).unwrap();
}

/// A card with the reviewers `to` that is in review after the run of its author.
fn in_review(s: &mut Service, to: Option<CardReviewers>) -> Task {
    let new = NewTask { title: "a".into(), reviewers: to, ..Default::default() };
    let task = s.create_task(&Actor::Human, "api", new).unwrap();
    write(s, &task.reference);
    task
}

fn verdict(s: &mut Service, r: &str, run: &Run, verdict: Verdict) {
    s.review_task(&Actor::Agent("reviewer".into()), r, verdict, "text", Some(run.id)).unwrap();
    s.end_run(run.id, "exit 0").unwrap();
}

/// Gives a verdict with the next reviewer. Returns its ID.
fn review(s: &mut Service, r: &str, result: Verdict) -> i64 {
    let run = claim(s);
    assert_eq!(run.rule, RuleKind::Review);
    verdict(s, r, &run, result);
    run.reviewer
}

fn idle(s: &Service) -> bool {
    s.run_candidates("api").unwrap().is_empty()
}

fn approved(s: &Service, task: &Task) -> bool {
    s.agent_approvals().unwrap().contains_key(&task.id)
}

#[test]
fn the_reviewers_of_a_card_work_in_sequence() {
    let mut s = project(|_| ());
    let ana = member(&mut s, "Ana");
    let task = in_review(&mut s, choice(&[1], &[ana]));
    let r = &task.reference;
    let first = claim(&mut s);
    assert_eq!(first.reviewer, 1);
    let moves = s.run_moves(&first).unwrap();
    assert!(moves.contains("1 of 2") && moves.contains("the next reviewer starts"), "{moves}");
    verdict(&mut s, r, &first, Verdict::Approve);
    assert!(!approved(&s, &task));
    let second = claim(&mut s);
    // A member of the card: its preset and the default prompt of a review.
    assert_eq!((second.reviewer, second.choice.agent.as_str(), second.choice.member), (-ana, "pi", Some(ana)));
    assert_eq!(second.prompt, "");
    assert!(s.member_context(second.choice.member).unwrap().contains("Read all"));
    let progress = &s.review_progress().unwrap()[&task.id];
    assert_eq!(progress.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Security", "Ana"]);
    verdict(&mut s, r, &second, Verdict::Approve);
    assert!(approved(&s, &task) && idle(&s));
}

#[test]
fn one_reviewer_of_the_project_and_one_of_the_card_work_in_parallel() {
    let mut s = project(|wf| {
        wf.extra_reviewers.clear();
        wf.review_order = ReviewOrder::Parallel;
        (wf.concurrency, wf.max_parallel) = (Concurrency::Parallel, 4);
    });
    let ana = member(&mut s, "Ana");
    let task = in_review(&mut s, choice(&[0], &[ana]));
    let (one, two) = (claim(&mut s), claim(&mut s));
    assert_eq!((one.reviewer, two.reviewer), (0, -ana));
    assert!(s.run_moves(&one).unwrap().contains("at the same time"));
    verdict(&mut s, &task.reference, &two, Verdict::Approve);
    assert!(!approved(&s, &task));
    verdict(&mut s, &task.reference, &one, Verdict::Approve);
    assert!(approved(&s, &task));
}

#[test]
fn a_choice_turns_on_the_review_of_one_card() {
    let mut s = project(|wf| wf.review.enabled = false);
    let ana = member(&mut s, "Ana");
    let plain = in_review(&mut s, None);
    assert!(idle(&s));
    assert_eq!(s.send_rule(&plain.reference).unwrap(), None);
    let new = NewTask { title: "b".into(), reviewers: choice(&[0], &[ana]), ..Default::default() };
    let task = s.create_task(&Actor::Human, "api", new).unwrap();
    let work = claim(&mut s);
    assert!(s.run_moves(&work).unwrap().contains("Then an agent reviews the code."));
    for status in [Status::Doing, Status::Review] {
        let code = (status == Status::Review).then_some(CodeChange::None);
        let up = TaskUpdate { status: Some(status), code, ..Default::default() };
        s.update_task(&Actor::Agent("claude".into()), &task.reference, up).unwrap();
    }
    s.settle_runs(|_| false).unwrap();
    // The step is turned on after the card went to review: the choice of the card still applies.
    change(&mut s, |wf| wf.review.enabled = true);
    change(&mut s, |wf| wf.review.enabled = false);
    assert_eq!(review(&mut s, &task.reference, Verdict::Approve), 0);
    assert_eq!(review(&mut s, &task.reference, Verdict::Approve), -ana);
    assert!(approved(&s, &task));
}

#[test]
fn changes_return_the_card_only_with_the_step_changes() {
    for changes in [true, false] {
        let mut s = project(|wf| wf.changes.enabled = changes);
        let task = in_review(&mut s, choice(&[1], &[]));
        let run = claim(&mut s);
        let moves = s.run_moves(&run).unwrap();
        assert_eq!(moves.contains("the card goes back to todo"), changes, "{moves}");
        verdict(&mut s, &task.reference, &run, Verdict::Changes);
        let status = if changes { Status::Todo } else { Status::Review };
        assert_eq!(s.task(&task.reference).unwrap().status, status);
        assert_eq!(idle(&s), !changes);
    }
}

#[test]
fn a_change_of_the_choice_counts_in_the_next_round() {
    let mut s = project(|_| ());
    let ana = member(&mut s, "Ana");
    let task = in_review(&mut s, choice(&[0], &[]));
    let r = &task.reference;
    choose(&mut s, r, choice(&[], &[ana]));
    assert_eq!(review(&mut s, r, Verdict::Approve), 0);
    assert!(approved(&s, &task) && idle(&s));
    // "Send to reviewer" opens a round with the present choice.
    s.send_to_agent(&Actor::Human, r, RuleKind::Review, &Config::default()).unwrap();
    assert!(!approved(&s, &task));
    assert_eq!(review(&mut s, r, Verdict::Changes), -ana);
    // The next stay in review also uses the present choice.
    choose(&mut s, r, choice(&[1], &[]));
    write(&mut s, r);
    assert_eq!(review(&mut s, r, Verdict::Approve), 1);
    assert!(approved(&s, &task));
}

#[test]
fn a_move_to_review_with_a_new_choice_uses_it() {
    let mut s = project(|_| ());
    let new = NewTask { title: "a".into(), ..Default::default() };
    let r = s.create_task(&Actor::Human, "api", new).unwrap().reference;
    let up = TaskUpdate {
        status: Some(Status::Review),
        code: Some(CodeChange::None),
        reviewers: Some(choice(&[1], &[])),
        ..Default::default()
    };
    s.update_task(&Actor::Human, &r, up).unwrap();
    assert_eq!(review(&mut s, &r, Verdict::Approve), 1);
    assert!(idle(&s));
}

#[test]
fn a_card_with_no_reviewer_waits_for_the_human() {
    let mut s = project(|wf| wf.auto_approve = true);
    let task = in_review(&mut s, choice(&[], &[]));
    assert!(idle(&s) && !approved(&s, &task));
    assert_eq!(s.send_rule(&task.reference).unwrap(), None);
    assert_eq!(s.stalled_cards().unwrap()[&task.id], "no reviewer; the card waits for your approval");
}

#[test]
fn an_archived_member_in_a_round_is_not_necessary_anymore() {
    let mut s = project(|wf| wf.auto_approve = true);
    let (ana, bo) = (member(&mut s, "Ana"), member(&mut s, "Bo"));
    let task = in_review(&mut s, choice(&[1], &[ana]));
    let first = claim(&mut s);
    s.archive_member(&Actor::Human, ana).unwrap();
    verdict(&mut s, &task.reference, &first, Verdict::Approve);
    assert!(approved(&s, &task) && idle(&s));

    // All the reviewers go away and the step is off: an empty list is not an approval.
    change(&mut s, |wf| wf.review.enabled = false);
    let other = in_review(&mut s, choice(&[], &[bo]));
    let run = claim(&mut s);
    s.archive_member(&Actor::Human, bo).unwrap();
    verdict(&mut s, &other.reference, &run, Verdict::Approve);
    assert!(!approved(&s, &other) && idle(&s));
    assert!(s.stalled_cards().unwrap().contains_key(&other.id));
}

#[test]
fn a_new_reviewer_of_the_project_does_not_take_the_place_of_a_member() {
    let mut s = project(|wf| wf.auto_approve = true);
    let ana = member(&mut s, "Ana");
    let all = Some(CardReviewers { project: None, members: vec![ana] });
    let task = in_review(&mut s, all);
    let r = &task.reference;
    assert_eq!(review(&mut s, r, Verdict::Approve), 0);
    // `since` has the precision of one second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    change(&mut s, |wf| {
        let choice = AgentChoice { member: Some(ana), ..Default::default() };
        wf.extra_reviewers.push(Reviewer { choice, ..named("Late") });
    });
    assert_eq!(review(&mut s, r, Verdict::Approve), 1);
    assert!(!approved(&s, &task));
    assert_eq!(review(&mut s, r, Verdict::Approve), -ana);
    assert!(approved(&s, &task));
}
