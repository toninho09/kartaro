//! The page of a draft (P-36, G-113): the stages, the marks of the cards, the notes and the texts of its buttons.

use kartaro_core::plan::{Change, Draft, DraftItem, can_wait, stages};
use kartaro_core::{Plan, PlanItem, PlanState, Status};

use crate::plans::{Tone, cards};

/// The question before a discard: the note and the button.
pub const DISCARD_NOTE: &str = "The draft goes away and Kartaro creates no cards. You cannot undo this.";
pub const REMOVE_NOTE: &str = "Its text goes away. You cannot undo this.";
/// The page of a plan whose agent sent no draft.
pub const NO_PLAN: &str = "The agent did not send a plan";
/// The dialog that starts a plan.
pub const START_NOTE: &str = "The agent opens in Kartaro, reads the repository of the project and can ask you \
                              questions. It sends a draft. No card is created before you approve the draft.";

/// The cards of each stage, as indexes of the draft.
pub fn grid(draft: &Draft) -> Vec<Vec<usize>> {
    let mut grid: Vec<Vec<usize>> = Vec::new();
    for (i, stage) in stages(&draft.items).into_iter().enumerate() {
        let column = stage.saturating_sub(1);
        if grid.len() <= column {
            grid.resize(column + 1, Vec::new());
        }
        grid[column].push(i);
    }
    grid
}

/// "Starts first", "After stage 1". `stage` starts at 0.
pub fn stage_note(stage: usize) -> String {
    if stage == 0 { "Starts first".to_string() } else { format!("After stage {stage}") }
}

/// The stage of the card `i`, from 0, and the cards above and below it in the stage. A move exchanges the card with
/// one of them.
pub fn neighbors(draft: &Draft, i: usize) -> (usize, Option<usize>, Option<usize>) {
    let grid = grid(draft);
    let stage = grid.iter().position(|rows| rows.contains(&i)).unwrap_or(0);
    let rows = grid.get(stage).map_or(&[][..], Vec::as_slice);
    let at = rows.iter().position(|n| *n == i).unwrap_or(0);
    (stage, at.checked_sub(1).map(|n| rows[n]), rows.get(at + 1).copied())
}

/// The change of the card `i` in the last draft of the agent. `None` for a card that the user added, or when the
/// user has an older draft.
pub fn change_of(plan: &Plan, draft: &Draft, i: usize) -> Option<Change> {
    let origin = draft.items.get(i)?.origin?;
    (draft.revision == plan.revision).then(|| plan.changes().0.get(origin - 1).copied())?
}

/// How the card `i` relates to the card `selected`.
pub fn relation(draft: &Draft, selected: usize, i: usize) -> Option<&'static str> {
    let waits = |a: usize, b: usize| draft.items.get(a).is_some_and(|d| d.item.waits_on.contains(&(b + 1)));
    if waits(selected, i) {
        Some("Needed first")
    } else if waits(i, selected) {
        Some("Waits for it")
    } else {
        None
    }
}

/// The marks of the card `i`.
pub fn marks(plan: &Plan, draft: &Draft, selected: usize, i: usize) -> Vec<(&'static str, Tone)> {
    let Some(d) = draft.items.get(i) else { return Vec::new() };
    let mut marks: Vec<_> = relation(draft, selected, i).map(|text| (text, Tone::Accent)).into_iter().collect();
    match change_of(plan, draft, i) {
        Some(Change::New) => marks.push(("New", Tone::Good)),
        Some(Change::Changed(_)) => marks.push(("Changed", Tone::Question)),
        _ => {}
    }
    if d.origin.is_none() {
        marks.push(("Yours", Tone::Muted));
    } else if draft.edited(plan, i) {
        marks.push(("Edited", Tone::Muted));
    }
    if d.item.description.trim().is_empty() {
        marks.push(("No description", Tone::Muted));
    }
    marks
}

/// The state of the plan in the title of its page. `runs`: the agent still runs.
pub fn state(plan: &Plan, draft: &Draft, runs: bool) -> (String, Tone) {
    match plan.state {
        PlanState::Planning => ("The agent makes the plan".into(), Tone::Accent),
        PlanState::Failed => ("Failed".into(), Tone::Danger),
        _ if plan.asked.is_some() && runs => ("The agent changes the draft".into(), Tone::Accent),
        _ => (format!("Draft {}", draft.revision), Tone::Question),
    }
}

