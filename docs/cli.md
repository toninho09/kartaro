# CLI

Code: `crates/cli/src/main.rs`, `args.rs` (arguments), `watch.rs`. The binary is `kartaro`.

| Command | Action |
|---|---|
| `kartaro` | Open the GUI. |
| `kartaro --timing` | Open the GUI and print the time to the first frame. |
| `kartaro --timing --bench-scroll` `--bench-poll` | Also print the frame intervals of a scroll and the time of each reload. `scripts/perf.py` uses these flags. |
| `kartaro --project <key>` | Open the GUI on the board of this project. |
| `kartaro --theme light\|dark\|system` | Use this theme for this run only. The saved choice in `config.toml` does not change. |
| `kartaro --screenshot <path> [--open <id>] [--select <ids>] [--group <group>] [--filter <text>] [--activity]` | Save a PNG of the window, then quit. `--open` opens first a dialog or a view: a task (`api#3`), `new-card`, `settings`, `settings-agents`, `workflow`, `plan` (the dialog of the goal), `plan-page` (the draft that is `ready`), `plan-page-graph` (its graph "Graph"), `plan-approval` (the budget dialog before approval), `plan-progress` (the first plan `approved` that is not finished), `plan-timeline` (the chart "Timeline" of that plan), `plan-graph` (the graph "Graph" of that plan), `plan-change` (the change proposal of an approved plan with one), `plan-change-request` (the dialog to ask for changes to an approved plan), `plan-change-working` (an approved plan with a change request at work), `plan-change-error` (an approved plan with a failed approval of its change proposal), `plan-revert` (the revert dialog of the first plan that can revert), `plans`, `plans-timeline` (the chart of all the plans, with the first one open), `agents`, `costs`, `schedules`, `schedules-month`, `schedules-week`, `schedule`, `new-project`, `help`, `quick-add`, `my-tasks`, `waiting`, `palette` or `terminal` (a new terminal). The targets without a project use the first project. `<task>@<path>` shows the image `path` of the code round large. `--select` selects tasks first, for example `api#1,api#2`. `--group` groups the board by `priority`, `owner` or `tag`. `--filter` puts text in the filter box. Only in builds with the `screenshot` feature. |
| `kartaro mcp` | Run the MCP server on stdio. Agents start this. At start, it removes the events above the limit of 5,000, as the GUI does. |
| `kartaro add <title> [options]` | Add a task as the human. |
| `kartaro project add <key> [--name <name>] [--no-link] [--autonomy off\|assisted\|auto]` | Create a project and link the current repo in one transaction. `--no-link` does not link the repo. `--autonomy` selects how much the agents do (P-84), default `off`. |
| `kartaro project autonomy <key> off\|assisted\|auto` | Change how much the agents do (P-84). The agents, the prompts and the budgets stay. |
| `kartaro project link <key> [remote]` | Link the current repo (or the given remote) to a project. Without `remote`, the link also saves the folder of the repo for "Run agent" (A-21). |
| `kartaro project check <key> <command> [--timeout <s>]` | Set the check command of a project (P-29). An agent move to `review` must pass it. An empty command removes the check. `--timeout`: 1 to 3600 seconds, default 300. |
| `kartaro project setup <key> <command> [--timeout <s>]` | Set the command that prepares each new worktree (P-64). An empty command removes it. `--timeout`: 1 to 3600 seconds, default 600. |
| `kartaro project forge <key> [options]` | Show or change the git server of a project (P-90). `--kind github\|gitlab`, `--host <host[:port]>`, `--path <group/repo>`, `--delivery local\|request`, `--on-open review\|done`, `--on-problem ask\|agent`, `--branch <template>`. `--test` connects to the server. |
| `kartaro issues list [text] [-p <key>] [--label <l>] [--assignee <user>] [--milestone <m>] [--page <n>]` | List the open issues of the git server. An issue with a card shows the card (P-91). |
| `kartaro issues import <numbers> [-p <key>]` | Make a card in `backlog` from each issue. |
| `kartaro project sandbox <key> [on\|off]` | Show or change the sandbox of the agents (A-38). `--write` and `--no-write` change the extra writable folders. `--hide` and `--unhide` change the hidden paths; `--unhide ~/.ssh` lets the agents read a default secret. `--block docker` and `--unblock docker` change the programs that the agents cannot run (A-44). Each option can repeat. A change applies to the next start of an agent. |
| `kartaro project list` | List projects, open counts, the autonomy when it is not `off`, the check command, the setup command and repos. |
| `kartaro project agents-can-finish <key> on\|off` | Allow or stop agents moving tasks to `done`/`archived`. |
| `kartaro project rename <key> <name>` | Change the name of a project. The key does not change. |
| `kartaro project archive <key> on\|off` | Archive or unarchive a project. The tasks stay. |
| `kartaro project delete <key> [--force]` | Delete a project. It fails when the project has tasks, unless `--force` is given. |
| `kartaro list [query] [-p <key>\|--all]` | List tasks, one line each. Default query: `is:open`. Use `--all` for all active projects. `-p all` lists the project named `all`, or all active projects if that key does not exist. |
| `kartaro costs [-p <key>] [--days <n>]` | Print the time, the tokens and the cost of the agents of a project: the total, by source, by agent, by plan, and the 10 cards with the highest cost (P-52). `--days` counts today. Without it, all the time. |
| `kartaro move <id> <status> [-c <text>]` | Move a task to a status, with an optional comment. |
| `kartaro comment <id> <text>` | Add a comment. The text `-` reads the comment from stdin. |
| `kartaro log <id> <text>` | Add a line to the work log of the task. The text `-` reads the line from stdin. |
| `kartaro done <id>` | Move a task to `done`. |
| `kartaro watch [-p <key>] [--json] [--task] [--kind <kind>]` | Print one event per line as the board changes. Stops with Ctrl-C. |
| `kartaro open <id>` | Open the task dialog in the board GUI. Starts the GUI when it is closed. |
| `kartaro connect` | Register `kartaro mcp` in Claude Code, Codex, Antigravity CLI, Gemini CLI, Pi (G-99), OpenCode (G-89), Cursor CLI (P-46), Command Code (P-78), Copilot CLI, Junie (P-86) and Grok (P-147). For OpenCode, it adds `mcp.kartaro` to `~/.config/opencode/opencode.json`. For Cursor CLI, it adds `mcpServers.kartaro` to `~/.cursor/mcp.json`. For Junie, it adds the same entry to `~/.junie/mcp/mcp.json`. |
| `kartaro doctor` | Check the data folder, git, the agent CLIs and the projects (A-25). For the projects with the sandbox on, it also checks that the sandbox works and that the extra writable folders exist. It changes nothing. The exit code is 1 when there is an error. |
| `kartaro export [--json\|--md]` | Print all projects and tasks, including archived projects. JSON is the default. |
| `kartaro restore [name]` | Without a name, list the backups of the database, oldest first. With a name (`kartaro-2026-12-21`), put that backup in the database (A-22). `before-update-<time>-v<n>` is the database from before an update of Kartaro (A-34): to go back to the old version, install it first, then restore this copy. The current database stays in `backups/before-restore-<time>.db` (`-2` for a second restore in the same second). The board and the agents can stay open: each table continues after its last ID of before the restore, so a row that an agent writes after the backup gets a new ID. |
| `kartaro work [-p <key>]` | Start the headless agents of the workflows and the schedules (P-47) until `Ctrl+C` (P-32). Without `-p`, it looks at all projects. The rules that use a terminal start only in the board. After `Ctrl+C`, the agents that run continue. The board can stay open: a card starts one time. It also sends the external alerts of all projects, also with `-p` (P-110). |
| `kartaro alert-exec` | Hidden. The process that sends the external alerts. Kartaro starts it. |
| `kartaro session-setup <id>` | Hidden. The setup of the worktree of a "Run agent" (P-149). The script of the run calls it before the agent. |
| `kartaro acp-exec <id>` | Hidden. The process of an ACP conversation of "Run agent" or a plan (P-80). Kartaro starts it. |
| `kartaro run-exec <id>` | Hidden. The process of one run of the workflow. Kartaro starts it. |
| `kartaro dev seed <n>` | Hidden. Add `n` test tasks in project `seed`. |

