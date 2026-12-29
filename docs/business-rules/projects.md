# Business rules: Projects

Index: [business-rules.md](../business-rules.md).

## 8. Projects

- `create_project_with` creates a project with its link and its autonomy (P-84, rule 19) in one transaction. An error creates nothing.
- An archived project is not in `list_projects` (Service and MCP) and not in the project switcher. Its tasks stay in the database.
- `next_task` and task lists without a project ignore the tasks of archived projects. A list of the project itself (`list_tasks` with its project) still returns its tasks.
- `resolve_project` still returns an archived project.
- A new task in an archived project gives: `project '<key>' is archived`.
- `delete_project` needs `force = true` when the project has tasks: `project '<key>' has tasks; delete the tasks first`. A delete stops the agents that work on the project (P-96). Agents cannot delete projects: `agents cannot delete projects`. Delete removes the repositories and the tasks (`ON DELETE CASCADE`) and the files of their attachments and of the copies of their code images.
- A paused project gives no new task to the agents (P-14). Only a human pauses or resumes: an agent gives `agents cannot pause or resume a project`. `set_paused` records the event `project.paused`.
- `set_project_icon` accepts a name of `PROJECT_ICONS` or an empty string (G-59). Another name gives `unknown project icon '<name>'`. The event is `project.updated`.
- `set_project_color` accepts a value of `PROJECT_COLORS` or an empty string (G-62). Another value gives `unknown project color '<color>'`. The event is `project.updated`.
- `set_project_instructions` saves the instructions of the project that the prompts of the agents get (P-69). The text is trimmed; an empty text removes them. Only a human can change them: an agent gives `agents cannot change the project instructions`. A text of more than 8 KiB (8192 bytes) after the trim gives `the project instructions are larger than 8 KiB`. The event is `project.updated`.

## 22. Memory of a project

The memory is a list of short notes that each agent of the project reads (P-43). `crates/core/src/service_memory.rs` has the rules.

- An agent suggests a note with `remember`. The note waits for the human, and no agent sees it. The human accepts it, changes it or discards it.
- A note of the human is in the memory at once. Only the human changes or deletes a note.
- The first task of a project that an agent reads in a connection ends with the memory. `get_memory` reads it again.
- "Save to memory" on a line note of a review makes a note of the human. A long text loses its end (P-65).
- A discarded suggestion stays in the database (`discarded_at`) and shows nowhere. An agent that suggests the same text gets: `the human discarded this note; do not suggest it again`.
- `review_history(reference)` gives the reviewer the notes of the other cards of the project: line notes and comments that start with `Review: changes`, from the last 30 days (P-65, M-32). It gives nothing when no `review` run works on the card.
- "Save to memory" on an answered question makes a note from the question and the answer.
- The suggestions of an archived project do not show.

| Cause | Error text |
|---|---|
| The text is empty | `the note is empty` |
| The text is too long | `a note has at most 1000 characters` |
| The project has a note with the same text | `the memory has this note already` |
| 20 suggestions wait | `20 notes wait for the human; do not suggest more now` |
| The accepted notes are larger than 8 KiB | `the memory is full (8 KiB); delete or shorten a note` |
| An agent changes or deletes a note | `only the human can change the memory; suggest a note` |

## 23. Schedules of a project

A schedule creates a card or runs an agent at set times (P-47). `crates/core/src/schedule.rs` has the types and the times. `crates/core/src/service_schedule.rs` has the rules. Only a human changes, starts or stops a schedule: `agents cannot change the schedules`.

**Action**
- Card: a title, a description, tags, a priority, an agent, and `todo` or `backlog`. The workflow then handles the card as any other card.
- Agent: a prompt and an agent (empty = the default agent). The agent is headless or works in a conversation (P-80), has no card and works in the folder of the project. `{project_instructions}` in the prompt becomes the instructions of the project when the agent starts (P-69). The other fields, for example `{ref}`, stay as text. The database keeps the field. When the prompt is empty after this, the start fails: `the prompt cannot be empty`.

