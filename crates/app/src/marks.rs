//! The marks of a card: the names of the agents, the texts of the marks and their icons. An icon is the name
//! of a file of Lucide. A color is `0xrrggbb`, and `None` is the muted color of the theme.

use kartaro_core::config::Config;
use kartaro_core::forge::{CiState, RequestState, ReviewState};
use kartaro_core::{
    CardRequest, Member, QueuedMerge, ReviewerProgress, ReviewerState, Run, RunState, Status, Task, age,
};

use crate::palette::{AMBER, DANGER, GREEN, ORANGE};

/// The names of the agents and of the members of the teams (P-138).
#[derive(Clone, Copy)]
pub struct Names<'a> {
    pub config: &'a Config,
    /// The members of all the projects, active or archived.
    pub members: &'a [Member],
}

impl<'a> Names<'a> {
    pub fn member(&self, id: i64) -> Option<&'a Member> {
        self.members.iter().find(|m| m.id == id)
    }

    /// The name of an agent CLI, for example `Claude Code`.
    pub fn cli(&self, bin: &str) -> String {
        self.config.all_agents().into_iter().find(|(b, _)| b == bin).map_or(bin.to_string(), |(_, name)| name)
    }

    /// The name of an agent. `bin` is the CLI that works; with the reserve agent, it is not the CLI of the
    /// member. For example `Ana · Claude Code`.
    pub fn agent(&self, bin: &str, member: Option<i64>) -> String {
        match self.member_and_cli(bin, member) {
            Some((name, cli)) => format!("{name} · {cli}"),
            None => self.cli(bin),
        }
    }

    /// The name of the member and the name of the CLI that works, for a place that shows them apart.
    pub fn member_and_cli(&self, bin: &str, member: Option<i64>) -> Option<(String, String)> {
        let member = self.member(member?)?;
        let bin = if bin.is_empty() { &member.choice.agent } else { bin };
        Some((member.name.clone(), self.cli(bin)))
    }

    /// The member of a card and the CLI that works: the member of its run, else the member of the card.
    pub fn of_card(&self, t: &Task, run: Option<&Run>) -> Option<(String, String)> {
        match run.filter(|r| r.choice.member.is_some()) {
            Some(run) => self.member_and_cli(&run.choice.agent, run.choice.member),
            None => self.member_and_cli("", t.agent.as_ref().and_then(|choice| choice.member)),
        }
    }

    /// The label of a run, for example `review by claude: running`. A member shows with its CLI.
    pub fn run(&self, run: &Run) -> String {
        let agent = match run.choice.member {
            Some(_) => self.agent(&run.choice.agent, run.choice.member),
            None => run.choice.text(),
        };
        let mut text = format!("{} by {}: {}", run.rule.as_str(), agent, run.state.as_str());
        if let Some(verdict) = run.verdict {
            text += &format!(" ({})", verdict.as_str());
        }
        if !run.reason.is_empty() {
            text += &format!(" ({})", run.reason);
        }
        text
    }

    /// For example `Reviewer (Ana · Claude Code): approved`.
    pub fn reviewer(&self, r: &ReviewerProgress) -> String {
        let agent = match r.member {
            Some(_) => self.agent(&r.agent, r.member),
            None => r.agent.clone(),
        };
        format!("{} ({agent}): {}", r.name, r.state.text())
    }
}

/// The icon of a status (G-78).
pub fn status_icon(status: Status) -> &'static str {
    match status {
        Status::Backlog => "circle-dashed",
        Status::Todo => "circle",
        Status::Doing => "loader-circle",
        Status::AwaitingHuman => "circle-question-mark",
        Status::Review => "eye",
        Status::Done => "circle-check",
        Status::Archived => "archive",
    }
}

/// The icon and the color of a run.
pub fn run_icon(state: RunState) -> (&'static str, Option<u32>) {
    match state {
        RunState::Queued => ("clock", None),
        RunState::Starting | RunState::Running => ("loader-circle", Some(AMBER)),
        RunState::Waiting => ("clock", Some(ORANGE)),
        RunState::Done => ("circle-check", Some(GREEN)),
        RunState::Failed => ("triangle-alert", Some(DANGER)),
        RunState::Cancelled => ("circle-x", None),
    }
}

