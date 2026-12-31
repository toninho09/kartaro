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
    /// One decision or rule. Say when it applies. Max 1000 characters. A project keeps 8 KiB of notes and 20 that wait.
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
    /// The text of a new note. Max 1000 characters.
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
    /// Max 1000 characters.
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
    /// Only what is new after this comment ID.
    pub since: Option<i64>,
    /// Only these comments, complete.
    pub comments: Option<Vec<i64>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LogArgs {
    #[serde(alias = "task")]
    pub id: String,
    /// One short line of work, for example `make check: ok`. Max 16 KiB.
    #[schemars(length(min = 1))]
    pub text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateArgs {
    /// Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: String,
    /// Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    /// Max 64 bytes each.
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3. Default P2.
    pub priority: Option<String>,
    /// Default `todo`.
    pub status: Option<CreateStatusArg>,
    /// The task IDs that must finish first.
    pub waits_on: Option<Vec<String>>,
    /// Max 500.
    #[schemars(length(max = MAX_STEPS), schema_with = "steps")]
    #[serde(default)]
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
    /// The decisions and the limits that all the tasks must follow. Max 16 KiB. Default: the last text.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub summary: Option<String>,
    /// The whole plan, in the order of the work. Max 50.
    #[schemars(length(min = 1, max = MAX_PLAN_ITEMS))]
    pub tasks: Vec<PlanTaskArg>,
}

/// One task of a plan.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanTaskArg {
    /// The card number from get_plan of a task that stays. Absent: a new task.
    pub card: Option<i64>,
    /// For a new task that another task waits for, for example `new:1`.
    pub key: Option<String>,
    /// Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: String,
    /// Markdown: what to do and how to check it. Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    /// Max 64 bytes each.
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3. Default P2.
    pub priority: Option<String>,
    /// Max 500.
    #[schemars(length(max = MAX_STEPS), schema_with = "steps")]
    #[serde(default)]
    pub steps: Option<Vec<StepArg>>,
    /// The tasks that must finish first: card numbers or keys.
    #[schemars(schema_with = "dependencies")]
    #[serde(default)]
    pub waits_on: Option<Vec<DepArg>>,
    /// The name of a member of the team that fits this task. Only with a team.
    pub member: Option<String>,
    /// The exact reviewers of this task: names of reviewers of the project and of members. Absent: the task
    /// follows the project. Empty: no agent reviews it.
    pub reviewers: Option<Vec<String>>,
}

/// A card number or the key of a new card.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum DepArg {
    Card(i64),
    New(String),
}

impl From<DepArg> for PlanDep {
    fn from(d: DepArg) -> Self {
        match d {
            DepArg::Card(card) => Self::Card(card),
            DepArg::New(key) => Self::New(key),
        }
    }
}

fn dependencies(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": "array", "items": {"type": ["integer", "string"]}})
}

fn steps(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type": "array", "maxItems": MAX_STEPS, "items": {
        "type": ["string", "object"], "properties": {"text": {"type": "string"}, "done": {"type": "boolean"}}
    }})
}

fn texts(steps: Vec<StepArg>) -> Vec<String> {
    steps.into_iter().map(|s| Step::from(s).text).collect()
}

impl PlanTaskArg {
    pub(super) fn into_task(self, svc: &Service, plan: i64) -> Result<PlanOp, Error> {
        OpFields {
            title: Some(self.title),
            description: self.description,
            tags: self.tags,
            priority: self.priority,
            steps: self.steps,
            waits_on: self.waits_on,
            member: self.member,
            reviewers: self.reviewers,
        }
        .op(svc, plan, self.card, self.key)
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposePlanChangeArgs {
    pub plan: i64,
    /// The reference of the card you work on. Only the planner can omit it.
    #[serde(alias = "task")]
    pub id: Option<String>,
    /// Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub reason: String,
    pub operations: Vec<PlanOpArg>,
}

#[derive(Clone, Copy, PartialEq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OpArg {
    Create,
    Change,
    Remove,
}

/// Creates, changes or removes one task. `change`: an absent field keeps its value, an empty one clears it.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanOpArg {
    pub op: OpArg,
    /// `change` and `remove`: the card number from get_plan.
    pub card: Option<i64>,
    /// `create`: a name for waits_on, for example `new:1`.
    pub key: Option<String>,
    /// Necessary for `create`. Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub title: Option<String>,
    /// Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    /// Max 64 bytes each.
    pub tags: Option<Vec<String>>,
    /// P0 (highest) to P3.
    pub priority: Option<String>,
    /// Max 500.
    #[schemars(length(max = MAX_STEPS), schema_with = "steps")]
    #[serde(default)]
    pub steps: Option<Vec<StepArg>>,
    /// The tasks that must finish first: card numbers or keys.
    #[schemars(schema_with = "dependencies")]
    #[serde(default)]
    pub waits_on: Option<Vec<DepArg>>,
    /// The name of a member of the team.
    pub member: Option<String>,
    /// Names of reviewers of the project and of members. Empty: no agent reviews it.
    pub reviewers: Option<Vec<String>>,
}

