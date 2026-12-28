//! The plans of a project (P-38): the list, the progress, the archive and the plans that a plan waits for.

use kartaro_core::{Plan, PlanProgress, PlanState, RunState, Status, Task};

use crate::runs::Runs;

/// The page with no plan: a title and a text.
pub const NOTHING: (&str, &str) = ("No plans yet", "Write a goal. An agent makes the cards, and you follow them here.");
pub const NO_MATCH: &str = "No plans match";
/// The menu "Waits for" with no plan to select.
pub const NO_OTHER_PLAN: &str = "The project has no other open plan";
pub const WAITS_TIP: &str = "The cards start after these plans finish. With worktrees, their code must also be merged";

/// The length of a goal in the menu "Waits for", in characters.
const GOAL_LEN: usize = 60;

/// "1 card", "3 cards".
pub fn cards(n: usize) -> String {
    format!("{n} card{}", if n == 1 { "" } else { "s" })
}

/// The first line of the goal.
pub fn goal_line(plan: &Plan) -> &str {
    plan.goal.lines().next().unwrap_or_default()
}

/// The cards and the plans that hold the card. `None` after its start: they do not stop it any more.
pub fn waits_text(t: &Task) -> Option<String> {
    if !t.waiting || !matches!(t.status, Status::Backlog | Status::Todo) {
        return None;
    }
    let plans = t.waits_on_plans.iter().map(|id| format!("plan #{id}"));
    let waits: Vec<_> = t.waits_on.iter().cloned().chain(plans).collect();
    (!waits.is_empty()).then(|| format!("Waits for {}", waits.join(", ")))
}

/// Why the card needs the user. A card in Review whose reviewer still works does not need the user.
pub fn needs_user(runs: &Runs, t: &Task) -> Option<&'static str> {
    let run = runs.cards.get(&t.id);
    match t.status {
        Status::AwaitingHuman => Some("Asks you"),
        _ if run.is_some_and(|r| r.state == RunState::Failed) => Some("The agent failed"),
        Status::Review if !run.is_some_and(|r| r.state.active()) => Some("Review"),
        _ => None,
    }
}

/// The number of plans that are not finished.
pub fn open_count(plans: &[PlanProgress]) -> usize {
    plans.iter().filter(|p| !p.plan.archived && !p.finished()).count()
}

/// The plans of the list that match the search.
#[derive(Default)]
pub struct Sections<'a> {
    pub drafts: Vec<&'a PlanProgress>,
    pub working: Vec<&'a PlanProgress>,
    pub finished: Vec<&'a PlanProgress>,
    pub archived: Vec<&'a PlanProgress>,
}

impl<'a> Sections<'a> {
    pub fn new(plans: &'a [PlanProgress], query: &str) -> Self {
        let mut all = Self::default();
        for p in plans.iter().filter(|p| p.matches(query)) {
            let section = if p.plan.archived {
                &mut all.archived
            } else if p.plan.state != PlanState::Approved {
                &mut all.drafts
            } else if p.finished() {
                &mut all.finished
            } else {
                &mut all.working
            };
            section.push(p);
        }
        all
    }

    pub fn is_empty(&self) -> bool {
        [&self.drafts, &self.working, &self.finished, &self.archived].iter().all(|s| s.is_empty())
    }
}

/// The color of a mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Accent,
    /// The plan waits for the human.
    Question,
    Danger,
    Good,
    Muted,
}

/// The mark and the second line of a plan in the list.
pub fn state_text(p: &PlanProgress, runs: &Runs) -> (Option<(String, Tone)>, String) {
    let plan = &p.plan;
    match plan.state {
        PlanState::Planning => {
            (Some(("Planning".into(), Tone::Accent)), format!("{} makes the plan", plan.choice.text()))
        }
        PlanState::Failed => (Some(("Failed".into(), Tone::Danger)), plan.reason.clone()),
        PlanState::Approved => {
            let need = p.cards.iter().flatten().filter(|t| needs_user(runs, t).is_some()).count();
            let text = format!("{need} need{} you", if need == 1 { "s" } else { "" });
            ((need > 0).then_some((text, Tone::Question)), progress_text(p))
        }
        _ if plan.asked.is_some() => {
            (Some((format!("Draft {}", plan.revision), Tone::Accent)), "You asked the agent for changes".into())
        }
        _ => (
            Some((format!("Draft {}", plan.revision), Tone::Question)),
            format!("{} to approve", cards(plan.items.len())),
        ),
    }
}

/// For example "4 of 7 done · 2 in progress · 1 in review".
pub fn progress_text(p: &PlanProgress) -> String {
    let (done, all) = p.done();
    let mut facts = vec![format!("{done} of {all} done")];
    for (status, text) in
        [(Status::Doing, "in progress"), (Status::Review, "in review"), (Status::AwaitingHuman, "with a question")]
    {
        let n = p.cards.iter().flatten().filter(|t| t.status == status).count();
        if n > 0 {
            facts.push(format!("{n} {text}"));
        }
    }
    facts.join(" · ")
}

