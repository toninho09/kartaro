# Claim, questions, create, dependencies

Index: [tasks.md](../tasks.md).

## 1. Claim (`next_task`)

1. Select tasks in `todo` of the project, with no owner, not human-only, not waiting, and with no active run of the workflow (rule 19).
   When the agent gives a `query`, the selection also matches the search filter.
2. Order by priority (no priority = P2), then by position.
3. Move the first task to `doing` and set the owner to the agent, in the same `IMMEDIATE` transaction.
   The claim sets `lease_at` (see rule 12).

A bad `query` gives the filter error and claims nothing.

A paused project gives no task (P-14).
`Service::next_task` reads `paused` in the claim transaction and gives `Error::Paused`; the MCP replies `project '<key>' is paused by the human; no task`; the card does not change.
`update_task`, `ask_human` and comments on a task of the paused project continue.

The claim does not expire.
To take a task from an agent that stopped, a human moves it to `todo` (or uses "Release" in the palette).
That clears the owner.

## 2. Question (`ask_human`)

- Only the owner can ask.
  The task must be in `doing`.
- One call asks 1–4 questions.
  Each question has an optional `header` (max 12 characters), the text, 0–4 options (`label` + optional `description`) and `multi_select`.
- Option labels are not empty and are unique in a question.
  `multi_select` needs 2 or more options.
- The questions are one `question` comment (`data` = questions JSON).
- The task moves to `awaiting_human`.
  The owner stays.
- An agent cannot move a task to `awaiting_human` with `update_task`.
  It must use `ask_human`.
- The owner agent can move the task out of `awaiting_human` with `update_task`.
  The open question then stays without an answer (M-20).

## 3. Answer (`answer`)

- Only the human answers (GUI, or `kartaro answer`).
  The task must be in `awaiting_human`.
- The answer has one item for each question: the selected labels and an optional "other" text.
- Each item needs a selected label or other text.
  A single-select question takes max 1 label.
  Labels must exist in the question.
- The answer is an `answer` comment (`data` = answers JSON, body = readable text).
  The human cannot answer the same question twice.
- The answer starts a new lease for the task owner.
- With no run and no agent that waits, the card goes to `todo` with no owner (P-d20261230-4).
- A reviewer asks with its `run`. The answer returns the card to `review`, and the round stays (P-d20261230-6).
- `next_task` does not give an agent a card that it moved to `todo`, until a human acts on it (P-d20261230-5).
- The task moves to `doing` with the same owner.
- `ask_human` blocks until the answer (default 120 s, max 300 s, 0 = no limit).
  On timeout, the task stays in `awaiting_human`.
- When the human moves the task out of `awaiting_human` without an answer, `ask_human` and `wait_for_decision` end at once with no answer.
- When the task has no `question` comment (the human moved the card to `awaiting_human`, or the agent never asked), `wait_for_decision` ends at once with no answer (M-19).
- `wait_for_decision` returns the first `answer` after the last `question`.

## 4. Finish

- An agent can move a task to `done` or `archived` only if the project has `agents_can_finish = true`.
- The default is `false`.
  Then the error is: `agents cannot finish tasks in project '<key>'; use status review`.
- Humans can always move a task to any status.

## 5. Create

- Agents create tasks only in `backlog` or `todo`.
  Other statuses give: `agents create tasks only in backlog or todo`.
- An agent moves a card from `backlog` to `doing` only when the human asks for it (P-49).
  Kartaro does not check this: `next_task` takes only cards in `todo`, but `update_task` permits the move.
- `created_by` keeps the name of the creator (`human` or the agent name).

## 6. Dependencies (`waits_on`)

- A task waits while one of its `waits_on` tasks is not finished (`done`/`archived`).
- A parent task also waits while one of its subtasks is not finished (rule 18, P-30).
- A task of a plan also waits while a plan that its plan waits for is not finished (rule 21, P-85).
  `Task.waits_on_plans` has those plans.
- `next_task` skips waiting tasks.
  An agent cannot move a waiting task to `doing`.
- The rule also applies when one `update_task` adds a dependency and moves the task to `doing`.
  The write fails and nothing changes.
- The GUI dims waiting cards.
- A task cannot wait on itself.
  The dependencies cannot form a cycle.
  A parent waits on its subtasks, so a subtask cannot wait on its parent, directly or through other tasks.
- A shared-branch plan (P-152) has one branch for all its cards.
  Inside the plan, a card waits only on its `waits_on` cards.
  A card outside the plan that waits on a card of the plan waits on all non-archived cards of the plan.
- A shared-branch plan that is in the base branch with no new work does not wait and does not count in a cycle.
  A new card or a new commit of a card is new work.
- The cycle check runs for a new `waits_on`, a new `parent`, a new card in `create_task`, the cards of `approve_plan`, `set_plan_waits`, `add_plan_card`, and a status change of a card.
- A cycle through a shared-branch plan names the cards and the plans: `<id> already waits on <id> through plan <n>: <ids>`.
- `get_task` and `next_task` give a result for each finished direct dependency, in `done` or `archived` (P-c144).
  The result has the title, the comments of the author and the commits of the last code round.
  An open dependency and an indirect dependency give no result.
- The author of a card is the actor of its first code round. A card without a code round has the owner (P-c155).
- The work summary is the last comment of the author at or before the first code round.
  A card without code gives its last comment as the work summary.
  The result also gives the last comment of the author, when it is another comment.
  When the author has no comment at or before the first code round, the result gives no work summary
  and gives the last comment as `last_comment`.
- A comment of the author is a `note` without a path.
  A comment that starts with `Review: approve` or `Review: changes` is a review comment and does not count, also when the reviewer has the name of the author.
  Questions and answers do not count.
- The result cuts each comment at 1 KiB and marks the cut.
  It lists at most 10 commits of the last code round and the number of the other commits.

## 7. Events

Every write adds an event in the same transaction (see [architecture.md](../../architecture/runtime.md#event-feed)).
