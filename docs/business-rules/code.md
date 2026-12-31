# Business rules: Code, merge and plans

Index: [business-rules.md](../business-rules.md).

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/core/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [code/review.md](code/review.md) | Code rounds, Line notes | `service_code.rs` |
| [code/check.md](code/check.md) | Check command, Check after the move | `check.rs`, `service_check.rs`, `dispatch/checks.rs` |
| [code/merge.md](code/merge.md) | Merge of a card, Conflict before review, Merge of a plan, Plan with many agents | `merge.rs`, `service_merge.rs` |
| [code/merge-card.md](code/merge-card.md) | Merge of two branches with a card, Delete the source | `service_merge_card.rs` |
| [code/final-review.md](code/final-review.md) | Final review, Plan review | `service_plan.rs`, `service_workflow.rs` |
| [code/queue-revert.md](code/queue-revert.md) | Merge queue, Automatic merge, Revert of a card, Revert of a plan | `service_queue.rs`, `dispatch/merges.rs`, `revert.rs`, `service_revert.rs` |
| [code/requests.md](code/requests.md) | Pull request, Merge request, Forge | `service_request.rs`, `service_forge.rs` |
| [code/plan.md](code/plan.md) | Draft, Proposal, Create the cards, Changes to a plan | `plan.rs`, `service_plan.rs` |
| [code/plan-review.md](code/plan-review.md) | Review of a draft by an agent | `service_draft_review.rs`, `dispatch/draft_review.rs` |
| [code/plan-draft.md](code/plan-draft.md) | Estimate, Members in a plan, Reviewers of the cards of a plan | `service_plan.rs` |
