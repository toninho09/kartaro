# Runs and limits

Index: [workflow.md](../workflow.md).

### Send again to an agent

**Send again to an agent** (P-71).
On a card in `review`, `todo` or `doing`, the human can put a new run in the queue without a change of the status.
The send starts the rule of the card now: `review` in `review`; in `todo` and `doing` the send starts `changes` when the card came from a review, else `work`.
A rule that is off, a card for a human, or an archived project has no send.
The card must have no run at work, also a run that waits for the human (P-54), and the terminal of the author must be closed.
A send of `work` or `changes` clears the owner of the card, so another agent can take it; a send of `review` does not touch the owner.
The run starts like a run that the human started again (P-70): no run limit, and no budget of the card or of the day.
The other causes still stop the run: a paused project, no free slot, the WIP limit, the usage limit of the CLI.
The send does not delete the limit of the CLI, unlike "Try again".
Only the human sends: there is no MCP tool, CLI command or GUI shortcut for it (the GUI menu is kartaro#33).

### States of a run

**States of a run**

| State | Meaning |
|---|---|
| `starting` | The run has a slot. The process has 30 s to start. |
| `running` | The process runs. A headless agent that continues after the process of its run was killed also counts. With worktrees, the run has no slot while its card is in `awaiting_human` (P-c157). |
| `waiting` | The process ended and the card is in `awaiting_human`. In a shared folder the run keeps its slot, because the folder can have unfinished changes. With worktrees the slot is free (P-c157). |
| `queued` | The human answered, or clicked "Continue", "Start over" or "Try again", or sent the card to an agent (P-71), or the run waits for a usage limit (P-56). The run starts again when a slot is free. In a shared folder, a run that started keeps its slot while its card is in `doing`, so no other card starts on its changes (P-99). In a worktree, the run waits for a free slot (P-c157). Such runs do not wait for each other in the queue: the first one starts. A card for a human has no slot. |
| `done` | The card went to `review`, `done` or `archived`, or the reviewer gave its verdict. For a headless run, the process ended too: until then the run stays `running` and keeps its slot (P-51). For a terminal run and a conversation, the slot is free, also when the CLI stays open. The board then closes the terminal (G-140). |
| `failed` | The process ended before that. A headless run can start again alone one time in its saved conversation (P-c158). Else only a human starts it again. |
| `cancelled` | The human stopped the run or moved the card out of its column. A headless process gets `SIGTERM`. When a process of its group still works after `stop_grace_s` (1 to 300 seconds, default 10), Kartaro sends `SIGKILL` (P-50). A headless run or a conversation keeps its slot until its process ends, and its card does not start before (P-97). A terminal stays open, and its slot is free at the cancel. |

### Automatic retry

**Automatic retry** (P-c158).
A headless run of the workflow that fails goes to `queued` one time.
It keeps the same run and continues its saved conversation.
Kartaro writes the failure in the work log of the card.
A time limit, a setup failure, a process that did not start, a human stop or move, or a run without a saved conversation does not retry.
A usage limit with a known time goes to `queued` (P-56) and does not use the retry.
A run that used its retry does not retry again.
A human "Continue" or "Try again" does not grant another retry.
The automatic start follows the card, day and plan budgets.
The same run does not count again in `max_runs`.
A shared folder keeps the slot while the card is `doing` (P-99).
A failure alert appears only when the run stays in `failed`.

### Budget

**Budget** (P-55).
`card_cost_cents`, `card_tokens`, `day_cost_cents` and `day_tokens` of the workflow; 0 = no limit.
The tokens are the input and the output, without the cache.

- At a limit, the agents at work continue and no new one starts.
  So the use can go above the limit.
- An automatic run does not start after its plan reaches either limit (P-c145).
  Runs at work continue.
  A request by the human can start a run.
- A move by the human does not reset plan use.
  Increase or remove the limit to let automatic runs start again.
- The budget of a card counts its runs and "Run agent" after the last move by a human.
  The budget of a day counts all the conversations of the project that started today, in the local time.
- Only the workflow and the schedules stop.
  "Run agent" and the plans continue, because the human starts them.
  A run that the human started again also continues.
- The use is known only when the process ends.
  Codex, Antigravity CLI and Gemini CLI give no cost, so they need the limit in tokens.
  Cursor CLI and a custom agent give nothing: use `max_runs` and the time limit.

### Usage limit of a CLI

**Usage limit of a CLI** (P-56, P-60).
`crates/core/src/quota.rs`.
When a headless agent ends at a usage limit, Kartaro reads the time of the reset:

| CLI | Source | The limit is for |
|---|---|---|
| Claude Code | The last answer of the conversation | The account |
| Codex | The end of the last turn and the full window (`rate_limits`) in the conversation | The account |
| Pi | The last answer of the conversation, only with a ChatGPT account | The model |
| OpenCode 2 | The end of the last turn in its database. OpenCode 1 has no such record | The model |
| Antigravity CLI, Gemini CLI | The output: `Resets in 3h32m38s`, `quota will reset after 16h03m18s` | The model |
| Command Code | The output: `You've reached your 5-hour usage limit. Resets in 3h 5m` | The model |
| Cursor CLI | The output. It has only a date, so the run waits until the next day | The model |

- Kartaro reads the output only when the agent failed, and only the text of the last start.
- With no known time, the run fails as before.
  Copilot CLI, Junie, Grok and a custom agent always do.

- The run goes to `queued` and starts again 1 minute after the reset, in the same conversation.
  No other agent with the same limit starts before, in all the projects.
  A limit for a model stops only the agents of this CLI with the same model.
- In a shared folder, the run keeps its slot: the folder can have unfinished changes.
  In a worktree, the slot is free.
- "Start now" on the run, or "Continue" on another run with the same limit, removes the limit.
- An agent of a schedule fails with the same text and does not start again (rule 23), unless the reserve agent can continue it.

### Reserve agent

**Reserve agent** (P-95).
`reserve` of the workflow, empty by default.
When the agent of a card is at its usage limit, the reserve agent does the work, in all the stages.
This applies to a run that waits and to a new card.

- A member of the team can have its own reserve agent (P-145).
  The order is: the agent of the member, the reserve agent of the member, the reserve agent of the project.
  The next one works when the one before is at its limit, is not installed or is hidden.
  A member with no reserve agent uses the one of the project.
- The same run continues.
  It keeps its folder, its branch and its log, and it does not count again for the run limit.
  The other causes in the table still stop it.
- The run keeps the member of the team (P-134).
  It has the agent, the model and the effort of the reserve agent.
  The new conversation gets the guideline and the memory of the member, and writes in the same list.
  This applies to runs and to schedules.
- The reserve agent always starts a new conversation, with the prompt of the rule and `resume` for a run that worked before.
  So one conversation never writes code and reviews it.
  The same CLI can do the two, in two conversations.
- The run of an author clears the owner of the card, so the reserve agent can take the card.
  The work log tells the change.
- The mode is the mode of the rule.
- The run waits for the reset when no reserve agent can start: it is at its limit too, is not installed or is hidden.
  A card also waits while the terminal of its author is open.
  A run of a reserve agent at its limit goes to the other reserve agent, else it waits for the reset of its own agent.
- The `changes` of the card continue the conversation of the reserve agent (P-61).
  A new card uses the first agent again after the reset.
- In a plan with one agent (P-72), the agent of the first run of the plan does the next cards with no member.
  This is the reserve agent when it took that run.
  A card with a member uses the preset of the member again after the reset.
  It continues only a conversation that its CLI can open.
- The agents of the schedules use it too (rule 23).
  A run of a schedule that reaches the limit goes back to the queue only when the reserve agent can start.

### Escalation agent

**Escalation agent** (P-c142).
`escalation` and `escalation_rounds` of the workflow.
The agent is empty by default: the option is off.
`escalation_rounds` is 1 to 20, 2 by default.

- Kartaro counts the rounds with the verdict `changes` after the last move of the card by a human, as for `review_rounds`.
  When the count reaches `escalation_rounds`, the next run of the rule `changes` is of the escalation agent.
  The next runs of `changes` stay with it until a human moves the card.
- The escalation agent wins over the agent of the card, the routes and the author of the conversation (P-61).
  The agent of a plan with one agent (P-72) does not apply to this run.
  The rules `work` and `review` do not change.
- The escalation agent starts a new conversation on its first run.
  With `keep_conversation` on, the next automatic run of `changes` can continue that conversation.
  A move by a human resets the count and prevents reuse of that escalation conversation.
- "Send again" (P-71) and "Start over" (P-151) start a new conversation.
  For `changes`, they select the escalation agent if the count has reached the threshold.
  They do not reset the count.
- A return from review for a conflict or a failed check does not count as a request for changes.
- A plan with one agent ignores escalation runs when it selects the agent and conversation of the next card.
- The escalation agent is a standalone agent: it cannot be a member of the team.
  The reserve agent (P-95) applies to its runs in the same way as to the other agents.

### Quiet agents and the time limit

**Quiet agents and the time limit** (P-57).

- A headless run of the workflow is quiet when its log, its conversation and its card have no write for `quiet_minutes` (`config.toml`, default 15, 0 = never).
  The board shows a mark and sends one notification.
  The run continues: a long build also looks quiet.
- `max_minutes` of the workflow (default 120, 0 = no limit, at most 1440) stops a headless agent of the workflow or of a schedule.
  The run fails with `stopped after <n> min (time limit)` and its slot is free.
- A workflow that was saved before the default (P-62) and has no limit keeps no limit.
  A project that never saved its workflow gets the default, also for its schedules.
- The time while the card is in `awaiting_human` does not count.

### Conflicts between cards

**Conflicts between cards** (P-59).
`crates/core/src/conflicts.rs`.
In a project with worktrees, Kartaro compares the branches of the cards in `doing`, `awaiting_human` and `review`, at most each 30 s.
A strong warning: git cannot merge the two branches.
A weak warning: the cards change the same file, also with no commit.
Nothing is blocked.
The cards of a plan with many agents start at the branch of the plan, not at the base of the project (P-152).