/// The icon and the color of a reviewer (P-124).
pub fn reviewer_icon(state: ReviewerState) -> (&'static str, Option<u32>) {
    match state {
        ReviewerState::ToDo => run_icon(RunState::Queued),
        ReviewerState::Working => run_icon(RunState::Running),
        ReviewerState::Approved => run_icon(RunState::Done),
        ReviewerState::Changes => ("message-square", Some(ORANGE)),
        ReviewerState::Failed => run_icon(RunState::Failed),
    }
}

/// The text of a run with no activity since `since` (P-57).
pub fn quiet_text(since: i64, now: i64) -> String {
    format!("no activity for {}", age(since, now))
}

/// The reviewers that approved the present round.
pub fn approved_count(reviewers: &[ReviewerProgress]) -> usize {
    reviewers.iter().filter(|r| r.state == ReviewerState::Approved).count()
}

/// The text of the approval by the agents (G-138). `reviewers` has the reviewers when there are 2 or more.
pub fn approval_text(reviewers: Option<&[ReviewerProgress]>, agents: &[String]) -> String {
    match reviewers {
        Some(list) => {
            let names = list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ");
            format!("Approved by the reviewers {names}")
        }
        None => format!("Approved by the reviewer {}", agents.join(", ")),
    }
}

/// What a card waits for. `None`: it does not wait.
pub fn waits_text(t: &Task) -> Option<String> {
    if !t.waiting {
        return None;
    }
    let mut parts = Vec::new();
    if !t.waits_on.is_empty() {
        parts.push(format!("Waits on {}", t.waits_on.join(", ")));
    }
    if !t.waits_on_plans.is_empty() {
        parts.push(format!("Waits on {}", t.plans_text()));
    }
    if t.children.0 < t.children.1 {
        parts.push("Waits on its subtasks".to_string());
    }
    Some(if parts.is_empty() { "Waits on another task".to_string() } else { parts.join(". ") })
}

/// Why a queued card waits (P-67).
pub fn queue_text(queue: &[QueuedMerge], q: &QueuedMerge) -> String {
    if !q.reason.is_empty() {
        return format!("Not merged: {}", q.reason);
    }
    if q.working {
        return format!("Merging into {}…", q.order.target);
    }
    let waits = |o: &&QueuedMerge| o.project == q.project && o.reason.is_empty();
    let place = queue.iter().filter(waits).position(|o| o.id == q.id).unwrap_or(0) + 1;
    format!("Merge queue: number {place}, into {}", q.order.target)
}

/// "MR" for a merge request of GitLab, else "PR".
pub fn request_kind(q: &CardRequest) -> &'static str {
    if q.url.contains("/merge_requests/") { "MR" } else { "PR" }
}

/// `!12` on GitLab, `#12` on GitHub.
pub fn request_number(q: &CardRequest) -> String {
    format!("{}{}", if request_kind(q) == "MR" { "!" } else { "#" }, q.number)
}

/// The color of a request (P-92): orange when the human must look at it, green when it is approved or merged.
pub fn request_color(q: &CardRequest) -> Option<u32> {
    let bad = q.conflict || q.ci == CiState::Failed || q.review == ReviewState::Changes;
    match q.state {
        RequestState::Closed => Some(ORANGE),
        RequestState::Merged => Some(GREEN),
        RequestState::Open if bad => Some(ORANGE),
        RequestState::Open => (q.review == ReviewState::Approved).then_some(GREEN),
    }
}

/// The label of "Approve" for a card. A card with a branch merges it (P-34) or opens a request (P-92).
/// `kind` is "PR" or "MR" when the project merges on its git server.
pub fn approve_label(branch: bool, kind: Option<&str>, request: Option<&CardRequest>) -> String {
    match kind {
        _ if !branch => "Approve".into(),
        Some(_) if request.is_some_and(|q| q.state == RequestState::Open) => "Push changes…".into(),
        Some(kind) => format!("Approve and open {kind}…"),
        None => "Approve and merge…".into(),
    }
}

