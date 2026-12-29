# Business rules: Workflow

Index: [business-rules.md](../business-rules.md).

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/core/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [workflow/rules.md](workflow/rules.md) | Rules of a project, Reviewers, Reviewers of a card, Moves in the prompt | `service_workflow.rs`, `service_reviewers.rs` |
| [workflow/autonomy.md](workflow/autonomy.md) | Autonomy, Automatic approval, Queue, Next card | `service_approval.rs`, `service_workflow.rs` |
| [workflow/runs.md](workflow/runs.md) | Send again, States of a run, Budget, Usage limit, Reserve agent, Escalation agent, Quiet agents, Time limit, Conflicts | `service_workflow.rs`, `dispatch.rs`, `quota.rs`, `conflicts.rs` |
| [workflow/conversations.md](workflow/conversations.md) | Conversations, Sessions, Continue an agent | `session.rs`, `service_session.rs` |
| [workflow/agents.md](workflow/agents.md) | Agent of a card, Context of a member, Defaults of the agents, A member as the choice | `service_workflow.rs`, `service_team.rs` |
| [workflow/acp.md](workflow/acp.md) | ACP, Permission requests | `acp.rs`, `service_acp.rs`, `dispatch/acp.rs` |
| [workflow/chats.md](workflow/chats.md) | Chats with no card, Skip the permissions, Use (costs and tokens) | `service_chat.rs`, `usage.rs` |
| [workflow/review.md](workflow/review.md) | Timeline of the plans, Review, Many reviewers, Conflict before review, Second review, Concurrency, Final review | `service_workflow.rs`, `service_reviewers.rs`, `timeline.rs` |
| [workflow/worktrees.md](workflow/worktrees.md) | Worktrees, Old work, Setup of a worktree | `worktree.rs` |
