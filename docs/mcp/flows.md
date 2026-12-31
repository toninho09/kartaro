# Questions, code, conversations

Index: [mcp.md](../mcp.md).

## Questions

`ask_human` works like the question tool of agent harnesses.
The GUI shows the questions as a form on the card and in the "Waiting for me" feed.
When you answer in the feed, the card leaves the feed.

```json
{"id": "api#2", "timeout_s": 120, "questions": [
  {"header": "Timeout", "question": "The session timeout is 15 min. What do we do?",
   "options": [{"label": "60 min", "description": "Change the timeout to 60 minutes"},
               {"label": "Refresh token"}]},
  {"header": "Clients", "question": "Which clients get the change?", "multi_select": true,
   "options": [{"label": "Web"}, {"label": "iOS"}, {"label": "Android"}]}
]}
```

| Field | Rule |
|---|---|
| `header` | Optional short label, max 12 characters. |
| `question` | Required text. |
| `options` | 0–4 items: `label` (unique, not empty), `description?`. Without options, the human types the answer. |
| `multi_select` | Optional. The human can select many options. Needs 2 or more options. |

`timeout_s` is the limit of the call: 0 to 300 seconds, the default is 120.
With `0`, the call waits with no limit.
When your client ends a call at its own limit, the task stays in `awaiting_human`: call `wait_for_decision` to get the answer.

The human can always type another answer ("Other").
Reply:

```
api#2 answered by human:
1. [Timeout] The session timeout is 15 min. What do we do? → Refresh token
2. [Clients] Which clients get the change? → Web, iOS; other: also the CLI
```

## Code

`update_task` takes `code` in one of three forms:

- `{"commits": ["a1b2c3d", ...]}`: only these commits, also when the branch has other work.
- `{"branch": "feat/x", "base": "main"}`: the commits of `branch` after its merge base with `base`.
  For the branch that Kartaro made for the card (`kartaro/<key>-<number>`), `base` is not necessary: Kartaro knows it.
  If the agent sends another base, Kartaro uses its own base and the reply has the line `base: feat/y (not main)` (`message` in the structured content).
  For other branches, `base` is required.
- `{"none": true}`: the task has no code (docs, research).

`code` can also be text with one of these JSON objects.
The text uses the same rules, also without unknown fields.
A text that is not a valid code object gives an error with an example.

`next_task` and `get_task` show the branch of the card and its base when the branch exists: `branch: kartaro/api-12 (base feat/y)`, and `branch` in the structured content.
A card of a plan with one agent does not show it.

For a card of a plan with a shared branch, send the branch of the card as `branch`.
Its base is the plan branch.
The round shows only the changes of the card.

The MCP server runs `git` in its folder before it takes the service lock.
A round saves a snapshot of the patch: at most 2 MB.
Binary files, files with more than 5,000 changed lines and lock files keep only their counts.
A round also saves a copy of each image of the commits, the new version only: 5 MB for one image, 20 MB for one round.
Errors: `<dir> is not a git repository`, `unknown commit <sha>`, `<branch> has no commits after <base>`, `code with a branch needs base: the branch where the work started`, `give code as commits, or branch and base, or none: true`.

In a project linked to a repo, a move to `review` without a new round gives `<id> needs code: send code with commits, or branch and base, or none: true`.
Send `code` in the same call as `status: review`, or before it.

### Check

When the project has a check list (`kartaro project check`), a move to `review` with `update_task` runs the commands first, unless `code` is `{"none": true}` or Kartaro runs the check after the move.
The server runs each command as `sh -c <command>` in its folder, without the service lock, in order, up to its time limit. With the `stop` option (the default), it stops at the first command that fails. With `run-all`, each command runs to its end.

- Fail: the card does not move.
  The work log gets one entry, and the reply is `error: ` and the same text: `check failed`, one line for each command (`✓`, `✗` or `–`), and the last 40 lines of the output of the command that did not pass.
  With more than one failed command, each output has a line with its command before it, in list order.
  Fix the code, then move again.
- Pass: the move continues.
  The work log gets one entry with `check passed` and one line for each command.
  The round line of `get_task` ends with `· check passed (<n> s)`.

For an agent of the workflow with its own branch, the move does not wait for the check.
The reply has the message `check pending; Kartaro runs it now. End your work: a failure sends the card back to todo.` The round line of `get_task` ends with `· check pending`, `· check failed (exit 2, 30 s)` or `· cannot run the check: <reason>`.
The work log gets one entry from `kartaro` with the check text for a pass, a failure and a command that could not run.
The structured round has the same text in `check`.

`get_task` shows the rounds and the line notes of the human and of the reviewers.
Each note shows its ID, severity when it has one, and state (open or resolved):

```
code:
- round 2 · branch feat/x (base main) · 3 commits · 5 files +120 −30 · check passed (42 s)

comments:
- #14 human 2m ago on src/a.rs:42 (round 2, open):
  > let x = parse(input);
  Handle the error here.
- #15 reviewer 1m ago on src/a.rs:41 (round 2, major, open):
  > let input = read();
  Check the error of the read.
- #16 human 1m ago on src/a.rs:50-52 (round 2, resolved by claude-code):
  > for item in items {
  >     total += item.price;
  > }
  Use iter().sum() here.
```

