# Search syntax

Code: `crates/core/src/filter.rs`. The GUI search box, the MCP `list_tasks` tool, and the CLI use the same parser.
The parser makes a SQL condition with parameters. User text never goes into the SQL string.

## Terms

| Term | Matches |
|---|---|
| `tag:auth` | Tasks with the tag. |
| `status:todo,doing` | Tasks in one of the statuses. |
| `priority:P1`, `priority:<=P1`, `priority:>P2` | Priority compare. No priority counts as P2. |
| `owner:claude` | Owner name. |
| `project:api` | Project key. |
| `created:>2026-01-01`, `updated:<2026-02-01` | Date compare (`>`, `>=`, `<`, `<=`, `=`). |
| `title:login`, `description:old` | The title or the description contains the text. `%` and `_` are literal. |
| `comment:blocked` | A comment contains the text. |
| `id:12`, `id:api#12` | The task number `12` in the project of the filter, or the full reference. |
| `comments:2`, `comments:>2` | Comment count compare (`>`, `>=`, `<`, `<=`, `=`). No operator means equal. |
| `is:waiting` | A `waits_on` task is not finished. |
| `is:human` | Human-only tasks. |
| `is:open` / `is:finished` | Not in / in `done`, `closed`. |
| `has:deps` / `has:owner` / `has:priority` / `has:tags` / `has:description` | The field has a value. A description with only spaces is empty. |
| `no:deps`, `no:owner`, `no:priority`, `no:tags`, `no:description` | Same as `-has:<value>`. |
| `sort:updated`, `sort:created`, `sort:priority`, `sort:id` | Order the result. |
| other text | Title or description contains the text. |

- Put `-` before a term to negate it: `-is:human`, `-status:done`.
- Use double quotes to keep spaces: `"login page"`, `tag:"needs review"`.
- All terms must match (AND). An empty query matches all tasks.
- An unknown qualifier gives an error with the valid values.
- `is:mine` matches the tasks of the agent that asks. Only the MCP server gives it a value (`owner:<clientInfo.name>`); `owner:me` works the same in the MCP server. In the GUI and the CLI, `is:mine` gives the qualifier error.
- `sort:` orders the result of `list_tasks`. The default is descending: at most `updated_at` first for `updated` and `created_at`, and the largest `id` first for `id`. `sort:priority` puts `P0` first. Put `-` in the value (`sort:-updated`, `sort:-priority`) to reverse the order. An invalid key gives an error. `sort:` does not filter. The project board ignores `sort:` and keeps the position order. `next_task` also ignores `sort:`.

## Examples

```
tag:auth is:open priority:<=P1
status:review owner:claude-code
-is:human -has:deps login
```
