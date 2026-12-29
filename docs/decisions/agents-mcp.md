# Agents and MCP decisions

## Review decisions — 2026-12-19

- An agent can edit a task with no owner, subject to the human-only rule.
- An agent can add a dependency to its task in Doing.
- A work log line from an agent marks the task as unread.

## M-01 — MCP over stdio, from the same binary

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `kartaro mcp` runs the MCP server on stdio. Each agent CLI starts its own process. No HTTP MCP endpoint in v1.
- **Reason**: All agent CLIs support stdio. No server process to keep alive.

## M-02 — Atomic claim, no expiry

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `next_task` claims a task in one `IMMEDIATE` transaction. The claim does not expire. Only a human releases a task of an agent that stopped (move to `todo`).
- **Reason**: Two agents never get the same task. A timer could give the task to a second agent while the first one still works.

## M-03 — `wait_for_decision` blocks

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `wait_for_decision(id, timeout_s)` blocks until the answer or the timeout. Default 120 s, range 1–300 s. It uses its own connection and checks `PRAGMA data_version` every 100 ms.
- **Reason**: The agent does not spend tokens on polling. The limit keeps the call under client timeouts.
- **Changed by**: M-13 (`timeout_s` 0 waits with no limit; the limit of the client is the responsibility of the agent), M-14 (the tool reads an answer again).

## M-04 — Compact text replies

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: Tools return short text, for example `api#12 [doing] P1 Fix login  tags:auth  owner:claude-code`. Not JSON.
- **Reason**: Fewer tokens for agents.
- **Changed by**: M-29 (each reply also has structured content).

## M-05 — Project from the git remote

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The server finds the project from the normalized git remote of its working directory. Fallback: `path:<repo root>`. A project can link many repos. Tools take an optional `project` argument.
- **Reason**: The agent does not need to know the project key. Clones in different folders map to the same project.

## M-06 — Agent name from `clientInfo.name`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The owner name of a claimed task is the `clientInfo.name` of the MCP handshake (for example `claude-code`).
- **Reason**: No extra configuration for each agent.

## M-07 — Structured questions; `ask_human` blocks

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `ask_human` takes 1–4 questions like the question tool of agent harnesses: optional header, text, 0–4 options with label and description, `multi_select`. The human can always type another answer. The call blocks until the answer, with a timeout (default 120 s, max 300 s). After a timeout the agent calls `wait_for_decision`. It replaces the old one-question format. Only the owner asks, in `doing`.
- **Reason**: Agents already know this question format. One call asks all questions and gets the answers, so the agent spends fewer tokens and round trips.
- **Changed by**: M-13 (`timeout_s` 0 waits with no limit).

## M-08 — `is:mine` and `owner:me` in the MCP server

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: In `list_tasks`, the MCP server replaces the tokens `is:mine` and `owner:me` with `owner:<agent name>` (`clientInfo.name`). `-is:mine` becomes `-owner:<agent name>`. The server replaces tokens only, not substrings. The service parser does not know the term; the error for `is:` cites `is:mine`. `get_task` and `update_task` do not change.
- **Reason**: An agent lists its own tasks without the project or the owner name in the query. The Service stays without knowledge of who asks.

## M-09 — `next_task` takes a query

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: `next_task` takes an optional `query` with the search syntax. The Service applies the filter before the claim rules. An invalid query gives an error and claims nothing. The no-task reply names the query: `no task ready in <key> for <query>`. `is:mine` and `owner:me` work in the query as in `list_tasks`.
- **Reason**: An agent claims only the work it can do, for example a tag or a priority.

## M-10 — MCP `update_comment` and `delete_comment`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The MCP server has `update_comment(id, comment_id, body)` and `delete_comment(id, comment_id)`. Each returns `<id> comment #<n> updated` or `deleted`. An agent changes only its own `note` comments. The comment lines of `get_task` start with `#<comment id>` and show `(edited)` after an edit.
- **Reason**: An agent corrects its progress notes without a new note. The comment ID is the target of the two tools.
- **Changed by**: M-30 (the two tools are removed; `get_task` still shows the ID and `(edited)`).

