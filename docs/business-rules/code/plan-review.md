# Review of a plan draft by an agent

Index: [code.md](../code.md). The review of the code of a plan is a different step ([final-review.md](final-review.md)).

## Who does what

- Only the planner changes the draft. The reviewer comments and gives `approve` or `changes`.
- A plan has one reviewer: a reviewer of the project or a member of the team.
- The reviewer gets the prompt "Review a plan" and the instructions of the member.

## Settings

- The Workflow of the project has the first value: off, the reviewer and 2 rounds (1 to 20).
- A new plan in the GUI can change the three values. A plan from a conversation uses the value of the project.
- A plan with a review needs a planner that can work in ACP or headless: no terminal opens.

## Automatic loop

1. The planner sends the first draft. The loop starts.
2. The reviewer reads the draft and calls `review_plan`.
3. With `changes`, the planner calls `revise_draft`: it changes cards, or keeps them and replies.
4. Steps 2 and 3 repeat until `approve` or the last round.

- The loop starts for the first draft, and again for each draft that answers "Ask for changes".
  When the human changed the draft after the request, it does not start: the human selects a draft first.
- `approve` ends the loop. Its comments stay for the human.
- At the last round with `changes`, the draft shows that the reviewer did not approve it. The human can approve it.
- Each card of a draft has a number that stays the same between drafts. The comments use it.
  A new card never gets the number of a removed card, also after the approval (P-d20261230-15).
- The reviewer continues one conversation between the rounds. A plan from a conversation gets the requests there.
- The cost of the reviewer counts for the plan.

## The human during the loop

- The human only reads. "Create cards" and "Ask for changes" work after "Stop review".
- A stopped loop does not continue. "Review draft" starts a new one.
- "Discard" cancels the loop.

## A review on request ("Review draft")

- It starts the same loop on the draft of now, at round 1. The human can select a different reviewer.
- A plan with no automatic review uses the number of rounds of the project.
- The reviewer reads the draft with the changes and the comments that the human did not send.
  With `changes`, the planner gets them too, as with "Ask for changes". With `approve`, they stay for the human.
- The planner works with no terminal. The request closes its terminal, and its idle conversation closes before its turn.
- The comments of the last round stay in the review. The human selects them and sends them to the planner, as with "Ask for changes".

## Questions of the planner and of the reviewer

- Only the planner asks with `ask_human` and `plan`. The loop waits for the answer.
- In ACP, the planner and the reviewer can also ask in their conversation. The agent waits in its turn.
  The page of the plan shows these questions too. The human can skip them. A chat of the project keeps its own questions.
- The human answers a question of `ask_human` on the page of the plan or with `kartaro answer plan:<number> …`.
- A planner that ended starts again with the answer.

## Failures

- An agent that ends without its result, or that uses all the minutes of the workflow, stops the loop.
  The draft goes back to the human with the reason and an alert.
- At a usage limit, the round waits for the reset and then continues.

## Tools

### `review_plan`

The verdict of the reviewer of a plan draft.
Arguments: `plan`, `verdict` (`approve` or `changes`), `comment`, `points` (`card`, `comment`).
`changes` needs a comment or a point.

### `revise_draft`

The answer of the planner to a review. Arguments: `plan`, `operations`, `replies` (`card`, `comment`), `summary`.
The operations are the ones of `propose_plan_change` ([operations](../../mcp/format.md#operations-of-a-plan)).
