//! Compact text replies for agents.
//! Doc: docs/mcp/replies.md

use kartaro_core::{
    AgentChoice, AllowedModel, Answer, CardView, ChangesSince, CodeRound, Comment, CommentKind, DependencyResult,
    Draft, MAX_CHANGES_BYTES, Member, MemberOutcome, Note, Plan, PlanContext, ReviewHistory, Status, Steer, TalkAnswer,
    Task, TaskDetail, Workflow, age, lease_expired, memory_text, now, preview, size_text,
};
use kartaro_core::{DraftReview, PlanQuestion, answer_text};
use std::fmt::Write;

/// One line for each task of `wait_for_tasks`: `api#7 doing→review`, or `api#7 timeout`.
pub fn waited_tasks(results: &[(String, Status, Option<Status>)]) -> String {
    results
        .iter()
        .map(|(reference, old, new)| match new {
            Some(new) if new == old => format!("{reference} is {}", new.as_str()),
            Some(new) => format!("{reference} {}→{}", old.as_str(), new.as_str()),
            None => format!("{reference} timeout, still {}", old.as_str()),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The reply of `focus`.
pub fn focus(reference: Option<&str>) -> String {
    match reference {
        Some(r) => format!("the human is looking at {r}"),
        None => "no card open".into(),
    }
}

/// The reply of `log`: `logged api#12`.
pub fn logged(reference: &str) -> String {
    format!("logged {reference}")
}

/// The memory of a project.
pub fn memory(key: &str, notes: &[Note]) -> String {
    if notes.is_empty() {
        return format!("the memory of {key} is empty");
    }
    memory_text(key, notes)
}

/// The own memory of an agent, with the IDs of the notes.
pub fn my_memory(notes: &[(i64, String)]) -> String {
    if notes.is_empty() {
        return "your memory is empty".into();
    }
    notes.iter().fold("your memory:".into(), |text, (id, note)| format!("{text}\n- [{id}] {note}"))
}

/// What the reviewer does with the notes of the earlier reviews.
pub const REPEAT_RULE: &str = "if this card has the same problem as another card, also call remember with one short rule \
     for the project; do not repeat a suggestion of the list";

/// The review notes of the other cards, for the reviewer.
pub fn review_history(key: &str, history: &ReviewHistory) -> String {
    let mut s = format!("review notes of other cards of {key} ({REPEAT_RULE}):");
    for n in &history.notes {
        let path = n.path.as_ref().map(|p| format!(" {p}")).unwrap_or_default();
        let _ = write!(s, "\n- {}{path}: {}", n.reference, n.body);
    }
    if !history.suggestions.is_empty() {
        s += "\nsuggested before:";
        for text in &history.suggestions {
            let _ = write!(s, "\n- {text}");
        }
    }
    s
}

/// The changes since the code round that the reviewer read last.
pub fn changes_since(c: &ChangesSince) -> String {
    let head = format!("changes since round {}:", c.base_round);
    let after = if c.base_round + 1 == c.last_round {
        format!("round {}", c.last_round)
    } else {
        format!("rounds {} to {}", c.base_round + 1, c.last_round)
    };
    if let Some(text) = &c.text {
        if text.is_empty() {
            return format!("{head} none. The card has no new code since your last review.");
        }
        return format!("{head} {after}, {} bytes\n{text}", c.bytes);
    }
    if c.too_large {
        let how = match &c.command {
            Some(command) => format!("Read them with `{command}`."),
            None => format!("Read them in the commits of {after} above."),
        };
        return format!("{head} {} bytes, over the limit of {} bytes. {how}", c.bytes, MAX_CHANGES_BYTES);
    }
    format!("{head} {after}, not known. Do a complete review.")
}

/// The UTC time of a timestamp as `HH:MM`.
fn hhmm(ts: i64) -> String {
    let secs = ts.rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}

/// A title can have a line break. A list reply has one line for each task.
/// The CLI prints the line in a terminal, thus an escape sequence of an imported issue must not stay.
fn one_line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// One line: `api#12 [doing] P1 Fix login  tags:auth  owner:claude`.
/// Fields with default values are left out.
// Tools return short text, not JSON.
pub fn task_line(t: &Task) -> String {
    let mut s = format!("{} [{}]", t.reference, t.status);
    if let Some(p) = t.priority {
        let _ = write!(s, " P{p}");
    }
    let _ = write!(s, " {}", one_line(&t.title));
    if !t.tags.is_empty() {
        let _ = write!(s, "  tags:{}", t.tags.join(","));
    }
    if let Some(o) = &t.owner {
        let _ = write!(s, "  owner:{o}");
    }
    if t.human {
        s.push_str("  human-only");
    }
    if !t.waits_on.is_empty() {
        let state = if t.waiting { "waiting" } else { "ready" };
        let _ = write!(s, "  waits_on:{} ({state})", t.waits_on.join(","));
    }
    if !t.waits_on_plans.is_empty() {
        let list: Vec<_> = t.waits_on_plans.iter().map(i64::to_string).collect();
        let _ = write!(s, "  waits_on_plans:{} (waiting)", list.join(","));
    }
    if let Some(p) = &t.parent {
        let _ = write!(s, "  parent:{p}");
    }
    if t.children.1 > 0 {
        let _ = write!(s, "  subtasks:{}/{}", t.children.0, t.children.1);
    }
    if t.comments > 0 {
        let _ = write!(s, "  comments:{}", t.comments);
    }
    s
}

/// One code round: `round 2 · branch feat/x (base main) · 3 commits · 5 files +120 −30`.
pub fn round_line(r: &CodeRound) -> String {
    let source = match (&r.branch, &r.base) {
        (Some(branch), Some(base)) => format!("branch {branch} (base {base})"),
        _ => {
            let shas: Vec<&str> = r.commits.iter().map(|c| c.sha.get(..7).unwrap_or(&c.sha)).collect();
            format!("commits {}", shas.join(" "))
        }
    };
    let n = r.commits.len();
    let commits = if n == 1 { "1 commit".to_string() } else { format!("{n} commits") };
    let files = r.files.len();
    let files = if files == 1 { "1 file".to_string() } else { format!("{files} files") };
    let mut line = format!("round {} · {source} · {commits} · {files} +{} −{}", r.round, r.added, r.removed);
    if let Some(secs) = r.check_secs {
        let _ = write!(line, " · check passed ({secs} s)");
    }
    if let Some(check) = &r.check {
        let _ = write!(line, " · {}", check.text());
    }
    line
}

/// The part of the goal of a plan that each task shows.
const GOAL_CHARS: usize = 1000;
/// The number of changes that a full task shows.
pub const MAX_CHANGES: usize = 5;
/// What an agent does with the plan of a task.
pub const PLAN_CONTEXT: &str = "This is context: do only this task.";
/// How an agent sends the code of a card whose branch has all the cards of its plan.
pub const PLAN_BRANCH: &str = "It has the code of all the tasks: send code with the commits of this task.";
/// How an agent sends the code of a card of a plan with a shared branch.
pub const PLAN_BRANCH_SHARED: &str = "The card starts from it. After approval, the code of the card enters it. Send `code` with the `branch` of the card. Do not commit on the plan branch.";
/// What the final review card of a plan checks.
pub const PLAN_REVIEW: &str = "The diff is the whole plan. Send the answer with `review_task`.";

/// The plan context that an agent reads in the structured message. A cut goal says how to read the full one.
pub fn plan_message(p: &PlanContext) -> String {
    let mut message = PLAN_CONTEXT.to_string();
    if p.plan_review {
        message.push(' ');
        message.push_str(PLAN_REVIEW);
    } else if p.branch.is_some() {
        message.push(' ');
        message.push_str(if p.shared_branch { PLAN_BRANCH_SHARED } else { PLAN_BRANCH });
    }
    if goal_is_cut(&p.goal) {
        message.push(' ');
        message.push_str(&goal_cut_text(p.id));
    }
    message
}

/// `true` when the goal of a plan does not fit in `GOAL_CHARS`.
fn goal_is_cut(goal: &str) -> bool {
    goal.chars().count() > GOAL_CHARS
}

/// How an agent reads the full goal of a cut plan. The text and the structured message give the same text.
pub fn goal_cut_text(id: i64) -> String {
    format!("The goal is cut. Read the full goal with `get_plan {id}` before you start.")
}

/// The start of the goal of a plan, and `true` when it is cut.
pub fn goal_start(goal: &str) -> (String, bool) {
    (goal.chars().take(GOAL_CHARS).collect(), goal_is_cut(goal))
}

/// The owner and its last signal, when the lease is expired. Only for a task in `doing`.
pub fn no_signal(d: &TaskDetail, now: i64) -> Option<(&str, i64)> {
    let lease = d.task.lease_at.filter(|lease| d.task.status == Status::Doing && lease_expired(*lease, now))?;
    Some((d.task.owner.as_deref()?, lease))
}

/// The task line, the description and the comments.
/// What an agent must know about a pull request.
pub const REQUEST: &str = "The human pushes: do not push.";

pub fn task_detail(view: &CardView, dependencies: &[DependencyResult]) -> String {
    let (d, now) = (&view.detail, now());
    let mut s = task_line(&d.task);
    let _ = write!(s, "\ncreated by {} {} ago", d.task.created_by, age(d.task.created_at, now));
    let _ = write!(s, "\nin {} for {}", d.task.status, age(d.task.status_at, now));
    if let Some((owner, lease)) = no_signal(d, now) {
        let _ = write!(s, "\nNo signal from {owner} for {}", age(lease, now));
    }
    if let Some(run) = d.shown_run() {
        let _ = write!(s, "\nworkflow: {} by {} {}", run.rule.as_str(), run.choice.agent, run.state.as_str());
        if !run.reason.is_empty() {
            let _ = write!(s, " ({})", run.reason);
        }
    }
    if let Some(i) = &d.issue {
        let _ = write!(s, "\nissue: {}", i.url);
    }
    if let Some(r) = &d.request {
        let _ = write!(s, "\npull request: {} ({}). {REQUEST}", r.url, r.text());
    }
    if let Some(p) = &d.plan {
        if p.plan_review {
            let _ = write!(s, "\nplan {} · review of the whole plan. {PLAN_CONTEXT} {PLAN_REVIEW}", p.id);
        } else {
            let _ = write!(s, "\nplan {} · task {} of {}. {PLAN_CONTEXT}", p.id, p.position, p.total);
        }
        let (goal, cut) = goal_start(&p.goal);
        let _ = write!(s, "\nplan goal: {goal}");
        if cut {
            let _ = write!(s, "… ({})", goal_cut_text(p.id));
        }
        if let Some(branch) = &p.branch {
            if p.plan_review {
                let _ = write!(s, "\nplan branch: {branch}.");
            } else if p.shared_branch {
                let _ = write!(s, "\nplan branch: {branch}. {PLAN_BRANCH_SHARED}");
            } else {
                let _ = write!(s, "\nplan branch: {branch}. {PLAN_BRANCH}");
            }
        }
        if !p.summary.is_empty() {
            let _ = write!(s, "\nplan decisions: {}", p.summary);
        }
    }
    if !d.blocks.is_empty() {
        let list: Vec<String> = d.blocks.iter().map(|b| format!("{} ({})", b.reference, b.status)).collect();
        let _ = write!(s, "\nblocks: {}", list.join(", "));
    }
    if !d.subtasks.is_empty() {
        s.push_str("\nsubtasks:");
        for t in &d.subtasks {
            let _ = write!(s, "\n- {} [{}] {}", t.reference, t.status, one_line(&t.title));
        }
    }
    if !d.changes.is_empty() {
        s.push_str("\nchanges:");
        for c in d.changes.iter().take(MAX_CHANGES) {
            let _ = write!(s, "\n- {}", c.line(now));
        }
    }
    if !d.task.description.trim().is_empty() {
        let _ = write!(s, "\n\n{}", d.task.description.trim());
    }
    if !dependencies.is_empty() {
        s.push_str("\n\nfinished dependencies:");
        for dep in dependencies {
            let _ = write!(s, "\n- {} {}", dep.reference, dep.title);
            for (label, comment) in [("Work summary", &dep.work_summary), ("Last comment", &dep.last_comment)] {
                if let Some(c) = comment {
                    let _ = write!(s, "\n  {label}: {}", c.body);
                    if c.cut {
                        s.push_str("… (comment cut)");
                    }
                }
            }
            for (sha, subject) in &dep.commits {
                let _ = write!(s, "\n  {sha} {subject}");
            }
            if dep.commits_more > 0 {
                let _ = write!(s, "\n  … {} more commits", dep.commits_more);
            }
        }
    }
    if !d.attachments.is_empty() {
        s.push_str("\n\nfiles:");
        for a in &d.attachments {
            let _ = write!(s, "\n- #{} {} ({}, {})", a.id, a.file, a.name, size_text(a.size));
        }
    }
    if !d.rounds.is_empty() {
        s.push_str("\n\ncode:");
        for r in &d.rounds {
            let _ = write!(s, "\n- {}", round_line(r));
        }
    }
    if !d.task.steps.is_empty() {
        s.push_str("\n\nsteps:");
        for step in &d.task.steps {
            let mark = if step.done { "x" } else { " " };
            let _ = write!(s, "\n- [{mark}] {}", step.text);
        }
    }
    let mut comments = view.comments().peekable();
    if comments.peek().is_some() {
        s.push_str("\n\ncomments:");
        for (c, cut) in comments {
            let kind = match c.kind {
                CommentKind::Note => "",
                CommentKind::Question => " QUESTION",
                CommentKind::Answer => " ANSWER",
            };
            let edited = if c.edited_at.is_some() { " (edited)" } else { "" };
            let _ = write!(s, "\n- #{} {} {} ago{edited}{kind}", c.id, c.author, age(c.created_at, now));
            // A line note: the place, then each quoted code line, then the body on its own line.
            if let Some(at) = &c.note {
                let state = match &c.resolved {
                    Some((by, _)) => format!("resolved by {by}"),
                    None => "open".into(),
                };
                let severity = c.severity.map(|s| format!(", {}", s.as_str())).unwrap_or_default();
                let _ = write!(s, " on {}:{} (round {}{severity}, {state}):", at.path, at.lines(), at.round);
                if cut {
                    let _ = write!(s, " {} (cut)", preview(&c.body));
                    continue;
                }
                for line in at.code.lines() {
                    let _ = write!(s, "\n  > {}", line.trim_end());
                }
                let _ = write!(s, "\n  {}", c.body.trim().replace('\n', "\n  "));
                continue;
            }
            if cut {
                let _ = write!(s, ": {} (cut)", preview(&c.body));
                continue;
            }
            // The lines of the comment: the value of each question for an answer, the questions
            // of a question comment, or only the body when there is no structured content.
            let mut lines = Vec::new();
            if c.kind == CommentKind::Answer && !c.answers.is_empty() {
                if let Some(question) = kartaro_core::question_of(&d.comment_list, c.id) {
                    lines = answer_lines(&question.questions, &c.answers);
                }
            } else if !c.questions.is_empty() {
                lines = c
                    .questions
                    .iter()
                    .enumerate()
                    .map(|(i, q)| {
                        let mut line = format!("{}. {}", i + 1, question_line(q));
                        if !q.options.is_empty() {
                            let labels: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
                            let many = if q.multi_select { " (multi)" } else { "" };
                            let _ = write!(line, " [options{many}: {}]", labels.join(" | "));
                        }
                        line
                    })
                    .collect();
            }
            let _ = write!(s, ":");
            if lines.is_empty() {
                let body = c.body.trim().replace('\n', "\n  ");
                let _ = write!(s, " {body}");
            } else {
                for line in lines {
                    let _ = write!(s, "\n  {line}");
                }
            }
        }
    }
    if let Some(message) = &view.message {
        let _ = write!(s, "\n\n{message}");
    }
    if !d.logs.is_empty() || view.old_logs > 0 {
        s.push_str("\n\nLog:");
        if view.old_logs > 0 {
            let _ = write!(s, "\n… {} older lines", view.old_logs);
        }
        for entry in &d.logs {
            let body = entry.body.trim().replace('\n', "\n  ");
            let _ = write!(s, "\n- {} {} {body}", entry.author, hhmm(entry.created_at));
        }
    }
    s
}

/// `[Header] question`, or only the question when it has no header.
fn question_line(q: &kartaro_core::Question) -> String {
    if q.header.is_empty() { q.question.trim().to_string() } else { format!("[{}] {}", q.header, q.question.trim()) }
}

/// The lines of an answer, one for each question:
/// `1. [Auth] Which timeout? → 60 min; other: text`.
fn answer_lines(questions: &[kartaro_core::Question], answers: &[Answer]) -> Vec<String> {
    questions
        .iter()
        .zip(answers)
        .enumerate()
        .map(|(i, (q, a))| {
            let mut value = a.selected.join(", ");
            if let Some(other) = &a.other {
                if !value.is_empty() {
                    value.push_str("; ");
                }
                let _ = write!(value, "other: {other}");
            }
            format!("{}. {} → {value}", i + 1, question_line(q))
        })
        .collect()
}

/// The human moved the card out of `awaiting_human` without an answer.
pub fn left_awaiting_human(reference: &str) -> String {
    format!("{reference} left awaiting_human without an answer")
}

/// What the agent does after the end of a wait: the status of the card and the next step.
pub fn next_step(task: &Task) -> String {
    let next = match task.status {
        Status::Todo => "claim it again (update_task status doing)",
        Status::Doing => "continue if you are the owner, else end your work",
        Status::Review => "continue if you are its reviewer, else end your work",
        _ => "end your work",
    };
    format!("{} is {}: {next}", task.reference, task.status.as_str())
}

/// The task is in `awaiting_human` but has no question comment.
pub fn no_question(reference: &str) -> String {
    format!("{reference} has no question to answer")
}

/// The answer to the last question, one line for each question:
/// `1. [Auth] Which timeout? → 60 min; other: text`.
pub fn decision(reference: &str, question: &Comment, answer: &Comment) -> String {
    let mut s = format!("{reference} answered by {}:", answer.author);
    if answer.answers.is_empty() {
        // An answer from before structured questions.
        let _ = write!(s, " {}", answer.body.trim());
        return s;
    }
    for line in answer_lines(&question.questions, &answer.answers) {
        let _ = write!(s, "\n{line}");
    }
    s
}

/// The end of a wait for the question `id` of a conversation.
pub fn chat_answer(id: i64, end: &TalkAnswer, secs: u64) -> String {
    match end {
        TalkAnswer::Answered(questions, answers) => {
            format!("question {id} answered:\n{}", answer_lines(questions, answers).join("\n"))
        }
        TalkAnswer::Declined => {
            format!("the human did not answer question {id}; decide yourself or continue without it")
        }
        TalkAnswer::Cancelled => format!("question {id} was cancelled; the turn ended"),
        TalkAnswer::Timeout => format!("no answer after {secs}s; question {id} waits; call wait_for_chat_answer"),
    }
}

/// The draft that the agent sees: the one that the human sent, else its own.
pub fn sent_draft(p: &Plan) -> Draft {
    p.asked.clone().unwrap_or_else(|| p.agent_draft())
}

/// The name of the member of a draft card. An archived member has no name here: the card gets no member.
pub fn member_name(team: &[Member], id: Option<i64>) -> Option<&str> {
    team.iter().find(|m| Some(m.id) == id).map(|m| m.name.as_str())
}

/// `true` when the human has changes that they did not send.
pub fn unsent_changes(p: &Plan) -> bool {
    p.asked.is_none() && p.edits.is_some()
}

/// The reply of `start_plan`.
pub fn plan_started(id: i64, instructions: &str) -> String {
    format!("plan {id} started: use plan {id} in propose_plan and get_plan\n\n{instructions}")
}

/// `reviewed`: a reviewer agent decides the proposal of the coordinator.
pub fn plan_change_sent(change: &kartaro_core::PlanChange, reviewed: bool) -> String {
    let who = if reviewed { "its reviewer" } else { "the human" };
    format!("plan {} proposal {} waits for {who}", change.plan, change.revision)
}

pub fn change_decided(plan: i64, revision: i64, approved: bool) -> String {
    format!("plan {plan} proposal {revision} {}", if approved { "approved" } else { "refused" })
}

pub fn plan_approved(plan: i64, tasks: &[Task]) -> String {
    let cards: Vec<_> = tasks.iter().map(|t| t.reference.as_str()).collect();
    format!("plan {plan} approved: {}. The agents start by themselves; end your turn", cards.join(", "))
}

pub fn answered(task: &Task) -> String {
    format!("{} has your answer [{}]", task.reference, task.status.as_str())
}

pub fn steered(task: &Task, steer: Steer) -> String {
    let what = match steer {
        Steer::Retry => "starts again and its agent continues its conversation",
        Steer::Fresh => "starts again with a new conversation",
        Steer::Stop => "stopped",
    };
    format!("{} {what} [{}]", task.reference, task.status.as_str())
}

/// The first line of the reply to a note for the project.
pub fn project_note(saved: bool) -> &'static str {
    if saved { "saved in the memory of the project\n" } else { "suggested: the human accepts the note\n" }
}

/// The result of a change of the team, then the team and the permitted models.
pub fn team_change(outcome: Option<MemberOutcome>, team: &[Member], models: &[AllowedModel]) -> String {
    let mut s = match outcome {
        None => String::new(),
        Some(MemberOutcome::Done(id)) => format!("member {id} saved\n"),
        Some(MemberOutcome::Asked(id)) => {
            format!("question {id} has no answer yet: send the same change again with question {id}\n")
        }
    };
    s += if team.is_empty() { "the team has no member" } else { "team:" };
    for m in team {
        let _ = write!(s, "\n- [{}] {}: {} ({})", m.id, m.name, m.use_for, choice(&m.choice));
        if !m.reserve.agent.is_empty() {
            let _ = write!(s, ", reserve {}", choice(&m.reserve));
        }
    }
    s += "\npermitted models:";
    for model in models {
        let _ = write!(s, "\n- {}", model.text());
    }
    s
}

/// The command, the model and the effort of an agent.
pub fn choice(c: &AgentChoice) -> String {
    [&c.agent, &c.model, &c.effort].into_iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" ")
}

/// The card numbers of the positions in `waits_on`.
pub fn card_numbers(draft: &Draft, waits_on: &[usize]) -> Vec<i64> {
    waits_on.iter().filter_map(|n| draft.items.get(n.checked_sub(1)?)).map(|d| d.item.id).collect()
}

/// The draft of a plan for its agent.
pub fn plan(
    p: &Plan,
    team: &[Member],
    wf: &Workflow,
    targets: &[kartaro_core::PlanChangeTarget],
    proposal: Option<&serde_json::Value>,
) -> String {
    let mut s = format!("plan {} of {} [{}]\ngoal: {}", p.id, p.project, p.state.as_str(), p.goal);
    if let Some(plans) = p.held_by() {
        let _ = write!(s, "\nwaits for plans: {plans}");
    }
    let draft = sent_draft(p);
    if !draft.summary.trim().is_empty() {
        let _ = write!(s, "\ndecisions: {}", draft.summary.trim());
        if draft.summary != p.summary {
            s.push_str(" (changed by the human)");
        }
    }
    if !draft.notes.trim().is_empty() {
        let _ = write!(s, "\nHUMAN COMMENT on the plan: {}", draft.notes.trim());
    }
    for (i, d) in draft.items.iter().enumerate() {
        let item = &d.item;
        let _ = write!(s, "\n\n[card {}] {}", item.id, one_line(&item.title));
        if let Some(target) = targets.iter().find(|t| t.position == i + 1) {
            let editable = if target.can_change { "can change" } else { "cannot change" };
            let _ = write!(s, " ({} [{}], {editable})", target.reference, target.status.as_str());
        }
        if let Some(p) = item.priority {
            let _ = write!(s, " P{p}");
        }
        for tag in &item.tags {
            let _ = write!(s, " #{tag}");
        }
        if !item.waits_on.is_empty() {
            let list: Vec<_> = card_numbers(&draft, &item.waits_on).iter().map(i64::to_string).collect();
            let _ = write!(s, " waits_on:{}", list.join(","));
        }
        if let Some(member) = member_name(team, item.member) {
            let _ = write!(s, " member:{member}");
        }
        if let Some(names) = wf.choice_names(item.reviewers.as_ref(), team) {
            let list = if names.is_empty() { "none".into() } else { names.join(",") };
            let _ = write!(s, " reviewers:{list}");
        }
        if d.skip {
            s.push_str(" (the human left this task out: it will not be created)");
        }
        if d.origin.is_none() {
            s.push_str(" (added by the human)");
        } else if draft.edited(p, i) {
            s.push_str(" (changed by the human)");
        }
        if !item.description.trim().is_empty() {
            let _ = write!(s, "\n{}", item.description.trim());
        }
        for step in &item.steps {
            let _ = write!(s, "\n- {step}");
        }
        if !d.comment.trim().is_empty() {
            let _ = write!(s, "\nHUMAN COMMENT: {}", d.comment.trim());
        }
    }
    if let Some(proposal) = proposal {
        let _ = write!(s, "\n\nProposal: {proposal}");
    }
    if unsent_changes(p) {
        s.push_str("\n\nThe human has changes that they did not send yet.");
    }
    s
}

/// The last review of the draft and the answers of the human, after `plan`.
pub fn draft_review(review: Option<&DraftReview>, questions: &[PlanQuestion]) -> String {
    let mut s = String::new();
    if let Some((r, verdict)) = review.and_then(|r| Some((r, r.verdict?))) {
        let _ = write!(s, "\n\nREVIEW round {} ({}): {}", r.round, verdict.as_str(), r.comment);
        for p in &r.points {
            let _ = write!(s, "\ncard {}: {}", p.card, p.comment);
        }
        for p in &r.replies {
            let _ = write!(s, "\nREPLY of the planner, card {}: {}", p.card, p.comment);
        }
    } else if let Some(r) = review.filter(|r| r.round > 1) {
        let _ = write!(s, "\n\nREVIEW round {}", r.round);
    }
    for text in plan_answers(questions) {
        let _ = write!(s, "\n\nANSWER of the human: {text}");
    }
    s
}

pub fn plan_answers(questions: &[PlanQuestion]) -> Vec<String> {
    questions
        .iter()
        .filter_map(|q| {
            let answers = q.answers.as_deref()?;
            let asked: Vec<_> = q.questions.iter().map(|q| q.question.as_str()).collect();
            Some(format!("{}: {}", asked.join(" / "), answer_text(&q.questions, answers)))
        })
        .collect()
}

pub fn plan_decision(plan: i64, question: Option<&PlanQuestion>) -> String {
    match question {
        Some(q) => format!("answer for plan {plan}: {}", plan_answers(std::slice::from_ref(q)).join("\n")),
        None => format!("no answer yet for plan {plan}; call wait_for_decision"),
    }
}
