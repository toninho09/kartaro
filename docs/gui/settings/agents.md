# Settings: Agents, Prompts, Terminals, Storage, Log

Index: [settings.md](../settings.md).

### Settings: agents and system

- **Agents** ("Defaults" has "Use ACP" for each agent, on by default (P-88); "Run agent" has the ACP command of each agent, P-80.
  When the ACP adapter of an installed CLI is missing, its row in "Defaults" shows the npm command with "Copy command" and "Install", P-81)
  - **Connect** (G-40): one line for each of `claude`, `codex`, `agy`, `gemini`, `pi` (G-99), `opencode` (G-89), `cursor-agent` (P-46), `commandcode` (P-78), `copilot`, `junie` (P-86) and `grok` (P-147): the CLI name, its path when it is on the `PATH`, and the state from its config file (`Connected`, `Not connected` or `Unknown`).
    The config file is under `HOME`; `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `PI_CODING_AGENT_DIR`, `XDG_CONFIG_HOME`, `COPILOT_HOME`, `JUNIE_HOME` and `GROK_HOME` change the folder, as in the CLIs.
    OpenCode has no `mcp add` command: "Connect" adds the entry `mcp.kartaro` (`{"type": "local", "command": [<kartaro>, "mcp"], "enabled": true}`) to `~/.config/opencode/opencode.json` and keeps the other keys.
    For Cursor CLI, it adds `mcpServers.kartaro` to `~/.cursor/mcp.json` in the same way, and for Junie to `~/.junie/mcp/mcp.json`.
    A file that is not plain JSON (for example with comments) does not change, and the line shows the error.
    Pi needs a version with `pi mcp`.
    Without `HOME`, the state is `Unknown`.
    "Connect" runs the command of `kartaro connect`.
    A connected CLI shows "Reconnect", which runs the same command.
    When the CLI is not on the `PATH`, the button is "Copy command" and copies the command to the clipboard.
    The result of the command, or "Copied", shows in the line.
    The GUI reads the `PATH` of the login shell one time at start (A-17).
    After 5 s the read stops and the GUI uses its own `PATH`.
  - **Defaults** (P-44): the default agent, and one row for each visible CLI with its agent fields.
    With no saved choice, the default agent is the first installed CLI (P-74).
    The custom agent also has "Models of <name>", an optional list with commas.
  - **Agent fields** (P-44, `crates/gui/src/app/agent_picker.rs`): the CLI, "Profile", "Model" and "Effort".
    Settings, the workflow, the card and the plan use them.
    A field shows only when the CLI takes the option.
    An empty field shows the default.
    A click opens a list with a search.
    `Enter` takes the same name, else the first match, else the text.
    "Use “…”" takes a name that is not in the list.
    Each change saves at once.
    A change of the CLI empties the options.
  - **The lists** (G-197) come from the CLI (`crates/core/src/models.rs`), in the background, at the first open.
    The refresh button reads them again.
    Claude Code has no command for its models, so its list is fixed.
    Gemini CLI has no list.
    The efforts depend on the model (P-148).
    When the CLI tells them, the field takes no other effort.
    A new model empties the effort only when it does not take that effort; this can take some seconds, because Kartaro asks the CLI.
    Each row of the model list has a star.
    A click on the star adds the model to the favorites of the CLI or removes it, without closing the list or selecting the model.
    The favorites come first, in the order of the list of the CLI.
    `config.toml` saves them in `[agent_defaults.<cli>]` as `favorite_models`.
    A favorite that the CLI does not list does not show.
  - **Run agent** (G-86): three buttons for the terminal app (Terminal, iTerm2, Ghostty; `[gui] terminal_app`, default Terminal) and, for each CLI (Claude Code, Codex, Antigravity CLI, Gemini CLI, OpenCode, Pi, Cursor CLI, Command Code, Copilot CLI, Junie, Grok and the custom agent, G-89), two command fields: "In terminal" and "Headless".
    An empty field shows the default:
    - `claude {prompt}` / `claude -p {prompt}`.
    - `codex {prompt}` / `codex exec {prompt}`.
    - `gemini -i {prompt}` / `gemini -p {prompt}`.
    - `opencode --prompt {prompt}` / `opencode run {prompt}`.
    - `pi {prompt}` / `pi -p {prompt}`.
    - `cursor-agent {prompt}` / `cursor-agent -p --trust {prompt}`.
    - `commandcode {prompt}` / `commandcode -p {prompt}`.
    - `copilot -i {prompt}` / `copilot --allow-tool=kartaro -p {prompt}`.
    - `junie --prompt {prompt}` / `junie --task {prompt}`.
    - `grok {prompt}` / `grok --allow mcp__kartaro -p {prompt}`.
    - `<name> {prompt}` for the custom agent.
    "Save" writes `[agent_commands.<bin>]` in `config.toml`.
    `{prompt}` becomes the quoted prompt of the agent.
    The last line is "Custom agent": a name field and "Save".
    The name is the binary of the CLI, for example `aider`.
    "Save" writes `custom_agent` in `config.toml`, and the agent gets command fields and items in "Run agent".
    An empty name removes it.
    A name of a known CLI adds nothing.
    "Remove" in the row of the custom agent, next to "Save", removes it and its commands (G-97).
    Each agent has a checkbox (G-104).
    At the start, only the connected agents and the custom agent have a check (G-156).
    A click saves the choice in `hidden_agents` or `shown_agents` in `config.toml`, and "Connect" then does not change it.
    A CLI that is not on the `PATH` and has no saved command does not show in the menus (P-74); this page always shows it.
    An agent with no check does not show in the "Run agent" menus, the palette, the `+` of the task dialog and the agent list of the workflow.
    When no agent has a check, the "Run agent" menus do not show.
    A workflow rule that uses a hidden agent continues to use it.
    The column "Skip permissions" has one checkbox for each agent that has such an option (P-79, `skip_permissions` in `config.toml`, off by default).
    A click saves it.
    The fields continue to show the command without the option ([the options](../../business-rules/workflow/chats.md#skip-the-permissions)).
  - **Stop and clean up** (P-50): "Warn when quiet for" (5, 15, 30 or 60 min, or "Never", default 15 min, `quiet_minutes`, P-57), "Force stop after" (5, 10, 30 or 60 s, default 10 s, `stop_grace_s`) and "Delete stashed changes after" (1, 7 or 30 days, or "Never", default 7 days, `merge_stash_days`).
    `config.toml` also permits other values.
- **Prompts** (G-112): the texts that Kartaro gives to the agents.
  Each field shows the text in use.
  "Save" writes it in `[prompts]` in `config.toml`; "Restore default" (it asks first) or an empty field gives the text of Kartaro again.
  "Restore all defaults" at the top asks first, then deletes all the texts of the page, also the texts for one agent.
  The texts of the projects stay.
  A text without a necessary field, for example `{ref}`, gives an error and does not save.
  `{project_instructions}` becomes the instructions from the Project page of the project; it disappears when they are empty (P-69).
  `{moves}` becomes the moves that the agent can do with the settings of the project; only "Author", "Changes", "Reviewer" and "Continue" have it (M-37).
  - **Cards**: "Work on a card", for "Run agent" and "Copy prompt for".
  - **Workflow**: "Author", "Changes", "Reviewer", "Start over" (the text after the prompt when an agent starts again with a new conversation) and "Continue" (the prompt for the same conversation).
    The text in the Workflow page of a project wins.
  - **Plans**: "Plan with agent", "Review a plan", "Changes to a plan" and "Continue a plan".
  - **For one agent** (G-46): one field for each agent of the board (`Service::agents()`), in place of "Work on a card".
    "Save" writes `[agent_prompts]`.
- **Terminals**: "Font size" (10 to 20 points, default 13, `[gui] terminal_font_size`) and "Idle after" (2 to 60 seconds, default 5, `[gui] terminal_idle_s`): after this time with no output, a terminal shows as idle, not as working (G-88).
  "Save" applies the value to the open terminals at once.
  A value out of the range gives an error and does not save.
  "Close finished terminals" (on by default, `[gui] close_finished_terminals`) closes the terminal of a workflow run when its work is done (G-140).
- **Storage** (P-53): "Clean up" has the age of the archived cards (30, 90 or 180 days, default 90, `cleanup_days`), the number of cards and files that go away, and the button "Clean up old content", which asks first (G-162).
  "Space in use" shows the size of the database, the attachments, the scripts and logs of the agents, the backups and the worktrees.
  "Warn above" has the limit: 500 MB, 1 GB (default), 5 GB or "No limit" (`storage_limit_mb`, 0 = no limit).
- **Log** (G-128, `settings/log.rs`): the service log (A-29), the newest line first, at most 1,000 lines.
  "Error", "Warn", "Info" and "Debug" show this level and the more important ones; the page opens with "Info".
  The text box searches the card, the operation, the source and the text.
  A click on a line shows its full text with "Copy".
  "Open file" opens the file in the default app.
  "Record from" is `log_level`: the board uses it at once, the other processes at their next start.
  The page reads the file again each 2 s.
