# Business rules: Code, merge and plans

Index: [business-rules.md](../business-rules.md).

## 16. Code review

- `update_task` with `code` adds a code round to the task (M-21): the round number, the author, the branch and base or the commit list, the files with their counts, and the patches. A round is an edit: the owner rule applies. The history line is `code round <n>`, in the event of the update (`task.updated`, or `task.moved` when the status changes in the same call).
- Kartaro gives the base of the branch of a card, `kartaro/<key>-<number>` (P-155, `Service::code_base`). It uses the first that exists: the branch of the plan with many agents, the base saved when Kartaro made the branch, the base branch of the project, the open branch of the repository, the base that the agent sent. A different base from the agent does not count, and the reply tells the agent. A merge into another target does not change the diff of a round.
- In a project with at least one linked repo, an agent move to `review` needs a round sent after the last time the task left `review`. Else the error is: `<id> needs code: send code with commits, or branch and base, or none: true`. `code` with `none: true` skips the rule. A human move is free.
- A line note is a `note` comment with the round, the file, the line, the side (`old` or `new`) and the quoted line. A note can be on many lines (G-82): it has the first line and its side too, and quotes all the lines, at most 50 (`a line note quotes at most 50 lines`). The notes of one update save in the same transaction, at most 200 (`too many line notes; the limit is 200`). A note body has the comment limit.
- In the GUI, a line note saves at "Add note" (G-81). "Request changes" needs a comment, or a line note of the human with `created_at >= status_at` of the task (added since the task entered `review`).
- In a project with a check command, an agent move to `review` also needs a passed check (rule 17).
- **Changes since the last round** (P-58): Kartaro calculates them when the round comes, because the old commits can go away after a rebase. After a rebase, git makes the last round again on the new base, so the changes of other cards do not show. There are none when this gives a conflict, when the commits are not one chain, when an old commit is not there, with git older than 2.40, or when the last round is from before P-58.
- **Review points** (P-c139): `review_task` takes an optional list of points with `file`, `line`, an optional `end_line`, a `severity` (`blocker`, `major` or `minor`) and `text`, in both verdicts. In the same transaction as the verdict, `Service::review_task` makes one line note for each point on the last code round. `diff::line_ref` finds the line and its side in the patch of that round. A point whose file or line is not in the diff keeps its text and enters the review comment as `file:line: text`; the call does not fail. The limits of line notes apply: at most 200 points, each text within the comment limit, a range at most 50 lines. The severity is saved in the `data` JSON of the note and informs only: it never rejects or changes the verdict. A note without severity (human or old) stays valid. The reviewer and author prompts name the points, and a custom prompt gets the same instruction as a separate part when it does not contain it already.
- **State of a line note** (P-58): open or resolved. The human resolves a note and opens it again. An agent resolves the notes of the card that it owns, also in the call that takes the card. Else the error is `only the owner of <id> can resolve its notes`, or `only the human can open a note again`. An open note does not stop the approval.
- `code_patches(round_id)` gives the combined patch and the patch of each commit, for the diff view.
- A round also keeps a copy of each image of the commits (M-22): the new version only (the version in the last commit; a deleted image gives the version before). An image is a file with an `image/*` MIME type from its extension. The copy goes to `files/` with the attachments. Limits: 5 MB for one image, 20 MB for all the images of one round. An image past a limit keeps only its counts ("not shown"). Rounds sent before M-22 have no copy. `delete_task` and `delete_project` also remove these files.

## 17. Check command

- A project has `check_command` (empty = no check) and `check_timeout_s` (default 300) (P-29).
- Only a human sets them with `set_check(actor, key, command, timeout_s)`. An agent gives `agents cannot change the check command`. A time limit out of 1 to 3600 gives `the check time limit must be 1 to 3600 seconds`. The write is one `IMMEDIATE` transaction with the event `project.check`.
- `kartaro mcp` runs the check when an agent moves a task into `review` with `update_task`, and the update does not send `code` with `none: true`. For a card of the workflow with its own branch, Kartaro runs the check after the move (see below). The command runs as `sh -c <command>` in the folder of the agent (the folder of `kartaro mcp`). The server does not hold the database lock while the check runs.
- With the sandbox of the project on (rule 28), each run of the check command and of the setup command is in a sandbox (A-41): the check of a move to `review`, the setup of a worktree, and the check and the setup of a merge, of the merge queue and of a pull or merge request. A revert runs no command.
    - The command can write in its folder, in the common git folder, in the caches of the toolchains and in the extra folders of the human. It has no state folder of an agent CLI and no MCP socket. The secrets and the data folder of Kartaro are hidden, except the worktree of the command.
    - The setup cannot write in the repository of `KARTARO_REPO`, except in its git folder. An extra folder that has the repository, or is in it, does not change this.
    - When the sandbox cannot start, the command does not run, and the check or the merge fails with the reason.
