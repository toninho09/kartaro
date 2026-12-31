//! The arguments of the tools.
//! Doc: docs/mcp/tools.md

use super::*;
use kartaro_core::MAX_ATTACHMENT_BYTES;

/// Status accepted when creating a task.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CreateStatusArg {
    Backlog,
    Todo,
}

impl From<CreateStatusArg> for Status {
    fn from(s: CreateStatusArg) -> Self {
        match s {
            CreateStatusArg::Backlog => Status::Backlog,
            CreateStatusArg::Todo => Status::Todo,
        }
    }
}

/// Status accepted when updating a task (`awaiting_human` requires `ask_human`).
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatusArg {
    Backlog,
    Todo,
    Doing,
    Review,
    Done,
    Archived,
}

impl From<UpdateStatusArg> for Status {
    fn from(s: UpdateStatusArg) -> Self {
        match s {
            UpdateStatusArg::Backlog => Status::Backlog,
            UpdateStatusArg::Todo => Status::Todo,
            UpdateStatusArg::Doing => Status::Doing,
            UpdateStatusArg::Review => Status::Review,
            UpdateStatusArg::Done => Status::Done,
            UpdateStatusArg::Archived => Status::Archived,
        }
    }
}

/// Verdict accepted by `review_task`.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VerdictArg {
    Approve,
    Changes,
}

