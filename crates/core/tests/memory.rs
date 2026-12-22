//! The rules of the memory of a project (P-43).

#![allow(clippy::unwrap_used)]

use kartaro_core::*;

fn setup() -> (Service, Actor) {
    let mut s = Service::open_in_memory().unwrap();
    s.create_project("api", "API").unwrap();
    s.create_project("web", "Web").unwrap();
    (s, Actor::Agent("claude".into()))
}

fn bodies(notes: &[Note]) -> Vec<&str> {
    notes.iter().map(|n| n.body.as_str()).collect()
}

#[test]
fn an_agent_suggests_and_the_human_decides() {
    let (mut s, agent) = setup();
    s.add_note(&agent, "api", "  Use tabs ").unwrap();
    s.add_note(&agent, "web", "Other").unwrap();
    s.add_note(&Actor::Human, "api", "No new dependency").unwrap();
    assert_eq!(bodies(&s.memory("api").unwrap()), ["No new dependency"]);
    let pending = s.pending_notes().unwrap();
    assert_eq!(bodies(&pending), ["Use tabs", "Other"]);
    assert_eq!((pending[0].author.as_str(), pending[0].project.as_str()), ("claude", "api"));

    for result in [s.accept_note(&agent, pending[0].id, "x"), s.delete_note(&agent, pending[0].id)] {
        assert!(matches!(result, Err(Error::Forbidden(_))));
    }
    s.accept_note(&Actor::Human, pending[0].id, "Use tabs in Go").unwrap();
    s.delete_note(&Actor::Human, pending[1].id).unwrap();
    assert!(s.pending_notes().unwrap().is_empty());
    assert_eq!(bodies(&s.memory("api").unwrap()), ["Use tabs in Go", "No new dependency"]);
    assert!(matches!(s.delete_note(&Actor::Human, pending[1].id), Err(Error::NotFound(_))));

    s.add_note(&agent, "web", "Other").unwrap();
    s.archive_project("web", true).unwrap();
    assert!(s.pending_notes().unwrap().is_empty());
}

#[test]
fn the_memory_has_limits() {
    let (mut s, agent) = setup();
    let fails = |r: Result<(), Error>, text: &str| {
        let e = r.unwrap_err().to_string();
        assert!(e.contains(text), "{e}");
    };
    fails(s.add_note(&agent, "api", "  "), "empty");
    fails(s.add_note(&agent, "api", &"é".repeat(1001)), "1000 characters");
    s.add_note(&agent, "api", "same").unwrap();
    fails(s.add_note(&agent, "api", "same "), "already");
    fails(s.add_note(&Actor::Human, "api", "same"), "already");
    for i in 1..20 {
        s.add_note(&agent, "api", &format!("n{i}")).unwrap();
    }
    fails(s.add_note(&agent, "api", "more"), "20 notes wait");
    s.add_note(&agent, "web", "more").unwrap();

    for i in 0..8 {
        s.add_note(&Actor::Human, "api", &format!("{i}{}", "x".repeat(999))).unwrap();
    }
    fails(s.add_note(&Actor::Human, "api", &"y".repeat(300)), "full");
    let id = s.pending_notes().unwrap()[0].id;
    fails(s.accept_note(&Actor::Human, id, &"y".repeat(300)), "full");
    // An edit does not count the old text of the note.
    let first = s.memory("api").unwrap()[0].id;
    s.accept_note(&Actor::Human, first, &"z".repeat(1000)).unwrap();
}

#[test]
fn an_answer_becomes_a_note() {
    let q = |text: &str| Question { question: text.into(), ..Default::default() };
    let a = Answer { selected: vec!["A".into(), "B".into()], other: Some("and C".into()) };
    assert_eq!(answer_note(&q("Which one? "), &a), "Which one?\nA, B, and C");
    let long = answer_note(&q(&"é".repeat(3000)), &a);
    assert!(long.ends_with("é…\nA, B, and C") && long.chars().count() == MAX_NOTE_CHARS);
    let other = Answer { selected: vec![], other: Some("x".repeat(3000)) };
    assert_eq!(answer_note(&q("Which one?"), &other).chars().count(), MAX_NOTE_CHARS);
}
