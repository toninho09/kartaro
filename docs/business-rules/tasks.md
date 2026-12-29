# Business rules: Tasks

Index: [business-rules.md](../business-rules.md).

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/core/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [tasks/lifecycle.md](tasks/lifecycle.md) | Claim (`next_task`), Question, Answer, Finish, Create, Dependencies, Events | `service.rs`, `service_question.rs`, `service_event.rs` |
| [tasks/details.md](tasks/details.md) | Comments, History, Steps, Lease, Work log, WIP limit, Attachments, Subtasks, Other rules | `service_update.rs`, `service_comment.rs`, `service_attachment.rs` |