/// The parts of the progress bar: the finished cards and the cards at work, from 0 to 1.
pub fn progress_parts(p: &PlanProgress) -> (f32, f32) {
    let (done, all) = p.done();
    let open = [Status::Doing, Status::Review, Status::AwaitingHuman];
    let work = p.cards.iter().flatten().filter(|t| open.contains(&t.status)).count();
    let part = |n: usize| n as f32 / all.max(1) as f32;
    (part(done), part(work))
}

/// The cards of a plan that the archive is about. `doing` is a part of `open`.
#[derive(Clone, Copy, Default)]
struct Counts {
    open: usize,
    doing: usize,
    done: usize,
}

/// The effect of the archive of a plan, and the warning when the work is not finished (P-82).
pub fn archive_text(p: &PlanProgress) -> (String, Option<String>) {
    let mut counts = Counts::default();
    for card in p.cards.iter().flatten() {
        match card.status {
            Status::Done => counts.done += 1,
            Status::Archived => {}
            status => {
                counts.open += 1;
                counts.doing += usize::from(status == Status::Doing);
            }
        }
    }
    confirm_text(counts)
}

fn confirm_text(c: Counts) -> (String, Option<String>) {
    let cards = |n: usize, kind: &str| format!("{n} {kind}card{}", if n == 1 { "" } else { "s" });
    let mut parts = Vec::new();
    if c.open > 0 {
        parts.push(cards(c.open, "open "));
    }
    if c.done > 0 {
        parts.push(format!("{} in Done", cards(c.done, "")));
    }
    let mut note = String::new();
    if !parts.is_empty() {
        let verb = if c.open + c.done == 1 { "goes" } else { "go" };
        note = format!("{} {verb} to Archived. ", parts.join(" and "));
    }
    note += "\"Unarchive\" brings back the plan, but not the status of the cards.";
    let warning = (c.open > 0).then(|| {
        let mut text = "This work is not finished.".to_string();
        if c.doing > 0 {
            text += " Kartaro does not stop an agent that already works.";
        }
        text
    });
    (note, warning)
}

/// The label of the menu "Waits for" (P-85, G-153).
pub fn waits_label(plan: &Plan) -> String {
    let numbers: Vec<_> = plan.waits_on.iter().map(|w| format!("#{}", w.id)).collect();
    format!("Waits for: {}", if numbers.is_empty() { "No plan".to_string() } else { numbers.join(", ") })
}

/// The plans of the menu of `plan`, with `true` for a selected plan. A finished plan shows only when it is
/// selected, because it holds nothing.
pub fn wait_choices(plan: &Plan, plans: &[PlanProgress]) -> Vec<(i64, String, bool)> {
    plans
        .iter()
        .filter(|p| p.plan.id != plan.id)
        .map(|p| (p, plan.waits_on.iter().any(|w| w.id == p.plan.id)))
        .filter(|(p, picked)| *picked || !p.finished())
        .map(|(p, picked)| (p.plan.id, item_label(&p.plan), picked))
        .collect()
}

/// The number and the start of the goal of a plan.
fn item_label(plan: &Plan) -> String {
    let goal = goal_line(plan);
    let mut text: String = goal.chars().take(GOAL_LEN).collect();
    if text.len() < goal.len() {
        text.push('…');
    }
    format!("#{} {text}", plan.id)
}

/// The line of the open plan that a conversation of a project started (P-105).
pub fn chat_line(plan: &Plan) -> (String, Tone) {
    let (text, tone) = match plan.state {
        PlanState::Ready if plan.asked.is_some() => ("you asked for changes".into(), Tone::Accent),
        PlanState::Ready => (format!("{} to review", cards(plan.items.len())), Tone::Question),
        PlanState::Failed => ("the agent did not send a draft".into(), Tone::Danger),
        _ => ("the agent writes the draft".into(), Tone::Accent),
    };
    (format!("Plan #{} · {text}", plan.id), tone)
}

#[cfg(test)]
mod tests {
    use kartaro_core::workflow::AgentChoice;
    use kartaro_core::{Actor, PlanItem, Service, TaskUpdate};

    use super::*;
    use crate::tests::task;

    const BACK: &str = "\"Unarchive\" brings back the plan, but not the status of the cards.";

    fn start(s: &mut Service, goal: &str) -> i64 {
        s.start_plan(&Actor::Human, "api", goal, AgentChoice::of("claude")).unwrap().id
    }

    /// Approves the plan `id` with one card for each title.
    fn approve(s: &mut Service, id: i64, titles: &[&str]) {
        let items: Vec<_> = titles.iter().map(|t| PlanItem { title: t.to_string(), ..Default::default() }).collect();
        s.propose_plan(&Actor::Agent("claude".into()), id, None, &items).unwrap();
        s.approve_plan(&Actor::Human, id, "", &items, Status::Todo, false).unwrap();
    }

    fn set(s: &mut Service, card: &str, status: Status) {
        let up = TaskUpdate { status: Some(status), ..Default::default() };
        s.update_task(&Actor::Human, card, up).unwrap();
    }

