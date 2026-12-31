# Review

Index: [workflow.md](../workflow.md).

### Timeline of the plans

**Timeline of the plans** (P-129, `crates/core/src/timeline.rs`, `Service::plan_timelines`; for one card, also with no plan, `Service::card_timeline`, P-141).
It uses only real times, from the status changes in `task_changes`.

- The phases of a card are `doing`, `awaiting_human` and `review`.
  The first one starts at the first `doing`.
  A card that was created in `doing` starts at its creation.
  An open phase has no end.
- The time in `backlog`, `todo` or `done` is a gap.
- A card is delivered when it is in `done`, or when it is in `archived` and came from `done`.
  Its bar ends at its last `done`.
- A card that left `done` is not delivered until the next `done`.
- A card that started and is archived with no delivery has a bar that ends at the archive.
  This applies also after a reopen.
- The milestone of a plan or a stage exists when all its cards are in `done` or `archived` and one card or more is delivered.
  It is the last end of its cards.
  A deleted card does not count.

### Review

**Review.** `review_task(actor, reference, verdict, comment, run)` needs an active `review` run on the card: `<id> has no active review run`.
The reviewer does not own the card.

- `changes` needs a comment or a point. `approve` needs none.
- `approve`: the comment is saved and the card stays in `review`.
  A human approves, or Kartaro does with `auto_approve` (P-84).
- `changes`: the comment is saved.
  The card goes to `todo` when the `changes` rule is on and the project has review rounds left.
  Else it stays in `review`.
- The rounds count from the last move by a human.
  The default is 0: the reviewer only comments.
- The board shows a green badge mark on a tint of green on a card in `review` that the reviewer agents approved (G-138).
  An approval counts when all are true: all the required reviewers approved the present round; the round belongs to the present stay in `review` (`runs.entry` is the last change of the status); and no code round came after the start of a run that approved.
  The state of the run does not matter: a headless run ends late (P-51).
  New code removes the mark until the reviewers give a new verdict.
  `Service::agent_approvals` gives the task IDs and the agent names.

### Many reviewers

**Many reviewers** (P-123, P-124).
With `review_order` = `sequence`, one run of one reviewer works at a time, in the order of `Workflow::reviewers`.
`runs.reviewer` has the ID of the reviewer and `runs.round` the number of the round in the stay.

- A round is the reviews of one stay in `review`.
  A new stay starts a new round.
  "Send to reviewer" also starts a new round (`round` 1 or more), from the first reviewer and with all the reviewers of that moment.
- A full task (`get_task`), the board and the search by run state show one run of the card: an active run, else a failed run of the last review round, else the last run.
- In sequence, the next reviewer starts after the `approve` of all before it.
  A `changes`, a failed run or a cancelled run stops the sequence.
  "Try again" continues it with the same reviewer.
- In parallel, all the reviewers of the round that have no run start at the same time.
  Each one uses a slot: with one slot, they work one at a time.
  A failed or cancelled run does not stop the others, but the card needs its `approve`.
  "Try again" also works when another reviewer ended later.
- After a `changes`, no other reviewer starts, and the runs of the round in the queue stop.
  The reviewers at work continue.
  The card goes back to `todo` when the last one gives its verdict, fails or is stopped, also when it approves.
- The setup of a worktree (P-64) runs in one process at a time.
  The other reviewers wait for it, and then do not run it again.
  A stopped run does not wait.
- An author and a reviewer of a card never work at the same time.
  The reviewers of a card use one folder, so their build commands can wait for each other.
  Two reviewers with the same CLI that does not accept a conversation ID (for example Codex) and that start at the same time can lose the usage and "Continue" of their conversations.
- A reviewer that was added after the start of a round does not review in it.
  A round starts when the card goes to `review`, or at the send of the human.
  A removed reviewer and an archived member are not necessary.
  When a round has no required reviewer, the card has no approval.
  When the removal leaves all the other reviewers approved, the card shows the approval and waits for the human, also with `auto_approve`: only an `approve` merges.
- Each run uses the agent, the mode and the prompt of its reviewer, also with the reserve agent (P-95) and after "Try again".
- `review_rounds` counts the rounds with a `changes`, not the verdicts.
  `max_runs` counts each run.
- `{moves}` tells the reviewer the number of its run, that its `approve` is 1 of N, and if the next reviewer starts after it or the reviewers work at the same time.
- `review_task` takes that number in `run`.
  Without `run`, the card must have one review run at work without a verdict.
  A prompt with no `{moves}` gets the line with the number when the reviewers work at the same time.

