# Pull requests

Index: [code.md](../code.md).

### Pull request or merge request (P-92, P-93)

A project can merge on its git server ([rule 26](../projects/services.md#26-git-server-of-a-project)).
`crates/core/src/service_request.rs` has the rules, `request.rs` the push, and `dispatch/requests.rs` the follow-up.

- Only the human opens a request and pushes, also in an automatic project.
  No MCP tool does it.
  The local merge, the merge queue and the automatic approval of code are off in this project.
  The card waits in `review`.
  A card of a plan with many agents merges into the branch of the plan in the local repository (P-152).
- The check command runs on the merged code first.
  Each check run that ends adds one work log entry with the agent `kartaro` as the author (P-c162).
  The entry is on the card, or on each card of a plan.
  The human can push after a failed check.
- The push never uses force.
  A message of the server, for example about the branch name, shows in full.
- Kartaro looks for an open request of the branch before it makes a new one.
  Thus a second try after a crash makes no duplicate.
- The text has the description of the card and `Closes #<n>` for each issue.
  It has no comment and no work log.
- After the request opens, the card stays in `review` or goes to `done`, as the project selects.
  The cards that wait for it start only after the merge.
- A plan with one agent has one request for all its cards.
- When the card comes back to `review` with new commits, the human pushes again to the same request.

A process looks at the open requests each 60 s, and less often after an error (at most 15 minutes).

| The server tells | Kartaro |
|---|---|
| Merged | Fetches the target, moves the local branch only with a fast-forward, saves the merge and moves the card to `done`, also from `todo` when a problem of the request sent it there and no agent works on it. |
| Merged, but the local target has other commits | The card goes to `done`. The local branch does not change, and the next cards wait: `merge <target> from the server first`. |
| Closed with no merge | Marks the card. The human decides. |
| The CI failed, a person asks for changes, or there is a conflict | Marks the card. The human sends it to the agent, or Kartaro does it when the project selects "Send to the agent". Each problem goes one time. |

- The comment for the agent has the open review comments with their files and lines, the failed jobs and the end of their logs.
  When Kartaro sends it by itself, it has only the comments of the people who can push.
  The text tells that it is external content.
- This automatic move does not start the run limits and the budget of the card again.
- Before the agent works again, Kartaro brings the commits that other people pushed to the branch, with a fast-forward.
- An open review thread of a person who can push is a problem too, also with no request for changes.
  On GitLab, this person is a member with the role Developer or higher.
- When the branch has commits that were not pushed before the merge, the card still goes to `done`.
  A comment on the card tells it, and the branch stays (P-102).
- When a person merges the request of a plan, the cards "Fix … of the plan" that no agent started go to `done` with a comment (P-103).
- A merge on the server cannot revert in Kartaro.
  The error has the link of the request.
