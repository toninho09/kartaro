use std::sync::atomic::AtomicBool;

use kartaro_app::merge::{MergeChoice, MergeStart};
use kartaro_app::revert::{RevertOf, RevertStart, archived_text};
use kartaro_app::summary::{Line, Mark};
use kartaro_core::merge::MergeKind;
use kartaro_core::merge_check::Outcome;

use super::*;

fn merge(b: &mut Bench, start: &MergeStart) {
    let choice =
        MergeChoice { target: "main".into(), kind: MergeKind::Merge, message: start.message.clone(), force: false };
    let request = start.request(&b.s, &b.dir, choice).unwrap();
    let Outcome::Merged(merged) = start.run(&request, &b.db(), &AtomicBool::new(false)).unwrap() else {
        panic!("no merge")
    };
    start.finish(&mut b.s, &merged, false).unwrap();
}

#[test]
fn a_card_reverts_and_goes_to_backlog() {
    let mut b = Bench::new("revert");
    b.card("Title");
    assert!(RevertStart::card(&b.s, "api#1").is_err());
    b.work("f", "x\n", Status::Review);
    let start = MergeStart::card(&b.s, "api#1").unwrap().unwrap();
    merge(&mut b, &start);
    let start = RevertStart::card(&b.s, "api#1").unwrap();
    assert_eq!((start.name.as_str(), start.of.target(), start.of.commits().len()), ("api#1", "main", 1));
    assert!(!start.checks && start.of.dependents().is_empty() && start.message.contains("Title"));
    let preview = start.preview().unwrap();
    assert_eq!((preview.files, preview.conflicts.len(), preview.reverted), (1, 0, false));
    let s = start.summary(Some(&Ok(preview)));
    assert_eq!((s.lines, s.ready), (vec![Line::State(Mark::Good, "No conflict. 1 file, +0 −1".into())], true));
    let s = start.summary(Some(&Err("no branch".into())));
    assert_eq!((s.lines, s.ready), (vec![Line::State(Mark::Bad, "no branch".into())], false));
    assert!(!start.summary(None).ready && start.note().starts_with("The card goes to Backlog."));

    let start = start.read_again(&b.s).unwrap();
    // The worktree of the card still has the branch open.
    let error = start.run(&start.message).unwrap_err().to_string();
    assert!(error.contains("api#1") && b.repo.join("f").exists(), "{error}");
    b.close_worktrees();
    let done = start.run(&start.message).unwrap();
    assert!(!b.repo.join("f").exists());
    start.finish(&mut b.s, &done, "the reason".into()).unwrap();
    assert_eq!(b.status("api#1"), Status::Backlog);
    assert_eq!(b.s.task_detail("api#1").unwrap().comment_list.last().unwrap().body, "the reason");
    assert!(start.read_again(&b.s).is_err());
}

#[test]
fn a_new_merge_stops_an_old_revert() {
    let mut b = Bench::new("revert-old");
    b.card("Title");
    b.work("f", "x\n", Status::Review);
    let start = MergeStart::card(&b.s, "api#1").unwrap().unwrap();
    merge(&mut b, &start);
    let old = RevertStart::card(&b.s, "api#1").unwrap();
    b.update("api#1", to(Status::Todo));
    b.work("g", "y\n", Status::Review);
    let start = MergeStart::card(&b.s, "api#1").unwrap().unwrap();
    merge(&mut b, &start);
    assert_eq!(old.read_again(&b.s).unwrap_err().to_string(), "the merges of api#1 changed; try again");
}

#[test]
fn a_plan_reverts_with_its_cards() {
    let mut b = Bench::new("revert-plan");
    let id = b.finished_plan("The goal\nmore");
    let start = MergeStart::plan(&b.s, id).unwrap();
    merge(&mut b, &start);
    let start = RevertStart::plan(&b.s, id).unwrap().read_again(&b.s).unwrap();
    assert_eq!((start.name.as_str(), start.title.as_str()), (format!("plan #{id}").as_str(), "The goal"));
    let RevertOf::Plan(_, plan) = &start.of else { panic!("not a plan") };
    assert_eq!((archived_text(plan), start.of.target(), start.of.dependents().len()), (None, "main", 0));
    b.close_worktrees();
    let done = start.run(&start.message).unwrap();
    start.finish(&mut b.s, &done, String::new()).unwrap();
    assert_eq!(std::fs::read_to_string(b.repo.join("a")).unwrap(), "one\n");
    assert_eq!(b.status("api#1"), Status::Backlog);
}

#[test]
fn the_text_of_the_archived_parts() {
    let plan = PlanRevert {
        merge_ids: vec![1],
        branch: "b".into(),
        target: "main".into(),
        commits: vec!["c".into()],
        cards: 2,
        archived_cards: 2,
        archived: true,
        dependents: Vec::new(),
    };
    let text = "Archived cards that also go to Backlog: 2. The plan is archived, and it comes back.";
    assert_eq!(archived_text(&plan).as_deref(), Some(text));
}
