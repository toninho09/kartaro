//! The rules of the team of a project (P-130).

#![allow(clippy::unwrap_used)]

use kartaro_core::*;

fn setup() -> Service {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.create_project("web", "Web").unwrap();
    s
}

fn draft(name: &str) -> MemberDraft {
    MemberDraft { name: name.into(), choice: AgentChoice::of("claude"), ..Default::default() }
}

fn names(members: &[Member]) -> Vec<&str> {
    members.iter().map(|m| m.name.as_str()).collect()
}

#[test]
fn the_human_creates_and_changes_a_member() {
    let mut s = setup();
    let choice =
        AgentChoice { agent: " claude ".into(), model: "opus ".into(), effort: "high".into(), profile: "rev".into() };
    let new =
        MemberDraft { name: " Ana ".into(), use_for: " Backend ".into(), choice, guideline: " Write tests. ".into() };
    let id = s.create_member(&Actor::Human, "api", new).unwrap();
    let ana = s.member(id).unwrap();
    assert_eq!((ana.project.as_str(), ana.name.as_str()), ("api", "Ana"));
    assert_eq!((ana.use_for.as_str(), ana.guideline.as_str()), ("Backend", "Write tests."));
    assert_eq!((ana.choice.agent.as_str(), ana.choice.model.as_str()), ("claude", "opus"));
    assert_eq!((ana.choice.effort.as_str(), ana.choice.profile.as_str()), ("high", "rev"));
    assert_eq!(ana.archived_at, None);

    let seq = s.last_seq().unwrap();
    s.update_member(&Actor::Human, id, draft("ANA")).unwrap();
    let ana = s.member(id).unwrap();
    assert_eq!((ana.name.as_str(), ana.choice, ana.guideline.as_str()), ("ANA", AgentChoice::of("claude"), ""));
    let events = s.events_since(seq).unwrap().unwrap();
    assert_eq!(events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["project.team"]);
    assert!(matches!(s.member(id + 1), Err(Error::NotFound(_))));
    assert!(matches!(s.update_member(&Actor::Human, id + 1, draft("Bo")), Err(Error::NotFound(_))));
}

#[test]
fn a_member_has_valid_texts() {
    let mut s = setup();
    let ok = MemberDraft {
        name: "é".repeat(MAX_MEMBER_NAME_CHARS),
        use_for: "é".repeat(MAX_USE_FOR_CHARS),
        guideline: "a".repeat(MAX_GUIDELINE_BYTES),
        ..draft("")
    };
    let id = s.create_member(&Actor::Human, "api", ok).unwrap();
    let bad_word = |choice| MemberDraft { choice, ..draft("Bo") };
    let cases = [
        (draft("  "), "name is empty"),
        (draft(&"a".repeat(MAX_MEMBER_NAME_CHARS + 1)), "at most 40 characters"),
        (MemberDraft { use_for: "a".repeat(MAX_USE_FOR_CHARS + 1), ..draft("Bo") }, "at most 200 characters"),
        (MemberDraft { guideline: "a".repeat(MAX_GUIDELINE_BYTES + 1), ..draft("Bo") }, "at most 8 KiB"),
        (bad_word(AgentChoice::default()), "select an agent"),
        (bad_word(AgentChoice { model: "a b".into(), ..AgentChoice::of("claude") }), "not a model name"),
        (bad_word(AgentChoice { effort: "-x".into(), ..AgentChoice::of("claude") }), "not an effort"),
        (bad_word(AgentChoice { profile: "a;b".into(), ..AgentChoice::of("claude") }), "not an agent profile"),
    ];
    for (bad, part) in cases {
        for result in
            [s.create_member(&Actor::Human, "api", bad.clone()).map(|_| ()), s.update_member(&Actor::Human, id, bad)]
        {
            let error = result.unwrap_err().to_string();
            assert!(error.contains(part), "{error}");
        }
    }
    assert_eq!(s.team("api").unwrap().len(), 1);
}

#[test]
fn a_name_is_unique_in_the_active_team_of_a_project() {
    let mut s = setup();
    let first = s.create_member(&Actor::Human, "api", draft("Ágata")).unwrap();
    let other = s.create_member(&Actor::Human, "api", draft("Bo")).unwrap();
    s.create_member(&Actor::Human, "web", draft("Ágata")).unwrap();
    for result in [
        s.create_member(&Actor::Human, "api", draft(" ágata ")).map(|_| ()),
        s.update_member(&Actor::Human, other, draft("ÁGATA")),
    ] {
        assert!(result.unwrap_err().to_string().contains("active member with the name"));
    }

    s.archive_member(&Actor::Human, first).unwrap();
    assert_eq!(names(&s.team("api").unwrap()), ["Bo"]);
    assert_eq!(names(&s.archived_team("api").unwrap()), ["Ágata"]);
    assert!(s.member(first).unwrap().archived_at.is_some());
    let second = s.create_member(&Actor::Human, "api", draft("ágata")).unwrap();
    let error = s.restore_member(&Actor::Human, first).unwrap_err().to_string();
    assert!(error.contains("active member with the name 'Ágata'"), "{error}");

    s.archive_member(&Actor::Human, second).unwrap();
    s.restore_member(&Actor::Human, first).unwrap();
    assert_eq!(names(&s.team("api").unwrap()), ["Ágata", "Bo"]);
    assert_eq!(names(&s.archived_team("api").unwrap()), ["ágata"]);
    assert_eq!(s.member(first).unwrap().archived_at, None);
}

#[test]
fn an_agent_cannot_change_the_team() {
    let mut s = setup();
    let id = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    let agent = Actor::Agent("claude".into());
    for result in [
        s.create_member(&agent, "api", draft("Bo")).map(|_| ()),
        s.update_member(&agent, id, draft("Bo")),
        s.archive_member(&agent, id),
        s.restore_member(&agent, id),
    ] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
    assert_eq!(names(&s.team("api").unwrap()), ["Ana"]);
}

#[test]
fn a_limited_connection_has_only_the_team_of_its_project() {
    let mut s = setup();
    let own = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    let other = s.create_member(&Actor::Human, "web", draft("Bo")).unwrap();
    s.restrict("api").unwrap();
    assert_eq!(names(&s.team("api").unwrap()), ["Ana"]);
    s.member(own).unwrap();
    for result in [
        s.team("web").map(|_| ()),
        s.archived_team("web").map(|_| ()),
        s.member(other).map(|_| ()),
        s.create_member(&Actor::Human, "web", draft("Cy")).map(|_| ()),
        s.update_member(&Actor::Human, other, draft("Cy")),
        s.archive_member(&Actor::Human, other),
        s.restore_member(&Actor::Human, other),
    ] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
}
