# CLI

The binary is `kartaro`.

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/cli/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [cli/commands.md](cli/commands.md) | All the commands, `--screenshot`, `restore` | `main.rs`, `args.rs`, `forge.rs`, `crates/core/src/doctor.rs` |
| [cli/usage.md](cli/usage.md) | `add` options, `list`, `move`, `comment`, `log`, `done`, `code`, `watch`, `open`, `connect`, Tests | `main.rs`, `watch.rs` |
| [cli/costs.md](cli/costs.md) | `costs`: the output and the quality of the agents | `main.rs` |

## Data folder

All commands use `$KARTARO_HOME/kartaro.db`, or `~/.kartaro/kartaro.db` when `KARTARO_HOME` is not set. The CLI and the GUI use the same `KARTARO_HOME`; the GUI socket is `$KARTARO_HOME/gui.sock`.
