# CLI: options and behaviour

Index: [cli.md](../cli.md).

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

`kartaro code <id> (--commits <sha>... | --branch <b> [--base <base>])` sends a code round of the task from the git repo of the current folder, as the human (M-21, P-25). It prints the task line. The branch that Kartaro made for the task needs no `--base` (P-155). The round also keeps a copy of each image of the commits (M-22). The rules of the snapshot are in [mcp.md](../mcp/flows.md#code).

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

## Tests

`crates/cli/tests/cli.rs` runs the binary (`env!("CARGO_BIN_EXE_kartaro")`) with `KARTARO_HOME` on a temporary folder. Each test makes its own folder, so the tests run in parallel. The tests cover `project add`, `link`, `list`, `rename`, `agents-can-finish`, `archive` and `delete`, `add`, `list`, `move`, `done`, `comment`, `log`, `export --json` and `--md`, the default project of a linked git repository, and the messages of the errors.

`crates/cli/tests/sandbox.rs` runs `kartaro sandbox-exec` with real processes, on Linux and macOS. When the system cannot make a sandbox, these tests say that they skip.

`make test-cli` runs the tests of the CLI. `make check` runs them too (see [development.md](../development.md#tests)).