## M-11 — `wait_for_tasks`

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The MCP server has `wait_for_tasks(ids, timeout_s)`. The wait ends when all the target tasks change status (any change, not only done or closed) or at the timeout. There is no restriction: any agent waits on any task ID, without an owner or `waits_on` rule. The server reads the status of each task at the call, then polls the Service in a separate connection with `data_version` and 100 ms, as `wait_for_decision` does. The reply has one line per task: `api#7 doing→review` (status at the call → new status) or `api#7 timeout`. An ID that does not exist gives `api#99 not found` before the wait.
- **Reason**: An agent waits for another task to change status without a lock and without polling `list_tasks` itself.
- **Changed by**: M-13 (`timeout_s` 0 waits with no limit).

## M-12 — `focus`: the task dialog the human has open

- **Date**: 2026-12-19 · **Status**: Accepted
- **Decision**: The MCP server has `focus` with no arguments. It writes `focus\n` to `$KARTARO_HOME/gui.sock` and reads one reply line with a 2 s timeout. The GUI replies with the reference of the open task dialog, or an empty line when no task dialog is open (Settings, Help, New card, New project, or no dialog). A selected card without an open dialog does not count. The tool replies `the human is looking at <id>`, or `no card open` when the socket is absent, the GUI is closed or the reply is empty. The socket protocol is now request and reply for each connection.
- **Reason**: The human writes "what do you think?" in the chat without the task reference. The agent reads the open task dialog in one call.

## M-13 — `timeout_s` 0 waits with no limit

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `ask_human`, `wait_for_decision` and `wait_for_tasks` take `timeout_s` from 0 to 300 seconds; the default is 120. With `0`, the call waits with no limit. A value above 300 is 300. `Service::wait_for_decision(reference, None)` waits with no limit and still checks `PRAGMA data_version` every 100 ms. It changes M-03, M-07 and M-11.
- **Reason**: The user wants that an agent can wait for the human answer for an indefinite time. The limit of the client that calls the MCP server is the responsibility of the agent: when the client ends the call, the task stays in `awaiting_human` and the agent calls `wait_for_decision`.

## M-14 — `get_task` shows the answers; `wait_for_decision` reads an answer again

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: An `ANSWER` comment in `get_task` lists the value of each question, in the format of the reply of `ask_human` (`1. [Header] question → value`). `wait_for_decision` returns the answer at once when the human already answered, and its description tells the agent to use it after `ask_human` ended without the answer. The comment list and `decision()` use the same function (`answer_lines`). It changes M-03.
- **Reason**: The user wants that the agent reads the answers of a task again, without a new question. When the client of the agent ends the call of `ask_human`, the agent needs the answer in a second call.

## M-15 — The core validates the name of each agent

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `Actor::agent` accepts 1 to 64 bytes of letters, digits, `.`, `_` or `-`, without the spaces at the ends, with the case unchanged. `human` is reserved for the human, in any case (`HUMAN`). An empty MCP `clientInfo.name` stays `agent`. A bad name gives an error before the write.
- **Reason**: The name is a key in the `owner:` filter, in `[agent_prompts]` of `config.toml` and in the agent lists of Settings. A space or a quote in a name breaks these keys. An agent with the name of the human passes for the human.

## M-16 — A wait ends when the task leaves `awaiting_human`

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `ask_human` and `wait_for_decision` end with no answer when the human moves the task out of `awaiting_human`. The agent does not wait for the timeout.
- **Reason**: Before, the agent waited until the timeout for an answer that could not come. With `timeout_s` 0 (M-13) it waited with no limit.

## M-17 — `list_tasks` has the argument `limit`, 200 by default

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `list_tasks` has the argument `limit`, with the default 200. When the reply cuts the list, the last line is `... <N> more; add a query`.
- **Reason**: A full board gives a reply too long for the context of the agent.