/// For example "4 cards · 2 stages · up to 3 at the same time · 1 left out".
pub fn facts(draft: &Draft) -> String {
    let (grid, items) = (grid(draft), &draft.items);
    let out = items.iter().filter(|d| d.skip).count();
    let most = grid.iter().map(|rows| rows.iter().filter(|i| !items[**i].skip).count()).max().unwrap_or(0);
    let stages = if grid.len() == 1 { "1 stage".into() } else { format!("{} stages", grid.len()) };
    let mut facts = vec![cards(items.len()), stages, format!("up to {most} at the same time")];
    if out > 0 {
        facts.push(format!("{out} left out"));
    }
    facts.join(" · ")
}

/// A line between the goal and the stages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// The agent works on the request of the human.
    Working,
    Stopped,
    /// The agent sent a draft, and the human has changes of the old one.
    Newer,
    /// What the last draft changed.
    Changes(String),
    /// The cards that do not wait any more for a card that is left out.
    LeftOut(String),
}

impl Note {
    pub fn text(&self) -> &str {
        match self {
            Note::Working => "The agent changes the draft. It got your changes and comments.",
            Note::Stopped => "The agent stopped before it sent a new draft. Ask again.",
            Note::Newer => "The agent sent a new draft. You still see your changes of the old draft.",
            Note::Changes(text) | Note::LeftOut(text) => text,
        }
    }
}

/// The notes of a draft. `seen` is the revision whose changes the human closed.
pub fn notes(plan: &Plan, draft: &Draft, runs: bool, seen: i64) -> Vec<Note> {
    let mut notes = Vec::new();
    if plan.asked.is_some() {
        notes.push(if runs { Note::Working } else { Note::Stopped });
    }
    if draft.revision < plan.revision {
        notes.push(Note::Newer);
    } else if plan.asked.is_none() && !plan.previous.is_empty() && seen < plan.revision {
        let (changes, removed) = plan.changes();
        let new = changes.iter().filter(|c| **c == Change::New).count();
        let changed = changes.iter().filter(|c| matches!(c, Change::Changed(_))).count();
        notes.push(Note::Changes(format!("New draft: {new} new · {changed} changed · {} removed", removed.len())));
    }
    // A card that is left out does not hold the other cards.
    let items = &draft.items;
    let free: Vec<String> = items
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.skip)
        .flat_map(|(i, d)| d.item.waits_on.iter().map(move |n| (i + 1, *n)))
        .filter(|(_, n)| items.get(n - 1).is_some_and(|d| d.skip))
        .map(|(i, n)| format!("{i} no longer waits for {n}"))
        .collect();
    if !free.is_empty() {
        notes.push(Note::LeftOut(format!("Cards left out: {}", free.join(" · "))));
    }
    notes
}

/// The number of cards that the approval creates.
pub fn count(draft: &Draft) -> usize {
    draft.items.iter().filter(|d| !d.skip).count()
}

/// What the human must know before the approval. `starts_agents`: the workflow starts an agent for a card in Todo.
pub fn hints(plan: &Plan, draft: &Draft, status: Status, starts_agents: bool) -> String {
    let mut hints = Vec::new();
    let empty = draft.items.iter().filter(|d| !d.skip && d.item.description.trim().is_empty()).count();
    if empty > 0 {
        let who = if empty == 1 { "1 card has".into() } else { format!("{empty} cards have") };
        hints.push(format!("{who} no description."));
    }
    let first = grid(draft).first().map_or(0, |rows| rows.iter().filter(|i| !draft.items[**i].skip).count());
    if let Some(plans) = plan.held_by() {
        hints.push(format!("The cards start after plan {plans}."));
    } else if starts_agents && status == Status::Todo && first > 0 {
        hints.push(format!("The workflow can start agents for the {} of stage 1.", cards(first)));
    }
    hints.join(" ")
}

/// The tooltip of "Same agent for all the cards" (P-72). `worktrees`: each card has a worktree. `members`: a card
/// has a member of the team.
pub fn same_agent_text(worktrees: bool, members: bool) -> String {
    let mut text = String::from(if worktrees {
        "The cards start one at a time and continue one conversation. They share one branch, which merges when all of them are done"
    } else {
        "The cards start one at a time and continue one conversation"
    });
    if members {
        text += ". With different members, each member continues its own conversation in its cards";
    }
    text
}

