# CLI

Code: `crates/cli/src/main.rs`. The binary is `kartaro`.

| Command | Action |
|---|---|
| `kartaro` | Open the GUI. |
| `kartaro --timing` | Open the GUI and print the time to the first frame. |
| `kartaro --timing --bench-scroll` `--bench-poll` | Also print the frame intervals of a scroll and the time of each reload. `scripts/perf.py` uses these flags. |
| `kartaro --project <key>` | Open the GUI on the board of this project. |
| `kartaro --theme light\|dark\|system` | Use this theme for this run only. The saved choice in `config.toml` does not change. |
| `kartaro --screenshot <path> [--open <id>]` | Save a PNG of the window, then quit. `--open` opens first a dialog: a task (`api#3`), `new-card`, `settings` or `new-project`. Only in builds with the `screenshot` feature. |
| `kartaro mcp` | Run the MCP server on stdio. Agents start this. |
| `kartaro add <title> [options]` | Add a task as the human. |
| `kartaro project add <key> [--name <name>]` | Create a project and link the current repo. |
| `kartaro project link <key> [remote]` | Link the current repo (or the given remote) to a project. |
| `kartaro project list` | List projects, open counts and repos. |
| `kartaro project agents-can-finish <key> on\|off` | Allow or stop agents moving tasks to `done`/`closed`. |
| `kartaro connect` | Register `kartaro mcp` in Claude Code, Codex and Gemini CLI. |
| `kartaro export [--json\|--md]` | Print all projects and tasks. JSON is the default. |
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
| `-d`, `--description <text>` | Description. |

Output: the task line, for example `api#1 [todo] Fix login`.

## `connect`

For each of `claude`, `codex` and `gemini` found on `PATH`, `connect` runs:

```
claude mcp add --scope user kartaro -- <kartaro path> mcp
codex  mcp add kartaro -- <kartaro path> mcp
gemini mcp add --scope user kartaro <kartaro path> mcp
```

If a command fails (for example, `kartaro` is registered already), `connect` prints the command so you can run it by hand.
If no CLI is found, it prints the server command to register by hand.

## Data folder

All commands use `$KARTARO_HOME/kartaro.db`, or `~/.kartaro/kartaro.db` when `KARTARO_HOME` is not set.
