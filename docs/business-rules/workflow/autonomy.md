# Autonomy and the queue

Index: [workflow.md](../workflow.md).

### Autonomy

**Autonomy** (P-84, `Workflow::with_autonomy`, `Service::set_autonomy`).
A preset of the settings of a project.
Only the human selects it: when the project is created, or later.
The CLI and the GUI give the installed agent CLIs.

| Setting | Off | Assisted | Automatic |
|---|---|---|---|
| `work`, `changes`, `review` | off | on | on |
| `auto_approve` | off | off | on |
| `review_rounds` | stays | 3 when it is 0 | 3 when it is 0 |
| `max_runs` | stays | `4 * (1 + reviewers) + 4` or more: 12 with one reviewer | the same as Assisted |
| Concurrency | stays | worktrees | worktrees |
| `agents_can_finish` | stays | off | off |

- The agents, the models, the prompts, the budgets and the base branch stay.
  A reviewer with no agent gets the first installed CLI that is not the author.
  With one CLI, the default agent does both.
- A linked folder with no git branch gets one agent at a time, not worktrees.
- The preset is not saved.
  `Workflow::autonomy` finds it from the rules, `auto_approve`, `review_rounds` and `agents_can_finish`.
  Other values are "Custom".
- "Off" stops only the starts by the workflow.
  "Run agent", the schedules and the agents that the human starts continue.

### Automatic approval

**Automatic approval** (P-84, `crates/core/src/service_approval.rs`).
With `auto_approve`, the `approve` that completes a review round (P-123) finishes the card.
A partial approval does not merge, does not move the card and is not the final approval.
The dispatcher does it, not the tool of the agent.

- A card with its own branch goes in the merge queue (rule 20).
  A card with no branch, or in a plan with one agent, goes to `done`.
- A card has one approval to use: the last one.
  When the reviewers approve the card again in the same stay in `review`, the older approval loses its mark (`runs.auto_approve`).
- The approval is for the last commit of the last code round.
  Newer code does not merge, and the card stays in `review` with the reason.
- Only an approval from after the option was turned on counts.
  Kartaro uses it one time: a card that the human takes out of the queue does not come back.
  When the human turns the option off, the approvals of the reviewer that did not merge yet leave the merge queue and wait for the human, also when the option comes back.
  The approvals of the human stay in the queue, and a merge that stopped keeps its reason.
- In a project that merges on its git server, the approval does not push.
  The card waits in `review` for the human (P-92).
- A conflict or a failed check sends the card to `todo`.
  This move is not a move by the human, so the limits of the card do not start again.
- When the review rounds are used, the card stays in `review` for the human.
- `stalled_cards` gives the cards that need the human: the reviewer still asks for changes, the run failed, or the card is at its run limit or budget.
  It also gives an approved card in `review` that waits for the human: it has no active run, it is not in the merge queue, and the dispatcher does not finish it.
  Examples: the human removed the last reviewer that did not approve, the project merges on its git server, or the human took the card out of the queue.

| Rule | It starts an agent for a card that is |
|---|---|
| `work` | in `todo`, and did not come from `review`. A card that waits starts when its last dependency finishes. |
| `changes` | in `todo`, and came from `review`. |
| `review` | in `review`, and came there after the human turned the rule on. |

- The state of the card decides, not the event.
  Thus a card that moved while Kartaro was closed starts later.
- A card gets one run for each entry in a column.
  A move by an agent also counts as an entry.
- The order is: priority, then the number of open cards that depend on the card (more first), then `review`, `changes`, `work`, then the board order.
- The blocked count reads `task_deps` only.
  It includes direct and indirect dependents.
  It counts each card one time, and it excludes cards in `done` or `archived`.
  The waits between plans do not count.
- `claim_run` checks the card and saves the run in one transaction.
  The board and `kartaro work` cannot start the same card.
  A card has one active run at most; only parallel reviewers work together (P-124).
  `next_task` skips a card with an active run.
- A human-only card does not start.
  For `work` and `changes`, a card with an owner does not start.

### A card stays in the queue

**A card stays in the queue**, with the reason, when:

| Cause | Reason text |
|---|---|
| The project is paused | `the project is paused` |
| The project has no folder | `link the repository folder first` |
| The card waits on other cards, or its plan waits on another plan (P-85) | `<id> waits on <ids>` or `<id> waits on plan #<n>` |
| The card used all its runs since the last move by a human | `run limit (<n>/<max>); move the card to start again` |
| The card is at its budget (P-55) | `card budget ($5.10/$5.00); move the card to start again` |
| The plan is at its budget (P-c145) | `plan budget (100/100 tokens)` |
| The project is at its budget of the day (P-55) | `day budget (2.2M/2.0M tokens)` |
| The agent is at its usage limit (P-56), and no reserve agent can start (P-95) | `claude: usage limit until 17:40` |
| All the slots are in use | `waits for a free slot` |
| The project is at its WIP limit (`work` and `changes`) | `WIP limit (<doing>/<limit>)` |
| Worktrees: the code of a dependency is not in the base branch, or not in the branch of the plan for two cards of a plan with many agents (P-152) | `merge <branch> first` |
| Worktrees: the base branch was deleted | `the base branch <name> does not exist` |
| One agent does the plan, and another card of the plan has a run (P-72) | `waits for <id>: one agent does the plan`. A run in the queue of a card that waits on other cards does not hold the plan. |
| One agent does the plan, and the run of another card failed in `doing` (P-72) | `waits for <id>: its agent failed` |
| Worktrees: a dependency is in the base branch and not in the branch of the plan (P-73, P-152, P-149) | `merge <base> into <branch> first`; with a conflict, `merge <base> into <branch> first: <files>` (P-153) |
| Worktrees, a plan with many agents: a card out of the plan depends on a card of the plan, and the branch of the plan is not in the base (P-152) | `merge kartaro/<key>-plan<id> first` |
| The project is no longer in worktrees, and its plan with many agents has its branch (P-152) | `the plan has its branch <branch>; use worktrees again, or archive the cards of the plan` |
| The conversation to continue is open (P-61) | `waits for the terminal of claude to close` |

### Next card

**Next card** (P-70).
`dispatch::next_card` gives the card that the workflow starts next: the first candidate that can start now, else the first candidate, in the start order, with no obstacle of its own.
An obstacle of the card itself: the card waits on other cards, a dependency has no merge in the base branch (or in the branch of the plan, P-152), the run limit, the budget of the card or plan, the merge queue, the check of the code (it waits, cannot run, or failed 3 times), another card of its plan with one agent (P-72), or a plan with many agents that has its branch in a project that left worktrees (P-152).
The other causes in the table do not hold the card: no free slot, the WIP limit, the usage limit of the agent, the budget of the day, a paused project, the open terminal of the author.
With no linked folder, the merge check does not run.
When the base branch was deleted, no card waits on a merge.
The card stays the next card in both cases.
All the rules off, or an empty queue: no next card.