/// The button "Ask for changes".
pub struct Ask {
    pub label: String,
    pub tip: &'static str,
    /// There is something to send.
    pub ready: bool,
}

pub fn ask(plan: &Plan, draft: &Draft, runs: bool) -> Ask {
    // The agent has the last request. When it stopped, the same request can go again.
    let stopped = plan.asked.is_some() && !runs;
    let news = plan.has_news(draft);
    let ready = news || stopped;
    let label = match draft.comments() {
        _ if stopped && !news => "Ask again".to_string(),
        0 => "Ask for changes".to_string(),
        n => format!("Ask for changes ({n})"),
    };
    let tip = if ready {
        "Send your comments and changes to the agent"
    } else if plan.asked.is_some() {
        "The agent has your request. Write a new comment to send more"
    } else {
        "Write a comment on a card or on the plan first"
    };
    Ask { label, tip, ready }
}

/// The index of the first card that has no title and that the approval creates.
pub fn without_title(draft: &Draft) -> Option<usize> {
    draft.items.iter().position(|d| !d.skip && d.item.title.trim().is_empty())
}

/// The positions of the cards that the card `i` can wait for, or waits for already. A card that would make a cycle
/// is not in the list.
pub fn wait_options(items: &[DraftItem], i: usize) -> Vec<usize> {
    let Some(d) = items.get(i) else { return Vec::new() };
    (1..=items.len()).filter(|n| d.item.waits_on.contains(n) || can_wait(items, i, n - 1)).collect()
}

/// The positions of the cards that wait for the card `i`.
pub fn needed_by(items: &[DraftItem], i: usize) -> Vec<usize> {
    (1..=items.len()).filter(|n| items[n - 1].item.waits_on.contains(&(i + 1))).collect()
}

/// Gives the reviewers of the card `from` to the cards that are not left out. No other field changes.
pub fn apply_reviewers(items: &mut [DraftItem], from: usize) {
    let Some(choice) = items.get(from).map(|d| d.item.reviewers.clone()) else { return };
    for d in items.iter_mut().filter(|d| !d.skip) {
        d.item.reviewers = choice.clone();
    }
}

/// One step for each line that has a text.
pub fn steps(text: &str) -> Vec<String> {
    text.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
}

/// The text of a card, one fact on each line, to compare two drafts.
pub fn lines(item: &PlanItem, all: &[PlanItem]) -> Vec<String> {
    let mut lines = vec![item.title.clone()];
    lines.extend(item.priority.map(|p| format!("Priority P{p}")));
    if !item.tags.is_empty() {
        lines.push(format!("Tags {}", item.tags.join(", ")));
    }
    lines.extend(item.waits_on.iter().filter_map(|n| all.get(n - 1)).map(|d| format!("Waits for {}", d.title)));
    lines.extend(item.description.lines().filter(|l| !l.trim().is_empty()).map(str::to_string));
    lines.extend(item.steps.iter().map(|s| format!("Step: {s}")));
    lines
}

/// The lines that are only in `before`, then the lines that are only in `after`. `true`: the line is new.
pub fn changed_lines(before: &[String], after: &[String]) -> Vec<(bool, String)> {
    let gone = before.iter().filter(|l| !after.contains(l)).map(|l| (false, l.clone()));
    gone.chain(after.iter().filter(|l| !before.contains(l)).map(|l| (true, l.clone()))).collect()
}

/// The texts of the card `i` before and after the last draft of the agent. `None`: the agent did not change it.
pub fn before_and_after<'a>(plan: &'a Plan, draft: &Draft, i: usize) -> Option<(&'a PlanItem, &'a PlanItem)> {
    let Some(Change::Changed(old)) = change_of(plan, draft, i) else { return None };
    plan.previous.get(old).zip(draft.items[i].origin.and_then(|n| plan.items.get(n - 1)))
}

#[cfg(test)]
mod tests {
    use kartaro_core::workflow::AgentChoice;
    use kartaro_core::{Actor, CardReviewers, Service};

    use super::*;

