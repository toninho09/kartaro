# Architecture

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/core/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [architecture/crates.md](architecture/crates.md) | Goal, Crates, Core modules, Code for one operating system | `platform/` |
| [architecture/sandbox.md](architecture/sandbox.md) | Sandbox, Codex sandbox | `sandbox.rs`, `platform/`, `crates/mcp/src/socket.rs`, `crates/mcp/src/share.rs` |
| [architecture/sandbox-ways-out.md](architecture/sandbox-ways-out.md) | Ways out, Limits of the sandbox | `sandbox.rs`, `crates/cli/tests/sandbox_escape.rs` |
| [architecture/runtime.md](architecture/runtime.md) | Processes, IPC, Write path, Event feed, Backup, Service log, Change detection, Concurrency, HTTP client | `gui_client.rs`, `journal.rs`, `backup.rs`, `watch.rs`, `http.rs` |
| [architecture/config.md](architecture/config.md) | config.toml, secrets.toml | `config.rs`, `secrets.rs` |