impl PlanOpArg {
    pub(super) fn into_operation(self, svc: &Service, plan: i64) -> Result<PlanOp, Error> {
        let bad = |text: &str| Err(Error::Invalid(text.into()));
        match (self.op, self.card) {
            (OpArg::Create, Some(_)) => return bad("`create` takes no card: the board gives the number"),
            (OpArg::Change | OpArg::Remove, None) => return bad("`change` and `remove` need a card"),
            _ => {}
        }
        let fields = OpFields {
            title: self.title,
            description: self.description,
            tags: self.tags,
            priority: self.priority,
            steps: self.steps,
            waits_on: self.waits_on,
            member: self.member,
            reviewers: self.reviewers,
        };
        let mut op = fields.op(svc, plan, self.card, self.key)?;
        op.remove = self.op == OpArg::Remove;
        Ok(op)
    }
}

/// The fields that the tools of a plan share.
struct OpFields {
    title: Option<String>,
    description: Option<String>,
    tags: Option<Vec<String>>,
    priority: Option<String>,
    steps: Option<Vec<StepArg>>,
    waits_on: Option<Vec<DepArg>>,
    member: Option<String>,
    reviewers: Option<Vec<String>>,
}

impl OpFields {
    fn op(self, svc: &Service, plan: i64, card: Option<i64>, key: Option<String>) -> Result<PlanOp, Error> {
        let member = |name: String| match name.trim() {
            "" => Ok(None),
            name => svc.plan_member(plan, name).map(Some),
        };
        Ok(PlanOp {
            card,
            key,
            remove: false,
            title: self.title,
            description: self.description,
            tags: self.tags,
            priority: self.priority.as_deref().map(priority).transpose()?,
            steps: self.steps.map(texts),
            waits_on: self.waits_on.map(|deps| deps.into_iter().map(PlanDep::from).collect()),
            member: self.member.map(member).transpose()?,
            reviewers: self.reviewers.map(|names| svc.plan_reviewers(plan, &names)).transpose()?,
        })
    }
}

