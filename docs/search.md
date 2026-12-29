# Search syntax

Code: `crates/core/src/filter.rs`. The GUI search box, the MCP `list_tasks` tool, and the CLI use the same parser.
The parser makes a SQL condition with parameters. User text never goes into the SQL string.

## Terms

| Term | Matches |
|---|---|
| `tag:auth` | Tasks with the tag. |
| `status:todo,doing` | Tasks in one of the statuses. |
| `priority:P1`, `priority:<=P1`, `priority:>P2` | Priority compare. No priority counts as P2. |
| `priority:P0..P1` | Priority range, both ends inclusive. |
| `owner:claude` | Owner name. |
| `member:Ana`, `member:"Ana Maria"` | The cards of a member of the team (P-140), see below. |
| `project:api` | Project key. |
| `created:>2026-01-01`, `updated:<2026-02-01` | Date compare (`>`, `>=`, `<`, `<=`, `=`). A date is a whole day (UTC): `=` and `<=` include the day, `>` starts at the next day. The year is 1 to 9999. |
| `created:2026-01-01..2026-01-31`, `updated:..2026-02-01` | Date range, both ends inclusive. The end date covers the whole day. |
| `updated:<7d`, `created:>2w`, `updated:1d..7d` | Age (P-54): `h`, `d` or `w`. `<7d` and `7d` are less than 7 days ago, `>7d` is more. |
| `cost:>2`, `cost:1..5` | The dollars of the runs and "Run agent" of the card (P-54). A card with no known cost does not match. |
| `run:failed`, `run:queued,running` | The state of the last workflow run of the card (P-54). |
| `title:login`, `description:old` | The title or the description contains the text. `%` and `_` are literal. |
| `comment:blocked` | A comment contains the text. |
| `id:12`, `id:api#12` | The task number `12` in the project of the filter, or the full reference. |
| `id:1..10`, `id:..10`, `id:10..` | Task number range, both ends inclusive. Open sides are accepted. In a view with several projects, the range applies to each project. |
| `comments:2`, `comments:>2` | Comment count compare (`>`, `>=`, `<`, `<=`, `=`). No operator means equal. |
| `comments:1..3`, `comments:..3`, `comments:3..` | Comment count range, both ends inclusive. Open sides are accepted. |
| `is:waiting` | A `waits_on` task, a subtask or a plan that its plan waits for is not finished. |
| `parent:api#3` | The subtasks of the task (P-30). |
| `is:human` | Human-only tasks. |
| `is:open` / `is:finished` | Not in / in `done`, `archived`. |
| `has:deps` / `has:owner` / `has:priority` / `has:tags` / `has:description` | The field has a value. A description with only spaces is empty. |
| `no:deps`, `no:owner`, `no:priority`, `no:tags`, `no:description` | Same as `-has:<value>`. |
| `sort:updated`, `sort:created`, `sort:priority`, `sort:id` | Order the result. |
| other text | Title or description contains the text. |

- Put `-` before a term to negate it: `-is:human`, `-status:done`. A negated term also keeps the tasks with no value: `-owner:claude` shows the tasks with no owner too.
- Use double quotes for literal text with spaces or colons: `"login page"`, `"note: draft"`. Quote a qualifier value as in `tag:"needs review"`. URLs such as `https://example.com` and times such as `12:30` also match as text without quotes.
- A range `a..b` works on `created`, `updated`, `id`, `priority` and `comments`. Both ends are inclusive. An open side (`..3`, `3..`) is accepted; `..` with no side is an error. An operator and a range together (`comments:>1..3`) is an error. For dates, the end date covers the whole day.
- `OR` in capital letters joins the two terms next to it (P-54): `tag:a OR tag:b is:open` is (`tag:a` or `tag:b`) and `is:open`. There are no parentheses. `OR` at the start, at the end or beside `sort:` is an error. `"OR"` is text.
- All other terms must match (AND). An empty query matches all tasks.
- An unknown qualifier gives an error with the valid values.
- `member:<name>` matches a card when one of these is true or more (P-140): the member is assigned to the card; the card has a run of the member, in each state, also in the queue and as the reviewer; the card has a conversation of the member from "Run agent".
  It applies to each column, also Done.
  A member that only a rule of the workflow names does not count until the rule makes a run on the card.
  The name is exact, as with `owner:`, and archived members match too.
  A name that no member has matches no card.
  Several members join with `OR`.
  A card can show the label of another member.
- `is:mine` matches the tasks of the agent that asks. Only the MCP server gives it a value (`owner:<clientInfo.name>`); `owner:me` works the same in the MCP server. In the GUI and the CLI, `is:mine` gives the qualifier error.
- Project keys in `project:` and `id:<key>#<number>` are case-insensitive. A date that does not exist in the calendar gives an error.
- `sort:` orders the result of `list_tasks`. The default is descending: at most `updated_at` first for `updated` and `created_at`, and the largest `id` first for `id`. `sort:priority` puts `P0` first. Put `-` in the value (`sort:-updated`, `sort:-priority`) to reverse the order. An invalid key gives an error. `sort:` does not filter. The project board ignores `sort:` and keeps the position order. `next_task` also ignores `sort:`.

## Autocomplete

The filter box of the board suggests values for these prefixes (G-35):

| Prefix | Values |
|---|---|
| `tag:` | The tags in use in the project (or in all visible projects in the "Waiting for me" and "My tasks" views). |
| `owner:` | The owners in use in the project (or in all visible projects in those views). |
| `member:` | The active members of the project (or each name of the visible projects one time, in those views). A name with a space gets quotes. |
| `project:` | The keys of the visible projects. |
| `status:` | The 7 status names (`backlog`, `todo`, `doing`, `awaiting_human`, `review`, `done`, `archived`). |
| `priority:` | `P0` to `P3`. |
| `is:` | `waiting`, `human`, `open`, `finished`. `mine` is not listed because the board filter does not accept it (MCP only). |
| `has:`, `no:` | `deps`, `owner`, `priority`, `tags`, `description`. |
| `run:` | The states of a run: `queued`, `starting`, `running`, `waiting`, `done`, `failed`, `cancelled`. |
| `sort:` | `updated`, `created`, `priority`, `id`. |

There is no list for `title:`, `description:`, `comment:`, `id:`, `comments:` and the dates. The list shows when the caret is right after `prefix:` (no space). It has at most 8 values, filtered by the text after the colon. `↑`/`↓` move, `Tab` or `Enter` complete the value and add a space, `Esc` closes the list (a second `Esc` clears the focus).

The filter box shows one chip for each term of the filter (terms with `OR` between them have one chip), with the count of the cards that match (G-36):

![Filter box with chips](images/filter-light.png)

## Examples

```
tag:auth is:open priority:<=P1
status:review owner:claude-code
-is:human -has:deps login
```
