//! The reviewers that the human chooses for one card (P-142).

#![allow(clippy::unwrap_used)]

use kartaro_core::*;

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.create_project("web", "Web").unwrap();
    workflow(&mut s, |wf| {
        wf.review.enabled = true;
        wf.changes.enabled = true;
        wf.review_rounds = 1;
        wf.extra_reviewers = vec![named("Security")];
    });
    s
}

fn named(name: &str) -> Reviewer {
    Reviewer { name: name.into(), ..Default::default() }
}

fn workflow(s: &mut Service, change: impl FnOnce(&mut Workflow)) {
    let mut wf = s.workflow("api").unwrap();
    change(&mut wf);
    s.set_workflow(&Actor::Human, "api", wf).unwrap();
}

fn member(s: &mut Service, project: &str, name: &str) -> i64 {
    let draft = MemberDraft { name: name.into(), choice: AgentChoice::of("claude"), ..Default::default() };
    s.create_member(&Actor::Human, project, draft).unwrap()
}

fn choice(project: Option<&[i64]>, members: &[i64]) -> CardReviewers {
    CardReviewers { project: project.map(<[i64]>::to_vec), members: members.to_vec() }
}

fn card(s: &mut Service, reviewers: Option<CardReviewers>) -> String {
    let new = NewTask { title: "t".into(), reviewers, ..Default::default() };
    s.create_task(&Actor::Human, "api", new).unwrap().reference
}

fn change(s: &mut Service, actor: &Actor, task: &str, to: Option<CardReviewers>) -> Result<Task, Error> {
    s.update_task(actor, task, TaskUpdate { reviewers: Some(to), ..Default::default() })
}

fn ids(s: &Service, task: &str) -> Vec<i64> {
    s.card_reviewers(task).unwrap().reviewers.iter().map(|r| r.id).collect()
}

#[test]
fn a_card_follows_the_project_or_its_choice() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let none = card(&mut s, None);
    let all = card(&mut s, Some(choice(None, &[ana])));
    let some = card(&mut s, Some(choice(Some(&[1]), &[])));
    let nobody = card(&mut s, Some(choice(Some(&[]), &[])));
    assert_eq!(s.task(&all).unwrap().reviewers, Some(choice(None, &[ana])));
    assert_eq!((ids(&s, &none), ids(&s, &all)), (vec![0, 1], vec![0, 1, -ana]));
    assert_eq!((ids(&s, &some), ids(&s, &nobody)), (vec![1], vec![]));

    workflow(&mut s, |wf| wf.extra_reviewers.push(named("Docs")));
    assert_eq!((ids(&s, &none), ids(&s, &all)), (vec![0, 1, 2], vec![0, 1, 2, -ana]));
    assert_eq!((ids(&s, &some), ids(&s, &nobody)), (vec![1], vec![]));

    // With the step off, only a choice gives reviewers.
    workflow(&mut s, |wf| wf.review.enabled = false);
    assert_eq!((ids(&s, &none), ids(&s, &some), ids(&s, &all).len()), (vec![], vec![1], 4));
}

#[test]
fn a_reviewer_that_does_not_exist_anymore_leaves_the_choice() {
    let mut s = setup();
    let (ana, bo) = (member(&mut s, "api", "Ana"), member(&mut s, "api", "Bo"));
    let task = card(&mut s, Some(choice(Some(&[1]), &[ana, bo])));
    assert_eq!(s.member_uses(ana).unwrap().cards, std::slice::from_ref(&task));
    s.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(ids(&s, &task), [1, -bo]);
    workflow(&mut s, |wf| wf.extra_reviewers.clear());
    assert_eq!(ids(&s, &task), [-bo]);
    // Nobody is left, so the card follows the project.
    s.archive_member(&Actor::Human, bo).unwrap();
    assert_eq!(ids(&s, &task), [0]);
    workflow(&mut s, |wf| wf.review.enabled = false);
    assert_eq!(ids(&s, &task), Vec::<i64>::new());
}

#[test]
fn a_member_does_not_review_two_times() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    workflow(&mut s, |wf| wf.extra_reviewers[0].choice = AgentChoice { member: Some(ana), ..Default::default() });
    let task = card(&mut s, Some(choice(None, &[ana])));
    assert_eq!(ids(&s, &task), [0, 1]);
}

