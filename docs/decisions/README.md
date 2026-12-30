# Decisions

This folder has only the architecture decision records (ADRs). An ADR records a choice that affects several modules or is hard to revert. A local decision does not get a file: explain it in a code comment with the reason, at the place of the choice. Each ADR is its own file `docs/decisions/<ID>.md`.

The per-card decision system and the old field format are gone. The migration to this format is in `docs/decisions-migration.csv`; the script lists the old files that still wait for it.

## When to create an ADR

Ask the human before you create an ADR. Create one only when the choice affects several modules, or is hard to revert. Before you change the architecture or a dependency, read the ADRs here. Do not go against an accepted ADR without asking.

## IDs

The ID is the group prefix and a number: `A-27`, `M-41`, `T-19`. A new ADR uses the next free number of its prefix. The prefix gives the group:

| Prefix | Group |
|---|---|
| `A` | Architecture: the processes, the data, the sandbox and the docs. |
| `M` | Agents and MCP: the tools, their replies and the integration with the agent CLIs. |
| `P` | Product: what Kartaro does, the workflow, the plans and the reviews. |
| `T` | Toolchain: the build, the packages, the tests and the performance. |

## File format

```markdown
# A-48: Title of the decision

Status: proposed
Date: 2026-12-30

## Context

The problem and its background.

## Decision

The rule that Kartaro follows.

## Rejected alternatives

The options that the decision did not take, and why.

## Consequences

What changes because of the decision.
```

Omit the `Rejected alternatives` or `Consequences` section when it has no source. A missing `Context` or `Decision` is an error.

## Status

- `proposed`: the decision waits for the review of the human.
- `accepted`: the human made the decision.
- `replaced by <ID>`: a later ADR replaces this one. Name the ID of the new ADR.

Only the human changes a status from `proposed` to `accepted`. To change a decision, write a new ADR and mark the old one as `replaced by`. Never edit the file of another ADR to record your decision.

## List

`make decisions` lists every ADR with ID, date, status and title. The script fails on a format error: a missing title, status, date, `Context` or `Decision` section, a status outside the vocabulary, or a `replaced by` that names an ID with no file. `make docs-check` runs it. The old per-card files that still exist during the migration appear as pending and do not fail the check. The script finds them in `docs/decisions-migration.csv`; a file that is not there must use the new format.
