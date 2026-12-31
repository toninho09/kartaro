# Examples

Index: [mcp.md](../mcp.md).

## Examples

The replies below come from a real server, with a project `checkout` that has a plan and a memory.

### A task of a plan (`get_task`)

The first read of a task in a project ends with the memory.
A task of a plan has its position in the plan, the goal and the decisions.
The reply shows the first 1000 characters of the goal.
When the goal is longer, `plan goal` ends with `… (…)` and `goal_cut` is `true`.
The text in parentheses and the end of `message` are the same: read the full goal with `get_plan` and the number of the plan, before the agent starts (P-c155).
When the plan has one branch (P-73), the line `plan branch` gives it and asks for `code` with `commits`.
The structured content has `branch`.

When the plan has a shared branch (P-152), the line `plan branch` gives the destination branch (P-149).
The card starts from it.
After approval, the code of the card enters it.
Send `code` with `branch` and this branch as `base`.
Do not commit on it.
The structured content has `branch`, `shared_branch: true` and the same text in `message`.

The final review card of a plan (P-154) has `plan_review: true`.
Its text says that the diff is the whole plan.
The answer uses `review_task`.

`get_task` and `next_task` show a `finished dependencies:` block for direct `waits_on` cards in `done` or `archived` (P-c144).
Reviewers see the same block.
Open dependencies stay in `waits_on` as references only.

Each result gives the reference, the title and up to two comments of the author of the card.
`Work summary` is the last comment of the author before its first code round.
`Last comment` comes after it, when the author wrote another comment later.
The rule is in [lifecycle.md](../business-rules/tasks/lifecycle.md#6-dependencies-waits_on) (P-c155).

```
finished dependencies:
- checkout#3 Add the intents table
  Work summary: The table has a unique index on the idempotency key.
  Last comment: The review found a race condition. The index is now partial.
  a12b345 Add the intents table
```

A comment that is cut at 1 KiB ends with `… (comment cut)`.
The result lists up to 10 commits of the last code round, with short SHAs and subjects, then `… <n> more commits`.

The structured content has `task.dependency_results` with the fields of [replies.md](replies.md#structured-output).

The task of a plan with one branch:

```
checkout#6 [doing] Write the integration tests of the intents endpoint  tags:payments,tests  owner:claude-code  waits_on:checkout#3,checkout#4 (ready)
created by human 2d ago
in doing for 22m
workflow: work by claude running
plan 1 · task 6 of 12. This is context: do only this task.
plan goal: Add Stripe payment intents to the checkout
plan decisions: - Use Stripe PaymentIntents. We do not use Checkout Sessions, because the web client owns the form.
- The idempotency key is the order ID.
- Webhooks are the only source of the final status. The client polls only to show progress.
blocks: checkout#11 (backlog)

finished dependencies:
- checkout#3 Add the intents table
  Work summary: The table has a unique index on the idempotency key.
  a12b345 Add the intents table
- checkout#4 Add the intents endpoint
  b23c456 Add the intents endpoint

steps:
- [x] Test the happy path
- [x] Test a declined card
- [ ] Test a duplicate idempotency key
- [ ] Test an expired webhook signature

Log:
- claude-code 19:25 The happy path and the declined card pass. The duplicate key returns a `500`: the unique index of the intents is missing.

memory of checkout (decisions of the human; follow them):
- Use `api.acme.dev` for the tests. Never run the tests against production.
- The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.
```

### The work loop of an agent without a workflow

```
next_task { project: "checkout" }
→ checkout#31 [doing] P1 Add a retry to the Stripe webhook sender  tags:infra,payments  owner:codex
  created by human 0s ago
  in doing for 0s
  changes:
  - owner none→codex by codex · 0s ago
  - status todo→doing by codex · 0s ago

  The sender drops a webhook when Stripe answers 5xx. Retry 3 times with a backoff. The tests are in tests/webhooks.rs.

  memory of checkout (decisions of the human; follow them):
  - Use `api.acme.dev` for the tests. Never run the tests against production.
  - The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.

log { id: "checkout#31", text: "Read the sender. The retry is in src/webhooks/send.rs." }
→ logged checkout#31

update_task { id: "checkout#31", comment: "Ring 0.17.12 fixes the advisory. I update Cargo.lock." }
→ checkout#31 [doing] P1 Add a retry to the Stripe webhook sender  tags:infra,payments  owner:codex  comments:1

ask_human { id: "checkout#31", timeout_s: 120, questions: [
    { header: "Backoff", question: "Which backoff do we use between the 3 retries?",
      options: [{ label: "1s, 4s, 16s" }, { label: "10s, 1m, 10m" }] },
    { header: "Alarm", question: "Do we send an alarm after the last retry?",
      options: [{ label: "Yes" }, { label: "No" }] }] }
→ checkout#31 answered by human:
  1. [Backoff] Which backoff do we use between the 3 retries? → 1s, 4s, 16s
  2. [Alarm] Do we send an alarm after the last retry? → Yes

  (no answer in the time:)
→ no answer after 120s; checkout#31 waits in awaiting_human; call wait_for_decision

update_task { id: "checkout#31", status: "review", comment: "Done. `cargo test` passes.", code: { commits: ["93ba57c"] } }
→ checkout#31 [review] P1 Add a retry to the Stripe webhook sender  tags:infra,payments  owner:codex  comments:2

  (the check commands of the project fail:)
→ error: check failed
  ✓ make fmt-check: passed (2 s)
  ✗ make test: failed (exit 101, 12 s)
  … the last 40 lines of the output of make test

list_tasks { query: "status:review", project: "checkout" }
→ checkout#13 [review] P1 Fix the race in the cart merge  tags:bug,cart  owner:claude-code  comments:5
  checkout#14 [review] P1 Reject coupons below zero  tags:bug,cart  owner:codex  comments:3
```

The claim of `next_task` is atomic: two agents never get the same card.
`next_task` gives only a task in `todo` with no owner.
An agent cannot change a task that another agent owns: `error: checkout#31 belongs to codex`.
A commit that is not in the repository is refused: `error: unknown commit c3f10ab`.

### A plan

```
propose_plan { plan: "Add Stripe payment intents to the checkout",
  summary: "Use the payment_intents API. The flag payments_v2 stays off in this release.",
  tasks: [
    { key: "new:1", title: "Add the payment_intents table", tags: ["payments"], priority: "P1", steps: ["Migration", "Model"] },
    { title: "Write the Stripe client", tags: ["payments"], waits_on: ["new:1"] },
    … ] }
→ plan 3 has 12 tasks and waits for the human

get_plan { plan: 3 }
→ … the draft with the changes and the comments of the human
```

### The memory

```
get_memory
→ memory of checkout (decisions of the human; follow them):
  - Use `api.acme.dev` for the tests. Never run the tests against production.
  - The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.

remember { note: "Stripe webhooks need the raw body for the signature check." }
→ the note waits for the human in checkout
```

### The memory of a member

```
my_memory { add: "The tests of checkout need Redis." }
→ your memory:
  - [4] The human wants one commit for each card.
  - [9] The tests of checkout need Redis.

my_memory { change: { id: 9, note: "The tests of checkout need Redis 7." } }
my_memory { delete: 4 }
```
