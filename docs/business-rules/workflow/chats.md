# Conversations of a project

Index: [workflow.md](../workflow.md).

### Conversations of a project (P-89)

The human can talk with an agent in a project with no card.
`service_chat.rs` has the rules, `start_chat` and `continue_chat` in `dispatch/acp.rs` start the process.

- Only an agent with ACP can do it.
  An agent with a profile, or with no ACP program, gives an error, and Kartaro saves nothing.
- The agent works in the repository folder of the project.
  With the option below off, it gets only the message of the human.
  Pi also gets the text about questions, which the conversation does not show (P-83).
- For each new conversation, the human can also send the instructions and the accepted notes of the memory of the project.
  The option is on at the start, and you can clear it (P-111).
  The agent gets this text one time, before the first message.
  A later change of the instructions or the memory does not go to the conversation.
  A project with none of them adds nothing.
- The first line of the first message is the title, with a maximum of 80 characters.
- A project can have more than one open conversation at the same time.
- The list has the newest conversation first, by the time of its creation.
  A message or a new start does not change the order (P-111).
- A conversation is unread when the agent finished an answer, or its process ended during an answer, and the human did not see it after that (P-112).
  The end of an idle conversation does not make it unread.
  Only conversations of a project can be unread.
  This does not count in "Waiting for me" and does not change the notifications.
- The human can pin a conversation, to keep it at the top of the list (P-113).
  An agent cannot.
  The pinned ones also have the order of their creation.
- The process closes 1 hour after the end of its last answer (P-114).
  The time is fixed.
  It does not close while the agent works, while a message, a permission or a question is open, while a plan of the conversation is open (the agent works on it, or the draft waits for the human), or when the agent cannot continue a conversation.
  The close also stops a program that the agent left in the background.
  The conversation shows as ended, with no error, no notification and no new unread mark.
  The next message continues it.
  A message at the moment of the close gets an error, and the text stays in the field.
  The human can also end the conversation.
  It does not need the board.
- When the process of a conversation fails, the conversation shows the error (P-107).
  The state of the conversation can stay "Working" for 30 seconds more.
- A message to an ended conversation starts the agent again, with the same conversation, model and effort.
- The agent can start a plan when the human asks (P-105, [code.md](../code/plan.md#21-plan-with-an-agent)).
  It gets `start_plan` in the server `kartaro-chat`, or in its own server for Pi.
  Command Code can ask for the permission to call it.
  Kartaro permits it for Claude Code.
- The conversation stays until the human deletes it.
  Only the human can delete it, and only after its end.
  The text goes away and the cost stays.
- The end of an answer does not count in "Waiting for me".
  A permission and a question count.
- The cost has the source "Conversations".
  It counts in the budget of the day, but the budget does not stop the conversation, because the human started it.

### Skip the permissions

**Skip the permissions** (P-79).
`skip_permissions` in `config.toml` has the CLIs that the human trusts.
`Config::command_for` adds the option of the CLI to its terminal and headless commands, in all the projects: "Run agent", the workflow, the plans, the schedules and "Continue".
The list is empty by default, and only a human changes it.

| CLI | Option |
|---|---|
| Claude Code, Antigravity CLI | `--dangerously-skip-permissions` |
| Codex | `--dangerously-bypass-approvals-and-sandbox` |
| OpenCode | `--auto` (the denied permissions of its config stay denied) |
| Gemini CLI, Command Code, Copilot CLI | `--yolo` |
| Junie | `--brave`, only in a terminal |
| Cursor CLI | `--force` |
| Grok | `--always-approve` |
| Pi, custom agent | No |

- A saved command gets the option too, when it starts with the CLI.
  A command that has the option does not get it again.
- A saved command with an option that conflicts does not change: `-a`, `--ask-for-approval` and `--approve-for-me` of Codex, `--approval-mode` of Gemini CLI, `--permission-mode` of Grok.
- Junie has no option for a headless run.
  The permissions then come from Junie.
  With its Brave Mode on, the agent changes files and runs commands with no question, also when "Skip permissions" is off.
- `opencode mini` does not have the option.
  OpenCode 2 thus asks for permissions in a terminal when the command has a profile or a model, and when it continues a conversation.

### Use

**Use** (P-40).
`crates/core/src/usage.rs` reads the tokens and the cost of a conversation when its process ends, or when the card is done and the CLI stays open.
The use of a planner is read after the end of all the processes of its terminal.

| CLI | Tokens | Cost |
|---|---|---|
| Claude Code | Yes, with subagents | Yes. A process that was killed gives no cost |
| Pi | Yes | Yes |
| Command Code | Yes | When the model has a price |
| Copilot CLI | Yes, only when the process ends well | Yes: one AI credit is US$ 0.01 |
| Junie | Yes, with subagents | Yes |
| OpenCode | Yes, with subagents | When the model has a price |
| Codex, Gemini CLI | Yes (not tested) | No |
| Antigravity CLI | Yes, with subagents | No |
| Cursor CLI, Grok, custom | No | No |

- The numbers of a continued conversation replace the old ones.
  "Start over" makes a new conversation, which adds to the run.
- The work time goes from the start of the process to the end of the run.
  When the process died and nobody saw it, that part of the time is not known.
  A plan has no work time of its planner.
- "Back from review" counts each move of a card from `review` to `todo` for the agent of its last run that is not a review.
- "Run agent" and the agents of the schedules count too (P-52).
  The terminals of the user do not count.
- **Costs of a project** (P-52): the sum of all its conversations.
  The use stays when the card, the plan, the schedule or an old start of a schedule is deleted.
  It goes away with the project.
- **Quality** (P-66): `project_quality(key, since, tag)` counts the cards in `done` or `archived` whose last move from `review` to `done` is in the time.
  A card belongs to the agent and the model of its last `work` or `changes` run before this move.
  A card with no such run does not count.
  - "Approved the first time": the card never moved from `review` to `todo` before.
  - A failed check is a line `check failed` or `check timed out` in the work log.
  - Each row has the runs of one agent and model in these cards, with its reviews (P-d20261229).
    Thus a reviewer with a different agent or model has its own row.
    The approvals, the returns and the failed checks belong only to the last author.
  - The cost of a card is the cost of the row divided by the number of different cards that the agent worked on.
    "Run agent" does not count here, because its conversation does not have the model.
  - The cost of an hour uses only the conversations with a work time and a cost.
    The work time includes the time that a run waits for a human.
- The use of a card is its runs and "Run agent".
  The use of a plan is its planner and the use of its cards.
- A conversation counts on the day of its start, also when it continues later.
  `+` after a number: some conversations do not have it.
