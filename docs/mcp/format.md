# Format of the arguments

Index: [mcp.md](../mcp.md).

## Rules

- `id` and `ids` are card references (`api#12`). `card` is the number of a task in a plan.
- A new task of a plan has a `key`, for example `new:1`, when another task waits for it.
- In a change, an absent field keeps its value. An empty value (`""`, `[]`) clears it.
- A step is `"text"` or `{text, done}`. A plan uses only the text.
- A field with a limit says it in its description, in the unit that `kartaro-core` counts.

## Operations of a plan

`revise_draft` and `propose_plan_change` take the same operations (M-d20261230-12):

- `{op: "create", key?, title, ...}`
- `{op: "change", card, ...}`: only the fields that change.
- `{op: "remove", card}`: no other field.

The other fields are `description`, `tags`, `priority`, `steps`, `waits_on`, `member` and `reviewers`.
`waits_on` replaces the list, with card numbers or keys.
An empty `priority` or `member` clears it. Empty `reviewers` means no reviewer.
Do not send another proposal from the same card (`id`) after a refusal unless the human asks again.
`propose_plan` stays for drafts.
