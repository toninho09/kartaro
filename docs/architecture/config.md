# Config and secrets

Index: [architecture.md](../architecture.md).

## Config file

`config.toml` is in the data folder (`~/.kartaro/` or `$KARTARO_HOME`).
Code: `crates/core/src/config.rs`, `config/gui.rs` (the `[gui]` section), `config/agents.rs` (the agent CLIs), `config/alerts.rs` (the `[alerts]` section), `config/integrations.rs` (the `[integrations]` section).

```toml
log_level = "debug"                             # the least important level in the service log: error, warn, info or debug (A-29)

[gui]
theme = "system"                                # light, dark or system
waiting_statuses = ["awaiting_human", "review"]  # the statuses that wait for the user
menubar_format = "code"                          # text of the menu bar counters: code, name or number (G-75)
talk_detail = "summary"                          # the work of the agent in a conversation: summary, changes or full (G-161)
my_tasks_query = "is:human is:open"             # the query of the "My tasks" view
quick_add_shortcut = "cmd-shift-k"              # global Quick add shortcut; absent = off
zoom = 100                                      # interface size in percent, 80 to 200 (G-98)
window_x = 100.0                                # board window from the last run
window_y = 80.0
window_width = 1400.0
window_height = 860.0
floating_x = 200.0                              # position of the floating card window (G-48)
floating_y = 120.0
last_view = "project:api"                       # the last project (G-159)
backlog_collapsed = false                       # the Backlog column is a strip on all the boards (G-134)
sounds = false                                  # system sounds for agent events (G-42)
celebrations = false                            # confetti when a move empties the review column (G-52, G-117)
activity_seen_at = 1766000000                   # time the user last opened the activity bell (G-44)

[gui.columns]
api = ["backlog", "todo", "doing"]              # visible columns of project `api`, in order

[prompts]                                       # default prompts that the user changed (G-112)
task = "Work on {ref} in Kartaro. Answer in Portuguese."

[agent_prompts]                                 # prompt per agent for "Copy prompt for" (G-46)
pi = "Work on {ref} in Kartaro. Read the task with get_task first."
```

- `waiting_statuses` gives the statuses that wait for the user.
  The menu bar item, the tray icon and the Dock badge use this list.
  The notifications use `notify_statuses` (G-154).
  The Settings window changes the list.
  The view "Waiting for me" does not use the list: it is a feed of the open questions of the agents (G-64).
- `menubar_format` gives the text of the counters of the menu bar item (G-75).
  The item shows one counter for each status of `waiting_statuses` that has cards, in board order.
  `code` shows a code and the number (`A2 R5 ✓3`, the default).
  `name` shows the name and the number (`Awaiting human 2 · Review 5 · Done 3`).
  `number` shows only the numbers (`2 · 5 · 3`).
  The Settings window changes the format.
- `talk_detail` gives how much of the work of an agent a conversation shows (G-161).
  `summary` (the default) shows one line between two messages.
  `changes` also shows the diffs.
  `full` shows each tool.
  The Settings window changes it.
- `my_tasks_query` gives the query of the "My tasks" view.
  The search syntax applies.
  An empty query hides the view.
  The Settings window changes the query.
- `quick_add_shortcut` gives the global shortcut of the Quick add window (G-28).
  An empty value turns it off.
  The Settings window changes the shortcut.
- `[gui.columns]` gives the visible columns and their order for each project key (G-30).
  A column that is not in the list is hidden.
  An empty list gives all 7 columns: a board keeps at least one visible column.
  A project without a key uses all 7 columns in the default order.
  The Settings window and the hidden-column strip change the list.
- `window_x`, `window_y`, `window_width`, `window_height` and `last_view` keep the window position, the size and the last project (G-39, G-159).
  The GUI writes them at quit.
  It uses the bounds only when they cross a display; the CLI `--project` and `--open` win over `last_view`.
- `backlog_collapsed` shows the Backlog column as a strip on all the boards (G-134).
  The default is `false`.
  The button in the header of the column changes it.
