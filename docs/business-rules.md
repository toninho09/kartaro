# Business rules

All rules of the board in one file. Each rule has its error text.
The paths are in `crates/core/src/`, unless they start with `crates/`.

## Tasks

1. **Claim** (`next_task`). Select `todo` tasks with no owner, not human-only, not waiting, with no active run.
   Order: priority (no priority = P2), then position. One `IMMEDIATE` transaction; it sets `lease_at`.
   A paused project gives `project '<key>' is paused by the human; no task`.
   Only a human releases a stopped agent (move to `todo`).
2. **Question** (`ask_human`). Only the owner asks, task in `doing`.
   One call asks 1–4 questions with 0–4 options. The task goes to `awaiting_human`; the owner stays.
   Only `ask_human` sets `awaiting_human`; if the owner moves out, the question stays unanswered.
3. **Answer** (`answer`). Only the human answers. One item per question: selected label(s) or "other" text.
   The answer moves the task to `doing` with the same owner; with no waiter, to `todo`.
4. **Finish**. With `agents_can_finish = false` (the default), only a human moves to `done` or `closed`:
   `agents cannot finish tasks in project '<key>'; use status review`.
5. **Create**. Agents create only in `backlog` or `todo`: `agents create tasks only in backlog or todo`.
   `created_by` keeps the creator.
6. **Dependencies** (`waits_on`). A task waits while a dependency, a subtask, or a plan that its plan waits for is not finished.
   `next_task` skips waiting tasks; an agent cannot move one to `doing`.
   No cycles: `<id> already waits on <id>`; through a plan: `... through plan <n>: <ids>`.
7. **Events**. Every write records an event in the same transaction.
9. **Comments**. Only `note` comments change: `question and answer comments cannot be changed`.
   A human edits any note; an agent only its own. Limit 16 KiB.
10. **Task history**. `update_task` records one `task_changes` row per changed field.
11. **Steps**. One checklist, set as a whole. At most 500: `a task has at most 500 steps`. Not in the history (A-14).
12. **Lease**. `lease_at` renews on each write of the owner agent. `heartbeat` is owner-only.
    Expired after 7200 s: only a warning on a card in `doing`.
13. **Work log**. Append-only lines with author. One transaction; an owner line renews the lease.
14. **WIP limit**. Counts all cards in `doing`; 0 = none. Only a human sets it: `agents cannot change the WIP limit`.
    At the limit `next_task` gives `project '<key>' is at its WIP limit (<doing>/<limit>)`.
15. **Attachments**. Stored in `files/` next to the database; any type, up to 10 MB.
    Delete by any actor. An update with attachments commits task and files in one transaction.
16. **Code review**. A `code` round keeps author, branch/base or commits, files and patches.
    An agent move to `review` needs a new round: `<id> needs code: send code with commits, or branch and base, or none: true`.
    Notes are open or resolved; only the owner resolves, only the human opens again.
17. **Check commands**. An ordered list, each with a time limit of 1–3600 s; mode `sequential` or `parallel`; on failure `stop` or `run-all`.
    Only a human sets them: `agents cannot change the check command`.
    A new or changed list invalidates the passed checks of unfinished cards.
    After the move to `review` the dispatcher runs the check.
    A failure sends the card to `todo`; after 3 failures: `check failed 3 times; move the card to start again`.
18. **Subtasks**. One level. A parent waits while a subtask is not finished.
    Only the owner and an active reviewer add a subtask to a foreign card.

Other rules: `<id> belongs to <owner>`; `<id> is for humans only`; `agents cannot delete tasks; use status archived or review`;
`title cannot be empty`; `nothing to change`; limits 16 KiB title/description/comments, 64 bytes per tag.
A linked repository keeps its local folder (A-21).

## Projects

8. **Projects**. An archived project leaves the lists; new tasks give `project '<key>' is archived`.
   An archive with open questions, reviews or runs needs a confirmation.
   `delete_project` with tasks: `project '<key>' has tasks; delete the tasks first`.
   A paused project gives no new task. Icon, color and instructions are human-only.
22. **Memory of a project**. Short notes that every agent reads. An agent suggests with `remember`;
   only the human accepts, changes or deletes. Errors: `a note has at most 1000 characters`;
   `the memory has this note already`; `the memory is full (8 KiB); delete or shorten a note`;
   `only the human can change the memory; suggest a note`.
23. **Schedules**. Create a card or run a headless agent.
   Times: one time, days of the week, 1–8760 hours from a human start, or cron.
   More than 5 minutes late: once with `catch_up`, else `skipped`; an overlap starts again only with `overlap`.
   Only a human changes them: `agents cannot change the schedules`.
24. **Storage**. `clean_up` (human only) deletes old archived cards, unused files, and old run files.
   Keeps the last 5000 events; the service log limits its own size (A-29); backups keep cards 7 days (A-34).
25. **While you were away**. `digest` lists finished cards moved by agents or the queue, failures, and cost.
26. **Git server**. GitHub or GitLab through `gh api`/`glab api`; no token saved. Only the human changes the settings.
   Issues: one copy card in `backlog`, no synchronization.
27. **First commit**. A new project can start a folder with no git or no commits.
   `start` runs `git init` and one commit only after the user confirms. It fails unchanged on a bad folder.
28. **Sandbox** (A-38, A-39). Off by default; only a human changes it. It wraps every agent, check and setup command (A-41).
   The MCP server of the agent is limited to its project: `this agent can only use the project <key>` (M-42).
   On macOS, Codex uses its own sandbox (A-45). No sandbox, no start.
   Paths are absolute or `~`, no `..`, never `/` or above the home.
   Secrets are hidden; the human can allow one; the human can block programs (A-44).