    fn item(title: &str, waits_on: &[usize]) -> PlanItem {
        PlanItem { title: title.into(), waits_on: waits_on.to_vec(), ..Default::default() }
    }

    /// A plan with the drafts `drafts`.
    fn plan(drafts: &[&[PlanItem]]) -> (Service, Plan) {
        let mut s = Service::open_in_memory().unwrap();
        s.create_project("api", "API").unwrap();
        let id = s.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
        for items in drafts {
            s.propose_plan(&Actor::Agent("claude".into()), id, None, items).unwrap();
        }
        let plan = s.plan(id).unwrap();
        (s, plan)
    }

    #[test]
    fn the_stages_have_the_cards_that_can_work_at_the_same_time() {
        let (_, plan) = plan(&[&[item("a", &[]), item("b", &[1]), item("c", &[]), item("d", &[2])]]);
        let mut draft = plan.draft();
        assert_eq!(grid(&draft), [vec![0, 2], vec![1], vec![3]]);
        assert_eq!((stage_note(0), stage_note(2)), ("Starts first".into(), "After stage 2".into()));
        assert_eq!(neighbors(&draft, 0), (0, None, Some(2)));
        assert_eq!(neighbors(&draft, 2), (0, Some(0), None));
        assert_eq!(neighbors(&draft, 3), (2, None, None));
        assert_eq!(facts(&draft), "4 cards · 3 stages · up to 2 at the same time");
        assert_eq!((relation(&draft, 1, 0), relation(&draft, 1, 3)), (Some("Needed first"), Some("Waits for it")));
        assert_eq!(relation(&draft, 1, 2), None);
        // A card that waits for `b` cannot hold it.
        assert_eq!(wait_options(&draft.items, 1), [1, 3]);
        assert_eq!(needed_by(&draft.items, 1), [4]);

        draft.items[0].skip = true;
        assert_eq!(count(&draft), 3);
        assert!(facts(&draft).ends_with("1 left out"));
        assert_eq!(notes(&plan, &draft, false, 0), [Note::LeftOut("Cards left out: 2 no longer waits for 1".into())]);
        assert!(grid(&Draft::default()).is_empty());
        assert!(wait_options(&[], 0).is_empty());
    }

    #[test]
    fn the_marks_and_the_notes_show_what_the_agent_changed() {
        let first = [item("a", &[]), item("b", &[])];
        let second = [PlanItem { priority: Some(1), ..item("a", &[]) }, item("c", &[1])];
        let (_, plan) = plan(&[&first, &second]);
        let mut draft = plan.draft();
        let none = ("No description", Tone::Muted);
        assert_eq!(marks(&plan, &draft, 0, 0), [("Changed", Tone::Question), none]);
        assert_eq!(marks(&plan, &draft, 0, 1), [("Waits for it", Tone::Accent), ("New", Tone::Good), none]);
        let changes = Note::Changes("New draft: 1 new · 1 changed · 1 removed".into());
        assert_eq!(notes(&plan, &draft, false, 0), [changes]);
        assert!(notes(&plan, &draft, false, plan.revision).is_empty());
        let (before, after) = before_and_after(&plan, &draft, 0).unwrap();
        let changed = changed_lines(&lines(before, &plan.previous), &lines(after, &plan.items));
        assert_eq!(changed, [(true, "Priority P1".to_string())]);
        assert!(before_and_after(&plan, &draft, 1).is_none());

        draft.items[0].item.description = "What to do".into();
        draft.items.push(DraftItem::default());
        assert_eq!(marks(&plan, &draft, 1, 0)[1..], [("Changed", Tone::Question), ("Edited", Tone::Muted)]);
        assert_eq!(marks(&plan, &draft, 0, 2), [("Yours", Tone::Muted), none]);
        assert_eq!(without_title(&draft), Some(2));
        assert!(marks(&plan, &draft, 0, 9).is_empty());
    }

