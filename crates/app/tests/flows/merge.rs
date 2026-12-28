use std::sync::atomic::AtomicBool;

use kartaro_app::merge::{MergeChoice, MergeOf, MergeStart, MergeState, fix_plan};
use kartaro_app::summary::{Line, Mark, Summary};
use kartaro_core::check::CheckOutcome;
use kartaro_core::conflicts::Conflict;
use kartaro_core::merge::MergeKind;
use kartaro_core::merge_check::Outcome;

use super::*;

fn choice(start: &MergeStart, target: &str, force: bool) -> MergeChoice {
    MergeChoice { target: target.into(), kind: MergeKind::Merge, message: start.message.clone(), force }
}

/// The state of the merge into `main`, with what git knows now.
fn summary(start: &MergeStart, failed: Option<&CheckOutcome>, busy: Option<u64>, conflicts: &[Conflict]) -> Summary {
    let (targets, preview) = (start.targets(), start.preview("main").map_err(|e| e.to_string()));
    start.summary(&MergeState { targets: &targets, target: "main", preview: Some(&preview), failed, busy, conflicts })
}

fn good(text: &str) -> Line {
    Line::State(Mark::Good, text.into())
}

/// Runs the merge with the settings of now.
fn run(b: &Bench, start: &MergeStart, force: bool, stop: bool) -> Result<Outcome, Error> {
    let request = start.request(&b.s, &b.dir, choice(start, "main", force))?;
    start.run(&request, &b.db(), &AtomicBool::new(stop))
}

#[test]
fn a_card_merges_and_goes_to_done() {
    let mut b = Bench::new("merge");
    b.card("Title");
    assert!(MergeStart::card(&b.s, "api#1").unwrap().is_none());
    b.work("f", "x\n", Status::Review);
    let start = MergeStart::card(&b.s, "api#1").unwrap().unwrap();
    assert_eq!((start.reference.as_str(), start.message.as_str()), ("api#1", "Title (api#1)"));
    assert!(matches!(start.of, MergeOf::Card(_)) && !start.checks && !start.changes_rule);

    let targets = start.targets();
    assert_eq!(targets.all, ["main"]);
    assert_eq!((targets.first.as_str(), targets.base.as_deref()), ("main", Some("main")));
    assert!(!targets.new_folder);
    let preview = start.preview("main").unwrap();
    assert_eq!((preview.commits, preview.files, preview.conflicts.len()), (1, 1, 0));

    let s = summary(&start, None, None, &[]);
    assert_eq!((s.lines, s.ready), (vec![good("No conflict. 1 commit, 1 file, +1 −0")], true));
    assert_eq!((targets.other_base("main"), targets.other_base("dev").is_some()), (None, true));
    let other = Conflict { reference: "api#7".into(), files: vec!["f".into()], real: true };
    let s = summary(&start, None, None, &[other]);
    assert_eq!(s.lines[1], Line::State(Mark::OtherCard { real: true }, "Conflicts with api#7: f".into()));
    let state =
        MergeState { targets: &targets, target: "main", preview: None, failed: None, busy: None, conflicts: &[] };
    let s = start.summary(&state);
    assert_eq!((s.lines, s.ready), (vec![Line::State(Mark::Wait, "Calculating the merge…".into())], false));

    let Outcome::Merged(merged) = run(&b, &start, false, false).unwrap() else { panic!("no merge") };
    assert_eq!(b.status("api#1"), Status::Review);
    let s = summary(&start, None, None, &[]);
    assert_eq!(s.lines, [good("main already has all the code of this branch.")]);
    start.finish(&mut b.s, &merged, true).unwrap();
    assert_eq!(b.status("api#1"), Status::Done);
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), merged.commit);
    assert_eq!(std::fs::read_to_string(b.repo.join("f")).unwrap(), "x\n");
    // The card is not in review now.
    assert!(start.allowed(&b.s).is_err() && run(&b, &start, false, false).is_err());
}

