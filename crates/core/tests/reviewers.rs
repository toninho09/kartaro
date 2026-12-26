//! The rules of the reviewers of a workflow (P-122).

#![allow(clippy::unwrap_used)]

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