- Fail (exit code not 0, or the time limit): the card does not move. The work log gets one line from the agent: `check failed (exit <code>, <n> s)` or `check timed out after <n> s`, and the last 40 lines of the output. The reply to the agent is `error: ` and the same text.
- Pass: the update continues. The latest code round of the task keeps the run time (`check_secs`). `get_task` shows `check passed (<n> s)` on the round line. The card in Review shows a check mark next to the line counts.
- `Service::update_task` refuses an agent move to `review` without a passed check: `<id> needs a passed check`. The check does not run when the task belongs to a different agent, or when the move needs code (rule 16). A human move skips the check.

**Check after the move** (P-d20261229-2). `crates/core/src/service_check.rs` has the rules. `crates/core/src/dispatch/checks.rs` is the process `kartaro check-exec <key>`.

- It applies when the card has an active run of `work` or `changes`, has its own worktree and branch, and is not in a plan with one agent. The other cards have the check before the move, because they share a folder or a branch with other work.
- The move goes through at once, and the latest code round waits for its check (`check pending`). No reviewer starts before the check passes.
- The dispatcher starts the process. One check works at a time in each project. The check waits until the process of the author ends. It runs on the last commit of the round, in the worktree of the card when this has no changes, else in a temporary folder.
- Pass: the round keeps the run time, and the reviewers can start. A merge of the same code does not run the check again.
- Fail: the card goes to `todo` with the end of the output in a comment and in the work log. The rule `changes` starts the author. This return is not a request for changes.
- After 3 failed checks in sequence, the card stays in `todo`: `check failed 3 times; move the card to start again`. A passed check or a move by the human starts the count again.
- When Kartaro cannot run the check (the sandbox does not start, the setup fails, the command does not start or a signal ends it), the card stays in `review` with `cannot run the check: <reason>`. This is not a failure. A new code round, a new check command or a move by the human ends this state.
- The human can approve, merge or move the card during the check. The check then stops. A merge runs its own check.
- After a crash of the process, the dispatcher starts the check again. With no dispatcher, the check waits.
- A project with no check command has no check that waits.

## 20. Merge of a card

A card in `review` with a branch of the workflow can merge when a human approves it (P-34). `crates/core/src/merge.rs` runs git. `crates/core/src/service_merge.rs` has the rules.

- The human selects the target branch and the type: a merge commit or a squash. The project keeps the last choice.
- `git merge-tree` calculates the result with no change to a folder. It needs git 2.38 or newer. With a conflict, nothing changes.
- When a folder has the target branch open, `git merge --ff-only` updates it there. Git refuses when it would replace a local change or an ignored file, also with `merge.autostash` in the git config of the user (A-32). Else only the branch moves. A target that moved at the same time gives an error, and the human tries again.
- Kartaro does not push. The merge runs no commit hooks and does not sign the commit. When a folder has the target branch open, git runs the `post-merge` hook of the repository there.
- `finish_merge` saves the merge and moves the card to `done` in one transaction. When the code is already in the target, there is no new commit, and the card only goes to `done`. Thus the human can approve again after a crash.
- **Check** (P-42): when the project has a check command, it runs on the merged code before the target moves. `crates/core/src/merge_check.rs` has the steps:
  1. Git makes the merge commit in no branch.
  2. The worktree of the card gets this commit, the command runs, and the worktree goes back to its branch. Changes in the folder that git does not ignore go to `git stash`: they can be from the check, or from a user or an agent that worked there at the same time. New commits there get the branch `<branch>-kept-<first 7 characters>`, and the merge stops with an error that names it. After a crash during the check, the dispatcher can restore the folder first: then only the service log names the branch, and the merge continues. When the worktree does not exist or has another branch, the check uses a temporary folder in `merges/`. Kartaro removes this folder and its changes after the check.
  3. When the check passes, the target moves. When the target got a new commit during the check, the merge starts again, three times at most.
  4. When the check fails, nothing changes. The human can send the card to `todo` with the output in a comment, or merge anyway. The history of the card shows `check passed` or `check failed`.
  - The check does not run again when the code of the merge is the code that passed on the way to `review`, or when the target already has the code.
  - The human can stop the check. While it works, no agent starts for the card and the worktree stays.
  - `merges/<key>-<number>.lock` has the folder to restore. After a crash, the next step of the dispatcher restores it. Changes in the folder go to `git stash`.
  - The dispatcher deletes these entries of `git stash` after `merge_stash_days` (default 7; 0 = never), at its start and each hour (P-50). It knows them by their message, `kartaro: changes during the check of a merge`. The other entries stay.
