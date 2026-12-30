# Code review and check

Index: [code.md](../code.md).

## 16. Code review

- `update_task` with `code` adds a code round to the task (M-21): the round number, the author, the branch and base or the commit list, the files with their counts, and the patches.
  A round is an edit: the owner rule applies.
  The history line is `code round <n>`, in the event of the update (`task.updated`, or `task.moved` when the status changes in the same call).
- Kartaro gives the base of the branch of a card, `kartaro/<key>-<number>` (P-155, `Service::code_base`).
  It uses the first that exists: the branch of the plan with many agents, the base saved when Kartaro made the branch, the target branch of the plan or the base branch of the project, the open branch of the repository, the base that the agent sent.
  A different base from the agent does not count, and the reply tells the agent.
  A merge into another target does not change the diff of a round.
- In a project with at least one linked repo, an agent move to `review` needs a round sent after the last time the task left `review`.
  Else the error is: `<id> needs code: send code with commits, or branch and base, or none: true`.
  `code` with `none: true` skips the rule.
  A human move is free.
- A line note is a `note` comment with the round, the file, the line, the side (`old` or `new`) and the quoted line.
  A note can be on many lines (G-82): it has the first line and its side too, and quotes all the lines, at most 50 (`a line note quotes at most 50 lines`).
  The notes of one update save in the same transaction, at most 200 (`too many line notes; the limit is 200`).
  A note body has the comment limit.
- In the GUI, a line note saves at "Add note" (G-81).
  "Request changes" needs a comment, or a line note of the human with `created_at >= status_at` of the task (added since the task entered `review`).
- In a project with a check list, an agent move to `review` also needs a passed check (rule 17).
- **Changes since the last round** (P-58): Kartaro calculates them when the round comes, because the old commits can go away after a rebase.
  After a rebase, git makes the last round again on the new base, so the changes of other cards do not show.
  There are none when the commits are not one chain, when an old commit is not there, when git fails or is older than 2.40, or when the last round is from before P-58.
  When git gives a conflict, the changes are from the tree that git writes: the removed lines have the conflict markers and the added lines show the solution of the author (P-c153).
- **Review points** (P-c139): `review_task` takes an optional list of points with `file`, `line`, an optional `end_line`, a `severity` (`blocker`, `major` or `minor`) and `text`, in both verdicts.
  In the same transaction as the verdict, `Service::review_task` makes one line note for each point on the last code round.
  `diff::line_ref` finds the line and its side in the patch of that round.
  A point whose file or line is not in the diff keeps its text and enters the review comment as `file:line: text`; the call does not fail.
  The limits of line notes apply: at most 200 points, each text within the comment limit, a range at most 50 lines.
  The severity is saved in the `data` JSON of the note and informs only: it never rejects or changes the verdict.
  A note without severity (human or old) stays valid.
  The reviewer and author prompts name the points, and a custom prompt gets the same instruction as a separate part when it does not contain it already.
- **State of a line note** (P-58): open or resolved.
  The human resolves a note and opens it again.
  An agent resolves the notes of the card that it owns, also in the call that takes the card.
  Else the error is `only the owner of <id> can resolve its notes`, or `only the human can open a note again`.
  An open note does not stop the approval.
- `code_patches(round_id)` gives the combined patch and the patch of each commit, for the diff view.
- A round also keeps a copy of each image of the commits (M-22): the new version only (the version in the last commit; a deleted image gives the version before).
  An image is a file with an `image/*` MIME type from its extension.
  The copy goes to `files/` with the attachments.
  Limits: 5 MB for one image, 20 MB for all the images of one round.
  An image past a limit keeps only its counts ("not shown").
  Rounds sent before M-22 have no copy.
  `delete_task` and `delete_project` also remove these files.

## 17. Check commands

- A project has an ordered list of check commands (`CheckList`), and each item has a command and a time limit in seconds (`CheckItem`) (P-c160).
  An empty list means no check.
  The default time limit is 300 seconds.
- A project has `CheckMode` (`sequential` default or `parallel`, P-c165) and `CheckOnFailure` (`stop` default or `run-all`, P-c166) for all commands.
- Only a human sets list, mode and option with `set_check(actor, key, commands, mode, on_failure)`.
  The function trims each command and ignores empty commands.
  An agent gives `agents cannot change the check command`.
  A time limit out of 1 to 3600 gives `the check time limit must be 1 to 3600 seconds`.
  The write replaces list, mode and option in one `IMMEDIATE` transaction (event `project.check`).
- When `set_check` changes the list (a new, removed, different or moved command), the passed checks of unfinished cards stop being valid (P-c164).
  The latest code round of each unfinished card loses `check_secs` in the same transaction.
  The card stays in its column, and its reviews and approval stay.
  No check starts at the change.
  A merge, a merge queue merge and a request run the new list.
  The same list or only timeout, mode or failure option change keeps passed checks.
  Finished cards and older code rounds do not change.
- A check that runs when the list changes does not count as a pass with the old list.
  Before the move, the move can continue, but the round does not keep a valid passed check.
  After the move, the card keeps `check pending` and the dispatcher runs the new list.
