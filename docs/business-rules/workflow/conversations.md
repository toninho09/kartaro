# Conversations of the CLIs

Index: [workflow.md](../workflow.md).

### Conversations

**Conversations** (P-39).
`crates/core/src/session.rs` has the arguments and the files of each CLI.
The table `agent_sessions` has the conversations of the runs, the plans and "Run agent".

- A run that starts again continues its conversation when Kartaro knows its ID: after an answer of the human and after "Continue".
  The agent gets the prompt `continue`.
  "Start over" makes a new conversation, with the prompt of the rule and `resume`.
  For an author run (`work`, `changes`), the agent, its options, its mode and its member are those of a new run, with the present configuration (P-151).
  A review run keeps them.
  A new conversation has the note "You worked on this task before" when the run had a start before, or when the card is in `doing`: the human sent it to the agent again (P-71).
  A new run of a card in `todo` or `review` starts clean.
- Claude Code, Pi, Gemini CLI, Cursor CLI, Copilot CLI and Grok: Kartaro selects the ID at the start and checks at the end that the file exists.
  OpenCode, Antigravity CLI, Codex, Command Code and Junie: Kartaro looks for a conversation in the same folder that started in the first 10 minutes.
  With none or more than one, no ID is saved.
- A custom agent, and a command that selects a conversation itself or does not start with the CLI cannot continue.
  They show "Try again", which starts over.
- Junie starts the MCP servers in a temporary folder when the user does not trust the repository.
  Kartaro then does not find the repository.
  Kartaro does not add `--trust-project`, because this option also loads the servers and the hooks of the repository: the user decides (P-86).
- When the command changed so that the agent cannot continue, the run fails: `the agent cannot continue its conversation; start over`.
- A failed plan continues in the same way, with the prompt `plan_continue`.
  "Ask for changes" with a closed terminal also continues the conversation.
- **Changes in the same conversation** (P-61).
  `keep_conversation` of the workflow, on by default, also in the projects from before this option.
  A new run of the rule `changes` continues the last conversation of the author of the card: a run of `work` or `changes`, or "Run agent".
  It never continues the conversation of the reviewer.
  - The agent gets the prompt of the rule `changes`, in the mode of the rule.
  - The member must be the same (P-134).
    When the human selected another member on the card, or changed between a member and a standalone agent, the run makes a new conversation, also with the same CLI.
  - The run gets a new conversation when the ID is not known, the folder is different, or the command cannot continue.
    With worktrees, a conversation of "Run agent" fits only when it worked in the worktree (P-149).
  - While the process of the conversation is open, the card waits: `waits for the terminal of claude to close`.
    This is the last check.
    When no other cause holds the card, the board closes the terminal in Kartaro.
    Kartaro does not stop a "Run agent" that is headless or in another terminal app: the card waits for its end.
  - A new `work` or `changes` run also waits when it makes a new conversation or uses another agent (P-104).
    Then the board does not close the terminal: the human closes it, or "Close finished terminals" does.
    A review does not wait.
  - A run of the escalation agent continues only a conversation of the escalation agent (P-c142).
    The other runs continue no conversation of the escalation agent.
  - The old run or "Run agent" cannot continue the conversation anymore.
    The use of the new run is only its own part.
- **One agent for the cards of a plan** (P-72).
  `plans.same_agent`, which the human selects when the plan creates its cards.
  `plan_same_agent` of the workflow is the first value, off by default.
  It does not change after that.
  - The first run of an author in the plan gives the agent and its options.
    The next `work` and `changes` runs of the plan continue the last conversation of its authors with this CLI, also with `keep_conversation` off.
    The conditions are the ones of P-61.
    When no conversation fits, the run makes a new one, and the next cards continue that one.
  - A card with a member uses that member, not the agent of the first card (P-134).
    The member can come from the card, from "Agents by card" or from the rule.
    Each member continues its own last conversation of an author in the plan.
    The first bullet and the next one apply to the cards with no member: they share among themselves, and never use the conversation of a member.
  - "Agents by card" with a standalone agent applies only to the first card with no member.
    When the human selected another CLI on a card, this card has its own conversation, and the plan keeps its own.
  - The runs of the plan work one at a time, also the reviews.
    The next card starts when the card before it goes to `review`.
    The start order of the project does not change, and the free slots go to other cards.
    A card with a run in the queue also holds the plan when the human marks it for a human.
  - A failed run holds the plan while its card is in `doing` or `awaiting_human`, because the folder can have changes with no commit.
  - "Send again" (P-71) makes a new conversation with the agent of the plan.
    `next_task` ignores the option.
- "Run agent" on a task saves its conversation too (P-45), in all the modes.
  When the agent ends, the task shows "Continue".
  It opens the conversation in a terminal in Kartaro with no prompt, in the folder of the first start and with the current defaults of the CLI.
  A task keeps only its last conversation of "Run agent".
  The script of the run calls `kartaro session-end <id>` at the end.
  A closed terminal stops the script and the agent before this call.
  Then the GUI saves the end, or the dispatcher does it when the process in `runs/session-<id>.pid` does not run.
  "Run agent" of a project saves nothing.
- "Run agent" on a task works in the worktree of the card, or of its plan with one agent, when the project uses worktrees (P-149).
  Kartaro makes the worktree when it does not exist.
  The setup command of the project runs before the agent (`kartaro session-setup <id>`).
  When the setup fails, the agent does not start and the work log gets one line.
  "Continue" keeps the folder of the first start.
  If Kartaro removed that worktree, "Continue" makes it again.
  "Run agent" does not wait for the dependencies of the card.
  It shows a warning, and starts, when the card waits on work that is not finished or when the workflow would show `merge <branch> first` (P-150).
  "Run agent" of a project and "New terminal" use the folder of the repository.