**Time**, in the time zone of the machine:
- One time. The schedule then goes off. A new time turns it on again.
- Days of the week and a time.
- Each 1 to 8760 hours, from a start that the human selects (P-48). The times count from this start: a late start, or "Run now", does not move them. The start can be in the past. The hours are real hours: when the clocks change, the time of day moves.
- A cron expression with 5 fields: minute, hour, day of the month, month, day of the week (0 and 7 = Sunday). A field has `*`, numbers, `1-5`, `*/15` or a list. With a limit in both day fields, one match is sufficient. An expression with no date in the next 5 years is an error.

A local time that does not exist (daylight saving time) moves forward. A local time that occurs two times starts one time.

**Start**
- The dispatcher of the board and of `kartaro work` starts the schedules. When neither runs, nothing starts.
- `fire_due` checks the time and saves the next time in one transaction. Two processes cannot start the same time.
- More than 5 minutes late: with "Start late" (`catch_up`), the schedule starts one time, for all the missed times. Without it, the start is `skipped`.
- A card of an earlier start is not in `done` or `archived`, or the last agent still works: the start is `skipped`, unless the schedule permits an overlap (`overlap`). A deleted card counts as finished. A second agent of the same schedule does not go in the queue.
- "Run now" also works when the schedule is off. It does not change the next time. It gives an error when the last card or agent is not finished and `overlap` is off.
- A paused project gets cards, but starts no agents. After the pause, the rule for a late start applies. An archived project starts nothing.

**Agents**: an agent of a schedule uses a slot of the workflow (rule 19, "Concurrency"), and starts before the cards. It does not need a rule of the workflow. The exit code 0 is `done`, and another end is `failed`. A failed agent does not start again alone. When the human stops an agent, its slot is free after the end of its process (P-101).

**Usage limit** (P-56, P-95): a start waits in the queue while its agent is at its usage limit. With a reserve agent of the member (P-145) or in the workflow of the project, the reserve agent does the work. An agent that reaches its limit during its work fails. When the reserve agent can start, the same run goes back to the queue and the reserve agent continues it in the same folder, with a new conversation. Its prompt tells it to look at the work that is done. The history shows the agent that did the end of the work. The mode is the mode of the schedule. In place of a conversation, the reserve agent uses its own default: a conversation or headless.

**History**: each schedule keeps its last 50 starts, and the starts whose card is open. A deleted schedule loses its history. Its cards stay. A schedule with an agent at work cannot be deleted.

## 24. Storage

`clean_up(actor, days)` deletes old content (P-53). Only the human can do it: `agents cannot clean up`. `cleanup_preview(days)` gives the same numbers and deletes nothing.

- **Cards**: the cards in `archived` for more than `days` days, in all the projects, with their subtasks, comments, code rounds and files. A card stays when a subtask is not old or not archived, when a run is active, when its worktree exists, when its merged branch waits for the delete, or when its parent or a card that waits on it is not finished.
- **Files**: the files in `files/` that no card uses, and the scripts, logs, locks and conversation events in `runs/` of the agents that ended. A file that changed in the last hour stays. The files of a conversation of a project stay until the human deletes the conversation (P-89).
- **Events**: the last 5,000 stay. Then `VACUUM` gives the space of the database back.
- The costs of a project stay (P-52). The deleted cards stay in the daily backups for up to 7 days, and in the last 3 copies from before an update (A-34). The files of the attachments are in no backup.

**Limit**: `storage_limit_mb` in `config.toml`. When the data folder is larger, the board shows a message at its start and each day. It deletes nothing. The worktrees do not count: the cleanup cannot remove them. The service log counts, and it limits its own size (A-29).

## 25. While you were away

`digest(since, until)` in `crates/core/src/service_digest.rs` gives the work in a time range (P-68), in the projects that are not archived.

- **Finished**: the cards in `done` whose last move is by an agent or by the merge queue.
- **Failed**: the runs and the agents of the schedules that are still failed, and the cards in `todo` that the merge queue sent back.
- **To review**: the cards in `review` that an agent moved there.
- **Cost**: the conversations that started in the range.
- The moves of the human are not in the digest. The GUI selects the range: an absence is 30 minutes or more.

