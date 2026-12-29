# Decisions

Each decision has an ID, a date, a status, a title and a group prefix. Each decision is its own file `docs/decisions/<ID>.md`.

## Status

- `Accepted`: the decision is made.
- `Accepted (changes P-29, G-52)`: it also changes, replaces or completes these older decisions. A note can follow the IDs: `Accepted (changes P-29; only for these cards)`.
- `Open`: it waits for an answer.
- `Changed (...)`: only in a few old decisions, where the work was different from the first plan.

Only the new decision records the link. `make decisions` calculates the other direction and shows `changed by` on the older decision. An older file can also have a `Changed by` line: do not add new ones.

## IDs

An old decision keeps its numeric ID: for example `P-01`, `G-95`. A new decision uses the group prefix and the card number: for example `P-c141`. A second decision of the same group in the same card adds `-2`: for example `P-c141-2`. For work with no card, the ID uses the date: for example `P-d20261229`.

The prefix gives the group:

| Prefix | Group |
|---|---|
| `P` | Product: what Kartaro does, the workflow, the plans and the reviews. |
| `G` | GUI: the windows, the views, the controls and the texts. |
| `A` | Architecture: the processes, the data, the sandbox and the docs. |
| `M` | Agents and MCP: the tools, their replies and the integration with the agent CLIs. |
| `T` | Toolchain: the build, the packages, the tests and the performance. |

## File format

```markdown
# P-c141 — Title of the decision

- **Date**: 2026-12-29 · **Status**: Accepted
- **Decision**: The rule.
- **Reason**: Why the human decided it.
- **Consequence**: What changes.
```

An old decision can miss the `Consequence` field, and a few miss the `Reason`. The script does not report them. In a new decision, a missing `Reason` is an error and a missing `Consequence` is a warning.

## List

`make decisions` lists every decision with ID, date, status and title. The script fails with a clear message when a field is missing, when the status has a different format, or when it names an ID with no file. `make docs-check` runs it.

Before you follow a decision, run `make decisions | grep '^P-29'` and read the decisions after `changed by`. The current rule is in the owner doc (`docs/README.md`).

Add a new decision as a new file. Never edit the file of another decision to record your decision. Two cards with decisions in different files merge with no conflict.
