# Rules and reviewers

Index: [workflow.md](../workflow.md).

## 19. Workflow

A workflow starts agents when cards move (P-32).
The rules are in `crates/core/src/service_workflow.rs`.
`crates/core/src/dispatch.rs` starts the processes.

### Rules of a project

**Rules of a project.** Each rule is on or off and has an agent, a mode (default, terminal in Kartaro, conversation or headless; P-80) and a prompt.
All rules are off by default.
A rule with no prompt uses the default prompt of `config.toml` at the time the agent starts (G-112).
A prompt puts the instructions of the project where it has `{project_instructions}` (P-69): the line `Instructions of the project:`, a line break, and the text.
When the project has no instructions, the field disappears with the blank line before it, and no title stays.
A prompt with no field gets no instructions.
The text of the instructions is literal, and Kartaro reads it when it makes the prompt.

### Reviewers

**Reviewers** (P-122, `Workflow::reviewers`).
A project can have 8 reviewers at most.
The rule `review` is the first one, with the ID 0 and the name `review_name`, which can be empty.
Its `enabled` turns the full step on or off.
The others are in `extra_reviewers`.
Each one has a name, an agent, a model, an effort, a profile, a mode, a prompt and `since`.
`review_order` is `sequence` (default) or `parallel`.
The section "Review" says how they work.

### Reviewers of a card

**Reviewers of a card** (P-142, `Workflow::card_reviewers`, `service_reviewers.rs`).
The human can choose the reviewers of one card.
The runs use this choice (P-143).
`Service::card_reviewers` reads it.

- A card with no choice follows the project: all its reviewers, or none when the step "Reviewer" is off.
- A choice has reviewers of the project (all of them, also the ones that the project gets later, or a fixed list) and members of the team, in the order of the selection.
  The reviewers of the project are first.
- Two empty lists mean that the card has no reviewer.
  It waits for the human, also in an automatic project.
- A choice with reviewers gives reviewers also when the step "Reviewer" is off.
  It does not turn on the step "Changes".
  With "Changes" off, or with no review round left, a `changes` leaves the card in `review` with the comment, and the human decides.
- A member of the card has the negative ID of the member, the default prompt and the preset of the member.
  A member does not review two times.
- An archived member and a removed reviewer are ignored.
  When a choice with reviewers has none that exists, the card follows the project.
- A card has 8 reviewers at most.
  A write with more is an error.
  When the project gets a reviewer later, the last members stay out.
- Only the human sets the choice, on a new card or on a change.
  The history of the card has the names (`reviewers`).
  A subtask, a card of a schedule and a new card of a plan have no choice.
- A member that only the card has uses the default mode and the default prompt of a review, with the preset, the guideline and the memory of the member.
  In `runs.reviewer`, its ID is the negative ID of the member.
- A round keeps the choice that the card had at its start (`tasks.round_reviewers`): the move to `review` or "Send to reviewer".
  A change of the choice counts in the next round.
- A card with reviewers of its own also starts a review when it went to `review` before the step "Reviewer" was turned on.
- A card with no reviewer has no review run, no "Send to reviewer" and no automatic approval.
  In an automatic project, `stalled_cards` gives it: `no reviewer; the card waits for your approval`.
- The warnings (they stop nothing): the author also reviews; `max_runs` is less than 1 + the number of reviewers; a `changes` does not go to an agent, because the step "Changes" is off or there is no review round.

`Service::set_workflow` checks the reviewers:

- Each reviewer after the first one needs a name.
  No two reviewers have the same name; uppercase and lowercase are equal.
- The agent and the prompt have the same checks as in a rule.
- A new reviewer has the ID 0 in the request.
  Kartaro gives it the next ID and the present time in `since`.
  A saved reviewer keeps its `since`.
- A different ID is an error.
  An ID of a removed reviewer does not come back (`last_reviewer_id`).

### Moves in the prompt

**Moves in the prompt** (M-37, `Service::run_moves`).
Kartaro replaces `{moves}` in the prompt of a workflow run when the agent starts.
The default prompts `work`, `changes`, `review` and `continue` have the field.
The text changes no rule.
It says:

- For the author: the check commands in order and if they run before or after the move to `review` ([rule 17](../code.md)), who reviews next (an agent or the human), and if the project permits `done` and `archived`.
- For the author, when the card has open steps (P-c154): a line with the number of the open steps.
  It asks to mark each step as done with `update_task` (`steps`) when the step is finished, and before the move to `review`.
  The line is only text: the move to `review` does not need the steps done.
- For the reviewer: if `changes` sends the card back to `todo` (the rule "Changes" is on and the card has review rounds left), and if `approve` can merge the code.
- For the reviewer, when the project has a check list and the latest code round has a passed check (P-c154): a line with the commands and the time of the check.
  The line says not to run that command again, and to run only a specific test that helps to confirm a defect.
  The line is only text: Kartaro does not prohibit the command.
  A passed check on an old code round gives no line.
  The final review of a plan gets no line, because it reads the whole branch of the plan.
