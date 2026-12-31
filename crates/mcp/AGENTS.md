# MCP crate

The MCP server (`kartaro mcp`, stdio). It exposes the board tools to the agent harnesses.

## Rules

- Use the local schema enums for `status` and `verdict` in the schemas; do not expose the model types (M-28).
- Each tool declares an `outputSchema` and returns `structuredContent`. The JSON leaves out empty fields, so the reply stays small (M-29).
- Keep each tool schema small: only the fields that help the model. Do not mirror the full service API in a schema (M-30).
