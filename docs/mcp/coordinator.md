# Tools of the coordinator

Index: [mcp.md](../mcp.md).

Only the conversation of the coordinator of a project has these tools ([the autonomous mode](../gui/agents/coordinator.md)).
Each one works only while the mode is on, and only for the project of the conversation.
Each decision needs a reason, which the human reads in the tab "Decisions".

### `decide_plan`

Arguments: `plan`, `revision`, `decision` (`approve`/`refuse`), `change?`, `reason`

With `change: true`, it approves or refuses the proposal of an approved plan, and `revision` is the revision of the proposal.
With no `change`, it approves the draft, and the cards start in `todo`.
To change a draft, send it again with `propose_plan`: a refuse of a draft is an error.
When the reviewer approved the old draft, the new one goes to the reviewer again.
An old revision gives `plan <n> is at revision <a>, not <b>; read it again with get_plan`.

### `answer_question`

Arguments: `id`, `answers`, `reason`

Answers the question of a card, one item for each question.

### `steer_task`

Arguments: `id`, `action` (`retry`/`fresh`/`stop`), `guidance`, `member?`

`retry` starts a stopped card again in its conversation, `fresh` in a new one, and `stop` stops the run that works.
`guidance` goes in a comment of the card.
`member` is the name of the member that does the card from now on.

### `manage_member`

Arguments: `create?`, `edit?` (`id`, `member`), `archive?` (ID), `reason?`, `question?`

With no argument, it gives the team and the permitted models.
With "only suggests", the tool asks the human in the conversation and waits.
After a timeout, call it again with the same change and the number `question`.

### `coordinator_memory`

Arguments: `add?`, `change?` (`id`, `note`), `delete?` (ID), `project?`

With no argument, it reads the notes of the coordinator.
`project: true` with `add` writes in the memory of the project, or suggests the note when the option is off.