## 26. Git server of a project

`crates/core/src/forge.rs` talks with GitHub and GitLab, also on the server of a company (P-90). `service_forge.rs` has the rules.

- Kartaro calls `gh api` or `glab api`. The CLI has the login, so Kartaro saves no token. `glab` gets the host in `GITLAB_HOST`, because its option `--hostname` refuses a port.
- Only the human changes the settings: `projects.forge`. The host and the path come from the git remote when they are empty. The kind is known for `github.com` and `gitlab.com`; for another host the human selects it.
- The host of the API can be different from the host of SSH, and it can have a port. The path can have subgroups. A GitLab in a subfolder of a URL does not work.
- The branch on the server has a template with `{number}` and an optional `{key}`, for example `feature/{key}-{number}`.
- A change between the local merge and the requests clears the merge queue and the automatic approvals of the project.

**Issues** (P-91). The human selects open issues and Kartaro makes one card for each, in `backlog`.

- The card has the title, the link, the text and the labels as tags. A text that is too long is cut, and the human sees it.
- The text of an issue comes from other people. The card tells the agent that it is external content.
- The card is a copy. A later change of the issue does not change it. The same issue cannot make two cards in a project.
- Kartaro does not close the issue. The server does it when the request merges into the default branch.

## 27. First commit of a folder

`crates/core/src/first_commit.rs` has the rules (P-106). The dialog of a new project uses them.

- `folder_state` gives `NoRepository`, `NoCommits` or `Ready`. A subfolder of a repository with commits is `Ready`. When git is not installed, the error is `git is not installed; install git and try again`.
- `preview` gives the root that gets the commit, its files and the alerts. It obeys `.gitignore`. It does not make `.git` and does not change the index. In a repository with no commits, the root is the root of the repository and the list also has the files of the index.
- `start` gets the list that the user confirmed. It runs `git init` when there is no repository, and makes the commit `Initial commit`. With no files, the commit is empty. A file of the index is committed as the index has it.
- `preview` and `start` fail and change nothing when: the repository has commits; the root is the home of the user or the root of a disk (real paths); another repository is in the folder and `.gitignore` does not ignore it. The error gives the path of the inner repository.
- `start` also fails with no change when git has no name or email of the user, or when the list of files is not the confirmed list.
- When the commit fails after `git init`, nothing is deleted. The folder is then `NoCommits`, and the user can try again.
- Alerts do not stop the commit: a possible secret (`.env`, `.env.*` but not `.env.example`, `.env.sample` and `.env.template`, `*.pem`, `*.key`, `id_rsa`, `id_ed25519`), a file larger than 10 MB, and one alert with the number of files for each `node_modules` or `target` folder. The files in these folders get no other alert.

## 28. Sandbox of a project

- A project has a sandbox choice, off by default (A-38). Only a human changes it and its path lists. No MCP tool changes them.
- With the choice on, the sandbox is for each agent that Kartaro starts in the project: workflow, "Run agent", plans, schedules, conversations, reviewer and "Continue", in all the run modes (A-39). A terminal that the human opens as a shell is not in it. The check command and the setup command also run in a sandbox (rule 17).
- Each start reads the choice. A change applies to the next start. An agent that runs does not change.
- When the sandbox cannot start (for example no `bwrap`, or Windows), the agent does not start. The run fails with the reason, or the GUI shows it.
- The agent cannot read or change the data folder of Kartaro, except the worktree of its run (M-43). It reads the attachments of the cards of its project through copies that the MCP server gives. The `kartaro` commands do not work in the sandbox: the agent uses the MCP tools.
- The MCP server of an agent in the sandbox is limited to the project of the agent (M-42). Each read and write of another project fails with `this agent can only use the project <key>`. An agent with no sandbox and the other connections keep their access.
- "Skip permissions" does not depend on the sandbox. On macOS, Codex uses its own sandbox with the rules of the project (A-45). There, the sandbox stays on with "Skip permissions", and Codex does not ask for approval, also without it.
- The human can add writable folders and hidden paths. A path is absolute or starts with `~`, and has no `..`.
- A writable folder cannot be `/`, the home or a folder above the home, also through a link.
- The default secrets are hidden (`sandbox::SECRETS`). The human can allow one, for example `~/.ssh` for a push. Kartaro keeps this exception. To hide the secret again removes it.
- The human can block programs (A-44). An entry is a path, or one name with no spaces. Each start searches a name in all the folders of `PATH`. The agent cannot read or run the files that it finds. A program that does not exist at the start is not blocked.