    #[test]
    fn the_request_of_the_human_goes_one_time_and_again_when_the_agent_stopped() {
        let (mut s, plan) = plan(&[&[item("a", &[])]]);
        let mut draft = plan.draft();
        let nothing = ask(&plan, &draft, true);
        assert!(!nothing.ready && nothing.label == "Ask for changes" && nothing.tip.contains("first"));
        draft.notes = "Smaller cards".into();
        let ready = ask(&plan, &draft, true);
        assert!(ready.ready && ready.label == "Ask for changes (1)" && ready.tip.starts_with("Send"));
        assert_eq!(state(&plan, &draft, true), ("Draft 1".into(), Tone::Question));

        let asked = s.ask_plan_changes(&Actor::Human, plan.id, &draft).unwrap();
        let draft = asked.draft();
        let waits = ask(&asked, &draft, true);
        assert!(!waits.ready && waits.tip.contains("has your request"));
        assert_eq!(state(&asked, &draft, true).0, "The agent changes the draft");
        assert_eq!(notes(&asked, &draft, true, 0), [Note::Working]);
        let again = ask(&asked, &draft, false);
        assert!(again.ready && again.label == "Ask again");
        assert_eq!(notes(&asked, &draft, false, 0), [Note::Stopped]);
        assert!(Note::Working.text().contains("changes the draft") && Note::Stopped.text().contains("Ask again"));

        // The human changes the draft while the agent works on the next one.
        s.save_draft(&Actor::Human, plan.id, Some(&draft)).unwrap();
        s.propose_plan(&Actor::Agent("claude".into()), plan.id, None, &[item("b", &[])]).unwrap();
        let newer = s.plan(plan.id).unwrap();
        assert_eq!(notes(&newer, &draft, false, 9)[0], Note::Newer);
        assert!(Note::Newer.text().contains("a new draft"));
        assert_eq!(change_of(&newer, &draft, 0), None);

        s.fail_plan(plan.id, "x").unwrap();
        let failed = Plan { state: PlanState::Failed, ..newer.clone() };
        assert_eq!(state(&failed, &draft, false).1, Tone::Danger);
        let planning = Plan { state: PlanState::Planning, ..newer };
        assert_eq!(state(&planning, &draft, false).0, "The agent makes the plan");
    }

    #[test]
    fn the_hints_tell_what_the_approval_starts() {
        let (mut s, plan) = plan(&[&[PlanItem { description: "x".into(), ..item("a", &[]) }, item("b", &[1])]]);
        let draft = plan.draft();
        let text = "1 card has no description. The workflow can start agents for the 1 card of stage 1.";
        assert_eq!(hints(&plan, &draft, Status::Todo, true), text);
        assert_eq!(hints(&plan, &draft, Status::Backlog, true), "1 card has no description.");
        let other = s.start_plan(&Actor::Human, "api", "First", AgentChoice::of("claude")).unwrap().id;
        s.set_plan_waits(&Actor::Human, plan.id, &[other]).unwrap();
        let held = s.plan(plan.id).unwrap();
        assert!(hints(&held, &draft, Status::Todo, true).ends_with(&format!("The cards start after plan #{other}.")));
        assert!(!same_agent_text(false, false).contains("branch") && same_agent_text(true, true).contains("members"));
    }

    #[test]
    fn all_the_cards_get_only_the_reviewers() {
        let card = |title: &str, skip: bool, members: Option<&[i64]>| {
            let reviewers = members.map(|m| CardReviewers { project: None, members: m.to_vec() });
            DraftItem { item: PlanItem { reviewers, ..item(title, &[]) }, skip, ..Default::default() }
        };
        let mut items = vec![card("a", false, None), card("b", false, Some(&[1])), card("c", true, Some(&[2]))];
        apply_reviewers(&mut items, 1);
        assert_eq!(items, [card("a", false, Some(&[1])), card("b", false, Some(&[1])), card("c", true, Some(&[2]))]);
        // A card with no choice makes all of them follow the project.
        items[0].item.reviewers = None;
        apply_reviewers(&mut items, 0);
        assert_eq!(items[1], card("b", false, None));
        apply_reviewers(&mut items, 9);
        assert_eq!(steps("one\n \n two"), ["one", " two"]);
    }

    #[test]
    fn the_text_of_a_card_has_one_fact_on_each_line() {
        let all = [item("first", &[]), item("second", &[1])];
        let full = PlanItem {
            tags: vec!["ux".into(), "api".into()],
            description: "one\n\ntwo".into(),
            steps: vec!["try".into()],
            ..item("second", &[1])
        };
        assert_eq!(lines(&full, &all), ["second", "Tags ux, api", "Waits for first", "one", "two", "Step: try"]);
    }
}