- After a conflict, the human can send the card to `todo` with a comment that lists the files. The `changes` rule then starts the agent.
- The deletion of the branch occurs after the worktree goes away, and only when the branch has no newer commit.
- When a card has more than one merge of the same branch, only the last merge decides the deletion of the branch. The older merges do not delete it.
- A dependency is merged when its branch, or its saved merge commit, is in the base branch.
- Undo does not revert a merge. A move to `done` in another way does not merge. See **Revert of a card** below.

**Conflict before review** (P-c138). `crates/core/src/dispatch.rs` calls `merge::preview_card` before the first review run of a round. It uses `Service::automatic_target` or the branch of a shared plan. The check is outside the transactions of `Service`. On a conflict, `Service::return_conflict` uses the common return path of `Service::return_merge`: it cancels queued or active review runs with the reason `the card left review`, adds the comment and the history `not merged: <reason>`, and moves the card to `todo`. A git error goes to the journal and does not block the review. The dispatcher keeps the result for the pair of the card commit and the target commit.

**Merge of a plan** (P-73). With worktrees, a plan with one agent (P-72) has one worktree and one branch for all its cards: `kartaro/<key>-plan<id>`.

- The approval of a card moves it to `done` with no merge. The card cannot merge alone and cannot go in the merge queue: `the code of <id> merges with its plan`.
- The plan can merge when all its cards are in `done` or `archived` and no agent works on them. Else the error is `plan <n> has <x> cards that are not finished` or `an agent still works on plan <n>`. A human merges it, or Kartaro in an automatic project (P-84). The merge has the same steps and the same check as the merge of a card.
- `finish_plan_merge` saves the merge for each card that has code in the branch.
- After a conflict or a failed check, the human can create a card in the plan with the reason (`add_plan_card`). The agent of the plan fixes the branch. The plan can merge when this card is finished. An archived plan gets no new card (P-82); the human can still merge its branch.
- A card does not wait for the merge of a dependency in the same plan. A card out of the plan waits for the merge of the plan.
- A code round needs `commits`. A round with `branch` gives `send code with commits: the branch has all the cards of the plan`.
- The worktree and the branch stay until all the cards of the plan are finished.

**Plan with many agents** (P-152). With worktrees, a plan with many agents has one branch for all its cards: `kartaro/<key>-plan<id>`. Each card keeps its own worktree and branch `kartaro/<key>-<number>`, which starts at the branch of the plan.

- New plans with many agents in a project with worktrees use this flow by default. `Service::approve_plan` sets `plans.shared_branch = 1` in the transaction of the approval, before it checks the dependencies for cycles. A plan with one agent, a plan in a project without worktrees, and a plan that was approved before this change keep `plans.shared_branch = 0` and use the old flow (P-73).

- The branch of the plan can take the code of the base branch (P-153). `Service::update_plan_branch` makes one merge commit of the base branch into the branch of the plan in the repository folder, with `merge::merge` (P-149). It does not run the check command. A conflict or an error leaves the branch as it was.

