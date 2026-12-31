# Merge of a card and a plan

Index: [code.md](../code.md).

## 20. Merge of a card

A card in `review` with a branch of the workflow can merge when a human approves it (P-34).
`crates/core/src/merge.rs` runs git.
`crates/core/src/service_merge.rs` has the rules.

- The human selects the target branch and the type: a merge commit or a squash.
  The project keeps the last target.
  The method and the deletion of the branch are options of the project (P-d20261231-2, `Workflow::merge_kind` and `Workflow::delete_branch`).
  They are the first values of the dialogs and the rule of an automatic merge.
  A change in one merge does not change the project.
- A card that merges two branches has one target: see [merge-card.md](merge-card.md).
- `git merge-tree` calculates the result with no change to a folder.
  It needs git 2.38 or newer.
  With a conflict, nothing changes.
- When a folder has the target branch open, `git merge --ff-only` updates it there.
  Git refuses when it would replace a local change or an ignored file, also with `merge.autostash` in the git config of the user (A-32).
  Else only the branch moves.
  A target that moved at the same time gives an error, and the human tries again.
- Kartaro does not push.
  The merge runs no commit hooks and does not sign the commit.
  When a folder has the target branch open, git runs the `post-merge` hook of the repository there.
- `finish_merge` saves the merge and moves the card to `done` in one transaction.
  When the code is already in the target, there is no new commit, and the card only goes to `done`.
  Thus the human can approve again after a crash.
- **Check** (P-42): when the project has a check list, the commands run in the mode and the option for a failure of the project on the merged code before the target moves (P-c160, P-c165, P-c166).
  `crates/core/src/merge_check.rs` has the steps:
  1. Git makes the merge commit in no branch.
  2. The worktree of the card gets this commit, the command runs, and the worktree goes back to its branch.
     Changes in the folder that git does not ignore go to `git stash`: they can be from the check, or from a user or an agent that worked there at the same time.
     New commits there get the branch `<branch>-kept-<first 7 characters>`, and the merge stops with an error that names it.
     After a crash during the check, the dispatcher can restore the folder first: then only the service log names the branch, and the merge continues.
     When the worktree does not exist or has another branch, the check uses a temporary folder in `merges/`.
     Kartaro removes this folder and its changes after the check.
  3. When the check passes, the target moves.
     When the target got a new commit during the check, the merge starts again, three times at most.
  4. When the check fails, nothing changes.
     The human can send the card to `todo` with the output in a comment, or merge anyway.
     The history of the card shows `check passed` or `check failed`.
  - Each check run that ends adds one work log entry with the agent `kartaro` as the author (P-c162).
    The entry is on the card, or on each card of a plan merge.
    It has the text of each command.
    No entry exists when no command runs or when the check stops.
  - The check does not run again when the code of the merge is the code that passed on the way to `review` and the check list did not change (P-c164), or when the target already has the code.
  - When the time limit stops the check, the dispatcher runs it one more time on the same commit (P-c156).
    Only the result of the second run counts.
    Before the second run, the dispatcher tests again if the merge is still valid: the card is in the queue, it can merge and its branch has the approved commit.
    When it is not, the second run does not start: a card out of the queue ends the merge with no result, and a card in the queue keeps the reason of the cause.
  - The human can stop the check.
    While it works, no agent starts for the card and the worktree stays.
  - `merges/<key>-<number>.lock` has the folder to restore.
    After a crash, the next step of the dispatcher restores it.
    Changes in the folder go to `git stash`.
  - The dispatcher deletes these entries of `git stash` after `merge_stash_days` (default 7; 0 = never), at its start and each hour (P-50).
    It knows them by their message, `kartaro: changes during the check of a merge`.
    The other entries stay.
- After a conflict, the human can send the card to `todo` with a comment that lists the files.
  The `changes` rule then starts the agent.
- The deletion of the branch occurs after the worktree goes away, and only when the branch has no newer commit.
- When a card has more than one merge of the same branch, only the last merge decides the deletion of the branch.
  The older merges do not delete it.
- A dependency is merged when its branch, or its saved merge commit, is in the base branch.
- Undo does not revert a merge.
  A move to `done` in another way does not merge.
  See **Revert of a card** below.

**Conflict before review** (P-c138).
`crates/core/src/dispatch.rs` calls `merge::preview_card` before the first review run of a round.
It uses the fixed target of the card, `Service::automatic_target` or the branch of a shared plan.
The check is outside the transactions of `Service`.
On a conflict, `Service::return_conflict` uses the common return path of `Service::return_merge`: it cancels queued or active review runs with the reason `the card left review`, adds the comment and the history `not merged: <reason>`, and moves the card to `todo`.
A git error goes to the journal and does not block the review.
The dispatcher keeps the result for the pair of the card commit and the target commit.

**Merge of a plan** (P-73).
With worktrees, a plan with one agent (P-72) has one worktree and one branch for all its cards: `kartaro/<key>-plan<id>`.

- The approval of a card moves it to `done` with no merge.
  The card cannot merge alone and cannot go in the merge queue: `the code of <id> merges with its plan`.
- The plan can merge when all its cards are in `done` or `archived` and no agent works on them.
  Else the error is `plan <n> has <x> cards that are not finished` or `an agent still works on plan <n>`.
  A human merges it, or Kartaro in an automatic project (P-84).
  The merge has the same steps and the same check as the merge of a card.
- `finish_plan_merge` saves the merge for each card that has code in the branch.
- After a conflict or a failed check, the human can create a card in the plan with the reason (`add_plan_card`).
  The agent of the plan fixes the branch.
  The plan can merge when this card is finished.
  An archived plan gets no new card (P-82); the human can still merge its branch.
- A card does not wait for the merge of a dependency in the same plan.
  A card out of the plan waits for the merge of the plan.
- A code round needs `commits`.
  A round with `branch` gives `send code with commits: the branch has all the cards of the plan`.
- The worktree and the branch stay until all the cards of the plan are finished.

**Plan with many agents** (P-152).
With worktrees, a plan with many agents has one branch for all its cards: `kartaro/<key>-plan<id>`.
Each card keeps its own worktree and branch `kartaro/<key>-<number>`, which starts at the branch of the plan.

- New plans with many agents in a project with worktrees use this flow by default.
  `Service::approve_plan` sets `plans.shared_branch = 1` in the transaction of the approval, before it checks the dependencies for cycles.
  A plan with one agent, a plan in a project without worktrees, and a plan that was approved before this change keep `plans.shared_branch = 0` and use the old flow (P-73).

- A plan in a project with worktrees can have a target branch (P-d20261230, `Service::set_plan_target`).
  The target takes the place of the base branch for the whole plan: the start, the updates, the final review, the merge and the pull request.
  Only the human selects it, and only before the approval. The names `kartaro/…` are not permitted.
  The approval makes a target that does not exist, at the base branch of the project. When git cannot make it, the plan stays a draft.
  In a project with no worktrees, the approval removes the target.
  The merge of a plan with a target does not change the last target of the project.
- The branch of the plan can take the code of the base branch (P-153).
  `Service::update_plan_branch` makes one merge commit of the base branch into the branch of the plan in the repository folder, with `merge::merge` (P-149).
  It does not run the check list.
  A conflict or an error leaves the branch as it was.