## `add` options

| Option | Value |
|---|---|
| `-p`, `--project <key>` | Default: the project of the current repo. |
| `--tags a,b` | Comma-separated tags. |
| `--priority P1` | `P0` to `P3`. |
| `--status <s>` | Default `todo`. The human can use any status. |
| `--waits-on api#3,api#4` | Dependencies. |
| `--human` | Only a human can take the task. |
| `--parent api#3` | The parent task. The new task is a subtask of it (P-30). |
| `-d`, `--description <text>` | Description. |

Output: the task line of `list` and `move` (`task_line`), for example `api#1 [todo] P1 Fix login  tags:ui`.

## `list`, `move`, `comment`, `log`, `done`

These commands call `Service` directly, with `Actor::Human`. They do not use the MCP server.

- `list` prints `task_line` for each task, in board order. Without `-p`, it uses the project of the current repo. Without a query, it uses `is:open`.
- `move`, `comment` and `done` print the task line of the changed task. `log` prints `logged <id>`.
- An error gives exit code 1 and the message of the Service on stderr.

## `code`

`kartaro code <id> (--commits <sha>... | --branch <b> [--base <base>])` sends a code round of the task from the git repo of the current folder, as the human (M-21, P-25). It prints the task line. The branch that Kartaro made for the task needs no `--base` (P-155). The round also keeps a copy of each image of the commits (M-22). The rules of the snapshot are in [mcp.md](mcp/flows.md#code).

## `watch`

`kartaro watch` prints one event per line. It waits for a change of the database (A-24) and reads `events_since`. It has no daemon (A-01). Ctrl-C stops it.

- Text line: `<iso time> <kind> <task id>`. A `task.deleted` event prints the row ID of the task. A project event prints the project key, also for `project.deleted`.
- `-p <key>`: only events of this project. Default: all projects.
- `--kind <kind>`: only events of this kind, for example `task.moved`.
- `--task`: add the task line of the current task after a task event.
- `--json`: one JSON object per line with `seq`, `kind`, `project`, `task` and `created_at`. `project` is the project key. `task` is the reference for a task, the row ID for a deleted task, and `null` for a project event.
- When the cursor is too old (`events_since` returns `None`), it prints a message on stderr and uses the last `seq`.

## `open`

`kartaro open <id>` sends one line `open <id>` to the board GUI through `$KARTARO_HOME/gui.sock`. When no GUI listens on the socket (the GUI is closed or the file is old), it starts `kartaro` with no arguments, waits up to 5 s for the socket, and sends the line. An error `cannot reach the kartaro gui` means that the socket did not come up. An error `the gui did not reply` means that the socket accepted the connection, but the GUI sent no line in 2 s.

## `connect`

`connect` registers the server in each agent CLI on `PATH`. For `claude`, `codex`, `agy`, `gemini`, `pi`, `commandcode` and `copilot`, it runs:

```
claude mcp add --scope user kartaro -- <kartaro path> mcp
codex  mcp add kartaro -- <kartaro path> mcp
agy mcp add kartaro -- <kartaro path> mcp
gemini mcp add --scope user kartaro <kartaro path> mcp
pi mcp add kartaro -- <kartaro path> mcp
commandcode mcp add --scope user kartaro -- <kartaro path> mcp
copilot mcp add kartaro -- <kartaro path> mcp
```

For `opencode`, `cursor-agent` and `junie`, `connect` adds the server to their config file (G-89, P-46, P-86).

If a command fails (for example, `kartaro` is registered already), `connect` prints the command so you can run it by hand. When one or more commands fail, `connect` exits with code 1.
If no CLI is found, `connect` gives an error with the server command to register by hand.
The GUI Settings → Agents does the same, shows the state from the CLI config files and reads the `PATH` of the login shell (A-17, G-40).

## `costs`

`kartaro costs -p <key> [--days <n>]` prints the time, the tokens and the cost of the agents of a project (P-52). `--days` counts today. Without it, all the time. The tables are the same as the tab Costs of the GUI: the total, by source, by agent, by plan, and the 10 cards with the highest cost. The output is plain text, for a report or a script:

```text
$ kartaro costs -p checkout --days 30
total  31h 44m · 3.6M in · 1.2M out · 38M cache · $30.45+

source
  Workflow  28h 25m · 3.2M in · 1.1M out · 32M cache · $27.33+
  Plans  1h 22m · 222k in · 65k out · 2.8M cache · $1.64
  Run agent  46m · 96k in · 39k out · 1.1M cache · $0.82+
  Schedules  1h 11m · 145k in · 50k out · 1.8M cache · $0.67

agents
  claude  11h 2m · 1.2M in · 428k out · 14M cache · $18.06
  codex  9h 33m · 1.2M in · 351k out · 11M cache · $6.25
  pi  5h 56m · 626k in · 234k out · 7.3M cache · $1.62
  opencode  2h 56m · 303k in · 131k out · 3.0M cache · $4.52
  gemini  2h 16m · 283k in · 91k out · 2.6M cache

plans
  Add Stripe payment intents to the checkout  11h 34m · 1.4M in · 429k out · 13M cache · $11.72+
  Rate limiting for the public API  8h 38m · 837k in · 308k out · 8.7M cache · $7.90+
  Move the session store to Postgres row-level security  10m · 84k in · 24k out · 833k cache · $0.44
  Add a wishlist to the web app  13m · 18k in · 7.7k out · 538k cache · $0.08
  Add GraphQL subscriptions to the API  17m · 52k in · 11k out · 199k cache · $0.07

top cards
  checkout#20  Upgrade to Vite 7  2h 37m · 289k in · 126k out · 3.6M cache · $3.16
  checkout#1  Add the PaymentIntent table and migration  2h 22m · 273k in · 86k out · 2.5M cache · $2.43+
  checkout#3  Create `POST /v1/checkout/intents`  1h 20m · 197k in · 74k out · 2.3M cache · $2.32
  checkout#2  Wrap the Stripe client with retries and idempotency keys  2h 20m · 246k in · 80k out · 2.3M cache · $2.11+
  checkout#5  Add the 3DS challenge flow to the web client  2h 46m · 350k in · 99k out · 2.7M cache · $2.11
  checkout#27  Return `429` with `Retry-After`  2h 35m · 210k in · 90k out · 2.3M cache · $2.07
  checkout#26  Add a token bucket to the API gateway  2h 9m · 173k in · 71k out · 2.7M cache · $2.02
  checkout#24  Changelog draft for week 50  2h 12m · 227k in · 59k out · 3.1M cache · $1.95+
  checkout#4  Sign and verify Stripe webhooks  2h 11m · 255k in · 72k out · 2.4M cache · $1.94
  checkout#23  Changelog draft for week 49  2h 13m · 249k in · 88k out · 2.0M cache · $1.82+
```

The last section, `quality`, has one line for each agent and model that worked on approved cards (P-66, P-d20261229), for example `claude opus  9 cards · 7 of 9 approved the first time · 3 back from review · 1 failed check · $1.00 per card · $4.80/hour`. The costs have only the runs of that agent and model, with its reviews.

A `+` after a number shows that some conversations have no value (an agent CLI that gives no tokens).

## Data folder

All commands use `$KARTARO_HOME/kartaro.db`, or `~/.kartaro/kartaro.db` when `KARTARO_HOME` is not set. The CLI and the GUI use the same `KARTARO_HOME`; the GUI socket is `$KARTARO_HOME/gui.sock`.

## Tests

`crates/cli/tests/cli.rs` runs the binary (`env!("CARGO_BIN_EXE_kartaro")`) with `KARTARO_HOME` on a temporary folder. Each test makes its own folder, so the tests run in parallel. The tests cover `project add`, `link`, `list`, `rename`, `agents-can-finish`, `archive` and `delete`, `add`, `list`, `move`, `done`, `comment`, `log`, `export --json` and `--md`, the default project of a linked git repository, and the messages of the errors.

`crates/cli/tests/sandbox.rs` runs `kartaro sandbox-exec` with real processes, on Linux and macOS. When the system cannot make a sandbox, these tests say that they skip.

`make test-cli` runs the tests of the CLI. `make check` runs them too (see [development.md](development.md#tests)).
