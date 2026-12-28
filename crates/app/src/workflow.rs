//! The page Workflow of a project: the names and the texts of the stages, and the fields of a stage.

use kartaro_core::config::RunMode;
use kartaro_core::workflow::{ReviewOrder, Route};
use kartaro_core::{AgentChoice, RuleKind, Workflow};

use crate::marks::Names;

pub const PRESET_NOTE: &str = "A preset changes the settings below. It keeps your agents, prompts and budgets.";
pub const CUSTOM_NOTE: &str =
    "Custom: you changed the settings below. A preset keeps your agents, prompts and budgets.";
pub const ROUTES_NOTE: &str = "The first row that matches a card selects the author. Without a match, the agent of the stage works. \
    An agent selected on the card always wins. The reviewer does not change.";
pub const RESERVE_NOTE: &str = "Continues the work when an agent is at its usage limit. It gets the branch, the log and \
    the notes, but not the conversation. The reserve agent of a member comes first.";
pub const KEEP_NOTE: &str = "The agent that did the work gets the changes. Kartaro closes its terminal first. \
    Without a conversation to continue, the agent of Author starts a new one.";
pub const SAME_AGENT_NOTE: &str = "The first value for a new plan. You can change it when you create the cards. \
    One agent does the cards one at a time, in one conversation.";

pub fn stage_name(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Work => "Author",
        RuleKind::Changes => "Changes",
        RuleKind::Review => "Reviewer",
    }
}

/// The name of the mode of a stage. `None`: the default of the agent.
pub fn mode_name(mode: Option<RunMode>) -> &'static str {
    match mode {
        None => "Default",
        Some(RunMode::Acp) => "Conversation",
        Some(RunMode::Headless) => "Headless",
        Some(_) => "Terminal",
    }
}

/// The text of a prompt field: the text of the project, or the default.
pub fn field_prompt<'a>(saved: &'a str, default: &'a str) -> &'a str {
    if saved.trim().is_empty() { default } else { saved }
}

/// The text to save. The default saves as empty, thus the project follows a later change of the default.
pub fn stored_prompt(text: &str, default: &str) -> String {
    if text.trim() == default.trim() { String::new() } else { text.trim().to_string() }
}

/// `true` when a field must show a new default: no text of the project and no edit.
pub fn follows_default(saved: &str, field: &str, old_default: &str) -> bool {
    saved.trim().is_empty() && field.trim() == old_default.trim()
}

/// The agent, the mode and the prompt that the stage shows: of the rule, or of another reviewer.
pub fn stage_fields(
    wf: &mut Workflow,
    kind: RuleKind,
    reviewer: i64,
) -> (&mut AgentChoice, &mut Option<RunMode>, &mut String) {
    let other = (kind == RuleKind::Review).then(|| wf.extra_reviewers.iter().position(|r| r.id == reviewer)).flatten();
    match other {
        Some(i) => {
            let r = &mut wf.extra_reviewers[i];
            (&mut r.choice, &mut r.mode, &mut r.prompt)
        }
        None => {
            let rule = wf.rule_mut(kind);
            (&mut rule.choice, &mut rule.mode, &mut rule.prompt)
        }
    }
}

/// The agent of a stage: its member, its profile, or the name of the CLI.
pub fn choice_label(names: &Names, choice: &AgentChoice) -> String {
    if choice.member.is_some() {
        return names.agent(&choice.agent, choice.member);
    }
    match (choice.agent.is_empty(), choice.profile.is_empty()) {
        (true, _) => names.cli(&names.config.default_agent()),
        (_, true) => names.cli(&choice.agent),
        _ => format!("{} · {}", names.cli(&choice.agent), choice.profile),
    }
}

/// The agent of a member with its model and its effort.
pub fn member_agent_text(names: &Names, choice: &AgentChoice) -> String {
    let model = if choice.model.is_empty() { "default model" } else { &choice.model };
    let effort = match choice.effort.as_str() {
        "" => "default effort".to_string(),
        effort => format!("effort {effort}"),
    };
    format!("{} · {model} · {effort}", choice_label(names, choice))
}