#[cfg(test)]
mod tests {
    use kartaro_core::merge::MergeKind;
    use kartaro_core::{Actor, AgentChoice, MemberDraft, MergeOrder, Service};

    use super::*;
    use crate::tests::task;

    #[test]
    fn a_member_shows_with_the_cli_that_works() {
        let mut svc = Service::open_in_memory().unwrap();
        svc.create_project("api", "API").unwrap();
        let choice = AgentChoice { agent: "claude".into(), ..Default::default() };
        let new = MemberDraft { name: "Ana".into(), choice, ..Default::default() };
        let id = svc.create_member(&Actor::Human, "api", new).unwrap();
        let (config, members) = (Config::default(), svc.all_members().unwrap());
        let names = Names { config: &config, members: &members };
        assert_eq!(names.agent("", Some(id)), "Ana · Claude Code");
        assert_eq!(names.agent("codex", Some(id)), format!("Ana · {}", names.cli("codex")));
        assert_eq!(names.agent("unknown", None), "unknown");
        assert_eq!(names.agent("claude", Some(id + 1)), "Claude Code");
        let mut t = task(1, None, None, &[]);
        assert_eq!(names.of_card(&t, None), None);
        t.agent = Some(AgentChoice { member: Some(id), ..Default::default() });
        assert_eq!(names.of_card(&t, None), Some(("Ana".into(), "Claude Code".into())));
        let mut r = ReviewerProgress {
            name: "Security".into(),
            agent: "claude".into(),
            member: Some(id),
            state: ReviewerState::Approved,
        };
        assert_eq!(names.reviewer(&r), "Security (Ana · Claude Code): approved");
        r.member = None;
        assert_eq!(names.reviewer(&r), "Security (claude): approved");
        assert_eq!(approved_count(std::slice::from_ref(&r)), 1);
        assert_eq!(approval_text(Some(&[r]), &[]), "Approved by the reviewers Security");
        assert_eq!(approval_text(None, &["claude".into()]), "Approved by the reviewer claude");
    }

    #[test]
    fn a_card_tells_what_it_waits_for() {
        let mut t = task(1, None, None, &[]);
        t.waits_on = vec!["api#2".into(), "api#3".into()];
        assert_eq!(waits_text(&t), None);
        t.waiting = true;
        t.children = (1, 2);
        assert_eq!(waits_text(&t).unwrap(), "Waits on api#2, api#3. Waits on its subtasks");
        t.waits_on.clear();
        t.children = (0, 0);
        assert_eq!(waits_text(&t).unwrap(), "Waits on another task");
    }

    #[test]
    fn the_label_of_approve_tells_what_it_does() {
        assert_eq!(approve_label(false, Some("PR"), None), "Approve");
        assert_eq!(approve_label(true, None, None), "Approve and merge…");
        assert_eq!(approve_label(true, Some("MR"), None), "Approve and open MR…");
    }

    #[test]
    fn the_text_has_the_place_in_the_queue_of_the_project() {
        let q = |id, project: &str, working, reason: &str| QueuedMerge {
            id,
            task_id: id,
            reference: format!("{project}#{id}"),
            project: project.into(),
            order: MergeOrder {
                target: "main".into(),
                kind: MergeKind::Merge,
                message: "m".into(),
                delete_branch: true,
                branch_commit: "c".into(),
            },
            working,
            reason: reason.into(),
            approved_by: String::new(),
        };
        let queue = [q(1, "api", true, ""), q(2, "web", false, ""), q(3, "api", false, "x"), q(4, "api", false, "")];
        let text: Vec<_> = queue.iter().map(|q| queue_text(&queue, q)).collect();
        let place = |n| format!("Merge queue: number {n}, into main");
        assert_eq!(text, ["Merging into main…".to_string(), place(1), "Not merged: x".into(), place(2)]);
    }
}