## 29. External alerts

The core has the settings, the send of one alert (`crates/core/src/alert.rs`), the queue (`service_alert.rs`) and the process that sends (`dispatch/alerts.rs`).

- The alerts are off by default: no destination is ready (P-108, P-118). A destination is `command`, `telegram`, `slack` or `ntfy`. `architecture.md` says when each one is ready. 
- The events are `question`, `review`, `agent_waiting`, `agent_failed`, `card_stopped`, `merge_failed`, `plan_ready`, `plan_change`, `plan_failed`, `schedule_failed`, `day_budget`, `plan_budget` and `usage_limit`. All are on. Each destination has its own `muted` list, which turns off an event for it; `[alerts] muted` is for the command. `[alerts] command_off` turns the command off and keeps its text (G-180). It is independent of the local notifications. `when` and `delay_minutes` apply to all destinations.
- The command runs with the shell of the platform in the data folder. The time limit is 30 s, and then the whole process tree ends.
- The command gets the alert only in variables: `KARTARO_ALERT_KIND`, `_PROJECT`, `_CARD` (empty with no card), `_TITLE`, `_BODY`, `_TEXT` (title, new line, body) and `_SLACK` (`{"text": ...}` with `&`, `<` and `>` escaped). Each value has no NUL and a maximum of 1000 characters. The text passes through the service that the user selects.
- A failure gives only `exit code N`, `timed out` or `no exit code`, also in the service log. The command and its output can have tokens. The command is plain text in `config.toml`.

Telegram (`integrations/telegram.rs`, P-119):

- To connect, `Bot::link` checks the token with `getMe` and makes a random code and the link `https://t.me/<bot>?start=<code>`. `Bot::wait_chat` reads `getUpdates` until a message `/start <code>` comes (in a group also `/start@<bot> <code>`) and returns the ID and the name of its chat. It accepts only this code. It waits 5 minutes at most, and the caller can cancel it.
- A message is the title in bold, the text and the card, or the project with no card. It is HTML with `&`, `<` and `>` escaped. The title and the text have 1000 characters together, below the 4096 of Telegram.
- The errors say: the token is not valid, the bot is blocked or not in the chat, the chat does not exist, Telegram refuses the request, another program or a webhook reads the updates of the bot (409). No error has the token, a URL or a text of the service.
- A send with status 400, 401, 403 or 404 has no other attempt. A status 429 waits the time that Telegram gives.

Slack (`integrations/slack.rs`, P-120):

- Webhook mode: `save_webhook` accepts only an address that starts with `https://hooks.slack.com/`. A send is a POST to it.
- Bot mode: `Bot::workspace` checks the token with `auth.test` and gives the name of the workspace. `Bot::channels` reads all the pages of `conversations.list` (50 pages of 200 at most) and gives the channels that are not archived, by name. The private channels come only when the token has `groups:read`. A send is `chat.postMessage`.
- The two ways send the same message: a block for the title, one for the text, one for the card or the project, and a plain `text` for the system notification. `&`, `<` and `>` are escaped and the blocks are `verbatim`, so a card text cannot mention `@channel`. The title and the text have 1000 characters together, and a block has 3000 at most.
- A reply with status 200 and `ok: false` is an error. The errors say: the token is not valid or was revoked, a scope is missing (and which one), the bot is not in the channel, the channel is archived or does not exist, the webhook was removed. They have no other attempt, the same as each refusal of Slack. A status 429 waits `Retry-After`. No error has the token, the webhook or a text of the service.

