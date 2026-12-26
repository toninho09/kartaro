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

fn bodies(s: &Service, member: i64) -> Vec<String> {
    s.member_notes(member).unwrap().into_iter().map(|n| n.body).collect()
}

/// Two members of `api`, and an agent.
fn two_members() -> (Service, i64, i64, Actor) {
    let mut s = setup();
    let ana = s.create_member(&Actor::Human, "api", draft("Ana")).unwrap();
    let bo = s.create_member(&Actor::Human, "api", draft("Bo")).unwrap();
    (s, ana, bo, Actor::Agent("claude".into()))
}

#[test]
fn a_member_writes_its_memory_and_the_history_has_each_change() {
    let (mut s, ana, bo, agent) = two_members();
    let mine = s.add_member_note(&agent, ana, "  Use tabs ").unwrap();
    let theirs = s.add_member_note(&Actor::Human, ana, "No new dependency").unwrap();
    let note = &s.member_notes(ana).unwrap()[0];
    assert_eq!((note.member, note.body.as_str(), note.author.as_str()), (ana, "Use tabs", "claude"));

    let seq = s.last_seq().unwrap();
    s.update_member_note(&agent, ana, theirs, "Few dependencies").unwrap();
    s.delete_member_note(&agent, ana, theirs).unwrap();
    let events = s.events_since(seq).unwrap().unwrap();
    assert_eq!(events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["project.team", "project.team"]);
    s.update_member_note(&Actor::Human, ana, mine, "Use spaces").unwrap();
    assert_eq!(bodies(&s, ana), ["Use spaces"]);
    assert!(bodies(&s, bo).is_empty() && s.memory("api").unwrap().is_empty());

    let history = s.member_note_history(ana).unwrap();
    let lines: Vec<_> = history
        .iter()
        .map(|c| (c.note, c.actor.as_str(), c.action, c.old_body.as_deref(), c.new_body.as_deref()))
        .collect();
    assert_eq!(
        lines,
        [
            (mine, "human", NoteAction::Change, Some("Use tabs"), Some("Use spaces")),
            (theirs, "claude", NoteAction::Delete, Some("Few dependencies"), None),
            (theirs, "claude", NoteAction::Change, Some("No new dependency"), Some("Few dependencies")),
            (theirs, "human", NoteAction::Add, None, Some("No new dependency")),
            (mine, "claude", NoteAction::Add, None, Some("Use tabs")),
        ]
    );
    assert!(s.member_note_history(bo).unwrap().is_empty());
}

#[test]
fn a_write_refuses_a_note_of_another_member() {
    let (mut s, ana, bo, agent) = two_members();
    let note = s.add_member_note(&agent, ana, "Mine").unwrap();
    for actor in [&agent, &Actor::Human] {
        for result in [s.update_member_note(actor, bo, note, "x"), s.delete_member_note(actor, bo, note)] {
            assert!(matches!(result, Err(Error::Forbidden(_))));
        }
    }
    assert!(matches!(s.delete_member_note(&agent, ana, note + 1), Err(Error::NotFound(_))));
    assert!(matches!(s.add_member_note(&agent, bo + 1, "x"), Err(Error::NotFound(_))));
    assert_eq!(bodies(&s, ana), ["Mine"]);
    assert_eq!(s.member_note_history(ana).unwrap().len(), 1);
}

#[test]
fn the_memory_of_a_member_has_limits() {
    let (mut s, ana, bo, agent) = two_members();
    let first = s.add_member_note(&agent, ana, "a").unwrap();
    s.add_member_note(&agent, bo, "b").unwrap();
    for (body, part) in [
        ("  ".to_string(), "the note is empty"),
        ("é".repeat(MAX_NOTE_CHARS + 1), "at most 1000 characters"),
        (" a ".to_string(), "this note already"),
    ] {
        let error = s.add_member_note(&agent, ana, &body).unwrap_err().to_string();
        assert!(error.contains(part), "{error}");
    }
    // The same text is free in the list of another member.
    s.add_member_note(&agent, bo, "a").unwrap();
    for i in 0..MAX_MEMORY_BYTES / MAX_NOTE_CHARS {
        s.add_member_note(&agent, ana, &format!("{i:x>width$}", width = MAX_NOTE_CHARS)).unwrap();
    }
    let big = "y".repeat(MAX_NOTE_CHARS);
    for result in [s.add_member_note(&agent, ana, &big).map(|_| ()), s.update_member_note(&agent, ana, first, &big)] {
        assert!(result.unwrap_err().to_string().contains("delete or shorten a note"));
    }
    s.update_member_note(&agent, ana, first, "a").unwrap();
}

#[test]
fn an_archived_member_keeps_the_notes_and_takes_no_write() {
    let (mut s, ana, _, agent) = two_members();
    let note = s.add_member_note(&agent, ana, "Keep").unwrap();
    s.archive_member(&Actor::Human, ana).unwrap();
    for actor in [&agent, &Actor::Human] {
        for result in [
            s.add_member_note(actor, ana, "x").map(|_| ()),
            s.update_member_note(actor, ana, note, "x"),
            s.delete_member_note(actor, ana, note),
        ] {
            assert!(result.unwrap_err().to_string().contains("the member is archived"));
        }
    }
    assert_eq!(bodies(&s, ana), ["Keep"]);
    s.restore_member(&Actor::Human, ana).unwrap();
    assert_eq!(bodies(&s, ana), ["Keep"]);
    assert_eq!(s.member_note_history(ana).unwrap().len(), 1);
    s.delete_member_note(&agent, ana, note).unwrap();
}

#[test]
fn a_limited_connection_has_no_memory_of_another_project() {
    let mut s = setup();
    let other = s.create_member(&Actor::Human, "web", draft("Bo")).unwrap();
    s.restrict("api").unwrap();
    for result in [
        s.member_notes(other).map(|_| ()),
        s.member_note_history(other).map(|_| ()),
        s.add_member_note(&Actor::Agent("claude".into()), other, "x").map(|_| ()),
    ] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
}