## M-18 — `update_task` reads the attachment files before it takes the lock

- **Date**: 2026-12-20 · **Status**: Accepted
- **Decision**: `update_task` reads the attachment files before it takes the lock of the service. The other tools do not wait for the disk.
- **Reason**: A read of a large file holds the lock, and the other tools wait for it.

## M-19 — `wait_for_decision` ends at once when the task has no question

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: When the task is in `awaiting_human` with no `question` comment (the human moved the card without `ask_human`), `Service::wait_for_decision` gives `None` at once. `Service::decision` gives `None` when the task has no question comment. `Service::has_question` tells the MCP server whether a question comment exists. The MCP reply is `<id> has no question to answer`.
- **Reason**: Before, `decision` gave the error `<id> has no question`, and the wait failed instead of ending (M-16).

## M-20 — The owner agent can move a task out of `awaiting_human`

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The owner agent can move a task from `awaiting_human` to another status with `update_task`, for example to `doing` after `ask_human` stops on timeout. The open question stays without an answer.
- **Reason**: Decision of the human after a code review. The agent can continue the work when the human does not answer.

## M-21 — The agent sends the code of a task to review

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `update_task` has the argument `code`: `{"commits": [sha, ...]}`, `{"branch": "x", "base": "main"}` (`base` is required) or `{"none": true}`. The MCP server runs `git` in its own folder (the repo of the agent) before it takes the service lock, and saves a snapshot of the patch in the database as a new code round (1, 2, …). Old rounds stay. With `commits`, only those commits are in the round, also when the branch has other work. A round has at most 2 MB of patch. A binary file, a file with more than 5,000 changed lines, a lock file (`*.lock`, `*-lock.json`, `*-lock.yaml`, `go.sum`) and the files after the 2 MB cap keep only the name and the counts. In a project linked to a repo, an agent move to `review` needs a round sent after the last time the task left `review`, in the same call or before. `{"none": true}` skips the rule. A human move is free. `get_task` shows one line for each round and the line notes with `file:line`, but no patch text.
- **Reason**: Decision of the human (grill of 2026-12-21). A snapshot works after a rebase, a squash or a deleted worktree. The human must see the code of the task, not the whole branch.

## M-22 — The snapshot of a code round copies the images

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: `repo::snapshot` copies each image file of the round (a path with an `image/*` MIME type) to `files/`, the directory of the attachments (A-19). It copies one version only: the version in the last commit of the round. A deleted image gives the version before the first commit. The limit is 5 MB for one image and 20 MB for all the images of one round; an image past a limit stays "not shown". `CodeFile.image` has the file name in `files/`. The rounds before this decision have no copy: their images stay "not shown". No migration: the `files` column of `code_rounds` is JSON.
- **Reason**: Decision of the human (2026-12-21). The human wants to see the image of a commit in the task dialog. The GUI does not run git. A copy works after a rebase or a squash.

## M-23 — `review_task` gives the verdict of the reviewer agent

- **Date**: 2026-12-21 · **Status**: Accepted
- **Decision**: The tool `review_task(id, verdict, comment)` works only while a review run of the workflow is active on the card. The reviewer does not own the card. The tool has no line notes.
- **Reason**: An agent cannot change the card of another agent. The run gives this one right, for this one card. Agents have no line notes in the other tools.

## M-24 — `propose_plan` sends the draft of a plan

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The tool `propose_plan(plan, tasks)` sends the full draft in one call. `waits_on` has positions in the list. It works only while the plan is `planning` or `ready`.
- **Reason**: The cards have no ID before the approval. One call for the full draft keeps the draft complete, and a new call is a simple way to change it.

## M-25 — `get_plan` gives the review of the human

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The tool `get_plan(plan)` gives the draft with the changes and the comments of the human. `propose_plan` gets `was`, the old position of a task. The terminal gets only one line that tells the agent to call `get_plan`.
- **Reason**: A long text in a terminal can break the input of the agent CLI. With `was`, the page shows what changed also when the title is new.

