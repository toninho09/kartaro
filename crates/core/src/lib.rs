//! kartaro-core: the data model, the SQLite store and the business rules.
//! The GUI, the MCP server and the CLI use only this crate to read and write.
//! Doc: docs/architecture/crates.md

// The source files with more than 1,000 lines are child modules, one for each subject. A child starts
// with `use super::*` (A-31).
pub mod acp;
pub mod alert;
pub mod backup;
pub mod check;
pub mod config;
pub mod conflicts;
pub mod connect;
pub mod coordinator;
mod cursor;
pub mod db;
pub mod diff;
pub mod dispatch;
pub mod doctor;
pub mod files;
pub mod filter;
pub mod first_commit;
pub mod forge;
pub mod gui_client;
pub mod http;
pub mod integrations;
pub mod journal;
mod lock;
pub mod merge;
pub mod merge_check;
pub mod model;
pub mod models;
pub mod plan;
pub mod plan_graph;
pub mod platform;
pub mod prompts;
mod quota;
pub mod repo;
pub mod request;
pub mod revert;
pub mod run;
pub mod sandbox;
pub mod schedule;
pub mod secrets;
mod service;
pub mod session;
pub mod timeline;
pub mod usage;
pub mod watch;
pub mod workflow;
pub mod worktree;

pub use coordinator::{
    AllowedModel, CONTEXT_RANGE, ChangeApproval, CoordinatorSettings, PlanApproval, QuestionPolicy, STEERS_RANGE,
    TeamPolicy,
};
pub use model::*;
pub use plan::{
    Draft, DraftItem, FinishedPlan, MAX_PLAN_ITEMS, Plan, PlanContext, PlanItem, PlanProgress, PlanReviewState,
    PlanState, PlanWait,
};
pub use run::ToolProfile;
pub use schedule::{CardTemplate, Schedule, ScheduleAction, ScheduleDraft, ScheduleRun, ScheduleState, Timing};
pub use service::ProjectSandbox;
pub use service::{
    AcpRequest, AcpRequestKind, AlertSettings, CardBranch, CardMerge, CardRequest, CardRevert, CardTarget,
    CheckCommand, Cleanup, DestinationState, Digest, DigestItem, EffectiveReviewers, ImportedIssue, IssueLink,
    LEASE_SECS, LastDelivery, MAX_GUIDELINE_BYTES, MAX_MEMBER_NAME_CHARS, MAX_MEMORY_BYTES, MAX_NOTE_CHARS,
    MAX_PENDING_NOTES, MAX_USE_FOR_CHARS, MEMORY_RULE, Member, MemberDraft, MemberNote, MemberUses, MemberWork,
    MemberWorks, MergeOrder, Note, NoteAction, NoteChange, OldBranch, PlanChange, PlanChangeCard, PlanChangeDependency,
    PlanChangeOp, PlanChangeRequest, PlanChangeRequestState, PlanChangeState, PlanChangeTarget, PlanRevert, PlanUpdate,
    QueuedAlert, QueuedMerge, RequestOf, RequestStart, RevertSource, ReviewHistory, ReviewNote, ReviewerWarning,
    SendResult, Service, StorageUse, TalkAnswer, TalkQuestion, WorkOwner, answer_note, memory_text, review_note,
};
pub use service::{CardPoint, DraftReview, DraftReviewSettings, DraftReviewState, PlanDep, PlanOp, PlanQuestion};
pub use service::{
    CoordinatorDecision, CoordinatorNote, CoordinatorNoteChange, CoordinatorSetup, CoordinatorStatus, HeldEvents,
    MemberChange, MemberOutcome, Steer, WAKE_PREFIX,
};
pub use session::{AgentSession, SessionOwner};
pub use usage::{
    AgentQuality, AgentUsage, CardCost, CostKind, DraftEstimate, EstimateRange, PlanCost, ProjectCosts, Spent,
};
pub use workflow::{
    AgentChoice, Autonomy, AutonomySetup, COST_RANGE, Candidate, CardReviewers, Concurrency, DRAFT_ROUNDS_RANGE,
    MAX_REVIEWERS, MINUTES_RANGE, PARALLEL_RANGE, ROUNDS_RANGE, RUNS_RANGE, ReviewOrder, Reviewer, ReviewerProgress,
    ReviewerState, Route, Rule, RuleKind, Run, RunState, TOKENS_RANGE, Verdict, Workflow,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Invalid(String),
    /// The project is paused: `next_task` gives no task.
    #[error("project '{0}' is paused by the human; no task")]
    Paused(String),
    /// The project has its WIP limit: `next_task` gives no task.
    #[error("project '{key}' is at its WIP limit ({doing}/{limit})")]
    WipLimit { key: String, doing: i64, limit: i64 },
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}