    #[test]
    fn only_a_card_that_did_not_start_shows_what_it_waits_for() {
        let mut t = task(1, None, None, &[]);
        assert_eq!(waits_text(&t), None);
        (t.waiting, t.waits_on, t.waits_on_plans) = (true, vec!["api#3".into()], vec![2]);
        for status in Status::ALL {
            t.status = status;
            let shown = matches!(status, Status::Backlog | Status::Todo);
            assert_eq!(waits_text(&t), shown.then(|| "Waits for api#3, plan #2".to_string()), "{status:?}");
        }
    }

    #[test]
    fn the_confirmation_gives_the_effect_of_the_archive() {
        let (note, warning) = confirm_text(Counts { open: 3, doing: 0, done: 4 });
        assert_eq!(note, format!("3 open cards and 4 cards in Done go to Archived. {BACK}"));
        assert_eq!(warning.as_deref(), Some("This work is not finished."));

        let (note, warning) = confirm_text(Counts { open: 0, doing: 0, done: 1 });
        assert_eq!((note, warning), (format!("1 card in Done goes to Archived. {BACK}"), None));

        let (note, warning) = confirm_text(Counts { open: 1, doing: 1, done: 0 });
        assert_eq!(note, format!("1 open card goes to Archived. {BACK}"));
        let stop = "This work is not finished. Kartaro does not stop an agent that already works.";
        assert_eq!(warning.as_deref(), Some(stop));

        assert_eq!(confirm_text(Counts::default()), (BACK.to_string(), None));
    }

    #[test]
    fn the_menu_has_the_open_plans_and_the_selected_plans() {
        let mut s = Service::open_in_memory().unwrap();
        let project = s.create_project("api", "API").unwrap().id;
        let (done, open, me) = (start(&mut s, "done"), start(&mut s, &"g".repeat(70)), start(&mut s, "me"));
        approve(&mut s, done, &["a"]);
        set(&mut s, "api#1", Status::Done);
        let list = |s: &Service| wait_choices(&s.plan(me).unwrap(), &s.project_plans(project).unwrap());
        let long = format!("#{open} {}…", "g".repeat(60));
        assert_eq!(list(&s), [(open, long.clone(), false)]);
        assert_eq!(waits_label(&s.plan(me).unwrap()), "Waits for: No plan");
        s.set_plan_waits(&Actor::Human, me, &[done]).unwrap();
        assert_eq!(list(&s), [(open, long, false), (done, format!("#{done} done"), true)]);
        assert_eq!(waits_label(&s.plan(me).unwrap()), format!("Waits for: #{done}"));
    }

    #[test]
    fn the_list_has_each_plan_in_its_section_with_its_state() {
        let mut s = Service::open_in_memory().unwrap();
        let project = s.create_project("api", "API").unwrap().id;
        let ids: Vec<_> = ["planning", "failed", "working", "finished", "old", "draft"]
            .iter()
            .map(|goal| start(&mut s, goal))
            .collect();
        s.fail_plan(ids[1], "no credits").unwrap();
        approve(&mut s, ids[2], &["a", "b", "c"]);
        approve(&mut s, ids[3], &["d"]);
        approve(&mut s, ids[4], &["e"]);
        let item = PlanItem { title: "f".into(), ..Default::default() };
        s.propose_plan(&Actor::Agent("claude".into()), ids[5], None, &[item]).unwrap();
        set(&mut s, "api#1", Status::Done);
        set(&mut s, "api#2", Status::Review);
        set(&mut s, "api#4", Status::Done);
        s.archive_plan(&Actor::Human, ids[4]).unwrap();

        let plans = s.project_plans(project).unwrap();
        let of = |list: &[&PlanProgress]| {
            let mut found: Vec<_> = list.iter().map(|p| p.plan.id).collect();
            found.sort_unstable();
            found
        };
        let all = Sections::new(&plans, "");
        assert_eq!(of(&all.drafts), [ids[0], ids[1], ids[5]]);
        assert_eq!(
            (of(&all.working), of(&all.finished), of(&all.archived)),
            (vec![ids[2]], vec![ids[3]], vec![ids[4]])
        );
        assert_eq!(open_count(&plans), 4);
        assert!(Sections::new(&plans, "nothing like this").is_empty());

        let runs = Runs::default();
        let state = |id: i64| state_text(plans.iter().find(|p| p.plan.id == id).unwrap(), &runs);
        assert_eq!(state(ids[0]).0, Some(("Planning".into(), Tone::Accent)));
        assert_eq!(state(ids[1]), (Some(("Failed".into(), Tone::Danger)), "no credits".into()));
        let need = Some(("1 needs you".to_string(), Tone::Question));
        assert_eq!(state(ids[2]), (need, "1 of 3 done · 1 in review".into()));
        assert_eq!(state(ids[3]), (None, "1 of 1 done".into()));
        assert_eq!(state(ids[5]), (Some(("Draft 1".into(), Tone::Question)), "1 card to approve".into()));
        assert_eq!(progress_parts(all.working[0]), (1. / 3., 1. / 3.));
        assert!(archive_text(all.working[0]).0.starts_with("2 open cards and 1 card in Done go to Archived."));
    }
}
