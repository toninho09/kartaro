//! The texts of the settings pages that each interface shows.

use kartaro_core::journal::{Entry, Level};
use kartaro_core::prompts::PromptKind;
use kartaro_core::{Cleanup, MemberUses, RuleKind, Status, Workflow, size_text};

/// The uses of a kind that the dialog "Archive" names. It counts the other ones.
const USES_SHOWN: usize = 8;

/// The name of a prompt and the text that tells when Kartaro uses it.
pub fn prompt_text(kind: PromptKind) -> (&'static str, &'static str) {
    match kind {
        PromptKind::Task => ("Work on a card", "For \"Run agent\" and \"Copy prompt for\". {ref} is the card."),
        PromptKind::Work => ("Author", "For a new card in Todo. {ref} is the card."),
        PromptKind::Changes => ("Changes", "For a card that comes back from Review. {ref} is the card."),
        PromptKind::Review => (
            "Reviewer",
            "For a card in Review. {ref} is the card. The agent must call review_task to give its verdict.",
        ),
        PromptKind::Resume => (
            "Start over",
            "Goes after the prompt when an agent starts again on a card with a new conversation. {ref} is the card.",
        ),
        PromptKind::Continue => {
            ("Continue", "For an agent that continues its conversation after a stop or an answer. {ref} is the card.")
        }
        PromptKind::PlanContinue => (
            "Continue a plan",
            "For an agent that continues its conversation before it sent a plan. {plan} is the number of the plan.",
        ),
        PromptKind::PlanChanges => (
            "Changes to a plan",
            "For \"Ask for changes\" on the page of a plan. {plan} is the number of the plan. The agent must call get_plan and propose_plan.",
        ),
        PromptKind::Plan => (
            "Plan with agent",
            "{goal} is your goal, {plan} is the number of the plan, {project} is the project. The agent must call propose_plan.",
        ),
    }
}

/// A size of the data folder.
pub fn bytes(size: u64) -> String {
    size_text(i64::try_from(size).unwrap_or(i64::MAX))
}

/// A limit of the data folder, in MB.
pub fn limit_text(mb: u64) -> String {
    match mb {
        0 => "No limit".into(),
        mb if mb % 1024 == 0 => format!("{} GB", mb / 1024),
        mb => format!("{mb} MB"),
    }
}

/// What a cleanup deletes.
pub fn cleanup_text(c: &Cleanup) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    format!("{} archived card{} and {} file{} ({})", c.cards, s(c.cards), c.files, s(c.files), bytes(c.bytes))
}

/// `a, b and 3 more`.
fn names(items: &[String]) -> String {
    let shown = items.iter().take(USES_SHOWN).cloned().collect::<Vec<_>>().join(", ");
    match items.len().saturating_sub(USES_SHOWN) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The rows of "Agents by card" that use a member, for `uses_text`.
pub fn uses_routes(uses: &MemberUses, workflow: &Workflow) -> Vec<String> {
    let route = |i: &usize| {
        workflow.routes.get(*i).map(|route| match (route.tag.is_empty(), route.priority) {
            (false, Some(p)) => format!("tag {} P{p}", route.tag),
            (false, None) => format!("tag {}", route.tag),
            (true, Some(p)) => format!("P{p}"),
            (true, None) => "all cards".into(),
        })
    };
    uses.routes.iter().filter_map(route).collect()
}

/// What the dialog "Archive" says about the uses of a member. `routes` has the tag or priority of each
/// rule of "Agents by card".
pub fn uses_text(uses: &MemberUses, routes: &[String]) -> String {
    let rules: Vec<String> = uses
        .rules
        .iter()
        .map(|kind| match kind {
            RuleKind::Work => "Work".into(),
            RuleKind::Review => "Reviewer".into(),
            RuleKind::Changes => "Changes".into(),
        })
        .collect();
    let schedules: Vec<String> = uses.schedules.iter().map(|(_, name)| name.clone()).collect();
    let kinds = [
        ("Cards", &uses.cards[..]),
        ("Workflow rules", &rules),
        ("Agents by card (the rule is removed)", routes),
        ("Reviewers", &uses.reviewers),
        ("Schedules", &schedules),
    ];
    let lines: Vec<String> = kinds
        .iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(label, items)| format!("{label}: {}.", names(items)))
        .collect();
    let notes = "Its notes and its history stay, and you can restore it.";
    if lines.is_empty() {
        format!("Nothing uses this member. {notes}")
    } else {
        // The list of the cards also has the cards where the member is only a reviewer.
        let reviews = if uses.cards.is_empty() {
            ""
        } else {
            "A card that has the member as reviewer ignores the member until you restore it.\n"
        };
        format!("These uses go back to the default agent:\n{}\n{reviews}{notes}", lines.join("\n"))
    }
}

