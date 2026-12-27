use kartaro_app::undo::UndoStack;

use super::*;

fn retag(tag: &str) -> TaskUpdate {
    TaskUpdate { tags: Some(vec![tag.into()]), ..Default::default() }
}

/// Changes a card like the human and records it.
fn edit(b: &mut Bench, stack: &mut UndoStack, reference: &str, up: TaskUpdate, batch: Option<u64>) {
    let before = b.s.task(reference).unwrap();
    let after = b.update(reference, up.clone());
    if up.status.is_some() {
        stack.moved(&before, &after, batch);
    } else {
        stack.edited(&before, &after, &up, batch);
    }
}

#[test]
fn a_move_and_an_edit_come_back() {
    let mut b = Bench::new("undo");
    b.card("a");
    let mut stack = UndoStack::default();
    edit(&mut b, &mut stack, "api#1", retag("x"), None);
    edit(&mut b, &mut stack, "api#1", to(Status::Backlog), None);
    // The same values add nothing.
    edit(&mut b, &mut stack, "api#1", retag("x"), None);
    edit(&mut b, &mut stack, "api#1", to(Status::Backlog), None);
    let done = stack.undo(&mut b.s).unwrap();
    assert_eq!((done.reference.as_str(), done.text.as_str()), ("api#1", "Moved back api#1 to Todo"));
    assert_eq!(b.status("api#1"), Status::Todo);
    assert_eq!(stack.undo(&mut b.s).unwrap().text, "Restored api#1");
    assert!(b.s.task("api#1").unwrap().tags.is_empty());
    assert_eq!(stack.undo(&mut b.s).unwrap_err(), "Nothing to undo");
}

#[test]
fn a_batch_comes_back_together_without_the_cards_that_changed() {
    let mut b = Bench::new("undo-batch");
    let cards = ["a", "b", "c", "d"].map(|title| b.card(title).reference);
    let mut stack = UndoStack::default();
    edit(&mut b, &mut stack, &cards[3], retag("single"), None);
    for card in &cards {
        edit(&mut b, &mut stack, card, to(Status::Backlog), Some(1));
    }
    for card in &cards {
        edit(&mut b, &mut stack, card, retag("x"), Some(2));
    }
    b.update(&cards[0], retag("other"));
    assert_eq!(stack.undo(&mut b.s).unwrap().text, "Restored 3 cards (1 card changed since)");
    b.update(&cards[1], to(Status::Review));
    b.s.delete_task(&Actor::Human, &cards[2]).unwrap();
    assert_eq!(stack.undo(&mut b.s).unwrap().text, "Moved back 2 cards to Todo (2 cards changed since)");
    assert_eq!(b.status(&cards[0]), Status::Todo);
    assert_eq!(b.status(&cards[1]), Status::Review);
    // The change before the batch is its own Undo.
    assert_eq!(stack.undo(&mut b.s).unwrap().text, format!("Restored {}", cards[3]));
}

#[test]
fn a_change_after_it_stops_an_undo() {
    let mut b = Bench::new("undo-late");
    let (one, two) = (b.card("a").reference, b.card("b").reference);
    let mut stack = UndoStack::default();
    edit(&mut b, &mut stack, &one, to(Status::Backlog), None);
    edit(&mut b, &mut stack, &two, retag("x"), None);
    b.s.delete_task(&Actor::Human, &two).unwrap();
    b.update(&one, to(Status::Todo));
    assert_eq!(stack.undo(&mut b.s).unwrap_err(), "api#2 does not exist; nothing to undo");
    assert_eq!(stack.undo(&mut b.s).unwrap_err(), "api#1 moved since; nothing to undo");
}

#[test]
fn each_field_of_an_edit_comes_back() {
    let mut b = Bench::new("undo-fields");
    b.card("a");
    b.card("b");
    let old = b.s.task("api#1").unwrap();
    let nobody = CardReviewers { project: Some(Vec::new()), members: Vec::new() };
    let up = TaskUpdate {
        title: Some("New".into()),
        description: Some("Text".into()),
        tags: Some(vec!["x".into()]),
        priority: Some(Some(0)),
        waits_on: Some(vec!["api#2".into()]),
        human: Some(true),
        agent: Some(Some(AgentChoice::of("fake"))),
        reviewers: Some(Some(nobody)),
        ..Default::default()
    };
    let fields = |t: Task| (t.title, t.description, t.tags, t.priority, t.waits_on, t.human, t.agent, t.reviewers);
    let mut stack = UndoStack::default();
    edit(&mut b, &mut stack, "api#1", up, None);
    let new = fields(b.s.task("api#1").unwrap());
    let old = fields(old);
    assert!(new.0 != old.0 && new.1 != old.1 && new.2 != old.2 && new.3 != old.3, "{new:?}");
    assert!(new.4 != old.4 && new.5 != old.5 && new.6 != old.6 && new.7 != old.7, "{new:?}");
    assert_eq!(stack.undo(&mut b.s).unwrap().text, "Restored api#1");
    assert_eq!(fields(b.s.task("api#1").unwrap()), old);
}