- In `sequential` mode, the list runs in order in the same folder and sandbox, and each command has its own time limit.
  With `stop`, the check stops at the first failure; the next commands are `not run` (P-c160). With `run-all`, all commands run.
- `parallel` starts all commands together in the same folder and sandbox.
  Each command has its own process tree, output and time limit.
  With `stop`, the first failure stops the other commands and sets their state to `stopped`; a `passed` command stays `passed`.
  With `run-all`, all commands run and no failure stops another.
  A stop by the human or a merge stops all commands.
  The function returns after all process trees end.
- `check::run_commands` runs the list in the project mode and option, and `CheckOutcome` keeps the results in `commands`, in list order.
  A stop between or during commands gives `None`.
  Its seconds are the sum for sequential and the elapsed time for parallel.
  Exit code and time-limit flag come from the first failed or timed-out command, else the first that cannot run.
- `kartaro mcp` runs the check when an agent moves a task into `review` with `update_task`, and the update does not send `code` with `none: true`.
  For a card of the workflow with its own branch, Kartaro runs the check after the move (see below).
  The command runs as `sh -c <command>` in the folder of the agent (the folder of `kartaro mcp`).
  The server does not hold the database lock while the check runs.
- With the sandbox of the project on (rule 28), each check or setup command runs in a sandbox (A-41): review moves, worktrees, merges, merge queues and requests.
  A revert runs no command.
    - The command can write in its folder, in the common git folder, in the caches of the toolchains and in the extra folders of the human.
      It has no state folder of an agent CLI and no MCP socket.
      The secrets and the data folder of Kartaro are hidden, except the worktree of the command.
    - The setup cannot write in the repository of `KARTARO_REPO`, except in its git folder.
      An extra folder that has the repository, or is in it, does not change this.
    - When the sandbox cannot start, the command does not run, and the check or the merge fails with the reason.
- The text of a check run starts with `check passed` or `check failed`, then has one line for each command (P-c161):
  - `✓ <command>: passed (<n> s)`
  - `✗ <command>: failed (exit <code>, <n> s)`, `✗ <command>: timed out after <n> s`, or `✗ <command>: cannot run`
  - `– <command>: not run`
  - `– <command>: stopped (<n> s)` (P-c165)
  A command with many lines shows its first line, shortened to one line.
  Each failure shows its last 40 lines; with several failures, each output starts with its command line, in order.
  The text has at most 16 KiB; a longer output loses its start and keeps its end; outputs share the room. Command lines stay.
- Fail (exit code not 0, or the time limit): the card does not move.
  The work log gets one entry from the agent with this text.
  The agent reply is `error: ` and the same text.
- Pass: the update continues.
  The work log gets one entry from the agent with this text.
  The latest code round of the task keeps the run time (`check_secs`).
  `get_task` shows `check passed (<n> s)` on the round line.
  The card in Review shows a check mark next to the line counts.
- `Service::update_task` refuses an agent move to `review` without a passed check: `<id> needs a passed check`.
  The check does not run when the task belongs to a different agent, or when the move needs code (rule 16).
  A human move skips the check.

**Check after the move** (P-d20261229-2).
`crates/core/src/service_check.rs` has the rules.
`crates/core/src/dispatch/checks.rs` is the process `kartaro check-exec <key>`.

- It applies when the card has an active run of `work` or `changes`, has its own worktree and branch, and is not in a plan with one agent.
  Other cards check before the move, because they share a folder or branch.
- The move goes through at once, and the latest code round waits for its check (`check pending`).
  No reviewer starts before the check passes.
- The dispatcher starts the process.
  One check works at a time in each project.
  The check waits until the process of the author ends.
  It runs on the last commit of the round, in the worktree of the card when this has no changes, else in a temporary folder.
  When the time limit stops the check, the dispatcher runs it one more time on the same commit (P-c156).
  Each run has the full time limit.
  Only the result of the second run counts: one pass, or one failure for the count below.
  When the time limit stops also the second run, the output ends with a line that says that the check passed the time limit two times.
- Pass: the round keeps the run time, the work log gets one entry from `kartaro` with the check text, and the reviewers can start.
  A merge of the same code does not run the check again when the check list did not change (P-c164).
- Fail: the card goes to `todo` with the check text in a comment and one entry from `kartaro` in the work log.
  The rule `changes` starts the author.
  This return is not a request for changes.
- After 3 failed checks in sequence, the card stays in `todo`: `check failed 3 times; move the card to start again`.
  A passed check or a move by the human starts the count again.
- When Kartaro cannot run the check (the sandbox does not start, the setup fails, the command does not start or a signal ends it), the card stays in `review` with `cannot run the check: <reason>`.
  A command that does not start or a signal ends it adds one entry from `kartaro` with the check text.
  When Kartaro cannot start the check at all, the entry keeps its current text.
  This is not a failure.
  A new code round, a new check command or a move by the human ends this state.
- The human can approve, merge or move the card during the check.
  The check then stops.
  A merge runs its own check.
- After a crash of the process, the dispatcher starts the check again.
  With no dispatcher, the check waits.
- A project with no check list has no check that waits.
