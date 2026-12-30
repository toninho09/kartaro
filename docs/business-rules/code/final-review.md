# Final review of a plan

Index: [code.md](../code.md).

## 20. Merge of a card: final review

**Final review of the plan** (P-154).
A shared-branch plan (`plans.shared_branch = 1`) with many agents gets one final review by agents before its automatic merge.
- `plans.reviewers` is the JSON `CardReviewers` of the final review (P-142).
  NULL follows the project.
  When the step "Reviewer" is off, the plan has no review.
  An empty choice is no review.
  An explicit nonempty choice reviews with the step off.
  `Service::set_plan_reviewers` validates the choice with the rules of the reviewers of a card and needs the human.
- Kartaro starts the review when all cards of the plan are in `done` or `archived`, `check_plan_merge` passes, and the plan has code.
  A plan with no code has no review.
  The review card is a task of the plan with `plan_review = 1` and no `plan_item`.
  Its title is `Review the plan`.
  Its code round has the branch of the plan and the base branch of the workflow, or the target branch of the plan (P-d20261230).
  `Service::plan_review_state` gives `NoReview`, `InProgress`, `Approved`, `ChangesRequested` or `Failed`.
- All required reviewers must approve.
  Then the review card is `done` with no merge of its own.
  An automatic merge of the plan waits for the approval; a human merge and a pull request do not wait.
- A `changes` verdict opens a correction card with the reviewer comment through `add_card`.
  The review card returns to `todo` and waits for the correction card.
  The correction card does not start an author agent on the review card.
  When the correction enters the plan branch, a new review round starts with all reviewers.
- After `review_rounds` changes verdicts, the plan waits for the human.
  The review card stays in `review`.
  A pause does not count as a round.
- A card added, reopened or reverted invalidates the approval.
  Active review runs stop and their late verdicts fail.
  The review starts again when all cards are finished.
  An update of the plan branch from the base branch does not invalidate the approval.
  A card that enters the plan branch, or a card reverted there, invalidates the approval.
- The review card is not an open card of the plan.
  It does not block `check_plan_finished`, the check of done cards without a merge, or the cycle check.
  It gets no author agent, and the progress, costs, revert and finished plans handle it.
- The prompt of the review says that the diff is the whole plan branch against its base, and the moves give the goal and the decisions of the plan.
- When a card of the plan depends on a card out of the plan and the base branch is not in the branch of the plan (P-73), the dispatcher (`dispatch::start_project`) calls the update before it starts the card.
  A conflict keeps the card waiting.
  The cause text is `merge <base> into <branch> first: <files>`, with the sorted conflict files.
  The dispatcher saves `conflict_base`, `conflict_branch` and `conflict_files` in `plans`.
  It does not try the update again while those commits do not change.
  An update with no conflict clears them.
  The update records `plan.changed`.
- A human can update the branch with `update_plan_branch`.
  An agent gets `agents cannot update the plan branch`.
  The other errors are `plan <n> has no branch`, `the branch <b> is already in <base>`, and `the branch <b> already has the code of <base>`.
  The function returns `PlanUpdate`: the branch, the base, the commit, `new_commit`, and the conflict files.
  A conflict returns the files and does not change the branch.
- The update takes the merge queue lock of the project (`merge-<key>`).
  When the queue works, the automatic update waits and the card stays blocked; a human request gives `a merge of <key> works already`.
- A plan with one agent keeps the old flow and has no branch to update.
  A plan that was approved before this change also keeps the old flow.

- The approval of a card of the plan puts it in the merge queue with `queue_plan_card` (P-67).
  The target is the branch of the plan, the type is a merge commit, the message is the message of the card, and the branch of the card is deleted.
  The human does not select the target or the type.
  The approval has the commit that the human saw.
- In an automatic project (P-84), the approval of a reviewer agent uses the same target and type (`approve_cards`).
  The merge does not change the last target and type of the project (`merge_prefs`).
- A project that makes pull or merge requests (P-92) merges these cards in the local repository into the branch of the plan.
  `need_local` does not stop `can_merge`, `queue_merge` and the automatic approval of a card of the plan.
  The request is for the plan: `can_request` of a card of the plan gives `the plan has the pull request`.
- `queue_merge` and `finish_merge` refuse another target or a squash for a card of the plan.
  The errors are `<id> merges into the branch of its plan: <branch>` and `<id> merges into the branch of its plan with a merge commit`.
- The check runs on the merged code, with the code of the card and the branch of the plan.
  It uses the worktree of the card (P-149), as the merge of a card does.
- With a conflict or a failed check, the card goes to `todo`.
  The comment names the two branches and tells the agent to merge the branch of the plan into the branch of the card.
  It tells the agent not to change the branch of the plan.
  The agent fixes the branch of the card and sends the card to review again.
- A card without a branch (the project does not use worktrees) goes to `done` as before.
- The plan merges into the base branch when all its cards are done or archived, as above.
  A card in `done` with commits in its last code round needs a merge into the branch of the plan that is not reverted and is equal to or later than that round.
  A card has a branch when it has a worktree or when the round names one.
  Else the plan merge stops with an error that names the card.
  An `archived` card does not stop the merge.
- `open_plan_merge` counts only merges whose branch is the branch of the plan.
  A merge of a card does not make the plan look integrated.
  The merge of the plan selects the cards that have a non-reverted merge into the branch of the plan, also when the card is archived.
- The branch of the plan stays while the plan has work.
  Kartaro can delete an integrated branch of a card.
- After the plan merges into the base branch, new work starts from the current base branch.
  When a new or reopened card starts, Kartaro recreates the branch of the plan from the current base branch only when the branch is still at the commit of the last plan merge.
  When the branch has more commits, Kartaro does not change it: the card waits and the reason names the branch.
  Kartaro also recreates an integrated branch of an old card.
  The plan needs one more merge at the end.
- When a card needs a fix for a conflict or a failed check, its comment asks the agent to merge the base branch into the branch of the card.
  The card enters the branch of the plan through the usual flow.
- In an automatic project (P-84), the approval of a card by an agent also sets `plans.auto_merge` and removes the old row in `plan_merges` when the card enters the branch of the plan.
- A human can open one pull request for the plan, with the branch of the plan.
  `can_request` accepts the plan.