**Final review of the plan** (P-154). A shared-branch plan (`plans.shared_branch = 1`) with many agents gets one final review by agents before its automatic merge.
- `plans.reviewers` is the JSON `CardReviewers` of the final review (P-142). NULL follows the project. When the step "Reviewer" is off, the plan has no review. An empty choice is no review. An explicit nonempty choice reviews with the step off. `Service::set_plan_reviewers` validates the choice with the rules of the reviewers of a card and needs the human.
- Kartaro starts the review when all cards of the plan are in `done` or `archived`, `check_plan_merge` passes, and the plan has code. A plan with no code has no review. The review card is a task of the plan with `plan_review = 1` and no `plan_item`. Its title is `Review the plan`. Its code round has the branch of the plan and the base branch of the workflow. `Service::plan_review_state` gives `NoReview`, `InProgress`, `Approved`, `ChangesRequested` or `Failed`.
- All required reviewers must approve. Then the review card is `done` with no merge of its own. An automatic merge of the plan waits for the approval; a human merge and a pull request do not wait.
- A `changes` verdict opens a correction card with the reviewer comment through `add_card`. The review card returns to `todo` and waits for the correction card. The correction card does not start an author agent on the review card. When the correction enters the plan branch, a new review round starts with all reviewers.
- After `review_rounds` changes verdicts, the plan waits for the human. The review card stays in `review`. A pause does not count as a round.
- A card added, reopened or reverted invalidates the approval. Active review runs stop and their late verdicts fail. The review starts again when all cards are finished. An update of the plan branch from the base branch does not invalidate the approval. A card that enters the plan branch, or a card reverted there, invalidates the approval.
- The review card is not an open card of the plan. It does not block `check_plan_finished`, the check of done cards without a merge, or the cycle check. It gets no author agent, and the progress, costs, revert and finished plans handle it.
- The prompt of the review says that the diff is the whole plan branch against its base, and the moves give the goal and the decisions of the plan.
- When a card of the plan depends on a card out of the plan and the base branch is not in the branch of the plan (P-73), the dispatcher (`dispatch::start_project`) calls the update before it starts the card. A conflict keeps the card waiting. The cause text is `merge <base> into <branch> first: <files>`, with the sorted conflict files. The dispatcher saves `conflict_base`, `conflict_branch` and `conflict_files` in `plans`. It does not try the update again while those commits do not change. An update with no conflict clears them. The update records `plan.changed`.
- A human can update the branch with `update_plan_branch`. An agent gets `agents cannot update the plan branch`. The other errors are `plan <n> has no branch`, `the branch <b> is already in <base>`, and `the branch <b> already has the code of <base>`. The function returns `PlanUpdate`: the branch, the base, the commit, `new_commit`, and the conflict files. A conflict returns the files and does not change the branch.
- The update takes the merge queue lock of the project (`merge-<key>`). When the queue works, the automatic update waits and the card stays blocked; a human request gives `a merge of <key> works already`.
- A plan with one agent keeps the old flow and has no branch to update. A plan that was approved before this change also keeps the old flow.

- The approval of a card of the plan puts it in the merge queue with `queue_plan_card` (P-67). The target is the branch of the plan, the type is a merge commit, the message is the message of the card, and the branch of the card is deleted. The human does not select the target or the type. The approval has the commit that the human saw.
- In an automatic project (P-84), the approval of a reviewer agent uses the same target and type (`approve_cards`). The merge does not change the last target and type of the project (`merge_prefs`).
- A project that makes pull or merge requests (P-92) merges these cards in the local repository into the branch of the plan. `need_local` does not stop `can_merge`, `queue_merge` and the automatic approval of a card of the plan. The request is for the plan: `can_request` of a card of the plan gives `the plan has the pull request`.
- `queue_merge` and `finish_merge` refuse another target or a squash for a card of the plan. The errors are `<id> merges into the branch of its plan: <branch>` and `<id> merges into the branch of its plan with a merge commit`.
- The check runs on the merged code, with the code of the card and the branch of the plan. It uses the worktree of the card (P-149), as the merge of a card does.
- With a conflict or a failed check, the card goes to `todo`. The comment names the two branches and tells the agent to merge the branch of the plan into the branch of the card. It tells the agent not to change the branch of the plan. The agent fixes the branch of the card and sends the card to review again.
- A card without a branch (the project does not use worktrees) goes to `done` as before.
- The plan merges into the base branch when all its cards are done or archived, as above. A card in `done` with commits in its last code round needs a merge into the branch of the plan that is not reverted and is equal to or later than that round. A card has a branch when it has a worktree or when the round names one. Else the plan merge stops with an error that names the card. An `archived` card does not stop the merge.
- `open_plan_merge` counts only merges whose branch is the branch of the plan. A merge of a card does not make the plan look integrated. The merge of the plan selects the cards that have a non-reverted merge into the branch of the plan, also when the card is archived.
- The branch of the plan stays while the plan has work. Kartaro can delete an integrated branch of a card.
- After the plan merges into the base branch, new work starts from the current base branch. When a new or reopened card starts, Kartaro recreates the branch of the plan from the current base branch only when the branch is still at the commit of the last plan merge. When the branch has more commits, Kartaro does not change it: the card waits and the reason names the branch. Kartaro also recreates an integrated branch of an old card. The plan needs one more merge at the end.
- When a card needs a fix for a conflict or a failed check, its comment asks the agent to merge the base branch into the branch of the card. The card enters the branch of the plan through the usual flow.
- In an automatic project (P-84), the approval of a card by an agent also sets `plans.auto_merge` and removes the old row in `plan_merges` when the card enters the branch of the plan.
- A human can open one pull request for the plan, with the branch of the plan. `can_request` accepts the plan.

**Merge queue** (P-67). `crates/core/src/service_queue.rs` has the rules. `crates/core/src/dispatch/merges.rs` is the process `kartaro merge-exec <key>`.