/// What the delete of a project with `tasks` tasks takes away (G-93).
pub fn delete_text(tasks: usize) -> String {
    match tasks {
        0 => "The project has no tasks.".into(),
        1 => "1 task, its comments and its files go away.".into(),
        n => format!("{n} tasks, their comments and their files go away."),
    }
}

/// Adds `status` to `list` at its default position: before the first column that comes after it (G-30).
/// A column that is in the list does not move.
pub fn add_column(list: &mut Vec<Status>, status: Status) {
    if list.contains(&status) {
        return;
    }
    let pos = list.iter().position(|s| s.index() > status.index()).unwrap_or(list.len());
    list.insert(pos, status);
}

pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Error => "Error",
        Level::Warn => "Warn",
        Level::Info => "Info",
        Level::Debug => "Debug",
    }
}

/// `2026-12-22 23:20:10` from the time of a line.
pub fn short_time(at: &str) -> String {
    at.get(..19).unwrap_or(at).replace('T', " ")
}

/// A line as text, for the clipboard.
pub fn entry_text(e: &Entry) -> String {
    format!("{} {} {} {} {} {}\n{}", e.at, e.level.as_str(), e.source, e.pid, e.op, e.reference, e.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kartaro_core::Route;

    #[test]
    fn each_prompt_has_its_own_name_and_tells_its_values() {
        let names: std::collections::HashSet<_> = PromptKind::ALL.iter().map(|k| prompt_text(*k).0).collect();
        assert_eq!(names.len(), PromptKind::ALL.len());
        for kind in PromptKind::ALL {
            let (name, note) = prompt_text(kind);
            assert!(note.contains("{ref}") || note.contains("{plan}"), "{name}");
        }
    }

    #[test]
    fn the_sizes_and_the_counts() {
        assert_eq!([0, 500, 2048].map(limit_text), ["No limit", "500 MB", "2 GB"]);
        let one = Cleanup { cards: 1, files: 1, bytes: 10 };
        assert_eq!(cleanup_text(&one), "1 archived card and 1 file (10 B)");
        let more = Cleanup { cards: 2, files: 0, bytes: 2048 };
        assert_eq!(cleanup_text(&more), "2 archived cards and 0 files (2 KB)");
        assert_eq!(delete_text(0), "The project has no tasks.");
        assert_eq!(delete_text(1), "1 task, its comments and its files go away.");
        assert_eq!(delete_text(3), "3 tasks, their comments and their files go away.");
    }

    #[test]
    fn the_archive_of_a_member_names_its_uses() {
        assert!(uses_text(&MemberUses::default(), &[]).starts_with("Nothing uses this member."));
        let route = |tag: &str, priority| Route { tag: tag.into(), priority, ..Default::default() };
        let routes = vec![route("ui", Some(1)), route("ui", None), route("", Some(0)), route("", None)];
        let wf = Workflow { routes, ..Default::default() };
        let mut uses = MemberUses {
            rules: vec![RuleKind::Work, RuleKind::Review, RuleKind::Changes],
            // The last one is not in the workflow any more.
            routes: vec![0, 1, 2, 3, 9],
            schedules: vec![(1, "Logs".into())],
            ..Default::default()
        };
        let text = uses_text(&uses, &uses_routes(&uses, &wf));
        assert!(text.contains("Workflow rules: Work, Reviewer, Changes."), "{text}");
        assert!(text.contains("(the rule is removed): tag ui P1, tag ui, P0, all cards."), "{text}");
        assert!(text.contains("Schedules: Logs.") && !text.contains("Cards:") && !text.contains("ignores"), "{text}");
        uses.cards = (1..=10).map(|n| format!("api#{n}")).collect();
        let text = uses_text(&uses, &[]);
        assert!(text.contains("api#8 and 2 more.") && !text.contains("api#9") && text.contains("ignores"), "{text}");
    }

    #[test]
    fn a_column_goes_to_its_default_position() {
        let mut list = vec![Status::Review, Status::Todo];
        add_column(&mut list, Status::Doing);
        add_column(&mut list, Status::Todo);
        assert_eq!(list, [Status::Doing, Status::Review, Status::Todo]);
        add_column(&mut list, Status::Archived);
        assert_eq!(list.last(), Some(&Status::Archived));
    }

    #[test]
    fn a_line_of_the_log_as_text() {
        let e = Entry {
            at: "2026-12-22T23:20:10.123-03:00".into(),
            level: Level::Warn,
            source: "gui".into(),
            pid: 7,
            op: "task.moved".into(),
            reference: "api#1".into(),
            text: "late".into(),
        };
        assert_eq!(short_time(&e.at), "2026-12-22 23:20:10");
        assert_eq!(short_time("now"), "now");
        assert_eq!(entry_text(&e), format!("{} {} gui 7 task.moved api#1\nlate", e.at, Level::Warn.as_str()));
        assert_eq!(Level::ALL.map(level_name).len(), 4);
    }
}
