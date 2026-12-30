# CLI: commands

Index: [cli.md](../cli.md).

## Commands

| Command | Action |
|---|---|
| `kartaro` | Open the GUI. |
| `kartaro --timing` | Open the GUI and print the time to the first frame. |
| `kartaro --timing --bench-scroll` `--bench-poll` | Also print the frame intervals of a scroll and the time of each reload. `scripts/perf.py` uses these flags. |
| `kartaro --project <key>` | Open the GUI on the board of this project. |
| `kartaro --theme light\|dark\|system` | Use this theme for this run only. The saved choice in `config.toml` does not change. |
| `kartaro --screenshot <path> [--open <id>] [--select <ids>] [--group <group>] [--filter <text>] [--activity]` | Save a PNG of the window, then quit. See [`--screenshot`](#--screenshot). |
| `kartaro mcp` | Run the MCP server on stdio. Agents start this. `--tools <all\|work\|review\|plan\|plan_review>` selects the board tools ([profiles](../mcp/server.md#tool-profiles)). At start, it removes the events above the limit of 5,000, as the GUI does. |
| `kartaro add <title> [options]` | Add a task as the human. |
| `kartaro project add <key> [--name <name>] [--no-link] [--autonomy off\|assisted\|auto]` | Create a project and link the current repo in one transaction. `--no-link` does not link the repo. `--autonomy` selects how much the agents do (P-84), default `off`. |
| `kartaro project autonomy <key> off\|assisted\|auto` | Change how much the agents do (P-84). The agents, the prompts and the budgets stay. |
| `kartaro project link <key> [remote]` | Link the current repo (or the given remote) to a project. Without `remote`, the link also saves the folder of the repo for "Run agent" (A-21). |
| `kartaro project check <key> <command>... [--timeout <s>] [--mode sequential\|parallel] [--on-failure stop\|run-all]` | Set the check commands of a project, their mode and failure option (P-c160, P-c165, P-c166). An agent move to `review` must pass each command. The call replaces the list; an empty command removes the check. `--timeout`: 1 to 3600 s per command, default 300. `--mode`: `sequential` or `parallel`; default keeps it. `--on-failure`: `stop` or `run-all`; default keeps it. |
| `kartaro project setup <key> <command> [--timeout <s>]` | Set the command that prepares each new worktree (P-64). An empty command removes it. `--timeout`: 1 to 3600 seconds, default 600. |
| `kartaro project forge <key> [options]` | Show or change the git server of a project (P-90). `--kind github\|gitlab`, `--host <host[:port]>`, `--path <group/repo>`, `--delivery local\|request`, `--on-open review\|done`, `--on-problem ask\|agent`, `--branch <template>`. `--test` connects to the server. |
| `kartaro issues list [text] [-p <key>] [--label <l>] [--assignee <user>] [--milestone <m>] [--page <n>]` | List the open issues of the git server. An issue with a card shows the card (P-91). |
| `kartaro issues import <numbers> [-p <key>]` | Make a card in `backlog` from each issue. |
| `kartaro project sandbox <key> [on\|off]` | Show or change the sandbox of the agents (A-38). `--write` and `--no-write` change the extra writable folders. `--hide` and `--unhide` change the hidden paths; `--unhide ~/.ssh` lets the agents read a default secret. `--block docker` and `--unblock docker` change the programs that the agents cannot run (A-44). Each option can repeat. A change applies to the next start of an agent. |
| `kartaro project list` | List projects, open counts, the autonomy when it is not `off`, the check commands with their limits, the check mode when it is `parallel`, the option after a failure when it is `run-all`, the setup command and repos. |
| `kartaro project agents-can-finish <key> on\|off` | Allow or stop agents moving tasks to `done`/`archived`. |
| `kartaro project rename <key> <name>` | Change the name of a project. The key does not change. |
| `kartaro project archive <key> on\|off [--force]` | Archive or unarchive a project. The tasks stay. With open questions, reviews or runs, `on` needs `--force`; the runs stop (P-d20261230-8). |
| `kartaro project unlink <key> [remote]` | Remove a repository from a project. It fails while a run, a worktree or a merge of that repository is open (P-d20261230-9). |
| `kartaro project delete <key> [--force]` | Delete a project. It fails when the project has tasks, unless `--force` is given. |
| `kartaro list [query] [-p <key>\|--all]` | List tasks, one line each. Default query: `is:open`. Use `--all` for all active projects. `-p all` lists the project named `all`, or all active projects if that key does not exist. |
| `kartaro costs [-p <key>] [--days <n>]` | Print the time, the tokens and the cost of the agents of a project: the total, by source, by agent, by plan, and the 10 cards with the highest cost (P-52). `--days` counts today. Without it, all the time. |
| `kartaro move <id> <status> [-c <text>]` | Move a task to a status, with an optional comment. |
| `kartaro comment <id> <text>` | Add a comment. The text `-` reads the comment from stdin. |
| `kartaro log <id> <text>` | Add a line to the work log of the task. The text `-` reads the line from stdin. |
| `kartaro done <id>` | Move a task to `done`. |
| `kartaro show <id>` | Print a card, its open questions and their options (P-d20261230-10). |
| `kartaro answer <id> <answer>...` | Answer the open questions, one argument for each. A label selects an option; other text is "other". Use commas for a multi-select (P-d20261230-10). |
| `kartaro watch [-p <key>] [--json] [--task] [--kind <kind>]` | Print one event per line as the board changes. Stops with Ctrl-C. |
| `kartaro open <id>` | Open the task dialog in the board GUI. Starts the GUI when it is closed. |
| `kartaro connect` | Register `kartaro mcp` in Claude Code, Codex, Antigravity CLI, Gemini CLI, Pi (G-99), OpenCode (G-89), Cursor CLI (P-46), Command Code (P-78), Copilot CLI, Junie (P-86) and Grok (P-147). For OpenCode, it adds `mcp.kartaro` to `~/.config/opencode/opencode.json`. For Cursor CLI, it adds `mcpServers.kartaro` to `~/.cursor/mcp.json`. For Junie, it adds the same entry to `~/.junie/mcp/mcp.json`. |
| `kartaro doctor` | Check the data folder, git, the agent CLIs and the projects (A-25). For the projects with the sandbox on, it also checks that the sandbox works and that the extra writable folders exist. It changes nothing. The exit code is 1 when there is an error. |
| `kartaro export [--json\|--md]` | Print all projects and tasks, including archived projects. JSON is the default. |
| `kartaro restore [name]` | Without a name, list the backups of the database, oldest first. See [`restore`](#restore). |
| `kartaro work [-p <key>]` | Start the headless agents of the workflows and the schedules (P-47) until `Ctrl+C` (P-32). Without `-p`, it looks at all projects. The rules that use a terminal start only in the board. After `Ctrl+C`, the agents that run continue. The board can stay open: a card starts one time. It also sends the external alerts of all projects, also with `-p` (P-110). |
| `kartaro alert-exec` | Hidden. The process that sends the external alerts. Kartaro starts it. |
| `kartaro session-setup <id>` | Hidden. The setup of the worktree of a "Run agent" (P-149). The script of the run calls it before the agent. |
| `kartaro acp-exec <id>` | Hidden. The process of an ACP conversation of "Run agent" or a plan (P-80). Kartaro starts it. |
| `kartaro run-exec <id>` | Hidden. The process of one run of the workflow. Kartaro starts it. |
| `kartaro dev seed <n>` | Hidden. Add `n` test tasks in project `seed`. |

## `--screenshot`

`--open` opens first a dialog or a view:

- a task (`api#3`).
- `plan` (the dialog of the goal).
- `plan-page` (the draft that is `ready`).
- `plan-page-graph` (its graph "Graph").
- `plan-page-review`, `plan-page-options`, `plan-page-agent` (its tabs "Review", "Options" and "Agent").
- `plan-progress` (the first plan `approved` that is not finished and has no change proposal).
- `plan-timeline` (the chart "Timeline" of that plan).
- `plan-graph` (the graph "Graph" of that plan).
- `plan-change` (the change proposal of an approved plan with one).
- `plan-change-request` (the dialog to ask for changes to an approved plan).
- `plan-change-working` (an approved plan with a change request at work).
- `plan-change-error` (an approved plan with a failed approval of its change proposal).
- `plan-revert` (the revert dialog of the first plan that can revert).
- `plans-timeline` (the chart of all the plans, with the first one open).
- `team`, `team-new` (the form of a new member).
- `team-member`, `team-history`, `team-archive` (the page of the first member; with the history open; with the question to archive).
- `team-memory-empty` (the page of the second member).
- `terminal` (a new terminal).
- `talk` (the first open ACP conversation).
- `new-card`, `settings`, `settings-agents`, `workflow`, `plans`, `agents`, `costs`, `schedules`, `schedules-month`, `schedules-week`, `schedule`, `new-project`, `help`, `quick-add`, `my-tasks`, `waiting`, `palette`, `git-server`, `issues`, `request`, `chats`, `chat`, `review`, `switcher`.

The targets without a project use the first project.
`<task>@<path>` shows the image `path` of the code round large.
`--select` selects tasks first, for example `api#1,api#2`.
`--group` groups the board by `priority`, `owner` or `tag`.
`--filter` puts text in the filter box.
Only in builds with the `screenshot` feature.

## `restore`

With a name (`kartaro-2026-12-21`), put that backup in the database (A-22).
`before-update-<time>-v<n>` is the database from before an update of Kartaro (A-34): to go back to the old version, install it first, then restore this copy.
The current database stays in `backups/before-restore-<time>.db` (`-2` for a second restore in the same second).
The board and the agents can stay open: each table continues after its last ID of before the restore, so a row that an agent writes after the backup gets a new ID.