- A human adds and removes a card (`queue_merge`, `unqueue_merge`). The dispatcher adds a card that the reviewer approved in an automatic project (P-84): the target is the base branch, or the open branch of the repository, and the type is the last one of the project. For a plan with many agents, see **Plan with many agents** (P-152). No tool of an agent merges. The card must be able to merge.
- The approval has the commit of the branch and the stay in `review`. When the card leaves `review`, the approval is not valid. When the branch has a new commit, the card does not merge.
- One merge works at a time in each project, in the order of the approvals. A card with an agent at work waits, and the next card merges. The pause of the project does not stop the queue.
- The dispatcher starts the process when a card can merge. After a crash, it starts the process again.
- A conflict or a failed check moves the card to `todo` with the same comment as the merge dialog. The history gets `not merged: <reason>`.
- Another error (changes with no commit, a new commit, a failed setup) keeps the card in `review` with the reason. Kartaro does not try it again. A new approval does.
- The removal of a card stops its check. The workflow starts no reviewer for a card that waits in the queue.

| Cause | Error text |
|---|---|
| The card is not in `review` | `<id> is not in review` |
| The card has an active run | `an agent still works on <id>` |
| The worktree has changes with no commit | The dialog says so and does not merge. |
| An agent merges | `agents cannot merge a card` |
| A merge of the card works already | `a merge of <id> works already` |
| The target moved three times during the check | `<target> changed during the check; try again` |

**Automatic merge of a plan** (P-84). The table `plan_merges` has the plans that wait. The same process merges them, after the cards.

- A plan with one agent merges when all its cards are finished and Kartaro approved one of them.
- The archive of a plan (P-82) stops its automatic merge. It does not come back with the plan: the human merges the branch.
- A conflict or a failed check adds a card to the plan. After 3 such cards, the merge stops and the page of the plan shows the reason. A new card of the human starts the count again.
- Another error, for example a commit after the last review, stops the merge. The human can merge the plan or add a card.

**Revert of a card** (P-77). `crates/core/src/service_revert.rs` has the rules. `crates/core/src/revert.rs` has the git code.

- A human can revert the last merge of a card in `done`. The last merge must be a merge that Kartaro made with a new commit, and the merge must not be reverted. A card with only code rounds cannot revert. A merge saved before migration 48 has `new_commit = 0` and cannot revert.
- Only the last merge is reverted. `can_revert` gives the ID of the merge, the branch, the target, the merge commit, the count of older merges with a commit that are not reverted (`older`), and the cards that wait on the card (`dependents`). Kartaro does not move or revert the dependent cards.
- A card of a plan with many agents (P-152) can revert its merge into the branch of the plan while the plan has no merge into the base. The revert commit goes to the branch of the plan. After the plan merges into the base, the last merge of the card is the merge of the plan: the card cannot revert it, also when the plan has one card. The error tells the human to revert the plan.
- Kartaro adds one revert commit to the target with `revert::revert`. The revert rewrites no history and does not push. With a conflict, no branch, folder or card changes. The project check command does not run.
- The old branch `kartaro/<key>-<n>` (P-149) gets the name `kartaro/<key>-<n>-reverted-<first 7 characters of the merge commit>` with `revert::set_aside`. Thus the next work of the card starts on a new branch from the base. Without this, git sees the old branch as merged and a new merge brings no code. `set_aside` also succeeds when the branch does not exist.
- The order is: the git revert commit, the rename of the old branch, then the database. Each git step can run again after a crash. The database write is one `IMMEDIATE` transaction. After a crash, the card is either as before or has all changes: the merge is reverted, the card is in `backlog`, and it has the history line and the comment.
- `finish_revert` checks the rules of `can_revert` again, and that the merge ID is still the last merge. It saves `revert_commit`, sets `delete_branch = 0` on all merges of the card, and adds a history line with field `revert`, old value = the branch and new value = `<target> (<short revert commit>)`. It moves the card to `backlog` with the comment when it is not empty. This also records the event and clears the owner. When the card is in a plan, it removes the waiting row of the plan in `plan_merges` (P-84, P-152), so the plan waits for the card again. `last_merge` ignores reverted merges, so a dependent card waits again.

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

**Revert of a plan** (P-94). The same files have the rules and the git code.