## M-26 — The default prompts say what the next reader needs

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The default prompts give the work, its limits, the check and the report. The planner knows that a different agent does each task and sees only that task. The author commits only the files of the task and does not merge. The reviewer compares the code with the task, and asks for changes only when something must change before the merge.
- **Reason**: Request of the human (2026-12-22). The short prompts did not tell the planner who reads the cards, and did not tell the reviewer what to check. A human merges the code (P-34).
- **Changed by**: M-31 (shorter texts with the same rules).

## M-27 — The first task has the memory of the project

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The first `get_task` or `next_task` of each project in a connection ends with the memory. The tool `get_memory` reads it again, and `remember` suggests a note.
- **Reason**: An agent does not always call one more tool. The text in each reply would cost tokens each time. A planner reads no task, so its prompt says to call `get_memory`.

## M-28 — Stricter MCP input payloads

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: All MCP tool argument structs use `#[serde(deny_unknown_fields)]`. `heartbeat` and `log` rename `reference` to `id` (no alias). `create_task.status`, `update_task.status` and `review_task.verdict` use local schema enums (`backlog`/`todo`, the 6 statuses without `awaiting_human`, and `approve`/`changes`). The schema exposes the size and range limits from `kartaro-core` (`minItems`, `maxItems`, `minLength`, `maxLength`, `minimum`, `maximum`). `maxLength` counts characters and the core counts bytes, so the core gives the final error for text that is not ASCII. `priority` stays `Option<String>`, `code` stays a flat object, `timeout_s` above 300 stays clamped to 300 (M-13), and replies stay compact text (M-04).
- **Reason**: Agents get clear contracts and catch typos early, without breaking clients that reject `anyOf` or changing the reply format.

## M-29 — Structured content together with the text

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: Each of the 20 tools declares an `outputSchema` and returns `structuredContent`. `content` keeps the compact text of M-04, not a copy of the JSON. The two have the same data, also the memory and the instructions. The JSON leaves out empty fields. Its times are ISO 8601 in UTC; the text keeps the ages. The schemas have no `anyOf`, `oneOf` or `null`, and no `uint` formats, because Claude Code warns about them. An error has only a text. The types are in `crates/mcp/src/output.rs`, separate from the JSON of `kartaro export`.
- **Reason**: Decision of the human (2026-12-22). A script of an agent (code mode) can read fields and does not parse text. Claude Code shows only `structuredContent` to the model, and Codex 0.179.0 gives the two (tests with the real CLIs). Public reports say that Gemini CLI shows only the text. So each one must be complete. A script can compare times, but not ages.
- **Cost**: The JSON is longer than the text. With the test data, `list_tasks` with 50 tasks has 3.7 KB of text and 6.0 KB of JSON (1.6 times), and a small full task has 198 and 403 bytes. The reply of `tools/list` goes from 17 KB to 42 KB because of the output schemas.

## M-30 — Fewer tools and small schemas

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The MCP server has 16 tools. `heartbeat`, `update_comment`, `delete_comment` and `delete_attachment` are removed, with no alias. The rules stay in `Service`. `crates/mcp/src/schema.rs` removes from each schema what does not help the model: `$schema`, number formats, defaults, `null` for an optional field, the descriptions of shared types, and text limits above 1000 characters. The server still accepts `null`, and the core still checks the limits. The descriptions do not repeat the server instructions. A test keeps the descriptions and the input schemas under 11,000 bytes.
- **Reason**: Request of the human (2026-12-22). Each session of an agent pays for the tools. The descriptions and the input schemas go from 16.2 KB to 9.6 KB, about 4,000 to 2,400 tokens. A write of the owner, also with `log`, renews the lease. An agent corrects a comment with a new comment. An agent could delete a file of the human.

## M-31 — Shorter default prompts

- **Date**: 2026-12-22 · **Status**: Accepted
- **Decision**: The nine default prompts keep each rule of M-26 with fewer words: 5,177 characters before, 4,682 now. A prompt does not explain what the tool descriptions say, for example what a note of `remember` is. A prompt that the user changed does not change.
- **Reason**: Request of the human (2026-12-22). Each run of an agent pays for its prompt.

