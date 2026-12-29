# Settings: General to Git servers

Index: [settings.md](../settings.md).

### Settings

Sidebar "Settings" or the palette command "Settings" opens it (G-94).
The dialog has a list of pages on the left and the page on the right.
The list has two titles, "App" and "Project: <name>" (G-133); the settings dialog of one project has no titles.
The page body scrolls.
Each section of a page is a rounded group with an icon and a title (G-78).
Each change saves at once in `config.toml` or in the database, except the fields with a "Save" button.

- **General**
  - **My tasks**: the query field and "Save".
    Kartaro saves the query in `config.toml` (`[gui] my_tasks_query`).
    The view "My tasks" uses this query.
    The query uses the [search syntax](../../search.md).
  - **Quick add**: the global shortcut record field (G-28, G-57).
    Kartaro saves the shortcut in `config.toml` (`[gui] quick_add_shortcut`).
    A click on the field starts the record: press a modifier and a key, for example `cmd-shift-k`, `ctrl-alt-space` or `cmd-f2`.
    At least one of `cmd`, `ctrl` or `alt` is necessary.
    The field shows the keys as key caps.
    `Esc` cancels the record, `Backspace` clears the shortcut and "Clear" turns it off.
    When macOS cannot register the shortcut (another app has it, or the key is not on the keyboard layout), an error toast shows, Kartaro does not save it and the old shortcut stays active.
  - **Data**: the data folder (`KARTARO_HOME`) with "Open in Finder" ("Open folder" on Linux), the settings file `config.toml` with "Open config.toml" (Kartaro reads it at start), and the path of the database.
    It also shows the path of the backups (A-22).
  - **About**: the version of Kartaro.
- **Appearance**: Light / Dark / System, the code font size (10 to 20 points, default 13, `[gui] code_font_size`): it changes the code review diff and the other code and mono texts at once, multiplied by the zoom; the terminals keep their own font size.
  And the "Celebration" switch for the confetti (default off, G-52, G-117, `[gui] celebrations`).
  "Conversations" has "Work of the agent": "Summary" (default), "Summary and file changes" or "All details" (G-161, `[gui] talk_detail`).
  The open conversations change at once.
- **Notifications**
  - **Waiting for me**: one button for each status (G-16).
    The selected statuses are the statuses that wait for you.
    Kartaro saves the list in `config.toml` (`[gui] waiting_statuses`).
    The Dock badge, the menu bar counters and the tray icon use this list.
    The notifications have their own list (G-154).
    The view "Waiting for me" is a feed of open questions and does not use this list (G-64).
  - **Alerts**: "Notifications" turns all the system notifications on or off (default on, `[gui] notifications`).
    When it is off, the three groups "Notify me about" are disabled.
    "Send test" posts a test notification, also when the notifications are off, and a toast shows the result or the error (G-100).
    "Dock badge" turns the badge of the Dock icon on or off (default on, `[gui] dock_badge`).
    "Sounds" turns the system sounds on or off (default off, G-42, `[gui] sounds`).
  - **Notify me about cards** (G-154): one button for each status.
    A card that an agent moves to a selected status sends a notification (default: Awaiting human and Review, `[gui] notify_statuses`).
    A `config.toml` without the key starts with the list `waiting_statuses`.
  - **Notify me about progress** and **Notify me about problems** (G-154): one switch for each kind, all on by default.
    `[gui] muted_notifications` has the kinds that are off.
    [system.md](../system/windows-notifications.md#notifications) lists the kinds.
  - **Away from the computer**: one line with "Open Integrations", which shows the page Integrations.
  - **Menu bar**: "Counters" shows or hides the counters next to the icon (default on, `[gui] menubar_counters`).
    The icon and its menu always stay.
    "Format" has one button for each format of the counters (G-75): "Code and number", "Name and number" and "Numbers" (`[gui] menubar_format`).
    The item of the menu bar changes at once.
- **Integrations** (G-180, `settings/integrations.rs`; only in the general settings): the external alerts and the git servers.
  - **Send alerts**: "Send" (`[alerts] when`) and "Wait" for all the destinations, and the warning that the text goes through the service that you choose.
  - **Alerts**: one row for each destination: icon, name, state ("Not connected", "On", "Off" or "Error" when the last send failed), the last send and its error (`Service::last_deliveries`), a switch and a part that opens with the form and the switches of the events.
    The rows are "Telegram", "Slack", "ntfy" and "Custom command".
    The switch keeps the text of the command (`[alerts] command_off`).
    "Command" saves with "Save" or Enter; an empty command disconnects the row.
    "Send" is "Always", "Only when the board is closed" or "When nobody acts", and the last one has a "Wait" field in minutes (1 to 1440).
    One switch for each of the 11 events saves `muted`; the switches are disabled until a command is saved.
    "Send a test" runs the command of the field out of the thread of the interface, also with all the events off, and a toast shows the result.
    These switches and the local notifications are independent.
  - **Telegram** (G-181, `settings/telegram.rs`): not connected, the row has a hidden field for the token of the bot and "Connect".
    The check runs in the background.
    Then the row shows the name of the bot, "Open Telegram", the message `/start <code>` with "Copy", "Waiting for your message…" and "Cancel".
    When the chat comes, Kartaro saves the token in `secrets.toml` and the chat and the bot name in `config.toml`, turns the destination on and sends a test.
    Nothing is saved before this.
    "Cancel", the close of the dialog or another dialog stops the wait.
    Connected, the row shows the bot and the chat, "Send a test", "Disconnect" (it asks first, then deletes the token) and the switches of the events.
    The saved token never shows.
    An error shows the text of the core in the row.
  - **Slack** (G-182, `settings/slack.rs`): "Way" selects "Webhook (recommended)", with one fixed channel, or "Bot", with a channel that the user selects.
    Webhook: a hidden field for the address, a text on how to make it and "Connect", which sends a test and saves only when the test works.
    Bot: the scopes of the app with "Copy", a hidden field for the token and "Connect", which checks the token and shows the workspace and the channels, with a search, "Refresh", "Cancel" and a hint to invite the bot.
    The list shows 8 channels at most.
    A click on a channel sends a test, then saves and turns the destination on.
    Connected, the row shows the way, the workspace and the channel when known, "Send a test", "Change the channel" (bot), "Disconnect" (it asks first) and the switches of the events.
    A change of the way deletes the old secret only when the new connection works.
    The saved secrets never show.
    "Cancel", the close of the dialog or another dialog drops the call that runs.
  - **ntfy** (G-183, `settings/ntfy.rs`): the server (default `https://ntfy.sh`), the topic with "Generate", a hidden field for the optional access token and "Connect", which sends a test and saves only when the test works.
    The row says that on a public server each person who knows the topic can read the alerts, and warns, with no block, when the server is `http://`.
    Connected, the row shows the server and if it has a token, "Copy the topic" (the only secret that the human can copy after the save; the page does not print it), "Send a test" and "Disconnect", which asks first and deletes the topic and the token.
  - **Git servers**: GitHub and GitLab with the login that `gh auth status` and `glab auth status` give (not installed, no login, no answer, account and host) and the command `gh auth login` or `glab auth login` with "Copy".
    The check runs in the background when the page opens.
    Kartaro saves no token of these.
    The repository is in the settings of each project.