- A human can revert a plan with one agent or a plan with many agents and one shared branch (`plans.shared_branch = 1`, P-152) when all its cards are in `done` or `archived` and no agent works on them. `can_revert_plan` gives the merges, the branch, the branches, the target, the commits, the counts of cards, and the cards and plans that wait on the plan (`dependents`). Kartaro does not change the dependents.
- For a plan with many agents, only the merges of the branch of the plan into the base are part of the revert. `merge_ids` does not include the merges of the cards into the branch of the plan. `finish_plan_revert` still saves `revert_commit` on those card merges. `PlanRevert.branches` has the branch of the plan and the branches of its cards that the database knows (P-149). The GUI checks that the worktrees of all these branches are closed, makes one revert commit on the target, and sets aside each branch that still exists.
- `revert::revert` undoes all the merges that are not reverted, newest first, and adds one commit. With a conflict in one merge, nothing changes. It does not push, and the check command does not run.
- With many merges, the commit message always has the line `This reverts commit <sha>.` for each merge. After a crash, Kartaro finds these lines in the last commit of the target and makes no second commit.
- The old branch of the plan, and the old branches of its cards that still exist, get the name `kartaro/<key>-plan<id>-reverted-<first 7 characters of the newest merge commit>` and `kartaro/<key>-<n>-reverted-<first 7 characters of the newest merge commit>` (P-149, P-152).
- `finish_plan_revert` checks the rules again. In one transaction, it saves `revert_commit` on all the merges of the cards of the plan, keeps the branches, adds the history line to the cards with code, and moves all the cards to `backlog` with the comment. It also removes the automatic merge and the rows in `plan_merges` (P-84), and brings back an archived plan.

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

### Pull request or merge request (P-92, P-93)

