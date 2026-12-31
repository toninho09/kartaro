# Architecture

Kartaro is a native kanban board that humans and AI agents share.
Humans use a GUI (GPUI), agents use MCP, and both work on one SQLite file.

Read only the file of your topic.

| File | Topics |
|---|---|
| [architecture/crates.md](architecture/crates.md) | Crates, core modules, code for one operating system |
| [architecture/runtime.md](architecture/runtime.md) | Processes, IPC, write path, event feed, backup, service log, change detection, concurrency, HTTP client |
| [architecture/sandbox.md](architecture/sandbox.md) | Sandbox, the sandbox of Codex, ways out of the sandbox |
| [architecture/config.md](architecture/config.md) | config.toml, secrets.toml |

## Modules

| Crate | Responsibility |
|---|---|
| `crates/core` (`kartaro-core`) | Model, SQLite, all business rules, events, search, repo identity. Depends on no GUI crate. |
| `crates/mcp` (`kartaro-mcp`) | The MCP server over stdio (`rmcp`) and its text replies. |
| `crates/gui` (`kartaro-gui`) | The GPUI app, notifications, the menu bar item and the tray icon. |
| `crates/cli` (`kartaro`) | The binary with the `clap` commands. It depends on core, mcp and gui. |

## Boundaries

- `Service` (`crates/core/src/service.rs` and `service_*.rs`) owns every business rule.
  The GUI, the MCP server and the CLI only call `Service`.
- Each write runs in one `IMMEDIATE` transaction and records an event.
- Code for one operating system lives only in `crates/core/src/platform/` and
  `crates/gui/src/platform/` (A-27). The other modules call `platform` and do not name a system.
- There is one binary and no server process (A-01). The GUI can be closed; agents still work.

## Write path in short

1. A caller calls one `Service` method.
2. The method starts a `BEGIN IMMEDIATE` transaction and checks the rules.
3. The method writes the change and rows in `events`, and commits.

The full path and the event feed are in [architecture/runtime.md](architecture/runtime.md).

## Decisions

The architecture decisions are ADRs in [decisions/](decisions/).
The file name is the ID, for example [decisions/A-03.md](decisions/A-03.md) (all rules in `Service`).
Each ADR names its ID, its status and its date.
