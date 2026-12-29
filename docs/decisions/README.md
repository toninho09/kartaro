# Decisions

Each decision has an ID, a date, a status, a title and a group prefix. Each decision is its own file `docs/decisions/<ID>.md`.

Status: **Accepted**, **Changed** (replaced by a later decision), **Open** (waits for an answer).

## IDs

An old decision keeps its numeric ID: for example `P-01`, `G-95`. A new decision uses the group prefix and the card number: for example `P-c141`. A second decision of the same group in the same card adds `-2`: for example `P-c141-2`. For work with no card, the ID uses the date: for example `P-d20261229`.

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

`make decisions` lists every decision with ID, date, status and title. The script fails with a clear message when a field is missing.

Add a new decision as a new file. Never edit the file of another decision to record your decision. Two cards with decisions in different files merge with no conflict.