## M-32 — The reviewer gets the notes of the other reviews

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: `get_task` of a card with a `review` run that works ends with the review notes of the other cards: the last 30 days, at most 20 notes, 200 characters for each note, 4 KiB together. It also lists the suggestions for the memory that wait or that the human discarded. The instruction is in the reply, not in the default prompt.
- **Reason**: P-65. A user who changed the prompt of the reviewer gets the function too. The other agents pay no tokens for it.
- **Consequence**: Kartaro does not know which agent calls (M-23), so another agent that reads the card during the review sees the notes too.

## M-33 — The review prompt says what `changes` does

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The default review prompt says that the verdict `changes` sends the card back to `todo` for the author when the project permits it, else the card stays in `review` for the human. It also says that `review_task` does the move and that the reviewer does not move the card with `update_task`. The rule in `Service::review_task` does not change. This is a request of the human and an exception to M-31: the prompt repeats what the tool description of `review_task` says.
- **Reason**: The human wants the reviewer to see the effect of `changes` in its prompt. A prompt that the user changed does not change (M-31).

## M-34 — The prompts of the author end with the move to `review`

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The last paragraph of the default prompts `task`, `work` and `changes` says that the agent must move the card to `review` with `update_task`, that the work is not complete while the card is in `doing`, and that the agent tries again when the move fails. `task` also names `ask_human`, the tests and the commit. `continue` ends with the move for the author and `review_task` for the reviewer. `continue` and `plan_continue` name the last message with the full instructions, not the first message of the conversation. This is an exception to M-31: the prompts are longer.
- **Reason**: Request of the human (2026-12-23). The move was in the middle of the text, and `task` did not have it. A `changes` run can continue the conversation of the author (P-61), so the first message can be the prompt of `work`. A prompt that the user changed does not change (M-31).

## M-35 — The description of `get_task` names its argument

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: The tool description of `get_task` says that the argument is `id`, shows the call `{"id": "api#12"}`, and says that there is no `task` argument. The description of the `id` parameter says the same. A call with a wrong argument name stays an error. There is no serde alias. The default prompts do not change (M-31).
- **Reason**: Agents of the workflow pass `task` instead of `id`, and each call fails with `unknown field \`task\``. Request of the human (2026-12-23).
- **Changed by**: M-38 (`task` is an alias of `id`).

## M-36 — The question tools of a conversation

- **Date**: 2026-12-23 · **Status**: Accepted
- **Decision**: `ask_in_chat` and `wait_for_chat_answer` show only in a server for one ACP conversation: `kartaro mcp --talk <id>`, or `KARTARO_TALK` for Pi. The other servers do not change.
- **Reason**: The number of the conversation in the command tells which conversation asks. Not all the agents pass their variables to an MCP server. An agent must not see the same tool two times (P-83), and the other sessions must not pay for tools that they cannot use (M-30).
- **Consequence**: The server instructions are different for each type of server, so `get_info` is written by hand.

## M-37 — The prompts show the call of `get_task` and the moves of the card

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The default prompts of a card show the full call: `get_task {"id": "api#12"}`. The default prompts of the workflow have the field `{moves}`. Kartaro fills it at the start of each run with the moves that the agent can do and their results, with the settings of the project at that time. This is an exception to M-31 and changes the text of M-33.
- **Reason**: Request of the human (2026-12-24). Agents still pass `task` in place of `id`. The old text said "when the project permits it", so the agent did not know what its project permits.
- **Consequence**: A prompt that the user changed does not change (M-31). It gets the moves when the user adds `{moves}`. "Run agent" does not fill the field, because it has no run of the workflow.