#[test]
fn a_choice_that_is_not_valid_is_an_error() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let other = member(&mut s, "web", "Wu");
    let task = card(&mut s, None);
    let many: Vec<i64> = (0..MAX_REVIEWERS - 1).map(|i| member(&mut s, "api", &format!("m{i}"))).collect();
    for bad in [
        choice(Some(&[9]), &[]),
        choice(Some(&[1, 1]), &[]),
        choice(None, &[ana, ana]),
        choice(None, &[other]),
        choice(None, &many),
    ] {
        assert!(matches!(change(&mut s, &Actor::Human, &task, Some(bad)), Err(Error::Invalid(_))));
    }
    change(&mut s, &Actor::Human, &task, Some(choice(Some(&[0]), &many))).unwrap();
    assert_eq!(ids(&s, &task).len(), MAX_REVIEWERS);
    // A new reviewer of the project does not put the card over the limit.
    let full = card(&mut s, Some(choice(None, &many[1..])));
    workflow(&mut s, |wf| wf.extra_reviewers.push(named("Docs")));
    assert_eq!(ids(&s, &full).len(), MAX_REVIEWERS);
}

#[test]
fn only_the_human_chooses_and_the_history_has_the_names() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let task = card(&mut s, None);
    let agent = Actor::agent("claude").unwrap();
    assert!(matches!(change(&mut s, &agent, &task, None), Err(Error::Forbidden(_))));
    let new = NewTask { title: "t".into(), reviewers: Some(choice(None, &[])), ..Default::default() };
    assert!(matches!(s.create_task(&agent, "api", new), Err(Error::Forbidden(_))));

    let seq = s.last_seq().unwrap();
    for to in [Some(choice(None, &[ana])), Some(choice(Some(&[0, 1]), &[])), Some(choice(Some(&[]), &[])), None] {
        change(&mut s, &Actor::Human, &task, to).unwrap();
    }
    assert_eq!(s.events_since(seq).unwrap().unwrap().len(), 4);
    let mut history = s.task_detail(&task).unwrap().changes;
    history.reverse();
    let values: Vec<&str> = history.iter().map(|c| c.new_value.as_str()).collect();
    assert_eq!(values, ["all of the project, Ana", "Reviewer, Security", "none", "by the project"]);
    assert_eq!(s.task(&task).unwrap().reviewers, None);
}

#[test]
fn a_subtask_and_a_new_plan_card_have_no_choice() {
    let mut s = setup();
    let parent = card(&mut s, Some(choice(Some(&[1]), &[])));
    let sub = NewTask { title: "s".into(), parent: Some(parent), ..Default::default() };
    assert_eq!(s.create_task(&Actor::Human, "api", sub).unwrap().reviewers, None);

    let plan = s.start_plan(&Actor::Human, "api", "x", AgentChoice::of("claude")).unwrap().id;
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    s.propose_plan(&Actor::agent("claude").unwrap(), plan, None, &items).unwrap();
    let cards = s.approve_plan(&Actor::Human, plan, "", &items, Status::Todo, false).unwrap();
    change(&mut s, &Actor::Human, &cards[0].reference, Some(choice(Some(&[]), &[]))).unwrap();
    assert_eq!(s.add_plan_card(&Actor::Human, plan, "b", "").unwrap().reviewers, None);
}

#[test]
fn the_warnings_of_the_reviewers() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let task = card(&mut s, Some(choice(None, &[ana])));
    let warnings = |s: &Service| s.card_reviewers(&task).unwrap().warnings;
    assert_eq!(warnings(&s), []);

    workflow(&mut s, |wf| wf.work.choice = AgentChoice { member: Some(ana), ..Default::default() });
    assert_eq!(warnings(&s), [ReviewerWarning::AuthorReviews("Ana".into())]);
    // A reviewer of the project with its own name: the warning still names the member.
    let before = s.workflow("api").unwrap().extra_reviewers;
    workflow(&mut s, |wf| wf.extra_reviewers[0].choice = AgentChoice { member: Some(ana), ..Default::default() });
    assert_eq!(warnings(&s), [ReviewerWarning::AuthorReviews("Ana".into())]);
    workflow(&mut s, |wf| wf.extra_reviewers = before);
    workflow(&mut s, |wf| {
        wf.work.choice = AgentChoice::default();
        wf.max_runs = 3;
        wf.review_rounds = 0;
    });
    assert_eq!(warnings(&s), [ReviewerWarning::FewRuns { max_runs: 3, needed: 4 }, ReviewerWarning::NoReturn]);
    workflow(&mut s, |wf| {
        wf.max_runs = 4;
        wf.review_rounds = 1;
        wf.changes.enabled = false;
    });
    assert_eq!(warnings(&s), [ReviewerWarning::NoReturn]);
    change(&mut s, &Actor::Human, &task, Some(choice(Some(&[]), &[]))).unwrap();
    assert_eq!(warnings(&s), []);
}

