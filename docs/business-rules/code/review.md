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