## M-38 — `task` is an alias of `id`

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: The tools that take the `id` of a card also accept it as `task`: `get_task`, `log`, `update_task`, `review_task`, `ask_human` and `wait_for_decision`. The schemas, the descriptions and the prompts name only `id`. A call with the two names is an error. This changes M-35.
- **Reason**: Request of the human (2026-12-24). Agents still pass `task`, and each wrong call costs one more turn.
- **Consequence**: A client that checks the arguments with the schema before the call can still refuse `task`.

## M-39 — The number of a question in a conversation is optional

- **Date**: 2026-12-24 · **Status**: Accepted
- **Decision**: `wait_for_chat_answer` without `question` waits for the last question of the conversation. `wait_for_tasks` gives an error when the human deletes one of its tasks.
- **Reason**: A client that ends `ask_in_chat` before the reply does not know the number. A deleted task never changes its status, so the wait had no end.
- **Consequence**: The schema of `wait_for_chat_answer` has no required argument.

## M-40 — `start_plan` opens a plan, and each operation has one tool

- **Date**: 2026-12-25 · **Status**: Accepted
- **Decision**: `start_plan` takes only the goal. It gives the plan number and the text of the prompt "Plan". The draft always goes through `propose_plan` with a number. Only a conversation of a project has `start_plan`. The server `kartaro-chat` has the question tools only for an agent that asks with them, so Claude Code and Command Code get only `start_plan`.
- **Reason**: An agent with two tools for one operation can select the wrong one. A `propose_plan` with an optional number can create a second plan when the agent forgets the number.
- **Consequence**: A new plan needs two calls. A test compares the exact tools of each type of conversation.

## M-41 — The MCP of an agent in the sandbox runs outside it

2026-12-25. Accepted.

`kartaro sandbox-exec` starts `kartaro mcp-serve` outside the sandbox. `kartaro mcp` inside only relays stdio to its Unix socket, so the sandbox needs no write access to the database. The folder, so the project, and the ACP conversation come from the start of the agent (`Policy::talk`). The server opens no path that the client sends: the relay reads the attachments in the sandbox and sends their bytes. When `KARTARO_HOME` in the sandbox is not the data folder of the server, `kartaro mcp` does not use the socket, so a test there does not change the real board. Linux puts the socket in the new `/dev` of the sandbox, where no other user can write; other sandboxes do not see it. macOS has one `/tmp`, so the profile denies the sockets `kartaro-mcp-*` except its own.

## M-42 — The agent in a sandbox uses only its project

2026-12-25. Accepted.

`Policy::project` gives the project of the agent to `kartaro mcp-serve`, which calls `Service::restrict`. The limit is in a temporary table of the connection, and the functions of `Service` that find a project, a card or a plan read it. So a new tool that uses them has the limit too. A test of the MCP server fails until a new tool has a line in it. Without a project in the policy, the server takes the project of the folder, and it refuses the connection when there is none.

## M-43 — The sandbox hides the data folder

2026-12-25. Accepted.

`Policy::private` is the data folder. It has the database, the commands, the scripts and the GUI socket, which run or are read outside the sandbox. The agent sees only its worktree there. The attachments were paths in this folder, so the MCP server outside copies each one that a reply names to its own folder. A bind of the files at the start does not show a file that the human adds during the run. `mcp-serve` gets the hidden folder as `KARTARO_HOME`, so it uses the same database also when the start lost the variable.

## M-44 — A member of a team has one tool for its memory

2026-12-26. Accepted.

`my_memory` reads, adds, changes and deletes the notes of the member, with one optional argument for each change. One tool keeps the schema small (M-30). The server reads `KARTARO_MEMBER` at its start, as `KARTARO_TALK`, and has the tool only for a member that is not archived. So the tools of an agent with no member do not change, and an agent cannot select a member.

## M-45 — Each code round has all the commits of the task

2026-12-29. Accepted.

The task dialog and the merge use the latest code round. An agent that sent only its new commits hid the commits of the earlier rounds. The MCP instructions and the `commits` argument now tell the agent to send all the commits of the task each time. `Service` does not check this: after a rebase or amend, the old SHAs are not a reliable reference.
