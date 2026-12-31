# Merge queue and revert

Index: [code.md](../code.md).

## 20. Merge of a card: queue and revert

**Merge queue** (P-67).
`crates/core/src/service_queue.rs` has the rules.
`crates/core/src/dispatch/merges.rs` is the process `kartaro merge-exec <key>`.

- A human adds and removes a card (`queue_merge`, `unqueue_merge`).
  The dispatcher adds a card that the reviewer approved in an automatic project (P-84): the target is the target branch of its plan (P-d20261230), the base branch, or the open branch of the repository, and the type and the deletion of the branch are the options of the project (P-d20261231-2).
  A revert card and a merge card use their own target.
  For a plan with many agents, see **Plan with many agents** (P-152).
  No tool of an agent merges.
  The card must be able to merge.
- The approval has the commit of the branch and the stay in `review`.
  When the card leaves `review`, the approval is not valid.
  When the branch has a new commit, the card does not merge.
- One merge works at a time in each project, in the order of the approvals.
  A card with an agent at work waits, and the next card merges.
  The pause of the project does not stop the queue.
- The dispatcher starts the process when a card can merge.
  After a crash, it starts the process again.
- A conflict or a failed check moves the card to `todo` with the same comment as the merge dialog.
  The history gets `not merged: <reason>`.
  Each check run that ends adds one work log entry with the agent `kartaro` as the author (P-c162).
  A run that the human stops or a change of the card stops adds no entry.
  A check that passes the time limit runs one more time before this result (P-c156).
- Another error (changes with no commit, a new commit, a failed setup) keeps the card in `review` with the reason.
  Kartaro does not try it again.
  A new approval does.
- The removal of a card stops its check.
  The workflow starts no reviewer for a card that waits in the queue.

| Cause | Error text |
|---|---|
| The card is not in `review` | `<id> is not in review` |
| The card has an active run | `an agent still works on <id>` |
| The worktree has changes with no commit | The dialog says so and does not merge. |
| An agent merges | `agents cannot merge a card` |
| A merge of the card works already | `a merge of <id> works already` |
| The target moved three times during the check | `<target> changed during the check; try again` |

**Automatic merge of a plan** (P-84).
The table `plan_merges` has the plans that wait.
The same process merges them, after the cards.

- A plan with one agent merges when all its cards are finished and Kartaro approved one of them.
- The archive of a plan (P-82) stops its automatic merge.
  It does not come back with the plan: the human merges the branch.
- A conflict or a failed check adds a card to the plan.
  A check that passes the time limit runs one more time before this result (P-c156).
  After 3 such cards, the merge stops and the page of the plan shows the reason.
  A new card of the human starts the count again.
- Another error, for example a commit after the last review, stops the merge.
  The human can merge the plan or add a card.

**Revert of a card** (P-77).
`crates/core/src/service_revert.rs` has the rules.
`crates/core/src/revert.rs` has the git code.

- A human can revert the last merge of a card in `done`.
  The last merge must be a merge that Kartaro made with a new commit, and the merge must not be reverted.
  A card with only code rounds cannot revert.
  A merge saved before migration 48 has `new_commit = 0` and cannot revert.
- Only the last merge is reverted.
  `can_revert` gives the ID of the merge, the branch, the target, the merge commit, the count of older merges with a commit that are not reverted (`older`), and the cards that wait on the card (`dependents`).
  Kartaro does not move or revert the dependent cards.
- A card of a plan with many agents (P-152) can revert its merge into the branch of the plan while the plan has no merge into the base.
  The revert commit goes to the branch of the plan.
  After the plan merges into the base, the last merge of the card is the merge of the plan: the card cannot revert it, also when the plan has one card.
  The error tells the human to revert the plan.
- Kartaro adds one revert commit to the target with `revert::revert`.
  The revert rewrites no history and does not push.
  With a conflict, no branch, folder or card changes.
  The project check command does not run.
- The old branch `kartaro/<key>-<n>` (P-149) gets the name `kartaro/<key>-<n>-reverted-<first 7 characters of the merge commit>` with `revert::set_aside`.
  Thus the next work of the card starts on a new branch from the base.
  Without this, git sees the old branch as merged and a new merge brings no code.
  `set_aside` also succeeds when the branch does not exist.
- The order is: the git revert commit, the rename of the old branch, then the database.
  Each git step can run again after a crash.
  The database write is one `IMMEDIATE` transaction.
  After a crash, the card is either as before or has all changes: the merge is reverted, the card is in `backlog`, and it has the history line and the comment.