#[test]
fn a_draft_card_warns_with_its_author() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let bia = member(&mut s, "api", "Bia");
    let team = s.team("api").unwrap();
    let mut wf = s.workflow("api").unwrap();
    wf.max_runs = 30;
    wf.changes.enabled = true;
    wf.review_rounds = 1;
    let mut item = PlanItem { reviewers: Some(choice(None, &[ana])), ..Default::default() };
    assert_eq!(wf.draft_reviewers(&item, &team).warnings, []);
    item.member = Some(ana);
    assert_eq!(wf.draft_reviewers(&item, &team).warnings, [ReviewerWarning::AuthorReviews("Ana".into())]);
    // Without a member on the draft, a route gives the author.
    item.member = None;
    item.tags = vec!["ui".into()];
    let choice = AgentChoice { member: Some(ana), ..Default::default() };
    wf.routes = vec![Route { tag: "ui".into(), choice, ..Default::default() }];
    assert_eq!(wf.draft_reviewers(&item, &team).warnings, [ReviewerWarning::AuthorReviews("Ana".into())]);
    item.member = Some(bia);
    assert_eq!(wf.draft_reviewers(&item, &team).warnings, []);
}

#[test]
fn a_plan_refuses_more_than_8_reviewers_on_a_card() {
    let mut s = setup();
    let ids: Vec<i64> = (0..7).map(|n| member(&mut s, "api", &format!("M{n}"))).collect();
    let plan = s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap();
    let items = [PlanItem { title: "a".into(), ..Default::default() }];
    let plan = s.propose_plan(&Actor::agent("claude").unwrap(), plan.id, None, &items).unwrap();
    // The 2 reviewers of the project and 7 members.
    let mut draft = plan.draft();
    draft.items[0].item.reviewers = Some(choice(None, &ids));
    let refused = "task 1: a card has at most 8 reviewers";
    assert_eq!(s.save_draft(&Actor::Human, plan.id, Some(&draft)).unwrap_err().to_string(), refused);
    assert_eq!(s.ask_plan_changes(&Actor::Human, plan.id, &draft).unwrap_err().to_string(), refused);
    let chosen = [draft.items[0].item.clone()];
    let approve = |s: &mut Service| s.approve_plan(&Actor::Human, plan.id, "", &chosen, Status::Todo, false);
    assert_eq!(approve(&mut s).unwrap_err().to_string(), refused);
    // An archived member does not count.
    s.archive_member(&Actor::Human, ids[0]).unwrap();
    s.save_draft(&Actor::Human, plan.id, Some(&draft)).unwrap();
    assert_eq!(approve(&mut s).unwrap().len(), 1);
}

#[test]
fn a_draft_card_matches_a_route_with_clean_tags() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let team = s.team("api").unwrap();
    let mut wf = s.workflow("api").unwrap();
    wf.max_runs = 30;
    wf.changes.enabled = true;
    wf.review_rounds = 1;
    let author = AgentChoice { member: Some(ana), ..Default::default() };
    wf.routes = vec![Route { tag: "ui".into(), choice: author, ..Default::default() }];
    for tag in ["#UI", "UI", "web ui"] {
        let item = PlanItem { tags: vec![tag.into()], reviewers: Some(choice(None, &[ana])), ..Default::default() };
        let warnings = wf.draft_reviewers(&item, &team).warnings;
        assert_eq!(warnings, [ReviewerWarning::AuthorReviews("Ana".into())], "{tag}");
    }
}

#[test]
fn a_new_card_drops_the_reviewers_that_do_not_exist() {
    let mut s = setup();
    let ana = member(&mut s, "api", "Ana");
    let team = s.team("api").unwrap();
    let wf = s.workflow("api").unwrap();
    let same = choice(Some(&[]), &[]);
    assert_eq!(wf.existing_reviewers(&same, &team), Some(same));
    let old = choice(Some(&[0, 99]), &[ana, 99]);
    assert_eq!(wf.existing_reviewers(&old, &team), Some(choice(Some(&[0]), &[ana])));
    // Nothing is left, so the card follows the project.
    assert_eq!(wf.existing_reviewers(&choice(Some(&[99]), &[99]), &team), None);
}