### Conflict before review

**Conflict before review** (P-c138).
Before the first review run of a round, the dispatcher tests the branch of the card against the merge target (P-84).
For a card of a shared-branch plan, the target is the branch of the plan (P-152).
A card with no branch, or in a plan with one agent (P-73), has no test.
On a conflict, no reviewer starts.
Queued or active review runs stop with the reason `the card left review`.
The card goes to `todo` with the comment of `merge::conflict_comment_into` and the history `not merged: <reason>`.
A new author run can start.
This return does not count as a `changes` round of `review_rounds` and does not reset the limits of the card.
Kartaro does not test the same card commit and target commit again.
A git error goes to the service log and does not block the review.

### Second review of a reviewer

**Second review of a reviewer** (P-c141).
A reviewer that gave a verdict on a code round of a card reads only the changes after that round when the card comes back to it.

- `review_task` saves the latest code round of the card in `runs.code_round` at the moment of the verdict.
  A run with no verdict has 0.
- A review run has the complete review prompt.
  The prompt gets also the part `prompts::REVIEW_AGAIN` when the reviewer has a verdict on a code round of the card (`Service::changes_since` finds a base) and the changes are known (`text` is set, or they are over the limit).
  The part says: read the points of the last review, call `get_task` with `id` and `run`, read only the changes that the reply shows.
  When the reply shows removed lines with conflict markers (`<<<<<<<`, `=======`, `>>>>>>>`), the reviewer checks that the solution of the author keeps the two sides (P-c153).
  When the reply shows no new code, the reviewer checks only the points of its last review and gives the verdict.
  The prompt of the human (`review` in `config.toml`) keeps its text and gets the part after it.
- `Service::changes_since(task_id, reviewer)` gives `ChangesSince`: `base_round` (the code round of the last verdict), `last_round` (the latest code round of the card), `text` (the `since` patches of the rounds after the base, together), `bytes`, `too_large` and `command`.
  - `text` is `None` when one round after the base has no `since` patch: the author sent the code without a diff.
    The reviewer does a complete review.
  - The limit is `MAX_CHANGES_BYTES` (32 KiB).
    Over the limit, `text` is `None`, `too_large` is `true` and `command` is `git diff <a>..<b>` with the last commit of the base and the last commit of the latest round.
    `command` is `None` when a round has no commits.
  - With no code round after the base, `text` is empty.
    It is also empty when the rounds after the base have no changes, for example after a rebase that changed nothing.
    The reviewer checks only the points of its last review and gives the verdict.
- `Service::run_changes_since(reference, run)` is the read for `get_task` with `run`.
  The run must be of the card and a `review` run.
  The reply forms are in [mcp.md](../../mcp/flows.md#changes-since-the-last-review-p-c141).

### Concurrency

**Concurrency** (one choice for each project): one agent at a time (default), or many agents in the same folder, or one git worktree for each card.
`max_parallel` (1 to 16, default 2) is the limit for the last two.
The agents of the schedules (rule 23) use the same slots.
`max_runs` is 1 to 100 (default 5).
`review_rounds` is 0 to 20.

### Final review of a plan with many agents

**Final review of a plan with many agents** (P-154).
A new plan with many agents in a project with worktrees gets a shared branch by default: `Service::approve_plan` sets `plans.shared_branch = 1`.
A plan with one agent, a plan in a project without worktrees, and a plan approved before this change keep `plans.shared_branch = 0` and the old flow.
A plan with a shared branch gets one review card when all its cards are finished and the plan branch can merge.
The review card has `plan_review = 1`, no `plan_item`, and follows the plan reviewers (`plans.reviewers`; NULL follows the project).
The review prompt reads the whole plan branch against its base and gets the goal and the decisions of the plan.
All required reviewers approve with the normal review rules.
The review card goes to `done` without its own merge.
The plan can merge automatically only when the review is `none` or `approved`.
A human merge and a pull request do not wait for the review.
A `changes` verdict creates a correction card with the reviewer comment; the review card waits in `todo`.
When the correction is in the plan branch, a new round starts with all reviewers.
After `review_rounds` changes verdicts, the review card stays in `review` and the plan waits for the human.
A pause does not count as a round.
A plan change invalidates the review and stops its active runs.
A plan update from the base branch keeps the review approval.
The review card has `plan_review = 1` and is not a plan item for progress, cycles, costs, revert and finished plans.