impl From<VerdictArg> for Verdict {
    fn from(v: VerdictArg) -> Self {
        match v {
            VerdictArg::Approve => Verdict::Approve,
            VerdictArg::Changes => Verdict::Changes,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
// Each argument struct denies unknown fields.
#[serde(deny_unknown_fields)]
pub struct RememberArgs {
    /// One decision or rule. Say when it applies.
    #[schemars(length(min = 1, max = MAX_NOTE_CHARS))]
    pub note: String,
    /// Default: the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryArgs {
    /// Default: the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MyMemoryArgs {
    /// The text of a new note.
    #[schemars(length(min = 1, max = MAX_NOTE_CHARS))]
    pub add: Option<String>,
    /// The new text of a note.
    pub change: Option<NoteChangeArg>,
    /// The ID of the note to delete.
    pub delete: Option<i64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteChangeArg {
    pub id: i64,
    #[schemars(length(min = 1, max = MAX_NOTE_CHARS))]
    pub note: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NextArgs {
    /// Limits the claim, with the search of list_tasks.
    pub query: Option<String>,
    /// Default: the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListArgs {
    /// Search. Examples: `tag:auth`, `status:todo,doing`, `priority:<=P1`, `is:waiting`, `-is:human`, `is:mine`, `owner:claude`, `member:Ana` (a member of the team), `tag:a OR tag:b`, `updated:<7d`, free text. Default: open tasks.
    pub query: Option<String>,
    /// Default: the current repo. `*`: all projects.
    pub project: Option<String>,
    /// Default 200.
    #[schemars(range(min = 1))]
    pub limit: Option<usize>,
}

// Some agents send the task reference as `task`. Each `id` of a task accepts it, and the schema shows only `id`.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdArg {
    /// The task reference, for example `api#12`. The argument name is `id`.
    #[serde(alias = "task")]
    pub id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DetailArgs {
    /// The task reference, for example `api#12`. The argument name is `id`.
    #[serde(alias = "task")]
    pub id: String,
    /// Your run number.
    pub run: Option<i64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogArgs {
    #[serde(alias = "task")]
    pub id: String,
    /// One short line of work, for example `make check: ok`.
    #[schemars(length(min = 1))]
    pub text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: String,
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3. Default P2.
    pub priority: Option<String>,
    /// Default `todo`.
    pub status: Option<CreateStatusArg>,
    /// The task IDs that must finish first.
    pub waits_on: Option<Vec<String>>,
    #[schemars(length(max = MAX_STEPS))]
    pub steps: Option<Vec<StepArg>>,
    /// The ID of the parent task.
    pub parent: Option<String>,
    /// Default: the current repo.
    pub project: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanArgs {
    /// The number of the plan from your prompt or from start_plan.
    pub plan: i64,
    /// The decisions and the limits that all the tasks must follow, at most 4 KiB. Default: the last text.
    #[schemars(length(max = MAX_SUMMARY_BYTES))]
    pub summary: Option<String>,
    /// The whole plan, in the order of the work.
    #[schemars(length(min = 1, max = MAX_PLAN_ITEMS))]
    pub tasks: Vec<PlanTaskArg>,
}

/// One task of a plan.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanTaskArg {
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: String,
    /// Markdown: what to do and how to check it.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3. Default P2.
    pub priority: Option<String>,
    #[schemars(length(max = MAX_STEPS))]
    pub steps: Option<Vec<String>>,
    /// The positions in this list, from 1, of the tasks that must finish first.
    pub waits_on: Option<Vec<usize>>,
    /// The position of this task in the last draft or in get_plan. Absent for a new task.
    pub was: Option<usize>,
    /// The name of a member of the team that fits this task. Only with a team.
    pub member: Option<String>,
    /// The exact reviewers of this task: names of reviewers of the project and of members. Absent: the task
    /// follows the project. Empty: no agent reviews it.
    pub reviewers: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposePlanChangeArgs {
    pub plan: i64,
    /// The reference of the card you work on. Only the planner can omit it.
    pub source: Option<String>,
    pub reason: String,
    pub operations: Vec<PlanChangeOpArg>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanChangeOpArg {
    Change { reference: String, card: PlanChangeCardArg },
    Remove { reference: String },
    Create { card: PlanChangeCardArg },
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanChangeCardArg {
    pub title: String,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    pub steps: Option<Vec<String>>,
    /// P0 to P3. Omit for no priority.
    pub priority: Option<String>,
    /// A card reference or a position among create operations, from 1.
    #[schemars(schema_with = "plan_change_dependencies")]
    pub waits_on: Option<Vec<PlanChangeDependencyArg>>,
    pub member: Option<String>,
    pub reviewers: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum PlanChangeDependencyArg {
    Card(String),
    New(usize),
}

fn plan_change_dependencies(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": "array", "items": {"type": ["string", "integer"]}})
}

impl PlanChangeCardArg {
    pub(super) fn into_card(self, svc: &Service, plan: i64) -> Result<kartaro_core::PlanChangeCard, Error> {
        use kartaro_core::PlanChangeDependency;
        Ok(kartaro_core::PlanChangeCard {
            title: self.title,
            description: self.description.unwrap_or_default(),
            tags: self.tags.unwrap_or_default(),
            steps: self.steps.unwrap_or_default(),
            priority: self.priority.as_deref().map(parse_priority).transpose()?,
            waits_on: self
                .waits_on
                .unwrap_or_default()
                .into_iter()
                .map(|d| match d {
                    PlanChangeDependencyArg::Card(reference) => PlanChangeDependency::Card(reference),
                    PlanChangeDependencyArg::New(position) => PlanChangeDependency::New(position),
                })
                .collect(),
            member: self.member.as_deref().map(|name| svc.plan_member(plan, name)).transpose()?,
            reviewers: self.reviewers.as_deref().map(|names| svc.plan_reviewers(plan, names)).transpose()?,
        })
    }
}

impl PlanChangeOpArg {
    pub(super) fn into_operation(self, svc: &Service, plan: i64) -> Result<kartaro_core::PlanChangeOp, Error> {
        use kartaro_core::PlanChangeOp;
        Ok(match self {
            Self::Change { reference, card } => PlanChangeOp::Change { reference, card: card.into_card(svc, plan)? },
            Self::Remove { reference } => PlanChangeOp::Remove { reference },
            Self::Create { card } => PlanChangeOp::Create { card: card.into_card(svc, plan)? },
        })
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewPlanArgs {
    pub plan: i64,
    pub verdict: VerdictArg,
    /// About the whole plan.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub comment: Option<String>,
    /// About one task each.
    pub points: Option<Vec<CardPointArg>>,
}

/// A text about one task of a plan.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CardPointArg {
    /// The card number from get_plan.
    pub card: i64,
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub comment: String,
}

impl From<CardPointArg> for kartaro_core::CardPoint {
    fn from(p: CardPointArg) -> Self {
        Self { card: p.card, comment: p.comment }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviseDraftArgs {
    pub plan: i64,
    /// The changes. Empty when you keep all the tasks.
    pub operations: Option<Vec<DraftOpArg>>,
    /// Your answers to the comments of the reviewer.
    pub replies: Option<Vec<CardPointArg>>,
    /// Default: the last text.
    #[schemars(length(max = MAX_SUMMARY_BYTES))]
    pub summary: Option<String>,
}

/// Changes, removes or adds one task. A field that is absent does not change.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftOpArg {
    /// The card number from get_plan. Absent: a new task.
    pub card: Option<i64>,
    pub remove: Option<bool>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    pub priority: Option<String>,
    pub steps: Option<Vec<String>>,
    /// The card numbers of the tasks that must finish first.
    pub waits_on: Option<Vec<i64>>,
    /// The new tasks that must finish first: the position among the new tasks of this call, from 1.
    pub waits_on_new: Option<Vec<usize>>,
    pub member: Option<String>,
    pub reviewers: Option<Vec<String>>,
}

impl DraftOpArg {
    pub(super) fn into_operation(self, svc: &Service, plan: i64) -> Result<kartaro_core::PlanOp, Error> {
        let member = self.member.as_deref().filter(|n| !n.trim().is_empty());
        Ok(kartaro_core::PlanOp {
            card: self.card,
            remove: self.remove.unwrap_or_default(),
            title: self.title,
            description: self.description,
            tags: self.tags,
            priority: self
                .priority
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(parse_priority)
                .transpose()?,
            steps: self.steps,
            waits_on: self.waits_on,
            waits_on_new: self.waits_on_new.unwrap_or_default(),
            member: member.map(|name| svc.plan_member(plan, name)).transpose()?,
            reviewers: self.reviewers.map(|names| svc.plan_reviewers(plan, &names)).transpose()?,
        })
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetPlanArgs {
    /// The number of the plan from your prompt or from start_plan.
    pub plan: i64,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StartPlanArgs {
    /// What the human wants, with the decisions of this conversation. The human reads it, and each task shows it.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub goal: String,
}

/// One step of the checklist of a task.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepArg {
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

pub(super) fn plan_item(arg: PlanTaskArg) -> Result<PlanItem, String> {
    let priority = match arg.priority.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(p) => Some(parse_priority(p).map_err(err)?),
    };
    Ok(PlanItem {
        id: 0,
        title: arg.title,
        description: arg.description.unwrap_or_default(),
        tags: arg.tags.unwrap_or_default(),
        priority,
        steps: arg.steps.unwrap_or_default(),
        waits_on: arg.waits_on.unwrap_or_default(),
        was: arg.was,
        member: None,
        reviewers: None,
    })
}

impl From<StepArg> for Step {
    fn from(s: StepArg) -> Self {
        Step { text: s.text, done: s.done }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateArgs {
    /// For example `api#12`.
    #[serde(alias = "task")]
    pub id: String,
    pub status: Option<UpdateStatusArg>,
    /// Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub comment: Option<String>,
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: Option<String>,
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    /// Replaces all tags.
    pub tags: Option<Vec<String>>,
    /// P0..P3, or `none`.
    pub priority: Option<String>,
    /// Replaces all dependencies.
    pub waits_on: Option<Vec<String>>,
    /// Replaces the whole checklist.
    #[schemars(length(max = MAX_STEPS))]
    pub steps: Option<Vec<StepArg>>,
    /// An empty text removes the parent.
    pub parent: Option<String>,
    /// Local file paths to add, max 10 MB each.
    pub attachments: Option<Vec<String>>,
    /// The content of the attachments of an agent in a sandbox (M-41). Only the relay gives it.
    #[schemars(skip)]
    pub files: Option<Vec<FileArg>>,
    /// The code for the review: `commits`, or `branch`, or `none: true`.
    pub code: Option<CodeArg>,
    /// The comment IDs of the line notes that you solved.
    pub resolve_notes: Option<Vec<i64>>,
}

/// A file as name and bytes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileArg {
    name: String,
    /// Two hexadecimal digits for each byte.
    data: String,
}

impl FileArg {
    pub(super) fn read(self) -> Result<(String, Vec<u8>), Error> {
        if self.data.len() > 2 * MAX_ATTACHMENT_BYTES {
            return Err(Error::Invalid("attachment is larger than 10 MB".into()));
        }
        let bytes = crate::socket::decode(&self.data)
            .ok_or_else(|| Error::Invalid(format!("the content of {} is not valid", self.name)))?;
        Ok((self.name, bytes))
    }
}

/// The code of a task: give `commits`, or `branch`, or `none: true`.
#[derive(schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CodeArg {
    /// All the SHAs of this task, also those of earlier rounds, and no others. Use it when the branch has other work.
    #[schemars(length(min = 1))]
    pub commits: Option<Vec<String>>,
    /// A branch with only the work of this task after its base.
    #[schemars(length(min = 1))]
    pub branch: Option<String>,
    /// The branch where the work started. Not necessary for the branch that Kartaro made for the task.
    #[schemars(length(min = 1))]
    pub base: Option<String>,
    /// The task has no code (docs, research).
    pub none: Option<bool>,
}

/// The code of a task as an object. The text form reads the same fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CodeArgFields {
    commits: Option<Vec<String>>,
    branch: Option<String>,
    base: Option<String>,
    none: Option<bool>,
}

impl From<CodeArgFields> for CodeArg {
    fn from(fields: CodeArgFields) -> Self {
        CodeArg { commits: fields.commits, branch: fields.branch, base: fields.base, none: fields.none }
    }
}

impl<'de> Deserialize<'de> for CodeArg {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::{MapAccess, Visitor};
        use std::fmt;

        struct CodeArgVisitor;

        impl<'de> Visitor<'de> for CodeArgVisitor {
            type Value = CodeArg;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("the code of a task")
            }

            fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let fields = CodeArgFields::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(fields.into())
            }

            fn visit_str<E>(self, text: &str) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                serde_json::from_str::<CodeArgFields>(text).map(CodeArg::from).map_err(|e| {
                    E::custom(format!(
                        "code as text must be a JSON object, for example {{\"branch\": \"feat\", \"base\": \"main\"}}: {e}"
                    ))
                })
            }

            fn visit_string<E>(self, text: String) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                self.visit_str(&text)
            }
        }

        deserializer.deserialize_any(CodeArgVisitor)
    }
}

impl CodeArg {
    /// The spec to read, or `None` for `none: true`. Exactly one form is allowed. The second value tells
    /// the agent that Kartaro used a different base.
    pub(super) fn spec(self, svc: &Service, id: &str) -> Result<(Option<CodeSpec>, Option<String>), Error> {
        let none = self.none == Some(true);
        match (self.commits, self.branch, none) {
            (Some(commits), None, false) if self.base.is_none() => Ok((Some(CodeSpec::Commits(commits)), None)),
            (None, Some(branch), false) => {
                let (spec, notice) = svc.branch_code(id, branch, self.base)?;
                Ok((Some(spec), notice))
            }
            (None, None, true) if self.base.is_none() => Ok((None, None)),
            _ => Err(Error::Invalid("give code as commits, or branch and base, or none: true".into())),
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeverityArg {
    Blocker,
    Major,
    Minor,
}

impl From<SeverityArg> for Severity {
    fn from(s: SeverityArg) -> Self {
        match s {
            SeverityArg::Blocker => Severity::Blocker,
            SeverityArg::Major => Severity::Major,
            SeverityArg::Minor => Severity::Minor,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointArg {
    #[schemars(length(min = 1))]
    pub file: String,
    #[schemars(range(min = 1))]
    pub line: i64,
    #[schemars(range(min = 1))]
    pub end_line: Option<i64>,
    pub severity: SeverityArg,
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub text: String,
}

impl From<PointArg> for ReviewPoint {
    fn from(p: PointArg) -> Self {
        // A line that is too large stays too large. The service refuses it.
        let line = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
        ReviewPoint {
            file: p.file,
            line: line(p.line),
            end_line: p.end_line.map(line),
            severity: p.severity.into(),
            text: p.text,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewArgs {
    #[serde(alias = "task")]
    pub id: String,
    // `decision` is an alias of `verdict`, like `task` is an alias of `id`.
    #[serde(alias = "decision")]
    pub verdict: VerdictArg,
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub comment: String,
    #[schemars(length(max = MAX_NOTES))]
    pub points: Option<Vec<PointArg>>,
    /// The number of your run, from your prompt. Necessary when the card has more than one reviewer at work.
    pub run: Option<i64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskArgs {
    /// The task. Absent for a question about a plan.
    #[serde(alias = "task")]
    pub id: Option<String>,
    /// The plan, when you are its planner.
    pub plan: Option<i64>,
    #[schemars(length(min = 1, max = MAX_QUESTIONS))]
    pub questions: Vec<QuestionArg>,
    pub run: Option<i64>,
    /// Seconds. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskChatArgs {
    #[schemars(length(min = 1, max = MAX_QUESTIONS))]
    pub questions: Vec<QuestionArg>,
    /// Seconds. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitChatArgs {
    /// The number of the question from the reply of ask_in_chat. Default: your last question.
    pub question: Option<i64>,
    /// Seconds. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionArg {
    /// A short label, for example "Auth".
    #[schemars(length(max = MAX_HEADER_CHARS))]
    pub header: Option<String>,
    /// The complete question, with the context needed to decide.
    #[schemars(length(min = 1))]
    pub question: String,
    /// The clear choices, your recommended one first. The human can always type another answer.
    #[schemars(length(max = MAX_OPTIONS))]
    pub options: Option<Vec<OptionArg>>,
    pub multi_select: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionArg {
    /// 1 to 5 words.
    #[schemars(length(min = 1))]
    pub label: String,
    /// What this choice means, or its trade-offs.
    pub description: Option<String>,
}

impl From<QuestionArg> for Question {
    fn from(q: QuestionArg) -> Question {
        Question {
            header: q.header.unwrap_or_default().trim().to_string(),
            question: q.question,
            options: q
                .options
                .unwrap_or_default()
                .into_iter()
                .map(|o| QuestionOption {
                    label: o.label.trim().to_string(),
                    description: o.description.unwrap_or_default(),
                })
                .collect(),
            multi_select: q.multi_select.unwrap_or(false),
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
// The `timeout_s` of the wait tools goes from 0 to 300; `0` waits with no limit.
pub struct WaitArgs {
    /// The task. Absent for a question about a plan.
    #[serde(alias = "task")]
    pub id: Option<String>,
    pub plan: Option<i64>,
    /// Seconds. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitTasksArgs {
    #[schemars(length(min = 1))]
    pub ids: Vec<String>,
    /// Seconds. 0 waits with no limit. Default 120.
    #[schemars(range(min = 0, max = MAX_WAIT_S))]
    pub timeout_s: Option<u64>,
}
