# MCP server

Code: `crates/mcp/src/lib.rs` (tools), `crates/mcp/src/args.rs` (arguments), `crates/mcp/src/format.rs` (text replies), `crates/mcp/src/output.rs` (structured content), `crates/mcp/src/schema.rs` (small schemas).

## Files

Read only the file of your topic.
The paths in "Code" are in `crates/mcp/src/`, unless they start with `crates/`.

| File | Topics | Code |
|---|---|---|
| [mcp/server.md](mcp/server.md) | Start, Identity and project, Server instructions, Errors, Agent loop, Tests | `crates/mcp/src/lib.rs` |
| [mcp/tools.md](mcp/tools.md) | Tools and their arguments | `crates/mcp/src/args.rs`, `crates/mcp/src/schema.rs` |
| [mcp/coordinator.md](mcp/coordinator.md) | Tools of the coordinator of the autonomous mode | `crates/mcp/src/lib.rs`, `crates/mcp/src/args.rs` |
| [mcp/format.md](mcp/format.md) | Format of the arguments, Operations of a plan | `crates/mcp/src/args.rs` |
| [mcp/flows.md](mcp/flows.md) | Questions, Code, Check, Changes since the last review, Plan in a conversation, Memory of a member | `crates/mcp/src/lib.rs` |
| [mcp/replies.md](mcp/replies.md) | Structured output, Reply format | `crates/mcp/src/format.rs`, `crates/mcp/src/output.rs` |
| [mcp/examples.md](mcp/examples.md) | Real replies: task, work loop, plan, memory | `crates/mcp/src/format.rs` |