pub fn approve_text(wf: &Workflow) -> &'static str {
    if wf.extra_reviewers.is_empty() {
        "When the reviewer approves, Kartaro merges the card into the base branch and moves it to Done. \
         It does not push. Off: you approve."
    } else {
        "When all the reviewers approve, Kartaro merges the card into the base branch and moves it to Done. \
         It does not push. Off: you approve."
    }
}

pub fn rounds_text(rounds: i64) -> &'static str {
    match rounds {
        0 => "The reviewer only comments.",
        _ => "The reviewer can send a card back this many times.",
    }
}

pub fn order_text(order: ReviewOrder) -> &'static str {
    match order {
        ReviewOrder::Sequence => "After a request for changes, the next reviewers do not start.",
        ReviewOrder::Parallel => "Each reviewer uses one slot of \"Maximum agents\".",
    }
}

/// The warning when the limit of the runs stops a card before all its reviewers work.
pub fn runs_warning(wf: &Workflow) -> Option<String> {
    let needed = 1 + wf.reviewers().len() as i64;
    (needed > 2 && wf.max_runs < needed)
        .then(|| format!("A round cannot end: \"Runs of a card\" is {}. Set it to {needed} or more.", wf.max_runs))
}

/// The warning for members that review and also do the work. `None`: no member does.
pub fn self_review_text(names: &Names, members: &[i64]) -> Option<String> {
    let members: Vec<&str> = members.iter().filter_map(|id| names.member(*id)).map(|m| m.name.as_str()).collect();
    (!members.is_empty()).then(|| format!("{} can review their own work.", members.join(" and ")))
}

/// The name of a new reviewer: the first number that no reviewer has.
pub fn new_reviewer_name(wf: &Workflow) -> String {
    let names: Vec<String> = wf.reviewers().iter().map(|r| r.name.to_lowercase()).collect();
    (2..).map(|n| format!("Reviewer {n}")).find(|n| !names.contains(&n.to_lowercase())).unwrap_or_default()
}

/// The cards of a row of "Agents by card", for example `#ui and P0`.
pub fn route_text(route: &Route) -> String {
    let tag = (!route.tag.is_empty()).then(|| format!("#{}", route.tag));
    tag.into_iter().chain(route.priority.map(|p| format!("P{p}"))).collect::<Vec<_>>().join(" and ")
}

/// The question before a change that starts agents.
pub fn ready_text(count: usize) -> String {
    let cards = if count == 1 { "1 card is".to_string() } else { format!("{count} cards are") };
    format!("{cards} ready and will start agents now.")
}

/// When the agent of a stage starts, and what it does.
pub fn stage_text(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::Work => {
            "Starts when a card is in Todo and waits on no other card. Writes the code and moves the card to Review."
        }
        RuleKind::Changes => {
            "Starts when a card goes from Review back to Todo. Reads the comments and changes the code."
        }
        RuleKind::Review => "Starts when a card goes to Review. Reads the code and writes a comment.",
    }
}

/// Where the agent of a stage works.
pub fn mode_text(mode: Option<RunMode>) -> &'static str {
    match mode {
        None => "The default of the agent, from Agents settings: a terminal or a conversation.",
        Some(RunMode::Headless) => "No window. The output goes to a log file.",
        Some(RunMode::Acp) => "A conversation in Kartaro (ACP). You answer the permission requests there.",
        Some(_) => "A terminal in Kartaro. You can talk to the agent.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_with_no_text_of_the_project_shows_the_default() {
        assert_eq!(field_prompt("", "Default"), "Default");
        assert_eq!(field_prompt("Own", "Default"), "Own");
    }

    #[test]
    fn the_default_saves_as_empty() {
        assert_eq!(stored_prompt("Default\n", "Default"), "");
        assert_eq!(stored_prompt("  ", "Default"), "");
        assert_eq!(stored_prompt("Own\n", "Default"), "Own");
    }

    #[test]
    fn only_a_field_with_no_text_and_no_edit_follows_a_new_default() {
        assert!(follows_default("", "Old", "Old"));
        assert!(!follows_default("", "Old and an edit", "Old"));
        assert!(!follows_default("Own", "Own", "Old"));
    }
}