ntfy (`integrations/ntfy.rs`, P-121):

- A send is a POST of JSON (topic, title, message, priority, tags) to the root of the server, so a title can have any character. The message is the text and the card, or the project with no card.
- The server starts with `https://` or `http://` (for a server in the local network). The access token is optional and goes in the `Authorization` header.
- Priority high (4): `question`, `agent_waiting`, `agent_failed`, `card_stopped`, `merge_failed`, `plan_failed`, `schedule_failed`, `day_budget`, `plan_budget` and `usage_limit`. Default (3): `review`, `plan_ready` and `plan_change`.
- A topic has letters, digits, `-` and `_`, 64 at most. `random_topic` gives `kartaro-` and 24 random characters: on a public server the name is the only protection.
- The errors say: the token is not valid, no access to the topic, the limit is reached (429), the server is not found, the server refuses the request. Only a 429, a status 500 or more and a failure of the connection have another attempt. No error has the topic, the token, a URL or a text of the service.

The queue (`Service::collect_alerts`, P-109):

| Event | Source | One alert for each |
|---|---|---|
| `question`, `review` | The last `task.moved` of a card, to `awaiting_human` or `review`. A move of the human sends none. A review that the reviewer agent approves sends none. A card that waits for its check sends `review` at `check.passed` (P-d20261229-2). | event |
| `merge_failed` | `merge.failed`, `plan.merge_failed` | event |
| `agent_failed` | A run in `failed` | run and time of its end |
| `card_stopped` | `stalled_cards`: also a card of any project whose check cannot run or failed 3 times | card and reason. A card that goes on and stops again gives a new one. |
| `day_budget` | `over_day_budget` | project and day |
| `plan_budget` | A plan reaches a limit (P-c145) | plan, limit type and value |
| `usage_limit` | A queued run with a later `resume_at` | CLI and time |
| `agent_waiting` | A permission or a question with no answer in an open ACP conversation of a run, "Run agent", a plan or a schedule | request |
| `agent_waiting` | A turn on a card that ended and waits for a message (`notice::card_waits_for_message`), with no message in the queue | turn |
| `plan_ready` | A plan in `ready` | plan and revision |
| `plan_change` | A proposal that waits for the human (P-c148) | plan and proposal revision |
| `plan_failed` | A plan in `failed` | plan and the start of its last agent. A plan that starts again and fails again gives a new one. |
| `schedule_failed` | A run of a schedule in `failed` | run of the schedule |

- A chat of a project sends no `agent_waiting`. A card in `awaiting_human` or `review` sends none for its conversation: `question` or `review` covers it. A permission that "Skip permissions" or Kartaro answers is not a request, so it sends none.

- The titles are the titles of the local notifications (`alert::notice`).
- The first collect, also after all destinations were off, marks the present state as seen. With no ready destination, the queue is empty.
- A new event gets one delivery for each destination that is ready and wants it. An event with no such destination, or of an archived project, is only marked as seen. A destination that the human turns on later gets only new events. One that is off or not ready drops its pending deliveries.
- A `secrets.toml` that is broken leaves the services that need a secret not ready. The command continues to work.
- When the cursor is older than the events, the collect goes on from the last event.
- A collect reads with no lock. It writes only for news, in one `IMMEDIATE` transaction. A unique key gives one alert for each event, also with two processes.
- `alert_is_current` tells if a waiting alert is still true: the card, the run, the budget, the limit, the request, the conversation, the draft or the failure did not change.
- A proposal alert is not current after replacement, approval, refusal or cancellation. Do not send it after any of these actions.
- A finished alert goes away after 7 days, when its state is not there.

The send (P-110):

