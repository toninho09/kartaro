# MCP crate

The MCP server (`kartaro mcp`, stdio). Its tools wrap the core `Service`; it holds no business rule.

## Rules

- Give every argument struct `#[serde(deny_unknown_fields)]`. An unknown field stays an error, so a wrong call fails instead of passing a default.
- Use the local schema enums for `status` and `verdict` in the schemas; do not expose the model types.
- Each tool declares an `outputSchema` and returns `structuredContent`. The JSON leaves out empty fields, so the reply stays small.
- Keep each tool schema small: only the fields that help the model. Do not mirror the full service API in a schema.
- The schemas and the prompts name only `id` for the card. The args also accept the alias `task`, but do not advertise it.
