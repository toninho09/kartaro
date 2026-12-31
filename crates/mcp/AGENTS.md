# MCP crate

The MCP server (`kartaro mcp`, stdio). It exposes the board tools to the agent harnesses.

## Rules

- Use the local schema enums for `status` and `verdict` in the schemas; do not expose the model types.
- Each tool declares an `outputSchema` and returns `structuredContent`. The JSON leaves out empty fields, so the reply stays small.
- Keep each tool schema small: only the fields that help the model. Do not mirror the full service API in a schema.
- Use one name and one type for the same argument in all the tools (`docs/mcp/format.md`). A planner used the wrong format when the tools were different.