- Each step of the dispatcher reads `config.toml` and `secrets.toml`, collects, and starts `kartaro alert-exec` when a delivery is due. Only one of these processes works. An error here does not stop the cards.
- Before a send, `alert-exec` claims the delivery in one transaction for 90 s. When the process dies, another one sends it after this time.
- Each destination has one send at a time, apart from the others. A slow destination does not hold the others.
- `when = always`: the alert is due at once. `board_closed`: the same, but with a GUI that listens on the socket, the alert is dropped. `unanswered`: the alert is due `delay_minutes` after its creation.
- An alert that is due and not current is dropped, in all modes. A delivery whose destination is off, or does not want the event, is due at once and dropped.
- A send that fails has 3 attempts, 1 minute apart. A service can ask for a longer wait. Some failures allow no other attempt. Then the delivery is failed, and the service log has an error with the destination and no part of the command or of a secret. The failure of one destination does not send again to another one.
- `last_deliveries` gives the last send of each destination: the time, sent or failed, and a short error. It reads only the alerts that are still in the queue.

## 30. Team of a project

The team is a list of members. A member is a preset of an agent of one project (P-130). A saved choice of an agent can name a member ("A member as the choice" in [workflow.md](workflow.md), P-132). `crates/core/src/service_team.rs` and `service_team_memory.rs` have the rules.

- A member has a name, the text "when to use", an agent, a model, an effort, a profile and a guideline. It can also have a reserve agent with its own model, effort and profile (P-145, [workflow.md](workflow.md)). The core removes the spaces at the ends of the texts.
- Only the human creates, changes, archives and restores a member. All can read the team.
- An archived member stays in the database. It shows only in the list of the archived members. The human can restore it.
- The name of an archived member is free: an active member can use it. Then the restore fails.
- Each write records the event `project.team`.
- A saved choice refuses a member of another project and an archived member.
- `member_uses(id)` gives the open cards (with the member as agent or as reviewer of the card), the rules, the rows of "Agents by card", the reviewers and the schedules that use a member.
- The archive of a member removes all its uses in the same transaction. A card goes back to the choice of the workflow, also a `done` or `archived` card, so a card that opens again never has an archived member. A rule, a reviewer and a schedule get the default agent. A row of "Agents by card" goes away. The runs keep the member. A restore does not bring the uses back. The exception is the choice of reviewers of a card (P-142): it keeps the ID, the card ignores the archived member, and a restore brings the member back as reviewer.
- A connection with a limit of one project (M-42) reads only the team of its project.

| Cause | Error text |
|---|---|
| The name is empty | `the name is empty` |
| The name is too long | `a name has at most 40 characters` |
| The text "when to use" is too long | `"when to use" has at most 200 characters` |
| The guideline is larger than 8 KiB | `a guideline has at most 8 KiB` |
| No agent | `select an agent` |
| The model, the effort or the profile is not valid | `'…' is not a model name` (`an effort`, `an agent profile`) |
| An active member of the project has the name, in any case of the letters | `the team has an active member with the name '…'` |
| An agent writes | `only the human can change the team` |
| The member does not exist | `this member does not exist anymore` |
| A choice has a member of another project | `… is a member of another project` |
| A choice has an archived member | `the member is archived; restore it first` |
| The reserve agent is a member | `the reserve agent cannot be a member of the team` |

### Memory of a member

Each member has its own list of notes, apart from the memory of the project (P-131).

- The human writes in the list of each member. An agent writes only for the member that it speaks as. It adds, changes and deletes all the notes of that list, also the notes of the human, with no approval.
- A write for one member refuses a note of another member.
- An archived member keeps the notes and takes no write. All can read them.
- Each write adds one line to the history of the member, with the actor, the action, the old text and the new text, and records the event `project.team`. The history shows the newest line first.
- The limits are the ones of the memory of a project (rule 22): 1000 characters for one note, 8 KiB for all the notes of the member, and no two notes with the same text.

| Cause | Error text |
|---|---|
| The text is empty, too long or a copy, or the memory is full | The texts of rule 22 |
| The member is archived | `the member is archived; restore it first` |
| The note is of another member | `this note is of another member` |
| The note does not exist | `this note does not exist anymore` |