/// An empty text is no priority.
pub(super) fn priority(text: &str) -> Result<Option<u8>, Error> {
    match text.trim() {
        "" => Ok(None),
        p => parse_priority(p).map(Some),
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewPlanArgs {
    pub plan: i64,
    pub verdict: VerdictArg,
    /// About the whole plan. Max 16 KiB. `changes` needs it or points.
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
    /// Max 16 KiB.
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
    pub operations: Option<Vec<PlanOpArg>>,
    /// Your answers to the comments of the reviewer.
    pub replies: Option<Vec<CardPointArg>>,
    /// Max 16 KiB. Default: the last text.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub summary: Option<String>,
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
    /// Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub goal: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecisionArg {
    Approve,
    Refuse,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecidePlanArgs {
    pub plan: i64,
    /// The revision of the draft or of the proposal that you read with get_plan.
    pub revision: i64,
    pub decision: DecisionArg,
    /// true: decide the open proposal of an approved plan.
    #[serde(default)]
    pub change: bool,
    /// Why. The human reads it. Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub reason: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnswerQuestionArgs {
    /// For example `api#12`.
    pub id: String,
    pub answers: Vec<AnswerArg>,
    /// Where the answer comes from. The human reads it. Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub reason: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnswerArg {
    /// The labels of the options.
    #[serde(default)]
    pub selected: Vec<String>,
    /// Your own text.
    pub other: Option<String>,
}

impl From<AnswerArg> for Answer {
    fn from(a: AnswerArg) -> Self {
        Self { selected: a.selected, other: a.other }
    }
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SteerArg {
    Retry,
    Fresh,
    Stop,
}

impl From<SteerArg> for Steer {
    fn from(s: SteerArg) -> Self {
        match s {
            SteerArg::Retry => Self::Retry,
            SteerArg::Fresh => Self::Fresh,
            SteerArg::Stop => Self::Stop,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SteerTaskArgs {
    /// For example `api#12`.
    pub id: String,
    pub action: SteerArg,
    /// What the agent must do in a different way. It becomes a comment on the task. Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub guidance: String,
    /// The name of the member that does the task from now on.
    pub member: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManageMemberArgs {
    pub create: Option<MemberArg>,
    pub edit: Option<MemberEditArg>,
    /// The ID of the member.
    pub archive: Option<i64>,
    /// Why. Mandatory for a change. The human reads it.
    pub reason: Option<String>,
    /// The question of the same change, from the reply of an earlier call.
    pub question: Option<i64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberEditArg {
    pub id: i64,
    /// All the fields. They replace the old ones.
    pub member: MemberArg,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberArg {
    pub name: String,
    /// When to use the member.
    pub use_for: String,
    pub agent: MemberAgentArg,
    /// Works while `agent` is at its usage limit.
    pub reserve: Option<MemberAgentArg>,
    /// How the member works, for each of its tasks.
    pub guideline: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemberAgentArg {
    /// The command, for example `claude`.
    pub command: String,
    pub model: String,
    pub effort: Option<String>,
}

impl From<MemberAgentArg> for AgentChoice {
    fn from(a: MemberAgentArg) -> Self {
        Self { model: a.model, effort: a.effort.unwrap_or_default(), ..Self::of(&a.command) }
    }
}

impl From<MemberArg> for MemberDraft {
    fn from(m: MemberArg) -> Self {
        Self {
            name: m.name,
            use_for: m.use_for,
            choice: m.agent.into(),
            reserve: m.reserve.map(Into::into).unwrap_or_default(),
            guideline: m.guideline.unwrap_or_default(),
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoordinatorMemoryArgs {
    /// The text of a new note. Max 1000 characters.
    #[schemars(length(min = 1, max = MAX_NOTE_CHARS))]
    pub add: Option<String>,
    /// The new text of a note.
    pub change: Option<NoteChangeArg>,
    /// The ID of the note to delete.
    pub delete: Option<i64>,
    /// true: `add` writes in the memory of the project.
    #[serde(default)]
    pub project: bool,
}

/// One step of the checklist of a task: a text, or a text with its state.
#[derive(Deserialize)]
#[serde(untagged)]
pub enum StepArg {
    Text(String),
    State(StepState),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepState {
    text: String,
    #[serde(default)]
    done: bool,
}

impl From<StepArg> for Step {
    fn from(s: StepArg) -> Self {
        match s {
            StepArg::Text(text) => Step { text, done: false },
            StepArg::State(s) => Step { text: s.text, done: s.done },
        }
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
    /// Max 16 KiB.
    #[schemars(length(min = 1, max = MAX_TEXT_BYTES))]
    pub title: Option<String>,
    /// Max 16 KiB.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub description: Option<String>,
    /// Replaces all tags. Max 64 bytes each.
    pub tags: Option<Vec<String>>,
    /// P0..P3. An empty text removes it.
    pub priority: Option<String>,
    /// Replaces all dependencies.
    pub waits_on: Option<Vec<String>>,
    /// Replaces the whole checklist. Max 500.
    #[schemars(length(max = MAX_STEPS), schema_with = "steps")]
    #[serde(default)]
    pub steps: Option<Vec<StepArg>>,
    /// An empty text removes the parent.
    pub parent: Option<String>,
    /// Local file paths to add. Max 10 MB each.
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
    /// Max 16 KiB.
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
    /// Max 16 KiB. `changes` needs it or points.
    #[schemars(length(max = MAX_TEXT_BYTES))]
    pub comment: Option<String>,
    /// Max 200. A point has at most 50 lines.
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
    /// 1 to 4.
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
    /// 1 to 4.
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
    /// A short label, for example "Auth". Max 12 characters.
    #[schemars(length(max = MAX_HEADER_CHARS))]
    pub header: Option<String>,
    /// The complete question, with the context needed to decide.
    #[schemars(length(min = 1))]
    pub question: String,
    /// Max 4 clear choices, your recommended one first. The human can always type another answer.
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