A project can merge on its git server ([rule 26](projects.md#26-git-server-of-a-project)). `crates/core/src/service_request.rs` has the rules, `request.rs` the push, and `dispatch/requests.rs` the follow-up.

- Only the human opens a request and pushes, also in an automatic project. No MCP tool does it. The local merge, the merge queue and the automatic approval of code are off in this project. The card waits in `review`. A card of a plan with many agents merges into the branch of the plan in the local repository (P-152).
- The check command runs on the merged code first. The human can push after a failed check.
- The push never uses force. A message of the server, for example about the branch name, shows in full.
- Kartaro looks for an open request of the branch before it makes a new one. Thus a second try after a crash makes no duplicate.
- The text has the description of the card and `Closes #<n>` for each issue. It has no comment and no work log.
- After the request opens, the card stays in `review` or goes to `done`, as the project selects. The cards that wait for it start only after the merge.
- A plan with one agent has one request for all its cards.
- When the card comes back to `review` with new commits, the human pushes again to the same request.

A process looks at the open requests each 60 s, and less often after an error (at most 15 minutes).

| The server tells | Kartaro |
|---|---|
| Merged | Fetches the target, moves the local branch only with a fast-forward, saves the merge and moves the card to `done`, also from `todo` when a problem of the request sent it there and no agent works on it. |
| Merged, but the local target has other commits | The card goes to `done`. The local branch does not change, and the next cards wait: `merge <target> from the server first`. |
| Closed with no merge | Marks the card. The human decides. |
| The CI failed, a person asks for changes, or there is a conflict | Marks the card. The human sends it to the agent, or Kartaro does it when the project selects "Send to the agent". Each problem goes one time. |

- The comment for the agent has the open review comments with their files and lines, the failed jobs and the end of their logs. When Kartaro sends it by itself, it has only the comments of the people who can push. The text tells that it is external content.
- This automatic move does not start the run limits and the budget of the card again.
- Before the agent works again, Kartaro brings the commits that other people pushed to the branch, with a fast-forward.
- An open review thread of a person who can push is a problem too, also with no request for changes. On GitLab, this person is a member with the role Developer or higher.
- When the branch has commits that were not pushed before the merge, the card still goes to `done`. A comment on the card tells it, and the branch stays (P-102).
- When a person merges the request of a plan, the cards "Fix … of the plan" that no agent started go to `done` with a comment (P-103).
- A merge on the server cannot revert in Kartaro. The error has the link of the request.

## 21. Plan with an agent

A human gives a goal, and an agent writes a draft of the cards (P-35). `crates/core/src/service_plan.rs` has the rules.

- Only the human changes, approves, discards or starts again a plan. The human starts it, or asks the agent of a conversation of the project to start it (P-105). The states are `planning`, `ready`, `approved`, `discarded` and `failed`.
- The agent sends the full draft with `propose_plan`. Each new draft replaces the last draft of the agent, while the plan is `planning` or `ready`.
- A draft has 1 to 50 cards. `waits_on` has positions in the list, from 1. The texts, the tags and the priorities follow the rules of a new card.
- The draft is not on the board. The approval creates all the cards and their dependencies in one transaction, in `todo` or `backlog`. Thus no agent claims a card before its dependencies exist.
- The human can add, change, remove, reorder and leave out cards before the approval. When a card goes away or is left out, the other cards do not wait for it.
- The database keeps the changes of the human apart from the draft of the agent (P-36). A card can have no title while the human writes. The approval checks all the rules.
- The human asks for changes: the draft with the changes and the comments goes to the agent, which reads it with `get_plan`. The comments then leave the draft of the human. A second request before the answer also has the comments of the first one. The next draft of the agent replaces the changes of the human. The cards that the human left out stay out. When the human changed something after the request, those changes stay until the human takes the new draft.
- `was` gives the old position of a card in the draft that the agent got. A card without `was` is the old card with the same title, or a new card.
- The progress of a plan comes from its cards and is not saved (P-38). A plan is finished when all its cards are in `done` or `archived`. A deleted card does not count. A plan that was approved before 0.5.0 has no link to its cards, so it is not in the list of plans.
- A plan has a summary: the decisions for all the cards, at most 4 KiB (P-37). The agent writes it and the human can change it. A new draft without a summary keeps the last text.
- The approval keeps the final cards and the summary in the plan, and each card keeps its plan and its position. `get_task` shows the goal (1000 characters), the summary and the position. Cards of plans from before 0.5.0 have no plan.
- The approval closes all terminals of the plan, and the use of the planner enters the cost of the plan (P-76).
- A card with no description gives a warning on the page. The human can still create it.
- Only the human archives and unarchives a plan (P-82). The human can archive an approved plan, also one with open cards. The archive moves all its cards to `archived` in the same transaction, as a move by hand does. An error leaves everything unchanged. The plan stays `approved` and has `plans.archived_at`.
- `archived` is a finished status. Thus a card outside the plan that waits on a card of an archived plan can start. The workflow cancels a review run of a moved card. It does not stop the process of an author that already works.
- Unarchive brings back only the plan. The cards stay in `archived`, because Kartaro does not keep their old statuses.
- `project_plans` also returns the archived plans.
- **Changes to an approved plan** (P-c148). The planner or the agent that owns a card in `doing` in the plan can send a proposal.
  - A proposal has a reason and operations to change, remove or create cards. A change supplies all editable fields. A dependency uses the reference of an existing card or the position among new cards, from 1.
  - Only cards in `backlog` or `todo` that did not start can change or leave. A card that returned from review cannot change or leave.
  - One proposal waits per plan. Only the same agent name and source card can replace it. A replacement increases the revision.
  - Affected cards show the reason for the hold. The dispatcher and `next_task` skip them. Other cards continue. The plan merge waits.
  - Only the human can approve or refuse a revision. The answer has a comment. Approval checks all operations again and applies them in one transaction. If an affected card changed or started after submission, the error names the card.
  - Approval moves removed cards to `archived` and takes them out of the plan. No open card can still depend on a removed card. New cards start in `todo`. Approval invalidates the current approval of the final merge, as adding a card does.
  - Refusal releases the cards. The source card cannot send a new proposal until the human asks again. The error gives the refusal comment. A different source card can still send a proposal.
  - The plan stays `approved`. Archiving cancels a pending proposal. An archived plan does not accept a proposal.
- **Request a proposal** (P-c149). The human calls `Service::request_plan_change` with text. The dispatcher starts the planner and continues its conversation when it can. A plan from a project conversation uses that conversation. A request after a refusal includes the human comment and lets the source card send a new proposal. The plan budget does not stop the request. Its usage counts in the plan. If the agent ends without a proposal, the request fails and the human can try again. The request does not change the approved plan or its cards.
- **Plan budget** (P-c145). Only the human can set or clear the cost and token limits with `Service::set_plan_budget`. Set them on a draft or an approved plan that is not archived. There is no project default. An empty limit does not stop runs. During approval, `Service::approve_plan_with_budget` saves the limits in the same transaction as the cards.
- The budget uses the same totals as plan progress: the planner and all plan cards. The final review card does not count. The cost limit counts only known cost. The token limit counts input and output tokens.
- **A plan waits for other plans** (P-85). The table `plan_deps` has the plans that the human selected with `set_plan_waits`, for a draft or an approved plan. No agent starts a card of the plan before all those plans finish: the cards wait as with `waits_on` (rule 6).
  - The plans are in the same project and can have any state, but not `discarded`. A plan that is not approved holds the other plan. A discarded plan leaves `plan_deps`.
  - A plan is finished when all its cards are in `done` or `archived`. With worktrees, the workflow also waits until their code is in the base branch (rule 20).
  - A new or reopened card in the first plan holds the other plan again. A card that works already continues.
  - Plans, cards and subtasks cannot wait for each other in a cycle.
  - A dependency on a card of a shared-branch plan also waits on all non-archived cards of that plan (P-152). A shared-branch plan in the base branch with no new work does not wait.
- When the terminal closes before the first draft, the plan is `failed`. The same occurs for a plan that is `planning` when the app starts.

- **A plan of a conversation** (P-105). `start_chat_plan` opens it for the agent of an open conversation of a project (P-89).
  - A conversation has one open plan. Before the first draft, a second start gives the same plan with the new goal. After a draft, it is an error.
  - The request for changes goes to the conversation. A conversation that ended starts again. When the human deleted it, a new planner gets the request.
  - The plan has the model and the effort of the conversation.
  - The agent learns the approval, with the cards, or the discard before the next message of the human. Kartaro starts no turn for it. The conversation shows this text closed.
  - The approval and the discard do not end the conversation. Its use does not enter the cost of the plan.
  - When the conversation ends before the first draft, the plan is `failed`.

**Estimate of a draft plan** (P-c146)

- `Service::draft_estimate(project, cards)` estimates the cost and the tokens of a draft with `cards` cards. The read writes nothing.
- It uses the last 20 cards in `done` of the project that have usage data. The usage of a card includes its runs and "Run agent" (P-40).
- Each card gives one cost and one token count. The token count is the new input and the output, without the cache.
- The cost estimate uses only the cards with cost data. A card without cost data still counts for the tokens.
- The planner does not enter the estimate.
- The estimate has a range with the first quartile (`low`), the median (`median`) and the third quartile (`high`). Each value is the value of the cards, multiplied by `cards`.
- The quartiles use linear interpolation between the closest ranks.
- With fewer than 5 cards with data of one type, there is no value for that type.
- With 0 cards in the draft, the values are 0 when the history has enough data.

**Members of the team in a plan** (P-135)
- A draft card can have a member (`PlanItem.member`). The agent suggests it with `propose_plan`, and the human can change it. A change of the member is a change of the card. The member is an active member of the project of the plan.
- The prompt "Plan" ends with the team: the name, "when to use", the CLI and the model of each active member. It asks for a member only when the member fits the card. A project with no team has the same prompt as before. A prompt that the user changed gets the list too. The guideline and the notes of the members are not in the list.
- The approval creates each card with its member. A member that the human archived after the draft does not stop the approval: the card has no member.
- The planner can be a member. The plan saves the member and its preset at the start. A new conversation of the planner gets the context of the member, and a continued conversation does not get it again.
- A plan of a conversation of the project has the member of the conversation.

**Reviewers of the cards of a plan** (P-144)
- A draft card can have a choice of reviewers (`PlanItem.reviewers`, the choice of P-142). No choice: the card follows the project. The agent suggests it with `propose_plan`, and the human can change it. A change of the choice is a change of the card.
- The agent sends a list of names: reviewers of the project and active members, with no difference of case. A reviewer of the project wins over a member with the same name. The first reviewer with no name is `Reviewer`. An empty list is "no reviewer". The list is exact: with all the reviewers of the project, the choice is "all of the project" and the members.
- `propose_plan` checks the choice as a card does. An unknown name is an error: `no reviewer '<name>'. The reviewers are: <names>`.
- The approval saves the choice on each card. An archived member and a removed reviewer do not stop it: the card ignores them, as in P-142.
- The prompt "Plan" lists the reviewers of the project before the team, says if the step "Reviewer" is on, and asks for `reviewers` only when the card needs something else. It has no such text when the step is off, the project has one reviewer and it has no team.

| Cause | Error text |
|---|---|
| The conversation has a plan with a draft | `plan <n> of this conversation has a draft: call propose_plan with plan <n> to change it` |
| The plan is in a different state | `plan <n> is <state>` |
| The draft has no card or too many | `a plan has 1 to 50 tasks` |
| A position does not exist | `task <n>: waits_on <x> is not a position in the plan` |
| The cards wait for each other | `these tasks wait in a cycle: <positions>` |
| The decisions are too long | `summary is larger than 4 KiB` |
| `was` does not exist in the last draft | `task <n>: was <x> is not a position in the last draft` |
| An agent starts, changes, approves, discards, archives or unarchives a plan | `only the human can start, change, approve, discard or archive a plan` |
| Archive a plan that is archived | `plan <n> is already archived` |
| Archive a plan that is not approved | `plan <n> is <state>; only an approved plan can be archived` |
| Unarchive a plan that is not archived | `plan <n> is not archived` |
| Add a card to an archived plan, or change the plans that it waits for | `plan <n> is archived` |
| Select a discarded plan, or change its selection | `plan <n> is discarded` |
| A plan waits for itself | `a plan cannot wait on itself` |
| A plan waits for a plan of another project | `plan <n> is in another project` |
| The plans or their cards wait for each other | `plan <n> already waits on plan <m>` |
| The plans or their cards wait for each other through a shared-branch plan (P-152) | `plan <n> already waits on plan <m> through plan <p>: <ids>` |