- `finish_revert` checks the rules of `can_revert` again, and that the merge ID is still the last merge.
  It saves `revert_commit`, sets `delete_branch = 0` on all merges of the card, and adds a history line with field `revert`, old value = the branch and new value = `<target> (<short revert commit>)`.
  It moves the card to `backlog` with the comment when it is not empty.
  This also records the event and clears the owner.
  When the card is in a plan, it removes the waiting row of the plan in `plan_merges` (P-84, P-152), so the plan waits for the card again.
  `last_merge` ignores reverted merges, so a dependent card waits again.

| Cause | Error text |
|---|---|
| The card is not in `done` | `<id> is not in done` |
| The card has an active run | `an agent still works on <id>` |
| The card has no merge | `Kartaro did not merge <id>` |
| The last merge has `new_commit = 0` | `the merge of <id> has no commit to revert` |
| The last merge is reverted | `<id> is already reverted` |
| The merge also has other cards of its plan, or it is the merge of a shared plan (P-73, P-87, P-152) | `the merge of <id> also has other cards of its plan; revert the plan` |
| An agent reverts | `agents cannot revert a card` |
| The merge is not the last merge any more | `the last merge of <id> changed; try again` |

**Revert of a plan** (P-94).
The same files have the rules and the git code.

- A human can revert a plan with one agent or a plan with many agents and one shared branch (`plans.shared_branch = 1`, P-152) when all its cards are in `done` or `archived` and no agent works on them.
  `can_revert_plan` gives the merges, the branch, the branches, the target, the commits, the counts of cards, and the cards and plans that wait on the plan (`dependents`).
  Kartaro does not change the dependents.
- For a plan with many agents, only the merges of the branch of the plan into the base are part of the revert.
  `merge_ids` does not include the merges of the cards into the branch of the plan.
  `finish_plan_revert` still saves `revert_commit` on those card merges.
  `PlanRevert.branches` has the branch of the plan and the branches of its cards that the database knows (P-149).
  The GUI checks that the worktrees of all these branches are closed, makes one revert commit on the target, and sets aside each branch that still exists.
- `revert::revert` undoes all the merges that are not reverted, newest first, and adds one commit.
  With a conflict in one merge, nothing changes.
  It does not push, and the check command does not run.
- With many merges, the commit message always has the line `This reverts commit <sha>.` for each merge.
  After a crash, Kartaro finds these lines in the last commit of the target and makes no second commit.
- The old branch of the plan, and the old branches of its cards that still exist, get the name `kartaro/<key>-plan<id>-reverted-<first 7 characters of the newest merge commit>` and `kartaro/<key>-<n>-reverted-<first 7 characters of the newest merge commit>` (P-149, P-152).
- `finish_plan_revert` checks the rules again.
  In one transaction, it saves `revert_commit` on all the merges of the cards of the plan, keeps the branches, adds the history line to the cards with code, and moves all the cards to `backlog` with the comment.
  It also removes the automatic merge and the rows in `plan_merges` (P-84), and brings back an archived plan.

| Cause | Error text |
|---|---|
| The plan is not a plan with one agent or a shared branch (P-152) | `plan <n> has no single branch; revert its cards` |
| A card is not finished | `plan <n> has <x> cards that are not finished` |
| An agent works | `an agent still works on plan <n>` |
| The plan waits for its automatic merge | `plan <n> waits for its automatic merge` |
| No merge with a new commit, or all are reverted | `plan <n> has no merge to revert` |
| The server made a merge | `the server merged plan <n>; revert it there: <url>` |
| The merges have different targets | `the merges of plan <n> have different targets; revert them with git` |
| The merges changed | `the merges of plan <n> changed; try again` |
| An agent reverts | `agents cannot revert a plan` |

**Revert with a conflict (P-d20261230-3)**

- `create_revert_card` makes a card in `todo`, out of any plan, for a card or a plan that can revert. Only a human can do it (`agents cannot revert`).
  The description gives the target, the commits, the files with a conflict, the reason and the steps for the agent.
- The card starts at the target of the revert and merges only into it: `<id> reverts code and merges into <branch>`.
- While the card is not in `done` or `archived`, a second revert gives `<id> already reverts it`.
- The merge of the card saves the revert, with the same effect as a revert with no conflict. The comment is `Reverted by <id>`.
  Then Kartaro gives the old branches their new names. An error there is only a comment on the card.
- When the revert is not valid at that time (for example, the merges changed), the merge stays.
  The card gets the comment `Kartaro did not save the revert: <cause>.`
