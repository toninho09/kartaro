# Start, identity, errors, loop

Index: [mcp.md](../mcp.md).

## Start

Agents start `kartaro mcp`.
The transport is stdio.
The server name is `kartaro`.

Register it with `kartaro connect` (see [cli.md](../cli.md)), or by hand as a stdio server with the command `<path>/kartaro mcp`.

In the sandbox of an agent, `kartaro mcp` does not open the database.
It relays the messages to `kartaro mcp-serve`, outside the sandbox, through the socket of `KARTARO_MCP_SOCKET` (M-41).
Without this variable, it finds the socket of its sandbox itself (A-47).
The first line on the socket is `board`, `board:<profile>` (`--tools`) or `talk` (`--talk`), a tab, and the data folder when `KARTARO_HOME` is set.
When this folder is not the one of the server, the server replies `other`, and `kartaro mcp` opens its own database: a test or a manual run in a sandbox does not change the real board.
When the connection closes, `kartaro mcp` ends with an error.
The server takes the folder, so the project, and the conversation from the start of the agent, not from the client.
It opens no path of the agent: the relay reads each attachment and sends its name and bytes in `files`, and the server refuses `attachments`.
The relay reads the files before the check command runs, so a file that the check makes gives `cannot read`.

The server of the socket is limited to the project of the agent (M-42).
Each tool refuses another project: the `project` argument, `*`, a card reference, `waits_on`, `parent` and a plan number.
The error is `this agent can only use the project api`.
`list_projects` shows only this project, and `focus` gives no card of another project.
A card of the project still shows the references and the status of linked cards of other projects, which a human made.

## Identity and project

- **Agent name**: the `clientInfo.name` of the MCP handshake.
  It becomes the task owner.
  An empty name is `agent`.
  A name that is not valid gives an error for each tool that uses it: `agent name ...` (see the business rules).
- **Project**: the server resolves the project from the git remote of its working directory (the directory where the agent CLI started it).
  Each tool that needs a project takes an optional `project` argument to override this.
- Without a linked project the error says: `no project is linked to <dir>. Pass project, or ask the human to run kartaro project link <key> in this repo`.

## Tool profiles

A profile selects the board tools of a server. It saves context. It is not a security limit.

| Profile | Board tools | Agents that Kartaro starts with it |
|---|---|---|
| `all` | all | the conversation of a project, the schedules |
| `work` | `get_task`, `update_task`, `log`, `ask_human`, `wait_for_decision`, `remember`, `propose_plan_change`, `get_plan`, `list_tasks`, `wait_for_tasks` | a run of the rules `work` and `changes`, "Run agent" of a card |
| `review` | `get_task`, `review_task`, `ask_human`, `wait_for_decision`, `remember` | a review run |
| `plan` | `get_memory`, `get_plan`, `propose_plan`, `revise_draft`, `propose_plan_change`, `list_tasks`, `get_task`, `remember`, `ask_human`, `wait_for_decision` | the agent of a plan |
| `plan_review` | `get_memory`, `get_plan`, `review_plan` | the reviewer of a plan draft |

The conversation tools and `my_memory` come on top of each profile.

The order of selection is: `kartaro mcp --tools <profile>`, then `KARTARO_TOOLS`, then `all`.
Kartaro sets `KARTARO_TOOLS` in the script of the agent. For `all`, the script removes the variable.
A value of the variable that is not known gives `all`.
To give an agent all the tools, register the server as `kartaro mcp --tools all`.
A session that you start, also with "Copy prompt for", has all the tools.

A CLI that removes the variables of its MCP servers, such as Codex with no sandbox, gives `all`.

## Server instructions

The conversation of the coordinator also gets the instructions of its [tools](coordinator.md).
Each profile has its own instructions, with only the tools of the profile (`crates/mcp/src/lib.rs`).
For `all`, the handshake sends:

> Kartaro is the task board you share with humans. Work loop: next_task claims a task (status doing). If the task has steps, mark each one done with update_task (steps) as soon as you finish it, and write a short line with log when you start a new part: the human sees them on the card. Comment on progress with update_task. If you need a human decision, call ask_human: it shows your questions on the card and blocks until the answer (on timeout or when your client ends the call, call wait_for_decision). Ask only what you cannot decide; give options when there are clear choices. When done, set status review (humans approve) and send code: the commits of the task, or a branch with its base, or none: true when there is no code. Each new code replaces the one that the task shows: always send all the commits of the task, also those of earlier rounds (after a rebase or amend, their new SHAs), never only the new ones. If the project has a check command, that move runs it first and fails when the check fails: fix the code and try again. If the reply says `check pending`, end your work: Kartaro runs the check, and a failure sends the card back to todo. Never take tasks marked human. The first task of a project shows its memory: follow it. Suggest a new note with remember when the human decides something that later tasks need. The project comes from the current git repo; pass project only to override. To open a task in the board for the human, print `kartaro open <id>`. Call focus to know the task the human has open in the board.

## Errors

A rule error returns a tool result with `isError: true` and only the text of the error (see [business-rules.md](../business-rules.md)).
The text tells the agent what to do, for example `use status review`.

## Typical agent loop

1. `next_task` → the agent owns a task in `doing`.
2. `update_task(id, comment: "...")` to report progress.
3. If a decision is necessary: `ask_human(id, questions)`.
   It returns the answers.
   If the reply is "no answer", or when your client ends the call, call `wait_for_decision` or work on another task.
4. `update_task(id, status: "review", comment: "summary", code: {"commits": ["a1b2c3d"]})`.
5. When the human requests changes, read the line notes in `get_task`, fix the code and send a new round, with the solved notes in `resolve_notes`.

## Tests

`crates/mcp/tests/mcp.rs` runs a real `rmcp` client against the server in the same process (duplex stream).
Each successful reply is compared with the output schema of its tool.
It covers: `next_task` → `done` refused → `ask_human` with 2 questions (blocks, human answers) → bad questions refused → `ask_human` timeout → `wait_for_decision` → `review` → `create_task` → `list_tasks`, then `next_task` with a query, `wait_for_tasks`, the comments, the size of the tools and the schemas.