#[test]
fn a_failed_or_stopped_check_changes_nothing() {
    let mut b = Bench::new("merge-check");
    b.card("Title");
    b.work("f", "x\n", Status::Review);
    b.s.set_check(&Actor::Human, "api", "echo broken; exit 3", 20).unwrap();
    let main = git(&b.repo, &["rev-parse", "main"]);
    let start = MergeStart::card(&b.s, "api#1").unwrap().unwrap();
    assert!(start.checks);
    assert!(matches!(&summary(&start, None, None, &[]).lines[1], Line::Detail(t) if t.starts_with("The check")));
    let working = summary(&start, None, Some(7), &[]);
    assert_eq!(working.lines[1], Line::Working("Checking the merged code…".into(), 7));
    let Outcome::Failed(outcome) = run(&b, &start, false, false).unwrap() else { panic!("no failure") };
    let text = start.problem("main", Some(&outcome), &[]);
    assert!(text.contains("this card") && text.contains("broken"), "{text}");
    // The human can merge after a failed check.
    let s = summary(&start, Some(&outcome), None, &[]);
    assert!(
        s.ready && matches!(&s.lines[1], Line::State(Mark::Bad, t) if t.ends_with("main did not change.")),
        "{s:?}"
    );
    assert!(matches!(&s.lines[2], Line::Output(t) if t.contains("broken")) && matches!(s.lines[3], Line::Next(_)));
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), main);
    b.s.set_check(&Actor::Human, "api", "sleep 20", 30).unwrap();
    assert!(matches!(run(&b, &start, false, true).unwrap(), Outcome::Stopped));
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), main);
    // The card moves while the check works.
    b.s.set_check(&Actor::Human, "api", "true", 20).unwrap();
    let request = start.request(&b.s, &b.dir, choice(&start, "main", false)).unwrap();
    b.update("api#1", to(Status::Todo));
    assert!(start.run(&request, &b.db(), &AtomicBool::new(false)).is_err());
    assert_eq!(git(&b.repo, &["rev-parse", "main"]), main);
    // The human merges after a failed check.
    b.update("api#1", to(Status::Review));
    b.s.set_check(&Actor::Human, "api", "exit 3", 20).unwrap();
    assert!(matches!(run(&b, &start, true, false).unwrap(), Outcome::Merged(_)));
}

#[test]
fn a_conflict_gives_a_text_for_the_agent() {
    let mut b = Bench::new("merge-conflict");
    b.card("Title");
    b.work("a", "two\n", Status::Review);
    commit(&b.repo, "a", "three\n");
    let start = MergeStart::card(&b.s, "api#1").unwrap().unwrap();
    let conflicts = start.preview("main").unwrap().conflicts;
    assert_eq!(conflicts, ["a"]);
    let s = summary(&start, None, None, &[]);
    assert!(s.conflict && !s.ready);
    assert_eq!(s.lines[..2], [Line::State(Mark::Bad, "Conflict with main in 1 file".into()), Line::File("a".into())]);
    let text = start.problem("main", None, &conflicts);
    assert!(text.contains("this card") && text.contains("main"), "{text}");
    assert!(run(&b, &start, false, false).is_err());
    assert_eq!(std::fs::read_to_string(b.repo.join("a")).unwrap(), "three\n");
}

#[test]
fn a_plan_merges_and_can_get_a_card_that_fixes_it() {
    let mut b = Bench::new("merge-plan");
    let id = b.finished_plan(&format!("{}\nmore", "x".repeat(100)));
    let start = MergeStart::plan(&b.s, id).unwrap();
    assert_eq!((start.of, start.title.as_str()), (MergeOf::Plan(id), "x".repeat(72).as_str()));
    assert!(start.changes_rule, "the stage of the author is on");
    let problem = start.problem("main", None, &["a".into()]);
    let fix = fix_plan(&mut b.s, id, "main", &problem).unwrap();
    assert_eq!((fix.title.as_str(), fix.description), ("Fix the merge of the plan with main", problem));
    assert!(start.allowed(&b.s).is_err(), "a card of the plan is open");
    b.update(&fix.reference, to(Status::Done));
    let Outcome::Merged(merged) = run(&b, &start, false, false).unwrap() else { panic!("no merge") };
    start.finish(&mut b.s, &merged, true).unwrap();
    assert_eq!(std::fs::read_to_string(b.repo.join("a")).unwrap(), "two\n");
    assert!(b.s.can_revert_plan(id).is_ok());
}

#[test]
fn a_project_with_no_folder_has_no_merge() {
    let mut b = Bench::new("merge-folder");
    b.card("Title");
    b.work("f", "x\n", Status::Review);
    std::fs::rename(&b.repo, b.dir.join("moved")).unwrap();
    let error = MergeStart::card(&b.s, "api#1").unwrap_err().to_string();
    assert_eq!(error, "The repository folder does not exist.");
}
