//! The rules of the memory of a project (P-43).

#![allow(clippy::unwrap_used)]

use kartaro_core::config::RunMode;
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

    // An agent cannot suggest a discarded note again. The human can add it.
    let again = s.add_note(&agent, "web", "Other").unwrap_err().to_string();
    assert!(again.contains("discarded"), "{again}");
    s.add_note(&agent, "web", "Another").unwrap();
    s.add_note(&Actor::Human, "web", "Other").unwrap();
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

/// The reviewer sees the notes of the other cards, to find a problem that comes again (P-65).
#[test]
fn the_reviewer_gets_the_notes_of_the_other_cards() {
    let (mut s, agent) = setup();
    s.link_repo("api", "path:/nowhere", Some(&std::env::temp_dir())).unwrap();
    let review =
        Rule { enabled: true, mode: Some(RunMode::Headless), choice: AgentChoice::of("codex"), ..Default::default() };
    s.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let add = |s: &mut Service, key: &str, text: &str| {
        let t = s.create_task(&Actor::Human, key, NewTask { title: "t".into(), ..Default::default() }).unwrap();
        let up = TaskUpdate { comment: Some(text.into()), ..Default::default() };
        s.update_task(&Actor::Human, &t.reference, up).unwrap();
        t.reference
    };
    let long = format!("Review: changes\n\nClose the\nfile {}", "é".repeat(400));
    let card = add(&mut s, "api", "Review: changes\n\nmy own card");
    add(&mut s, "api", &long);
    add(&mut s, "api", "an ordinary comment");
    add(&mut s, "api", "Review: approve\n\ngood");
    add(&mut s, "web", "Review: changes\n\nanother project");
    s.add_note(&agent, "api", "waits").unwrap();
    s.add_note(&agent, "api", "bad idea").unwrap();
    let bad = s.pending_notes().unwrap()[1].id;
    s.delete_note(&Actor::Human, bad).unwrap();
    assert_eq!(s.review_history(&card).unwrap(), None, "no review run");

    let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    s.update_task(&Actor::Human, &card, up).unwrap();
    let candidate = s.run_candidates("api").unwrap().remove(0);
    s.claim_run(&candidate, &config::Config::default()).unwrap().unwrap();
    let h = s.review_history(&card).unwrap().unwrap();
    assert_eq!(h.notes.len(), 1, "{h:?}");
    assert_eq!((h.notes[0].reference.as_str(), &h.notes[0].path), ("api#2", &None));
    assert!(h.notes[0].body.starts_with("Close the file é") && h.notes[0].body.ends_with('…'));
    assert_eq!(h.notes[0].body.chars().count(), 200);
    assert_eq!(h.suggestions, ["waits", "bad idea"]);

    for _ in 0..30 {
        add(&mut s, "api", &long);
    }
    let h = s.review_history(&card).unwrap().unwrap();
    let bytes: usize = h.notes.iter().map(|n| n.body.len() + n.reference.len()).sum();
    assert!(h.notes.len() > 5 && bytes <= 3072, "{} {bytes}", h.notes.len());
    assert_eq!(review_note(&"a".repeat(3000)).chars().count(), MAX_NOTE_CHARS);
}