A note on many lines (`50-52`) quotes all its code lines, at most 50.

### Changes since the last review

A reviewer that comes back to a card reads only the changes after the code round that it read last.
The prompt of its second review says it: read the points of the last review, then call `get_task` with `id` and `run` (the number of its review run, the same as in `review_task`).

```json
{"id": "api#12", "run": 7}
```

The reply has a part `changes since round <base>:` (`base` = the code round of the last verdict of that reviewer).
The structured content has the same data in `changes_since`: `base_round`, `last_round`, `text`, `bytes`, `limit`, `too_large`, `command`.

- The changes are known and under the limit (32 KiB): `changes since round 1: round 2, 412 bytes` and the changes on the next lines.
  They are the `since` patches of the rounds after the base, together.
  With many rounds: `rounds 2 to 4, 900 bytes`.
- The card has no code round after the base: `changes since round 1: none. The card has no new code since your last review.`
- The changes are over the limit: `changes since round 2: 40000 bytes, over the limit of 32768 bytes. Read them with `git diff abc123..def456`.` The command uses the last commit of the base and the last commit of the latest round.
  Without them: `Read them in the commits of rounds 3 to 4 above.`
- One round after the base has no `since` patch (the agent CLI sent no diff): `changes since round 1: rounds 2 to 3, not known. Do a complete review.`

Errors: `the run <n> is not a run of <id>` and `the run <n> is not a review run`.
Without `run`, the reply has no `changes since` part.

### Long threads

Some clients cut a long reply in the middle, where the comments are. Thus `get_task` and `next_task` make the old part of the thread short.
The old part is before the code round before the last one. A card with fewer than two rounds has no old part.

- A resolved line note and a comment of an agent in the old part show only their start (120 characters) and `(cut)`.
- An open line note, a comment of the human, a question and an answer are always complete.
- The log has only the lines after the old part.
- With `run`, the old part ends at the latest at the round that the reviewer read last. Its last points are complete.

`comments` gives the full text of the comments with these IDs, and no other part of the card:

```json
{"id": "api#12", "comments": [505, 510]}
```

`since` gives only what is new after a comment ID:

```json
{"id": "api#12", "since": 504}
```

The reply has the new comments, the older comments that changed after it, all the open line notes and the new log lines.
It leaves out the plan and the dependencies. It keeps the description, because Kartaro does not record when the description changes.

When a changes run continues the conversation of the author, its prompt has this call.
The ID is the last comment before the last start of that conversation. A comment that came while the author worked comes again, so the author misses none.

Errors: `<id> has no comment #<n>` and `` send `since` or `comments`, not the two ``.

### Questions in a conversation

Only the agent of an ACP conversation has these tools.
The question shows in the conversation, not on the card, and the status of the card does not change.

| Tool | Arguments | Reply |
|---|---|---|
| `ask_in_chat` | `questions` (1–4, as in `ask_human`), `timeout_s?` (default 120, range 0–300; 0 = no limit) | Blocks. The answers, or a text that says that the human skipped the question, that it is cancelled, or that the time is over. |
| `wait_for_chat_answer` | `question?` (the number in the reply of `ask_in_chat`; the default is the last question of the conversation), `timeout_s?` | The answer of this question, after a call that ended without it. |

- Only an agent that asks with these tools gets them.
  Claude Code asks with a form and Command Code with a permission.

### Plan in a conversation

Only the agent of a conversation of a project has this tool.
The agents of a card, a schedule or a plan do not have it.

| Tool | Arguments | Reply |
|---|---|---|
| `start_plan` | `goal` | `plan <id> started`, and the instructions of the prompt "Plan". Structured: `plan`, `goal`, `instructions`. The agent then sends the draft with `propose_plan` and this number. |

### The server of a conversation

- `kartaro mcp --talk <id>` has only the tools of the conversation.
  Kartaro gives this server to the agent with the name `kartaro-chat`.
- With the variable `KARTARO_TALK=<id>`, `kartaro mcp` has the tools of the conversation and all the others.
  Kartaro sets it only for Pi.

### The memory of a member

- `kartaro mcp` and `kartaro mcp-serve` read `KARTARO_MEMBER=<id>` at their start.
  Kartaro sets the variable for a member of a team.
  In the sandbox, the server outside reads it: the agent cannot select the member.
- The server has `my_memory` only when the member exists and is not archived.
  With a sandbox, the member must also be of the project of the agent.
  Else the tools and the replies are the same as with no variable.
- The member comes only from the variable.
  No tool has an argument for it, and no tool assigns or changes a member.
- A server with only the tools of a conversation (`--talk`) does not have `my_memory`.
  The agent has it on its own board server.
- A member that the human archives during the conversation gets an error from `my_memory`.
- `remember` is different: it suggests a note for the whole project and waits for the human.
