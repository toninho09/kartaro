# Draft of a plan: estimate, team, reviewers

Index: [code.md](../code.md).

## 21. Plan with an agent: the draft

**Estimate of a draft plan** (P-c146)

- `Service::draft_estimate(project, cards)` estimates the cost and the tokens of a draft with `cards` cards.
  The read writes nothing.
- It uses the last 20 cards in `done` of the project that have usage data.
  The usage of a card includes its runs and "Run agent" (P-40).
- Each card gives one cost and one token count.
  The token count is the new input and the output, without the cache.
- The cost estimate uses only the cards with cost data.
  A card without cost data still counts for the tokens.
- The planner does not enter the estimate.
- The estimate has a range with the first quartile (`low`), the median (`median`) and the third quartile (`high`).
  Each value is the value of the cards, multiplied by `cards`.
- The quartiles use linear interpolation between the closest ranks.
- With fewer than 5 cards with data of one type, there is no value for that type.
- With 0 cards in the draft, the values are 0 when the history has enough data.

**Members of the team in a plan** (P-135)
- A draft card can have a member (`PlanItem.member`).
  The agent suggests it with `propose_plan`, and the human can change it.
  A change of the member is a change of the card.
  The member is an active member of the project of the plan.
- The prompt "Plan" ends with the team: the name, "when to use", the CLI and the model of each active member.
  It asks for a member only when the member fits the card.
  A project with no team has the same prompt as before.
  A prompt that the user changed gets the list too.
  The guideline and the notes of the members are not in the list.
- The approval creates each card with its member.
  A member that the human archived after the draft does not stop the approval: the card has no member.
- The planner can be a member.
  The plan saves the member and its preset at the start.
  A new conversation of the planner gets the context of the member, and a continued conversation does not get it again.
- A plan of a conversation of the project has the member of the conversation.

**Reviewers of the cards of a plan** (P-144)
- A draft card can have a choice of reviewers (`PlanItem.reviewers`, the choice of P-142).
  No choice: the card follows the project.
  The agent suggests it with `propose_plan`, and the human can change it.
  A change of the choice is a change of the card.
- The agent sends a list of names: reviewers of the project and active members, with no difference of case.
  A reviewer of the project wins over a member with the same name.
  The first reviewer with no name is `Reviewer`.
  An empty list is "no reviewer".
  The list is exact: with all the reviewers of the project, the choice is "all of the project" and the members.
- `propose_plan` checks the choice as a card does.
  An unknown name is an error: `no reviewer '<name>'. The reviewers are: <names>`.
- The approval saves the choice on each card.
  An archived member and a removed reviewer do not stop it: the card ignores them, as in P-142.
- The prompt "Plan" lists the reviewers of the project before the team, says if the step "Reviewer" is on, and asks for `reviewers` only when the card needs something else.
  It has no such text when the step is off, the project has one reviewer and it has no team.

| Cause | Error text |
|---|---|
| The conversation has a plan with a draft | `plan <n> of this conversation has a draft: call propose_plan with plan <n> to change it` |
| The plan is in a different state | `plan <n> is <state>` |
| The draft has no card or too many | `a plan has 1 to 50 tasks` |
| `waits_on` names a card or a key that is not in the call | `task <n>: waits_on <x> is not a task of the call` |
| The cards wait for each other | `these tasks wait in a cycle: <positions>` |
| The decisions are too long | `summary is larger than 16 KiB` |
| `card` does not exist in the last draft | `task <n>: plan <id> has no card <x>` |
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
