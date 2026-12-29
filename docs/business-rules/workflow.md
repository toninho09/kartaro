# Business rules: Workflow

Index: [business-rules.md](../business-rules.md).

## 19. Workflow

A workflow starts agents when cards move (P-32). The rules are in `crates/core/src/service_workflow.rs`. `crates/core/src/dispatch.rs` starts the processes.

**Rules of a project.** Each rule is on or off and has an agent, a mode (default, terminal in Kartaro, conversation or headless; P-80) and a prompt. All rules are off by default. A rule with no prompt uses the default prompt of `config.toml` at the time the agent starts (G-112). A prompt puts the instructions of the project where it has `{project_instructions}` (P-69): the line `Instructions of the project:`, a line break, and the text. When the project has no instructions, the field disappears with the blank line before it, and no title stays. A prompt with no field gets no instructions. The text of the instructions is literal, and Kartaro reads it when it makes the prompt.

**Reviewers** (P-122, `Workflow::reviewers`). A project can have 8 reviewers at most. The rule `review` is the first one, with the ID 0 and the name `review_name`, which can be empty. Its `enabled` turns the full step on or off. The others are in `extra_reviewers`. Each one has a name, an agent, a model, an effort, a profile, a mode, a prompt and `since`. `review_order` is `sequence` (default) or `parallel`. The section "Review" says how they work.

**Reviewers of a card** (P-142, `Workflow::card_reviewers`, `service_reviewers.rs`). The human can choose the reviewers of one card. The runs use this choice (P-143). `Service::card_reviewers` reads it.

- A card with no choice follows the project: all its reviewers, or none when the step "Reviewer" is off.
- A choice has reviewers of the project (all of them, also the ones that the project gets later, or a fixed list) and members of the team, in the order of the selection. The reviewers of the project are first.
- Two empty lists mean that the card has no reviewer. It waits for the human, also in an automatic project.
- A choice with reviewers gives reviewers also when the step "Reviewer" is off. It does not turn on the step "Changes". With "Changes" off, or with no review round left, a `changes` leaves the card in `review` with the comment, and the human decides.
- A member of the card has the negative ID of the member, the default prompt and the preset of the member. A member does not review two times.
- An archived member and a removed reviewer are ignored. When a choice with reviewers has none that exists, the card follows the project.
- A card has 8 reviewers at most. A write with more is an error. When the project gets a reviewer later, the last members stay out.
- Only the human sets the choice, on a new card or on a change. The history of the card has the names (`reviewers`). A subtask, a card of a schedule and a new card of a plan have no choice.
- A member that only the card has uses the default mode and the default prompt of a review, with the preset, the guideline and the memory of the member. In `runs.reviewer`, its ID is the negative ID of the member.
- A round keeps the choice that the card had at its start (`tasks.round_reviewers`): the move to `review` or "Send to reviewer". A change of the choice counts in the next round.
- A card with reviewers of its own also starts a review when it went to `review` before the step "Reviewer" was turned on.
- A card with no reviewer has no review run, no "Send to reviewer" and no automatic approval. In an automatic project, `stalled_cards` gives it: `no reviewer; the card waits for your approval`.
- The warnings (they stop nothing): the author also reviews; `max_runs` is less than 1 + the number of reviewers; a `changes` does not go to an agent, because the step "Changes" is off or there is no review round.

`Service::set_workflow` checks the reviewers:

- Each reviewer after the first one needs a name. No two reviewers have the same name; uppercase and lowercase are equal.
- The agent and the prompt have the same checks as in a rule.
- A new reviewer has the ID 0 in the request. Kartaro gives it the next ID and the present time in `since`. A saved reviewer keeps its `since`.
- A different ID is an error. An ID of a removed reviewer does not come back (`last_reviewer_id`).

**Moves in the prompt** (M-37, `Service::run_moves`). Kartaro replaces `{moves}` in the prompt of a workflow run when the agent starts. The default prompts `work`, `changes`, `review` and `continue` have the field. The text changes no rule. It says:

- For the author: the check command and if it runs before or after the move to `review` ([rule 17](code.md)), who reviews next (an agent or the human), and if the project permits `done` and `archived`.
- For the reviewer: if `changes` sends the card back to `todo` (the rule "Changes" is on and the card has review rounds left), and if `approve` can merge the code.

**Autonomy** (P-84, `Workflow::with_autonomy`, `Service::set_autonomy`). A preset of the settings of a project. Only the human selects it: when the project is created, or later. The CLI and the GUI give the installed agent CLIs.

| Setting | Off | Assisted | Automatic |
|---|---|---|---|
| `work`, `changes`, `review` | off | on | on |
| `auto_approve` | off | off | on |
| `review_rounds` | stays | 3 when it is 0 | 3 when it is 0 |
| `max_runs` | stays | `4 * (1 + reviewers) + 4` or more: 12 with one reviewer | the same as Assisted |
| Concurrency | stays | worktrees | worktrees |
| `agents_can_finish` | stays | off | off |

- The agents, the models, the prompts, the budgets and the base branch stay. A reviewer with no agent gets the first installed CLI that is not the author. With one CLI, the default agent does both.
- A linked folder with no git branch gets one agent at a time, not worktrees.
- The preset is not saved. `Workflow::autonomy` finds it from the rules, `auto_approve`, `review_rounds` and `agents_can_finish`. Other values are "Custom".
- "Off" stops only the starts by the workflow. "Run agent", the schedules and the agents that the human starts continue.

**Automatic approval** (P-84, `crates/core/src/service_approval.rs`). With `auto_approve`, the `approve` that completes a review round (P-123) finishes the card. A partial approval does not merge, does not move the card and is not the final approval. The dispatcher does it, not the tool of the agent.