29. **External alerts**. Off by default. Destinations: `command`, `telegram`, `slack`, `ntfy`; each mutes events on its own.
   The command gets the alert only in `KARTARO_ALERT_*` variables. Tokens live in `secrets.toml`.
   The queue holds one alert per event key; 3 attempts, 1 minute apart.
30. **Team**. A member is an agent preset of one project: name (max 40), "when to use" (200), guideline (8 KiB).
   Only the human changes it: `only the human can change the team`.
   The archive removes all uses in the same transaction; the runs keep the member.
   Member memory: the agent of that member writes all notes of the list.

## Workflow

19. **Workflow**. Three rules per project: `work`, `changes`, `review`; each is on or off with an agent, a mode and a prompt.
   All are off by default.
   Reviewers: 8 at most; `review` is the first (ID 0); `review_order` is `sequence` (default) or `parallel`.
   A card can have its own reviewer choice: two empty lists = no reviewer.
   **Autonomy**: Off, Assisted or Automatic, a preset; only a human selects it. "Off" stops only workflow starts.
   **Automatic approval**: the `approve` that completes a round finishes the card: own branch → merge queue, no branch → `done`.
   One approval counts, the last; used once.
   **Queue causes**: paused project; no folder; waiting; run limit; budget; usage limit; no free slot; WIP limit;
   missing merge; open terminal of the author.
   **Next card**: priority, then open dependents, then `review`, `changes`, `work`, then board order.
   **Run states**: `starting`, `running`, `waiting`, `queued`, `done`, `failed` (one automatic retry), `cancelled`.
   **Automatic retry**: a failed headless workflow run goes to `queued` once and continues its saved conversation.
   **Budget**: card and day limits in cost and tokens; at a limit no new automatic run starts.
   **Usage limit**: the run restarts 1 minute after the CLI reset, in the same conversation.
   **Reserve agent**: at a usage limit the reserve agent continues the same run: same folder, branch and log.
   **Escalation agent**: after `escalation_rounds` `changes` rounds, the next `changes` runs use it
   until a human moves the card. It starts a new conversation; it cannot be a member.
   **Quiet and time limit**: no write for `quiet_minutes` (15) gives one mark; `max_minutes` (120) fails the run.
   **Conflicts**: a strong warning is a git conflict, a weak one is the same file.
   **Conversations**: a restart continues the known conversation; "Start over" makes a new one.
   `keep_conversation` continues the author conversation on a return from review, never the reviewer.
   **Agent of a card**: card choice, then "Agents by card" (tag and priority, first match), then the rule.
   **Member context**: a new conversation of a member starts with its name, guideline and notes.
   **Defaults**: empty agent → default agent → first visible CLI; empty model/effort → CLI defaults.
   **ACP**: `/command` goes alone with no context; `@path` mentions become `resource_link` blocks.
   Agent questions stay in the conversation; task decisions use `ask_human`.
   **Chats of a project**: only ACP agents; newest first; unread after an unseen answer;
   the process closes 1 hour after the last answer. The agent starts a plan only when the human asks.
   **Skip permissions**: per CLI in `config.toml`, off by default; only a human changes it.
   **Usage**: tokens and cost are read from the CLI files when the process ends.
   **Worktrees**: folder `worktrees/<key>-<number>`, branch `kartaro/<key>-<number>` from the base branch.
   A shared-branch plan card starts at the plan branch, which the dispatcher updates from the base.
   Setup command, once per worktree; failure: `setup failed (exit <code>, <n> s)`.
   **Timeline**: phases from `task_changes`: `doing`, `awaiting_human`, `review`; delivered at `done`.
   **Review**: `review_task` needs an active review run: `<id> has no active review run`.
   `changes` goes to `todo` when the rule is on and rounds remain.
   A conflict before the first run of a round returns the card to `todo`.
   **Concurrency**: `max_parallel` 1–16, `max_runs` 1–100, `review_rounds` 0–20.
   **Final review of a shared-branch plan**: one review card when all cards are finished; all required reviewers approve.
   After `review_rounds` changes verdicts the plan waits for the human.

## Code: merge, plans, requests

20. **Merge of a card**. A human merges a card in `review`: target and type; a conflict changes nothing.
   Git refuses to replace a local change in the folder of the target (A-32). Kartaro does not push.
   The check runs on the merged code first; a failure stops the merge; the human can merge anyway.
   **Merge queue**: one merge at a time per project; a conflict or failed check sends the card to `todo`.
   **Merge of a plan**: a one-agent plan has one branch; the approval of a card does not merge
   (`the code of <id> merges with its plan`); the plan merges when all cards are finished.
   A shared-branch plan has one branch; its cards merge into it with a merge commit.
   **Revert of a card**: only a human, only the last Kartaro merge of a card in `done`:
   one revert commit, the old branch is renamed, the card goes to `backlog`. `agents cannot revert a card`.
   **Revert of a plan**: one agent or a shared branch, all cards finished: one commit reverts the merges.
21. **Plans**. The human gives a goal; an agent drafts the cards.
   States `planning`, `ready`, `approved`, `discarded`, `failed`. 1–50 cards (`a plan has 1 to 50 tasks`);
   the approval creates all cards and dependencies in one transaction.
   Only the human changes, approves, discards, archives: `only the human can start, change, approve, discard or archive a plan`.
   "Ask for changes" sends the human changes to the planner.
   The archive moves all cards to `archived`; unarchive brings back only the plan.
   A proposal touches only cards that did not start; only the human approves or refuses. The plan budget is human-only.
   **Draft review**: one reviewer; the automatic loop (off by default) runs `review_plan` and `revise_draft`.
   Only the planner asks with `ask_human` and `plan`.
</content>