- `floating_x` and `floating_y` keep the position of the floating card window (G-48).
  The GUI writes them at quit and uses them only when the window crosses a display.
- `sounds` turns the system sounds on or off (G-42).
  The default is `false`.
  The Settings window changes it.
- `activity_seen_at` is the time the user last opened the activity bell (G-44).
  The default is absent.
  The items newer than this time are unread.
  `[gui.activity_seen]` has the time for each project key (G-159).
  A project uses the later of the two times.
- `[prompts]` has the changed default prompts (G-112, `crates/core/src/prompts.rs`): `task`, `work`, `changes`, `review`, `resume`, `continue`, `plan`, `plan_review`, `plan_changes` and `plan_continue`.
  A missing or empty value uses the text of Kartaro.
  `{ref}` is the card.
  `plan` and `plan_changes` have `{goal}`, `{plan}` and `{project}`.
- `[agent_prompts]` has one prompt per agent (G-46).
  `{ref}` becomes the task reference.
  A missing or empty value uses the prompt `task`.
  The Settings window changes the prompts.

- `[windows]` has the options that only Windows uses (A-28).
  `shell` is `git-bash` (default) or `powershell`.

- The GUI reads the file at start.
  A change in the Settings window writes the full file: it replaces the changes that the user made in the file after the start, and the comments.
  At quit, the GUI reads the file again and changes only the window position, the size, the position of the floating card window and the last project.
- No file: the default values.
- A file that Kartaro cannot read or parse: the file moves to `config.toml.bad`, so that the next save does not replace it.
  The GUI shows an error toast and uses the default values.
  The user can repair the copy and move it back.
  `kartaro run` and the processes of the agents do not move the file: they write the error to the service log, and `kartaro run` starts no agent until the file is correct.

The `[alerts]` section (P-108).
Kartaro does not write it while all the values are the defaults:

```toml
[alerts]
command = ""          # the shell command that sends an alert. Empty: off.
when = "always"       # "always", "board_closed" or "unanswered"
delay_minutes = 5     # 1 to 1440, only for "unanswered"
muted = []            # the events that do not go to the command, for example ["review"]
```

The `[integrations]` section (P-116) has the services that get the alerts.
Kartaro does not write it while all the values are the defaults.
`[alerts] when` and `delay_minutes` apply to all the destinations.
Telegram, Slack and ntfy have a send (business rules, section 29).

```toml
[integrations.telegram]
enabled = false
muted = []                  # the events that are off for this destination
chat_id = ""
chat_name = ""              # only to show the chat
bot_name = ""               # only to show the bot

[integrations.slack]
enabled = false
muted = []
mode = "webhook"            # "webhook" or "bot"
channel_id = ""             # only for "bot"
channel_name = ""           # only to show the channel
workspace = ""              # only to show the workspace of the bot

[integrations.ntfy]
enabled = false
muted = []
server = "https://ntfy.sh"
```

A destination is ready when it is on and has all that a send needs: `telegram` needs `chat_id` and the token; `slack` needs the webhook URL, or `channel_id` and the bot token; `ntfy` needs `server` and the topic (the token is optional).
`command` is ready when it is not empty.
Each destination is ready only when its switch is on: `enabled` for the services, and not `command_off` for the command.

## Secrets file

`secrets.toml` is in the data folder.
Code: `crates/core/src/secrets.rs`.
It has the secrets of the integrations, one key for each: `telegram_token`, `slack_webhook_url`, `slack_bot_token`, `ntfy_topic` and `ntfy_token`.

- Only the user can read the file (mode 0600 on Linux and macOS).
  Kartaro corrects a wider mode when it reads the file.
  On Windows the file has the access of the data folder.
- A write goes to a new private file, which then replaces `secrets.toml`.
- A file that Kartaro cannot parse gives an error with the line number.
  Kartaro does not change that file.
- The sandbox hides the file with the data folder.
  The backups have only the database.
