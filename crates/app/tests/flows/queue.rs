use kartaro_app::queue::{QueueStart, order};
use kartaro_core::merge::MergeKind;

use super::*;

/// The cards `api#1` to `api#3` are selected. Two of them are in review with a branch.
fn bench(name: &str) -> (Bench, QueueStart) {
    let mut b = Bench::new(name);
    for (file, title) in [("f", "First"), ("g", "Second")] {
        b.card(title);
        b.work(file, "x\n", Status::Review);
    }
    b.card("Third");
    let start = QueueStart::new(&b.s, &selected(&b)).unwrap().unwrap();
    (b, start)
}

fn selected(b: &Bench) -> Vec<Task> {
    ["api#1", "api#2", "api#3"].map(|r| b.s.task(r).unwrap()).into()
}

#[test]
fn the_cards_with_a_branch_go_in_the_queue() {
    let (mut b, start) = bench("queue");
    let names: Vec<_> = start.cards.iter().map(|c| (c.reference.as_str(), c.title.as_str())).collect();
    assert_eq!((names.as_slice(), start.left_out), ([("api#1", "First"), ("api#2", "Second")].as_slice(), 1));
    let branches = start.branches();
    assert_eq!((branches.targets.as_slice(), branches.first.as_str()), (["main".to_string()].as_slice(), "main"));
    for (card, commit) in start.cards.iter().zip(branches.commits) {
        let commit = commit.unwrap();
        assert_eq!(commit, git(&b.repo, &["rev-parse", &card.branch]));
        let order = order(card, commit.clone(), &branches.first, MergeKind::Squash, true);
        assert_eq!((&order.message, &order.branch_commit), (&format!("{} ({})", card.title, card.reference), &commit));
        b.s.queue_merge(&Actor::Human, &card.reference, &order).unwrap();
    }
    assert_eq!(b.s.merge_queue().unwrap().len(), 2);
}

#[test]
fn a_card_with_no_branch_has_no_commit() {
    let (b, mut start) = bench("queue-none");
    start.cards[0].branch = "gone".into();
    let commits = start.branches().commits;
    assert!(commits[0].is_none() && commits[1].is_some());
    assert!(QueueStart::new(&b.s, &[b.s.task("api#3").unwrap()]).unwrap().is_none());
}

#[test]
fn the_cards_of_two_projects_do_not_merge_together() {
    let (mut b, _) = bench("queue-two");
    b.s.create_project("web", "Web").unwrap();
    let mut tasks = selected(&b);
    // The branch of `api#2` with the project of another card.
    tasks[1].project = "web".into();
    let error = QueueStart::new(&b.s, &tasks).unwrap_err().to_string();
    assert_eq!(error, "Select the cards of one project to merge them");
}