- A card with its own branch goes in the merge queue (rule 20). A card with no branch, or in a plan with one agent, goes to `done`.
- A card has one approval to use: the last one. When the reviewers approve the card again in the same stay in `review`, the older approval loses its mark (`runs.auto_approve`).
- The approval is for the last commit of the last code round. Newer code does not merge, and the card stays in `review` with the reason.
- Only an approval from after the option was turned on counts. Kartaro uses it one time: a card that the human takes out of the queue does not come back. When the human turns the option off, the approvals of the reviewer that did not merge yet leave the merge queue and wait for the human, also when the option comes back. The approvals of the human stay in the queue, and a merge that stopped keeps its reason.
- In a project that merges on its git server, the approval does not push. The card waits in `review` for the human (P-92).
- A conflict or a failed check sends the card to `todo`. This move is not a move by the human, so the limits of the card do not start again.
- When the review rounds are used, the card stays in `review` for the human.
- `stalled_cards` gives the cards that need the human: the reviewer still asks for changes, the run failed, or the card is at its run limit or budget. It also gives an approved card in `review` that waits for the human: it has no active run, it is not in the merge queue, and the dispatcher does not finish it. Examples: the human removed the last reviewer that did not approve, the project merges on its git server, or the human took the card out of the queue.

| Rule | It starts an agent for a card that is |
|---|---|
| `work` | in `todo`, and did not come from `review`. A card that waits starts when its last dependency finishes. |
| `changes` | in `todo`, and came from `review`. |
| `review` | in `review`, and came there after the human turned the rule on. |

- The state of the card decides, not the event. Thus a card that moved while Kartaro was closed starts later.
- A card gets one run for each entry in a column. A move by an agent also counts as an entry.
- The order is: priority, then the number of open cards that depend on the card (more first), then `review`, `changes`, `work`, then the board order.
- The blocked count reads `task_deps` only. It includes direct and indirect dependents. It counts each card one time, and it excludes cards in `done` or `archived`. The waits between plans do not count.
- `claim_run` checks the card and saves the run in one transaction. The board and `kartaro work` cannot start the same card. A card has one active run at most; only parallel reviewers work together (P-124). `next_task` skips a card with an active run.
- A human-only card does not start. For `work` and `changes`, a card with an owner does not start.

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

**Next card** (P-70). `dispatch::next_card` gives the card that the workflow starts next: the first candidate that can start now, else the first candidate, in the start order, with no obstacle of its own. An obstacle of the card itself: the card waits on other cards, a dependency has no merge in the base branch (or in the branch of the plan, P-152), the run limit, the budget of the card or plan, the merge queue, the check of the code (it waits, cannot run, or failed 3 times), another card of its plan with one agent (P-72), or a plan with many agents that has its branch in a project that left worktrees (P-152). The other causes in the table do not hold the card: no free slot, the WIP limit, the usage limit of the agent, the budget of the day, a paused project, the open terminal of the author. With no linked folder, the merge check does not run. When the base branch was deleted, no card waits on a merge. The card stays the next card in both cases. All the rules off, or an empty queue: no next card.

