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

- The loop runs for the first draft only. "Ask for changes" does not start it again.
- `approve` ends the loop. Its comments stay for the human.
- At the last round with `changes`, the draft shows that the reviewer did not approve it. The human can approve it.
- Each card of a draft has a number that stays the same between drafts. The comments use it.
- The reviewer continues one conversation between the rounds. A plan from a conversation gets the requests there.
- The cost of the reviewer counts for the plan.

## The human during the loop

- The human only reads. "Create cards" and "Ask for changes" work after "Stop review".
- A stopped loop does not continue. "Review draft" asks for one more review.
- "Discard" cancels the loop.

## One review ("Review draft")

- The reviewer of the plan reads the draft one time. The human can select a different reviewer.
- Its comments go to the cards and to the notes. The human selects them and uses "Ask for changes".

## Questions of the planner

- Only the planner asks, with `ask_human` and `plan`. The loop waits for the answer.
- The human answers on the page of the plan or with `kartaro answer plan:<number> …`.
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
An operation with no `card` adds a card. With `card` it changes that card, or removes it with `remove`.
`waits_on` has card numbers, and `waits_on_new` has positions of the new cards of the call.
