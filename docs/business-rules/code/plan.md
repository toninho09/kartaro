# Plan with an agent

Index: [code.md](../code.md).

## 21. Plan with an agent

A human gives a goal, and an agent writes a draft of the cards (P-35).
`crates/core/src/service_plan.rs` has the rules.

- Only the human changes, approves, discards or starts again a plan.
  The human starts it, or asks the agent of a conversation of the project to start it (P-105).
  The states are `planning`, `ready`, `approved`, `discarded` and `failed`.
- The agent sends the full draft with `propose_plan`.
  Each new draft replaces the last draft of the agent, while the plan is `planning` or `ready`.
- A draft has 1 to 50 cards.
  `waits_on` names tasks by card number or key ([format](../../mcp/format.md#rules)).
  The texts, the tags and the priorities follow the rules of a new card.
- The draft is not on the board.
- An agent can review the draft before the human does ([plan-review.md](plan-review.md)).
  The approval creates all the cards and their dependencies in one transaction, in `todo` or `backlog`.
  Thus no agent claims a card before its dependencies exist.
- The human can add, change, remove, reorder and leave out cards before the approval.
  When a card goes away or is left out, the other cards do not wait for it.
- The database keeps the changes of the human apart from the draft of the agent (P-36).
  A card can have no title while the human writes.
  The approval checks all the rules.
- The human asks for changes: the draft with the changes and the comments goes to the agent, which reads it with `get_plan`.
  The comments then leave the draft of the human.
  A second request before the answer also has the comments of the first one.
  The next draft of the agent replaces the changes of the human.
  The cards that the human left out stay out.
  When the human changed something after the request, those changes stay until the human takes the new draft.
- `card` names a card of the draft that the agent got.
  A task without `card` is the old card with the same title, or a new card.
- The progress of a plan comes from its cards and is not saved (P-38).
  A plan is finished when all its cards are in `done` or `archived`.
  A deleted card does not count.
  A plan that was approved before 0.5.0 has no link to its cards, so it is not in the list of plans.
- A plan has a summary: the decisions for all the cards, at most 16 KiB (P-37, P-d20261230-14).
  The agent writes it and the human can change it.
  A new draft without a summary keeps the last text.
- The approval keeps the final cards and the summary in the plan, and each card keeps its plan and its position.
  `get_task` shows the goal (1000 characters), the summary and the position.
  Cards of plans from before 0.5.0 have no plan.
- The approval closes all terminals of the plan, and the use of the planner enters the cost of the plan (P-76).
- A card with no description gives a warning on the page.
  The human can still create it.
- Only the human archives and unarchives a plan (P-82).
  The human can archive an approved plan, also one with open cards.
  The archive moves all its cards to `archived` in the same transaction, as a move by hand does.
  An error leaves everything unchanged.
  The plan stays `approved` and has `plans.archived_at`.
- `archived` is a finished status.
  Thus a card outside the plan that waits on a card of an archived plan can start.
  The workflow cancels a review run of a moved card.
  It does not stop the process of an author that already works.
- Unarchive brings back only the plan.
  The cards stay in `archived`, because Kartaro does not keep their old statuses.
- `project_plans` also returns the archived plans.
- **Changes to an approved plan** (P-c148).
  The planner or the agent that owns a card in `doing` in the plan can send a proposal.
  - A proposal has a reason and operations to change, remove or create cards.
    A change supplies only the fields that change. An empty value clears a field.
    A dependency uses the card number of an existing card or the key of a new card.
  - Only cards in `backlog` or `todo` that did not start can change or leave.
    A card that returned from review cannot change or leave.
  - One proposal waits per plan.
    Only the same agent name and source card can replace it.
    A replacement increases the revision.
  - Affected cards show the reason for the hold.
    The dispatcher and `next_task` skip them.
    Other cards continue.
    The plan merge waits.
  - Only the human can approve or refuse a revision.
    The answer has a comment.
    Approval checks all operations again and applies them in one transaction.
    If an affected card changed or started after submission, the error names the card.
  - Approval moves removed cards to `archived` and takes them out of the plan.
    No open card can still depend on a removed card.
    New cards start in `todo`.
    Approval invalidates the current approval of the final merge, as adding a card does.
  - Refusal releases the cards.
    The source card cannot send a new proposal until the human asks again.
    The error gives the refusal comment.
    A different source card can still send a proposal.
  - The plan stays `approved`.
    Archiving cancels a pending proposal.
    The delete of a card that the proposal changes or removes cancels the proposal (P-d20261230-2).
    An archived plan does not accept a proposal.
- **Request a proposal** (P-c149).
  The human calls `Service::request_plan_change` with text.
  The dispatcher starts the planner and continues its conversation when it can.
  A plan from a project conversation uses that conversation.
  A request after a refusal includes the human comment and lets the source card send a new proposal.
  The plan budget does not stop the request.
  Its usage counts in the plan.
  If the agent ends without a proposal, the request fails and the human can try again.
  The request does not change the approved plan or its cards.
- **Plan budget** (P-c145).
  Only the human can set or clear the cost and token limits with `Service::set_plan_budget`.
  Set them on a draft or an approved plan that is not archived.
  There is no project default.
  An empty limit does not stop runs.
  During approval, `Service::approve_plan_with_budget` saves the limits in the same transaction as the cards.
- The budget uses the same totals as plan progress: the planner and all plan cards.
  The final review card does not count.
  The cost limit counts only known cost.
  The token limit counts input and output tokens.
- **A plan waits for other plans** (P-85).
  The table `plan_deps` has the plans that the human selected with `set_plan_waits`, for a draft or an approved plan.
  No agent starts a card of the plan before all those plans finish: the cards wait as with `waits_on` (rule 6).
  - The plans are in the same project and can have any state, but not `discarded`.
    A plan that is not approved holds the other plan.
    A discarded plan leaves `plan_deps`.
  - A plan is finished when all its cards are in `done` or `archived`.
    With worktrees, the workflow also waits until their code is in the base branch (rule 20).
  - A new or reopened card in the first plan holds the other plan again.
    A card that works already continues.
  - Plans, cards and subtasks cannot wait for each other in a cycle.
  - A dependency on a card of a shared-branch plan also waits on all non-archived cards of that plan (P-152).
    A shared-branch plan in the base branch with no new work does not wait.
- When the terminal closes before the first draft, the plan is `failed`.
  The same occurs for a plan that is `planning` when the app starts.

- **A plan of a conversation** (P-105).
  `start_chat_plan` opens it for the agent of an open conversation of a project (P-89).
  - A conversation has one open plan.
    Before the first draft, a second start gives the same plan with the new goal.
    After a draft, it is an error.
  - The request for changes goes to the conversation.
    A conversation that ended starts again.
    When the human deleted it, a new planner gets the request.
  - The plan has the model and the effort of the conversation.
  - The agent learns the approval, with the cards, or the discard before the next message of the human.
    Kartaro starts no turn for it.
    The conversation shows this text closed.
  - The approval and the discard do not end the conversation.
    Its use does not enter the cost of the plan.
  - When the conversation ends before the first draft, the plan is `failed`.
