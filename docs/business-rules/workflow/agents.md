# Agent and member of a card

Index: [workflow.md](../workflow.md).

### Agent of a card

**Agent of a card** (P-41).
`Workflow::agent_for` selects the agent and its options (profile, model, effort) of a new run:

1. The agent that the human selected on the card.
2. The first row of "Agents by card" whose tag and priority match.
   A card with no priority is P2.
3. The agent of the rule.
   For `changes` with `keep_conversation` on, the agent of the rule `work` (P-63).
   The saved agent of `changes` stays and applies again when the option is off.

- The rule `review` always uses its own agent and options.
- A `changes` run that continues a conversation (P-61) keeps the agent and the options of the author.
  When the human selected the same CLI on the card, the options of the card apply.
  When the human selected another CLI, the run uses it with a new conversation.
- Only a human changes these values.
  An existing run keeps its agent.
  Only "Start over" of an author run (`work`, `changes`) selects the agent and its options again, as for a new run: a run of a plan with one agent that starts over gives no old values to its card (P-151).
  Only the reserve agent can take it (P-95).
- A project has at most 20 rows.
  A row needs a tag or a priority.
  A model, an effort and a profile are one word each.

### Context of a member

**Context of a member** (P-133).
Each new conversation of a member starts with a text of Kartaro: the name, the guideline, the notes with their IDs and the guidance about the memory (`Service::member_context`).

- This applies to the runs of the workflow (terminal, headless and ACP), "Run agent", the schedules and the conversations of a project.
  A conversation that continues does not get the text again.
- The text comes before the prompt.
  When the prompt is a command such as `/review`, the text comes after it, also in an ACP conversation.
  In an ACP conversation the view shows the text apart from the prompt.
- A conversation of a project always gets the context of the member.
  The option of the conversation controls only the instructions and the memory of the project.
- A conversation keeps its member (`agent_sessions.member_id`), also when another card continues it.
  An archived member does not count.
- The script of each start sets `KARTARO_MEMBER=<id>` for the member of the conversation.
  With no member, it removes the variable.
  The agent, the sandbox and `kartaro mcp-serve` get it from the script.
- "Run agent" of a card with a member runs as the member when the selected CLI is the CLI of the member.
  The menu "Run agent" of the card has one entry for the member.

### Defaults of the agents

**Defaults of the agents** (P-44).
`config.toml` has the default agent and, for each CLI, a profile, a model and an effort.
`Config::resolve` fills the empty parts at the start of a run, a plan or "Run agent":

1. An empty agent becomes the default agent.
   With no saved default agent, or a hidden one, it is the first visible CLI on the `PATH`; when none is installed, the first visible one (P-74).
   A saved default agent stays, also when it is not installed.
2. A choice with a profile gets no default, because the profile can have its own model.
3. In a choice without a profile, an empty model and an empty effort get the defaults of the CLI.
   The default effort applies only with the default model, because another model can refuse it (P-148).
   The default profile applies only when the profile, the model and the effort are all empty.
4. A value that stays empty gives no argument: the CLI decides.

- A run and a plan save the result.
  A later change of the defaults does not change them, also after "Continue".
  "Start over" of an author run fills the empty parts again, with the present defaults (P-151).
- A **profile** is an agent that the user made in the CLI, for example the agent `review` of OpenCode.
  Claude Code, Antigravity CLI, OpenCode, Copilot CLI and Junie have profiles.
  The profile needs permission for the tools of Kartaro, else a reviewer cannot send its verdict.
- OpenCode 1 starts a different agent when it does not know the profile or when it is a subagent.
  A workflow run then fails with the reason.
  OpenCode 2 gives its own error.

`with_choice` in `crates/core/src/session.rs` puts the options in the command.
An option replaces the same option of the command.

### A member as the choice

**A member as the choice** (P-132).
A choice is a member of the team (rule 30) or a standalone agent.
A card, a rule, a row of "Agents by card", a reviewer and a schedule can have a member.

- A saved choice of a member has only the ID.
  The core empties the agent, the model, the effort and the profile.
  A card with a member has no adjustment of the model or of the effort.
- At the start of a run, the core fills the choice with the present preset of the member.
  Then `Config::resolve` applies the defaults.
  The run saves the result and the member.
  A change of the preset applies only to the next runs.
- A run that waits in the queue with its values keeps them.
- A new run can take the choice of an old run: a `changes` run that continues a conversation, and the next card of a plan with one agent.
  When the member of that choice is archived, the run keeps the CLI and the options and has no member.
- A member on a card is a choice of the human on the card (point 1 above).
  The rule `review` uses only its reviewers.
- The reserve agent is a standalone agent, but its run keeps the member of the card (P-134).
  A plan can have a member (rule 21 in [code.md](../code.md), P-135).

| CLI | Profile | Model | Effort |
|---|---|---|---|
| Claude Code, Antigravity CLI, Junie, Grok | `--agent` | `--model` | `--effort` |
| Copilot CLI | `--agent` | `--model` | `--reasoning-effort` |
| Codex | No | `--model` | `-c model_reasoning_effort=` |
| Gemini CLI | No | `--model` | No |
| Pi | No | `--model` | `--thinking` |
| Command Code | No | `--model` | `--effort` |
| Cursor CLI | No | `--model` | The full name of the model in its list, for example `gpt-5.5-high`; it needs a model |
| OpenCode 1 | `--agent` | `--model` | `--variant`, only headless |
| OpenCode 2 | `--agent` | `--model` | `--model <model>#<effort>`, only headless; it needs a model |

- OpenCode updates itself, so Kartaro asks its version at each start.
  In a terminal, OpenCode 2 takes a profile or a model only with `opencode mini`, so Kartaro uses it then.
- When the CLI cannot take an effort in the mode of the run, the run starts without it.
- **Efforts of a model** (P-148).
  The field "Effort" shows only the efforts that the model takes.
  Codex, Junie, OpenCode, Cursor CLI, Antigravity CLI and Command Code tell them.
  The aliases of Claude Code take all its efforts.
  Grok 4.7 has none.
  A model of Pi with no thinking has none.
  In the other cases, for example Copilot CLI or a model name that the CLI does not list, the field shows all the efforts of the CLI, with a note.
  This check is only in the GUI fields: a value that is already saved stays.
- The list of Antigravity CLI has names such as `gemini-helium-high`.
  Kartaro shows `gemini-helium`, and the effort has its own field.
  In ACP, Kartaro divides a full name that the human wrote (P-148).
- A command can have the fields `{agent}`, `{model}` and `{effort}`.
  A custom agent needs them.
  A field without a value, or a value that the command cannot take, stops the run with the reason.

<a id="skip-the-permissions"></a>
