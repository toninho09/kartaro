# Conversations (ACP)

Index: [workflow.md](../workflow.md).

### Conversations (ACP)

An agent can work in a conversation through the Agent Client Protocol (P-80).
`crates/core/src/acp.rs` is the client, `service_acp.rs` has the writes, `dispatch/acp.rs` is the process.

- A stage has a mode: default, terminal, conversation or headless.
  The default is the one of the agent in `config.toml`: a conversation when "Use ACP" is on, else a terminal.
  "Use ACP" is on by default (P-88).
  The default is a terminal when the ACP program is not on the `PATH`, when Kartaro knows no ACP command for the agent, or when the choice has a profile.
  A saved stage with `headless` stays headless.
- A schedule can use default, conversation or headless.
  The default is a conversation in the same cases as for a stage, else headless.
- A Kartaro process is the client of the agent, not the board.
  `kartaro work` starts these runs too.
  A question then waits until a human opens the board.
- When a turn ends and the card is not complete, the run waits for a message.
  A schedule ends with its first turn.
- When the card is complete, the process ends after 30 s with no turn.
- The time limit does not count the time that the agent waits for a permission, an answer or a message.
- **Commands** (P-125).
  The agent gives the list of its commands in `available_commands_update`, also during `session/load`.
  A process that has no list yet uses the last list in the file of events of the conversation.
  A message is a command when it starts with `/` and the first word, without the `/`, is a name in the list.
  `/home/x is wrong` is a normal message.
  With no list, each message is normal.
  - A command goes alone: with no context of the project, no news about the plans and no text about questions.
    The next normal message gets them.
    Only the context of a member goes with the first command, after it (P-133).
  - Limit: the first context is only in the memory of the process.
    When the process ends after a command and before a normal message, the agent does not get it.
- **Files** (P-127).
  `crates/core/src/files.rs` has the list and the search of the files for `@`.
  - The list has the tracked and the new files of the folder of the conversation, without the ignored and the deleted ones, and the folders of these files.
    A folder without git has an empty list.
  - The search gives at most 50 paths with the letters of the text in their order, with no difference of case.
    First the names that start with the text, then the names that contain it, then the paths that contain it, then the others.
    In each part, the shortest path comes first.
    A text that is a folder of the list, with its `/`, gives only the content of the folder.
  - A mention is `@path` or `@"path with space"`, at the start of the message or after a space.
    For each mentioned file or folder that is in the folder of the conversation, the agent gets one `resource_link` after the text, with a `file://` URI.
    The text does not change.
    The punctuation at the end of a mention does not count when the path exists only without it.
  - A mention of a path that does not exist, or that goes out of the folder (`..`, symbolic link), is only text.
    Kartaro does not read mentions in the context.
    A command has no links.
- An answer to a permission is valid one time.
  With "Skip permissions", Kartaro selects the option `allow_once`, never `allow_always`.
  When there is no such option, it asks the human.
- **Questions** (P-83).
  The agent can ask the human in the conversation.
  The question does not go to the card and does not change its status.
  Decisions about the task use `ask_human`.
  - "Skip permissions" never answers a question.
    The first answer is the only valid one.
    The human can also skip the question.
    "Stop turn" and the end of the conversation cancel it.
  - Claude Code sends a form of ACP.
    A form with a field that Kartaro cannot show gets an error.
  - Codex, OpenCode, Antigravity CLI, Gemini CLI, Cursor CLI, Copilot CLI, Junie, Grok and the custom agent get the MCP server `kartaro-chat` (M-36) at each start of the conversation.
    Kartaro permits the tools of this server with no question.
  - Pi does not use the MCP servers of the client.
    Its process gets `KARTARO_TALK`, and the registered `kartaro mcp` then has the same tools.
    Kartaro adds a text to the first message that the process gets: use only `ask_in_chat` for a question in the conversation.
    The conversation does not show this text.
    Without it, Pi can select the question tool of an extension, which fails outside a terminal.
  - Command Code sends a question as a permission.
    A permission with 2 or more options, all `allow_once`, is a question.
    Cursor CLI does the same for its own question tool, with one more option, `__ask_question_skip__`.
    Kartaro does not show this option and sends it when the human skips the question (P-147).
- **Thoughts** (P-83).
  Kartaro sets `CLAUDE_CODE_THINKING_DISPLAY=summarized` for Claude Code, when the user did not set it.
  Claude Code sends a thought only when the model thinks.
- Kartaro sets the model and the effort with the options of the agent.
  Junie puts the provider before the model (`v1:12:jetbrains-ai:<model>`), so Kartaro finds the value that ends with the name.
  When the option has a list and the value is not in it, the start fails and the error shows the list.
  An option with no list takes any value.
  A profile does not work in a conversation: the start fails.
- Cursor CLI has one value for each model with each effort.
  Kartaro sends `parameterizedModelPicker` in `_meta` of `clientCapabilities` (P-146).
  Then Cursor CLI gives the names of the models and a separate option for the effort.
  The model `auto` of its list is `default` in ACP.
  The lists of Kartaro show the short name of each model one time, for example `claude-opus-5`, and the effort has its own field.
  The names of the list of the CLI have the model, the effort, `thinking` and `fast`, for example `claude-opus-5-thinking-high-fast`.
  The human can also write such a name.
  In ACP, Kartaro sends each part to its own option (P-147).
  An effort that the human selects replaces the effort of the name.
  With no selected effort, the effort of the name applies.
- Cursor CLI refuses a conversation in a folder that the user does not trust.
  The ACP command of Kartaro thus has `--trust`, as the headless command (P-147).
- At each start, also when a conversation continues, Kartaro writes the event `{"kind": "setup", "model": "…", "effort": "…"}` in the file of events (`runs/acp-<id>.jsonl`).
  Each value is the current value of the option of the agent with the category `model` or `thought_level`.
  Without the option, it is the choice of the human.
  With no value, the event does not have the key.
  A later change comes from the agent as `config_option_update`, in an event `update`.
- Claude Code, Codex, OpenCode, Command Code, Antigravity CLI, Junie and Grok use the same conversations in a terminal and through ACP, so "Continue" can change the mode.
  The other agents continue only in the mode of the start.
- Claude Code, Codex and Pi need one more program: `claude-agent-acp`, `codex-acp` and `pi-acp`.
  Kartaro installs it only when the human clicks "Install" in Settings → Agents (P-81).
  The error of a start shows the command.