**Send again to an agent** (P-71). On a card in `review`, `todo` or `doing`, the human can put a new run in the queue without a change of the status. The send starts the rule of the card now: `review` in `review`; in `todo` and `doing` the send starts `changes` when the card came from a review, else `work`. A rule that is off, a card for a human, or an archived project has no send. The card must have no run at work, also a run that waits for the human (P-54), and the terminal of the author must be closed. A send of `work` or `changes` clears the owner of the card, so another agent can take it; a send of `review` does not touch the owner. The run starts like a run that the human started again (P-70): no run limit, and no budget of the card or of the day. The other causes still stop the run: a paused project, no free slot, the WIP limit, the usage limit of the CLI. The send does not delete the limit of the CLI, unlike "Try again". Only the human sends: there is no MCP tool, CLI command or GUI shortcut for it (the GUI menu is kartaro#33).

**States of a run**

| State | Meaning |
|---|---|
| `starting` | The run has a slot. The process has 30 s to start. |
| `running` | The process runs. A headless agent that continues after the process of its run was killed also counts. |
| `waiting` | The process ended and the card is in `awaiting_human`. The run keeps its slot, because the folder can have unfinished changes. |
| `queued` | The human answered, or clicked "Continue", "Start over" or "Try again", or sent the card to an agent again (P-71), or the run waits for a usage limit (P-56). The same run starts again when a slot is free. In a shared folder, a run that started and has its card in `doing` keeps its slot, so no other card starts on its unfinished changes (P-99). Such runs do not wait for each other in the queue: the first one starts. A card for a human keeps no slot. |
| `done` | The card went to `review`, `done` or `archived`, or the reviewer gave its verdict. For a headless run, the process ended too: until then the run stays `running` and keeps its slot (P-51). For a terminal run and a conversation, the slot is free, also when the CLI stays open. The board then closes the terminal (G-140). |
| `failed` | The process ended before that. The run does not start again alone. Only a human starts it again. |
| `cancelled` | The human stopped the run or moved the card out of its column. A headless process gets `SIGTERM`. When a process of its group still works after `stop_grace_s` (1 to 300 seconds, default 10), Kartaro sends `SIGKILL` (P-50). A headless run or a conversation keeps its slot until its process ends, and its card does not start before (P-97). A terminal stays open, and its slot is free at the cancel. |

**Budget** (P-55). `card_cost_cents`, `card_tokens`, `day_cost_cents` and `day_tokens` of the workflow; 0 = no limit. The tokens are the input and the output, without the cache.

- At a limit, the agents at work continue and no new one starts. So the use can go above the limit.
- An automatic run does not start after its plan reaches either limit (P-c145). Runs at work continue. A request by the human can start a run.
- A move by the human does not reset plan use. Increase or remove the limit to let automatic runs start again.
- The budget of a card counts its runs and "Run agent" after the last move by a human. The budget of a day counts all the conversations of the project that started today, in the local time.
- Only the workflow and the schedules stop. "Run agent" and the plans continue, because the human starts them. A run that the human started again also continues.
- The use is known only when the process ends. Codex, Antigravity CLI and Gemini CLI give no cost, so they need the limit in tokens. Cursor CLI and a custom agent give nothing: use `max_runs` and the time limit.

**Usage limit of a CLI** (P-56, P-60). `crates/core/src/quota.rs`. When a headless agent ends at a usage limit, Kartaro reads the time of the reset:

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
- With no known time, the run fails as before. Copilot CLI, Junie, Grok and a custom agent always do.

- The run goes to `queued` and starts again 1 minute after the reset, in the same conversation. No other agent with the same limit starts before, in all the projects. A limit for a model stops only the agents of this CLI with the same model.
- In a shared folder, the run keeps its slot: the folder can have unfinished changes. In a worktree, the slot is free.
- "Start now" on the run, or "Continue" on another run with the same limit, removes the limit.
- An agent of a schedule fails with the same text and does not start again (rule 23), unless the reserve agent can continue it.

**Reserve agent** (P-95). `reserve` of the workflow, empty by default. When the agent of a card is at its usage limit, the reserve agent does the work, in all the stages. This applies to a run that waits and to a new card.

- A member of the team can have its own reserve agent (P-145). The order is: the agent of the member, the reserve agent of the member, the reserve agent of the project. The next one works when the one before is at its limit, is not installed or is hidden. A member with no reserve agent uses the one of the project.
- The same run continues. It keeps its folder, its branch and its log, and it does not count again for the run limit. The other causes in the table still stop it.
- The run keeps the member of the team (P-134). It has the agent, the model and the effort of the reserve agent. The new conversation gets the guideline and the memory of the member, and writes in the same list. This applies to runs and to schedules.
- The reserve agent always starts a new conversation, with the prompt of the rule and `resume` for a run that worked before. So one conversation never writes code and reviews it. The same CLI can do the two, in two conversations.
- The run of an author clears the owner of the card, so the reserve agent can take the card. The work log tells the change.
- The mode is the mode of the rule.
- The run waits for the reset when no reserve agent can start: it is at its limit too, is not installed or is hidden. A card also waits while the terminal of its author is open. A run of a reserve agent at its limit goes to the other reserve agent, else it waits for the reset of its own agent.
- The `changes` of the card continue the conversation of the reserve agent (P-61). A new card uses the first agent again after the reset.
- In a plan with one agent (P-72), the agent of the first run of the plan does the next cards with no member. This is the reserve agent when it took that run. A card with a member uses the preset of the member again after the reset. It continues only a conversation that its CLI can open.
- The agents of the schedules use it too (rule 23). A run of a schedule that reaches the limit goes back to the queue only when the reserve agent can start.

**Escalation agent** (P-c142). `escalation` and `escalation_rounds` of the workflow. The agent is empty by default: the option is off. `escalation_rounds` is 1 to 20, 2 by default.

- Kartaro counts the rounds with the verdict `changes` after the last move of the card by a human, as for `review_rounds`. When the count reaches `escalation_rounds`, the next run of the rule `changes` is of the escalation agent. The next runs of `changes` stay with it until a human moves the card.
- The escalation agent wins over the agent of the card, the routes and the author of the conversation (P-61). The agent of a plan with one agent (P-72) does not apply to this run. The rules `work` and `review` do not change.
- The escalation agent starts a new conversation on its first run. With `keep_conversation` on, the next automatic run of `changes` can continue that conversation. A move by a human resets the count and prevents reuse of that escalation conversation.
- "Send again" (P-71) and "Start over" (P-151) start a new conversation. For `changes`, they select the escalation agent if the count has reached the threshold. They do not reset the count.
- A return from review for a conflict or a failed check does not count as a request for changes.
- A plan with one agent ignores escalation runs when it selects the agent and conversation of the next card.
- The escalation agent is a standalone agent: it cannot be a member of the team. The reserve agent (P-95) applies to its runs in the same way as to the other agents.

**Quiet agents and the time limit** (P-57).

- A headless run of the workflow is quiet when its log, its conversation and its card have no write for `quiet_minutes` (`config.toml`, default 15, 0 = never). The board shows a mark and sends one notification. The run continues: a long build also looks quiet.
- `max_minutes` of the workflow (default 120, 0 = no limit, at most 1440) stops a headless agent of the workflow or of a schedule. The run fails with `stopped after <n> min (time limit)` and its slot is free.
- A workflow that was saved before the default (P-62) and has no limit keeps no limit. A project that never saved its workflow gets the default, also for its schedules.
- The time while the card is in `awaiting_human` does not count.

**Conflicts between cards** (P-59). `crates/core/src/conflicts.rs`. In a project with worktrees, Kartaro compares the branches of the cards in `doing`, `awaiting_human` and `review`, at most each 30 s. A strong warning: git cannot merge the two branches. A weak warning: the cards change the same file, also with no commit. Nothing is blocked. The cards of a plan with many agents start at the branch of the plan, not at the base of the project (P-152).

**Conversations** (P-39). `crates/core/src/session.rs` has the arguments and the files of each CLI. The table `agent_sessions` has the conversations of the runs, the plans and "Run agent".

- A run that starts again continues its conversation when Kartaro knows its ID: after an answer of the human and after "Continue". The agent gets the prompt `continue`. "Start over" makes a new conversation, with the prompt of the rule and `resume`. For an author run (`work`, `changes`), the agent, its options, its mode and its member are those of a new run, with the present configuration (P-151). A review run keeps them. A new conversation has the note "You worked on this task before" when the run had a start before, or when the card is in `doing`: the human sent it to the agent again (P-71). A new run of a card in `todo` or `review` starts clean.
- Claude Code, Pi, Gemini CLI, Cursor CLI, Copilot CLI and Grok: Kartaro selects the ID at the start and checks at the end that the file exists. OpenCode, Antigravity CLI, Codex, Command Code and Junie: Kartaro looks for a conversation in the same folder that started in the first 10 minutes. With none or more than one, no ID is saved.
- A custom agent, and a command that selects a conversation itself or does not start with the CLI cannot continue. They show "Try again", which starts over.
- Junie starts the MCP servers in a temporary folder when the user does not trust the repository. Kartaro then does not find the repository. Kartaro does not add `--trust-project`, because this option also loads the servers and the hooks of the repository: the user decides (P-86).
- When the command changed so that the agent cannot continue, the run fails: `the agent cannot continue its conversation; start over`.
- A failed plan continues in the same way, with the prompt `plan_continue`. "Ask for changes" with a closed terminal also continues the conversation.
- **Changes in the same conversation** (P-61). `keep_conversation` of the workflow, on by default, also in the projects from before this option. A new run of the rule `changes` continues the last conversation of the author of the card: a run of `work` or `changes`, or "Run agent". It never continues the conversation of the reviewer.
  - The agent gets the prompt of the rule `changes`, in the mode of the rule.
  - The member must be the same (P-134). When the human selected another member on the card, or changed between a member and a standalone agent, the run makes a new conversation, also with the same CLI.
  - The run gets a new conversation when the ID is not known, the folder is different, or the command cannot continue. With worktrees, a conversation of "Run agent" fits only when it worked in the worktree (P-149).
  - While the process of the conversation is open, the card waits: `waits for the terminal of claude to close`. This is the last check. When no other cause holds the card, the board closes the terminal in Kartaro. Kartaro does not stop a "Run agent" that is headless or in another terminal app: the card waits for its end.
  - A new `work` or `changes` run also waits when it makes a new conversation or uses another agent (P-104). Then the board does not close the terminal: the human closes it, or "Close finished terminals" does. A review does not wait.
  - A run of the escalation agent continues only a conversation of the escalation agent (P-c142). The other runs continue no conversation of the escalation agent.
  - The old run or "Run agent" cannot continue the conversation anymore. The use of the new run is only its own part.
- **One agent for the cards of a plan** (P-72). `plans.same_agent`, which the human selects when the plan creates its cards. `plan_same_agent` of the workflow is the first value, off by default. It does not change after that.
  - The first run of an author in the plan gives the agent and its options. The next `work` and `changes` runs of the plan continue the last conversation of its authors with this CLI, also with `keep_conversation` off. The conditions are the ones of P-61. When no conversation fits, the run makes a new one, and the next cards continue that one.
  - A card with a member uses that member, not the agent of the first card (P-134). The member can come from the card, from "Agents by card" or from the rule. Each member continues its own last conversation of an author in the plan. The first bullet and the next one apply to the cards with no member: they share among themselves, and never use the conversation of a member.
  - "Agents by card" with a standalone agent applies only to the first card with no member. When the human selected another CLI on a card, this card has its own conversation, and the plan keeps its own.
  - The runs of the plan work one at a time, also the reviews. The next card starts when the card before it goes to `review`. The start order of the project does not change, and the free slots go to other cards. A card with a run in the queue also holds the plan when the human marks it for a human.
  - A failed run holds the plan while its card is in `doing` or `awaiting_human`, because the folder can have changes with no commit.
  - "Send again" (P-71) makes a new conversation with the agent of the plan. `next_task` ignores the option.
- "Run agent" on a task saves its conversation too (P-45), in all the modes. When the agent ends, the task shows "Continue". It opens the conversation in a terminal in Kartaro with no prompt, in the folder of the first start and with the current defaults of the CLI. A task keeps only its last conversation of "Run agent". The script of the run calls `kartaro session-end <id>` at the end. A closed terminal stops the script and the agent before this call. Then the GUI saves the end, or the dispatcher does it when the process in `runs/session-<id>.pid` does not run. "Run agent" of a project saves nothing.
- "Run agent" on a task works in the worktree of the card, or of its plan with one agent, when the project uses worktrees (P-149). Kartaro makes the worktree when it does not exist. The setup command of the project runs before the agent (`kartaro session-setup <id>`). When the setup fails, the agent does not start and the work log gets one line. "Continue" keeps the folder of the first start. If Kartaro removed that worktree, "Continue" makes it again. "Run agent" does not wait for the dependencies of the card. It shows a warning, and starts, when the card waits on work that is not finished or when the workflow would show `merge <branch> first` (P-150). "Run agent" of a project and "New terminal" use the folder of the repository.

**Agent of a card** (P-41). `Workflow::agent_for` selects the agent and its options (profile, model, effort) of a new run:

1. The agent that the human selected on the card.
2. The first row of "Agents by card" whose tag and priority match. A card with no priority is P2.
3. The agent of the rule. For `changes` with `keep_conversation` on, the agent of the rule `work` (P-63). The saved agent of `changes` stays and applies again when the option is off.

- The rule `review` always uses its own agent and options.
- A `changes` run that continues a conversation (P-61) keeps the agent and the options of the author. When the human selected the same CLI on the card, the options of the card apply. When the human selected another CLI, the run uses it with a new conversation.
- Only a human changes these values. An existing run keeps its agent. Only "Start over" of an author run (`work`, `changes`) selects the agent and its options again, as for a new run: a run of a plan with one agent that starts over gives no old values to its card (P-151). Only the reserve agent can take it (P-95).
- A project has at most 20 rows. A row needs a tag or a priority. A model, an effort and a profile are one word each.

**Context of a member** (P-133). Each new conversation of a member starts with a text of Kartaro: the name, the guideline, the notes with their IDs and the guidance about the memory (`Service::member_context`).

- This applies to the runs of the workflow (terminal, headless and ACP), "Run agent", the schedules and the conversations of a project. A conversation that continues does not get the text again.
- The text comes before the prompt. When the prompt is a command such as `/review`, the text comes after it, also in an ACP conversation. In an ACP conversation the view shows the text apart from the prompt.
- A conversation of a project always gets the context of the member. The option of the conversation controls only the instructions and the memory of the project.
- A conversation keeps its member (`agent_sessions.member_id`), also when another card continues it. An archived member does not count.
- The script of each start sets `KARTARO_MEMBER=<id>` for the member of the conversation. With no member, it removes the variable. The agent, the sandbox and `kartaro mcp-serve` get it from the script.
- "Run agent" of a card with a member runs as the member when the selected CLI is the CLI of the member. The menu "Run agent" of the card has one entry for the member.

**Defaults of the agents** (P-44). `config.toml` has the default agent and, for each CLI, a profile, a model and an effort. `Config::resolve` fills the empty parts at the start of a run, a plan or "Run agent":

1. An empty agent becomes the default agent. With no saved default agent, or a hidden one, it is the first visible CLI on the `PATH`; when none is installed, the first visible one (P-74). A saved default agent stays, also when it is not installed.
2. A choice with a profile gets no default, because the profile can have its own model.
3. In a choice without a profile, an empty model and an empty effort get the defaults of the CLI. The default effort applies only with the default model, because another model can refuse it (P-148). The default profile applies only when the profile, the model and the effort are all empty.
4. A value that stays empty gives no argument: the CLI decides.

- A run and a plan save the result. A later change of the defaults does not change them, also after "Continue". "Start over" of an author run fills the empty parts again, with the present defaults (P-151).
- A **profile** is an agent that the user made in the CLI, for example the agent `review` of OpenCode. Claude Code, Antigravity CLI, OpenCode, Copilot CLI and Junie have profiles. The profile needs permission for the tools of Kartaro, else a reviewer cannot send its verdict.
- OpenCode 1 starts a different agent when it does not know the profile or when it is a subagent. A workflow run then fails with the reason. OpenCode 2 gives its own error.

`with_choice` in `crates/core/src/session.rs` puts the options in the command. An option replaces the same option of the command.

**A member as the choice** (P-132). A choice is a member of the team (rule 30) or a standalone agent. A card, a rule, a row of "Agents by card", a reviewer and a schedule can have a member.

- A saved choice of a member has only the ID. The core empties the agent, the model, the effort and the profile. A card with a member has no adjustment of the model or of the effort.
- At the start of a run, the core fills the choice with the present preset of the member. Then `Config::resolve` applies the defaults. The run saves the result and the member. A change of the preset applies only to the next runs.
- A run that waits in the queue with its values keeps them.
- A new run can take the choice of an old run: a `changes` run that continues a conversation, and the next card of a plan with one agent. When the member of that choice is archived, the run keeps the CLI and the options and has no member.
- A member on a card is a choice of the human on the card (point 1 above). The rule `review` uses only its reviewers.
- The reserve agent is a standalone agent, but its run keeps the member of the card (P-134). A plan can have a member (rule 21 in [code.md](code.md), P-135).

| CLI | Profile | Model | Effort |
|---|---|---|---|
| Claude Code, Antigravity CLI, Junie, Grok | `--agent` | `--model` | `--effort` |
| Copilot CLI | `--agent` | `--model` | `--reasoning-effort` |
| Codex | No | `--model` | `-c model_reasoning_effort=` |
| Gemini CLI | No | `--model` | No |
| Pi | No | `--model` | `--thinking` |
| Command Code | No | `--model` | `--effort` |
| Cursor CLI | No | `--model` | The full name of the model in its list, for example `gpt-5.5-high`; it needs a model |
| OpenCode 1 | `--agent` | `--model` | `--variant`, only headless |
| OpenCode 2 | `--agent` | `--model` | `--model <model>#<effort>`, only headless; it needs a model |

- OpenCode updates itself, so Kartaro asks its version at each start. In a terminal, OpenCode 2 takes a profile or a model only with `opencode mini`, so Kartaro uses it then.
- When the CLI cannot take an effort in the mode of the run, the run starts without it.
- **Efforts of a model** (P-148). The field "Effort" shows only the efforts that the model takes. Codex, Junie, OpenCode, Cursor CLI, Antigravity CLI and Command Code tell them. The aliases of Claude Code take all its efforts. Grok 4.7 has none. A model of Pi with no thinking has none. In the other cases, for example Copilot CLI or a model name that the CLI does not list, the field shows all the efforts of the CLI, with a note. This check is only in the GUI fields: a value that is already saved stays.
- The list of Antigravity CLI has names such as `gemini-helium-high`. Kartaro shows `gemini-helium`, and the effort has its own field. In ACP, Kartaro divides a full name that the human wrote (P-148).
- A command can have the fields `{agent}`, `{model}` and `{effort}`. A custom agent needs them. A field without a value, or a value that the command cannot take, stops the run with the reason.

<a id="skip-the-permissions"></a>
### Conversations (ACP)

An agent can work in a conversation through the Agent Client Protocol (P-80). `crates/core/src/acp.rs` is the client, `service_acp.rs` has the writes, `dispatch/acp.rs` is the process.

- A stage has a mode: default, terminal, conversation or headless. The default is the one of the agent in `config.toml`: a conversation when "Use ACP" is on, else a terminal. "Use ACP" is on by default (P-88). The default is a terminal when the ACP program is not on the `PATH`, when Kartaro knows no ACP command for the agent, or when the choice has a profile. A saved stage with `headless` stays headless.
- A schedule can use default, conversation or headless. The default is a conversation in the same cases as for a stage, else headless.
- A Kartaro process is the client of the agent, not the board. `kartaro work` starts these runs too. A question then waits until a human opens the board.
- When a turn ends and the card is not complete, the run waits for a message. A schedule ends with its first turn.
- When the card is complete, the process ends after 30 s with no turn.
- The time limit does not count the time that the agent waits for a permission, an answer or a message.
- **Commands** (P-125). The agent gives the list of its commands in `available_commands_update`, also during `session/load`. A process that has no list yet uses the last list in the file of events of the conversation. A message is a command when it starts with `/` and the first word, without the `/`, is a name in the list. `/home/x is wrong` is a normal message. With no list, each message is normal.
  - A command goes alone: with no context of the project, no news about the plans and no text about questions. The next normal message gets them. Only the context of a member goes with the first command, after it (P-133).
  - Limit: the first context is only in the memory of the process. When the process ends after a command and before a normal message, the agent does not get it.
- **Files** (P-127). `crates/core/src/files.rs` has the list and the search of the files for `@`.
  - The list has the tracked and the new files of the folder of the conversation, without the ignored and the deleted ones, and the folders of these files. A folder without git has an empty list.
  - The search gives at most 50 paths with the letters of the text in their order, with no difference of case. First the names that start with the text, then the names that contain it, then the paths that contain it, then the others. In each part, the shortest path comes first. A text that is a folder of the list, with its `/`, gives only the content of the folder.
  - A mention is `@path` or `@"path with space"`, at the start of the message or after a space. For each mentioned file or folder that is in the folder of the conversation, the agent gets one `resource_link` after the text, with a `file://` URI. The text does not change. The punctuation at the end of a mention does not count when the path exists only without it.
  - A mention of a path that does not exist, or that goes out of the folder (`..`, symbolic link), is only text. Kartaro does not read mentions in the context. A command has no links.
- An answer to a permission is valid one time. With "Skip permissions", Kartaro selects the option `allow_once`, never `allow_always`. When there is no such option, it asks the human.
- **Questions** (P-83). The agent can ask the human in the conversation. The question does not go to the card and does not change its status. Decisions about the task use `ask_human`.
  - "Skip permissions" never answers a question. The first answer is the only valid one. The human can also skip the question. "Stop turn" and the end of the conversation cancel it.
  - Claude Code sends a form of ACP. A form with a field that Kartaro cannot show gets an error.
  - Codex, OpenCode, Antigravity CLI, Gemini CLI, Cursor CLI, Copilot CLI, Junie, Grok and the custom agent get the MCP server `kartaro-chat` (M-36) at each start of the conversation. Kartaro permits the tools of this server with no question.
  - Pi does not use the MCP servers of the client. Its process gets `KARTARO_TALK`, and the registered `kartaro mcp` then has the same tools. Kartaro adds a text to the first message that the process gets: use only `ask_in_chat` for a question in the conversation. The conversation does not show this text. Without it, Pi can select the question tool of an extension, which fails outside a terminal.
  - Command Code sends a question as a permission. A permission with 2 or more options, all `allow_once`, is a question. Cursor CLI does the same for its own question tool, with one more option, `__ask_question_skip__`. Kartaro does not show this option and sends it when the human skips the question (P-147).
- **Thoughts** (P-83). Kartaro sets `CLAUDE_CODE_THINKING_DISPLAY=summarized` for Claude Code, when the user did not set it. Claude Code sends a thought only when the model thinks.
- Kartaro sets the model and the effort with the options of the agent. Junie puts the provider before the model (`v1:12:jetbrains-ai:<model>`), so Kartaro finds the value that ends with the name. When the option has a list and the value is not in it, the start fails and the error shows the list. An option with no list takes any value. A profile does not work in a conversation: the start fails.
- Cursor CLI has one value for each model with each effort. Kartaro sends `parameterizedModelPicker` in `_meta` of `clientCapabilities` (P-146). Then Cursor CLI gives the names of the models and a separate option for the effort. The model `auto` of its list is `default` in ACP. The lists of Kartaro show the short name of each model one time, for example `claude-opus-5`, and the effort has its own field. The names of the list of the CLI have the model, the effort, `thinking` and `fast`, for example `claude-opus-5-thinking-high-fast`. The human can also write such a name. In ACP, Kartaro sends each part to its own option (P-147). An effort that the human selects replaces the effort of the name. With no selected effort, the effort of the name applies.
- Cursor CLI refuses a conversation in a folder that the user does not trust. The ACP command of Kartaro thus has `--trust`, as the headless command (P-147).
- At each start, also when a conversation continues, Kartaro writes the event `{"kind": "setup", "model": "…", "effort": "…"}` in the file of events (`runs/acp-<id>.jsonl`). Each value is the current value of the option of the agent with the category `model` or `thought_level`. Without the option, it is the choice of the human. With no value, the event does not have the key. A later change comes from the agent as `config_option_update`, in an event `update`.
- Claude Code, Codex, OpenCode, Command Code, Antigravity CLI, Junie and Grok use the same conversations in a terminal and through ACP, so "Continue" can change the mode. The other agents continue only in the mode of the start.
- Claude Code, Codex and Pi need one more program: `claude-agent-acp`, `codex-acp` and `pi-acp`. Kartaro installs it only when the human clicks "Install" in Settings → Agents (P-81). The error of a start shows the command.

### Conversations of a project (P-89)

The human can talk with an agent in a project with no card. `service_chat.rs` has the rules, `start_chat` and `continue_chat` in `dispatch/acp.rs` start the process.

- Only an agent with ACP can do it. An agent with a profile, or with no ACP program, gives an error, and Kartaro saves nothing.
- The agent works in the repository folder of the project. With the option below off, it gets only the message of the human. Pi also gets the text about questions, which the conversation does not show (P-83).
- For each new conversation, the human can also send the instructions and the accepted notes of the memory of the project. The option is on at the start, and you can clear it (P-111). The agent gets this text one time, before the first message. A later change of the instructions or the memory does not go to the conversation. A project with none of them adds nothing.
- The first line of the first message is the title, with a maximum of 80 characters.
- A project can have more than one open conversation at the same time.
- The list has the newest conversation first, by the time of its creation. A message or a new start does not change the order (P-111).
- A conversation is unread when the agent finished an answer, or its process ended during an answer, and the human did not see it after that (P-112). The end of an idle conversation does not make it unread. Only conversations of a project can be unread. This does not count in "Waiting for me" and does not change the notifications.
- The human can pin a conversation, to keep it at the top of the list (P-113). An agent cannot. The pinned ones also have the order of their creation.
- The process closes 1 hour after the end of its last answer (P-114). The time is fixed. It does not close while the agent works, while a message, a permission or a question is open, while a plan of the conversation is open (the agent works on it, or the draft waits for the human), or when the agent cannot continue a conversation. The close also stops a program that the agent left in the background. The conversation shows as ended, with no error, no notification and no new unread mark. The next message continues it. A message at the moment of the close gets an error, and the text stays in the field. The human can also end the conversation. It does not need the board.
- When the process of a conversation fails, the conversation shows the error (P-107). The state of the conversation can stay "Working" for 30 seconds more.
- A message to an ended conversation starts the agent again, with the same conversation, model and effort.
- The agent can start a plan when the human asks (P-105, [code.md](code.md#21-plan-with-an-agent)). It gets `start_plan` in the server `kartaro-chat`, or in its own server for Pi. Command Code can ask for the permission to call it. Kartaro permits it for Claude Code.
- The conversation stays until the human deletes it. Only the human can delete it, and only after its end. The text goes away and the cost stays.
- The end of an answer does not count in "Waiting for me". A permission and a question count.
- The cost has the source "Conversations". It counts in the budget of the day, but the budget does not stop the conversation, because the human started it.

**Skip the permissions** (P-79). `skip_permissions` in `config.toml` has the CLIs that the human trusts. `Config::command_for` adds the option of the CLI to its terminal and headless commands, in all the projects: "Run agent", the workflow, the plans, the schedules and "Continue". The list is empty by default, and only a human changes it.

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

- A saved command gets the option too, when it starts with the CLI. A command that has the option does not get it again.
- A saved command with an option that conflicts does not change: `-a`, `--ask-for-approval` and `--approve-for-me` of Codex, `--approval-mode` of Gemini CLI, `--permission-mode` of Grok.
- Junie has no option for a headless run. The permissions then come from Junie. With its Brave Mode on, the agent changes files and runs commands with no question, also when "Skip permissions" is off.
- `opencode mini` does not have the option. OpenCode 2 thus asks for permissions in a terminal when the command has a profile or a model, and when it continues a conversation.

**Use** (P-40). `crates/core/src/usage.rs` reads the tokens and the cost of a conversation when its process ends, or when the card is done and the CLI stays open. The use of a planner is read after the end of all the processes of its terminal.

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

- The numbers of a continued conversation replace the old ones. "Start over" makes a new conversation, which adds to the run.
- The work time goes from the start of the process to the end of the run. When the process died and nobody saw it, that part of the time is not known. A plan has no work time of its planner.
- "Back from review" counts each move of a card from `review` to `todo` for the agent of its last run that is not a review.
- "Run agent" and the agents of the schedules count too (P-52). The terminals of the user do not count.
- **Costs of a project** (P-52): the sum of all its conversations. The use stays when the card, the plan, the schedule or an old start of a schedule is deleted. It goes away with the project.
- **Quality** (P-66): `project_quality(key, since, tag)` counts the cards in `done` or `archived` whose last move from `review` to `done` is in the time. A card belongs to the agent and the model of its last `work` or `changes` run before this move. A card with no such run does not count.
  - "Approved the first time": the card never moved from `review` to `todo` before.
  - A failed check is a line `check failed` or `check timed out` in the work log.
  - Each row has the runs of one agent and model in these cards, with its reviews (P-d20261229). Thus a reviewer with a different agent or model has its own row. The approvals, the returns and the failed checks belong only to the last author.
  - The cost of a card is the cost of the row divided by the number of different cards that the agent worked on. "Run agent" does not count here, because its conversation does not have the model.
  - The cost of an hour uses only the conversations with a work time and a cost. The work time includes the time that a run waits for a human.
- The use of a card is its runs and "Run agent". The use of a plan is its planner and the use of its cards.
- A conversation counts on the day of its start, also when it continues later. `+` after a number: some conversations do not have it.

**Timeline of the plans** (P-129, `crates/core/src/timeline.rs`, `Service::plan_timelines`; for one card, also with no plan, `Service::card_timeline`, P-141). It uses only real times, from the status changes in `task_changes`.

- The phases of a card are `doing`, `awaiting_human` and `review`. The first one starts at the first `doing`. A card that was created in `doing` starts at its creation. An open phase has no end.
- The time in `backlog`, `todo` or `done` is a gap.
- A card is delivered when it is in `done`, or when it is in `archived` and came from `done`. Its bar ends at its last `done`.
- A card that left `done` is not delivered until the next `done`.
- A card that started and is archived with no delivery has a bar that ends at the archive. This applies also after a reopen.
- The milestone of a plan or a stage exists when all its cards are in `done` or `archived` and one card or more is delivered. It is the last end of its cards. A deleted card does not count.

**Review.** `review_task(actor, reference, verdict, comment, run)` needs an active `review` run on the card: `<id> has no active review run`. The reviewer does not own the card.

- `approve`: the comment is saved and the card stays in `review`. A human approves, or Kartaro does with `auto_approve` (P-84).
- `changes`: the comment is saved. The card goes to `todo` when the `changes` rule is on and the project has review rounds left. Else it stays in `review`.
- The rounds count from the last move by a human. The default is 0: the reviewer only comments.
- The board shows a green badge mark on a tint of green on a card in `review` that the reviewer agents approved (G-138). An approval counts when all are true: all the required reviewers approved the present round; the round belongs to the present stay in `review` (`runs.entry` is the last change of the status); and no code round came after the start of a run that approved. The state of the run does not matter: a headless run ends late (P-51). New code removes the mark until the reviewers give a new verdict. `Service::agent_approvals` gives the task IDs and the agent names.

**Many reviewers** (P-123, P-124). With `review_order` = `sequence`, one run of one reviewer works at a time, in the order of `Workflow::reviewers`. `runs.reviewer` has the ID of the reviewer and `runs.round` the number of the round in the stay.

- A round is the reviews of one stay in `review`. A new stay starts a new round. "Send to reviewer" also starts a new round (`round` 1 or more), from the first reviewer and with all the reviewers of that moment.
- A full task (`get_task`), the board and the search by run state show one run of the card: an active run, else a failed run of the last review round, else the last run.
- In sequence, the next reviewer starts after the `approve` of all before it. A `changes`, a failed run or a cancelled run stops the sequence. "Try again" continues it with the same reviewer.
- In parallel, all the reviewers of the round that have no run start at the same time. Each one uses a slot: with one slot, they work one at a time. A failed or cancelled run does not stop the others, but the card needs its `approve`. "Try again" also works when another reviewer ended later.
- After a `changes`, no other reviewer starts, and the runs of the round in the queue stop. The reviewers at work continue. The card goes back to `todo` when the last one gives its verdict, fails or is stopped, also when it approves.
- The setup of a worktree (P-64) runs in one process at a time. The other reviewers wait for it, and then do not run it again. A stopped run does not wait.
- An author and a reviewer of a card never work at the same time. The reviewers of a card use one folder, so their build commands can wait for each other. Two reviewers with the same CLI that does not accept a conversation ID (for example Codex) and that start at the same time can lose the usage and "Continue" of their conversations.
- A reviewer that was added after the start of a round does not review in it. A round starts when the card goes to `review`, or at the send of the human. A removed reviewer and an archived member are not necessary. When a round has no required reviewer, the card has no approval. When the removal leaves all the other reviewers approved, the card shows the approval and waits for the human, also with `auto_approve`: only an `approve` merges.
- Each run uses the agent, the mode and the prompt of its reviewer, also with the reserve agent (P-95) and after "Try again".
- `review_rounds` counts the rounds with a `changes`, not the verdicts. `max_runs` counts each run.
- `{moves}` tells the reviewer the number of its run, that its `approve` is 1 of N, and if the next reviewer starts after it or the reviewers work at the same time.
- `review_task` takes that number in `run`. Without `run`, the card must have one review run at work without a verdict. A prompt with no `{moves}` gets the line with the number when the reviewers work at the same time.

**Conflict before review** (P-c138). Before the first review run of a round, the dispatcher tests the branch of the card against the merge target (P-84). For a card of a shared-branch plan, the target is the branch of the plan (P-152). A card with no branch, or in a plan with one agent (P-73), has no test. On a conflict, no reviewer starts. Queued or active review runs stop with the reason `the card left review`. The card goes to `todo` with the comment of `merge::conflict_comment_into` and the history `not merged: <reason>`. A new author run can start. This return does not count as a `changes` round of `review_rounds` and does not reset the limits of the card. Kartaro does not test the same card commit and target commit again. A git error goes to the service log and does not block the review.

**Second review of a reviewer** (P-c141). A reviewer that gave a verdict on a code round of a card reads only the changes after that round when the card comes back to it.

- `review_task` saves the latest code round of the card in `runs.code_round` at the moment of the verdict. A run with no verdict has 0.
- A review run has the complete review prompt. The prompt gets also the part `prompts::REVIEW_AGAIN` when the reviewer has a verdict on a code round of the card (`Service::changes_since` finds a base) and the changes are known (`text` is set, or they are over the limit). The part says: read the points of the last review, call `get_task` with `id` and `run`, read only the changes that the reply shows. The prompt of the human (`review` in `config.toml`) keeps its text and gets the part after it.
- `Service::changes_since(task_id, reviewer)` gives `ChangesSince`: `base_round` (the code round of the last verdict), `last_round` (the latest code round of the card), `text` (the `since` patches of the rounds after the base, together), `bytes`, `too_large` and `command`.
  - `text` is `None` when one round after the base has no `since` patch: the author sent the code without a diff. The reviewer does a complete review.
  - The limit is `MAX_CHANGES_BYTES` (32 KiB). Over the limit, `text` is `None`, `too_large` is `true` and `command` is `git diff <a>..<b>` with the last commit of the base and the last commit of the latest round. `command` is `None` when a round has no commits.
  - With no code round after the base, `text` is empty: the reviewer reads only the points of its last review.
- `Service::run_changes_since(reference, run)` is the read for `get_task` with `run`. The run must be of the card and a `review` run. The reply forms are in [mcp.md](../mcp.md#changes-since-the-last-review-p-c141).

**Concurrency** (one choice for each project): one agent at a time (default), or many agents in the same folder, or one git worktree for each card. `max_parallel` (1 to 16, default 2) is the limit for the last two. The agents of the schedules (rule 23) use the same slots. `max_runs` is 1 to 100 (default 5). `review_rounds` is 0 to 20.

**Final review of a plan with many agents** (P-154). A new plan with many agents in a project with worktrees gets a shared branch by default: `Service::approve_plan` sets `plans.shared_branch = 1`. A plan with one agent, a plan in a project without worktrees, and a plan approved before this change keep `plans.shared_branch = 0` and the old flow. A plan with a shared branch gets one review card when all its cards are finished and the plan branch can merge. The review card has `plan_review = 1`, no `plan_item`, and follows the plan reviewers (`plans.reviewers`; NULL follows the project). The review prompt reads the whole plan branch against its base and gets the goal and the decisions of the plan. All required reviewers approve with the normal review rules. The review card goes to `done` without its own merge. The plan can merge automatically only when the review is `none` or `approved`. A human merge and a pull request do not wait for the review. A `changes` verdict creates a correction card with the reviewer comment; the review card waits in `todo`. When the correction is in the plan branch, a new round starts with all reviewers. After `review_rounds` changes verdicts, the review card stays in `review` and the plan waits for the human. A pause does not count as a round. A plan change invalidates the review and stops its active runs. A plan update from the base branch keeps the review approval. The review card has `plan_review = 1` and is not a plan item for progress, cycles, costs, revert and finished plans.

**Worktrees** (P-33): the folder is `worktrees/<key>-<number>` in the data folder, and the branch is `kartaro/<key>-<number>`. New plans with many agents in a project with worktrees use one branch for the plan (P-152) by default. `Service::approve_plan` sets `plans.shared_branch = 1`. Plans approved before this change keep the old flow. A new branch starts at the base branch of the workflow (`base_branch`; empty = the `HEAD` of the repository). Kartaro saves the name of that branch in the git config of the repository, `branch.<name>.kartaroBase`, for the diff of the card (P-155). "Run agent" uses the same folder and branch (P-149). A card of a plan with many agents (P-152) starts at the branch of the plan, `kartaro/<key>-plan<id>`. The first card of the plan makes that branch at the base branch. When a card of the plan needs the code of the base branch, the dispatcher merges the base branch into the branch of the plan automatically (P-153). A conflict saves its files in the plan and shows them in the cause; it does not block the merge queue (P-149). The branch of the plan has no worktree. When the card is in `done` or `archived` and the process ended, Kartaro removes the folder. The branch stays, unless a merge asked for its deletion (rule 20). A folder with changes that have no commit stays, and the work log gets one line. The files that git ignores (for example `.env`) go away with the folder.

**Old work in a worktree** (P-100). The first run of a card does not start when its folder has changes, or its branch has commits that are not in the base branch, and no run of the project made them. This occurs after the delete of a project with the same key, or a restore of an old database. The run fails and tells what to rename or delete. The same check runs on the first run of a plan with many agents, for the branch of the plan (P-152).

**Setup of a worktree** (P-64). `setup_command` (empty = no setup) and `setup_timeout_s` (1 to 3600, default 600) of the project. `set_setup` changes them.

- The process of the run executes the command in the worktree before the agent starts. `KARTARO_REPO` has the folder of the repository, for example `cp "$KARTARO_REPO/.env" . && npm ci`.
- An ACP conversation with no messages shows `Running the worktree setup…` during the command, not `The agent starts…`.
- It runs one time in each worktree. The file `kartaro-setup` in the git folder of the worktree has the command that passed. Another command runs again.
- A failure ends the run as `failed`, with the reason `setup failed (exit <code>, <n> s)`. The work log of the card gets the last 40 lines of the output. "Try again" runs the setup again.
- The setup does not use the time limit of the agent. A stop of the run ends the setup.
- A run in the folder of the repository has no setup.
- The temporary folder of a merge check (rule 20) runs the setup first. A failure there is an error of the merge, not a failure of the check.
- An agent gets: `agents cannot change the setup command`.

Only a human changes the workflow, or starts and stops a run: `agents cannot change the workflow`, `agents cannot start or stop a run`.
