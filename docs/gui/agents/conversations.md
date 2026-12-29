# Conversations

Index: [agents.md](../agents.md).

## Conversations (ACP, P-80)

`crates/gui/src/app/conversation/`: `mod.rs` has the state, `view.rs` the elements, `events.rs` reads the file of events.
The rules are in [workflow.md](../../business-rules/workflow/acp.md#conversations-acp).

- A conversation has an item in TERMINALS and a tab in the task dialog, as a terminal has.
  On the page of a plan it takes the place of the terminal.
  A conversation of a project is only on its page (G-160).
- It shows your messages, the text of the agent, its work, its steps and its errors.
  `[gui] talk_detail` in Settings → Appearance selects how the work shows (G-161):
  - **Summary** (the default): the tools, the changed files and the thoughts between two messages are one line, for example `Read 5 files · Ran 2 commands · Changed 1 file`.
    A click opens the details below the line.
    The line has an icon while a tool works.
  - **Summary and file changes**: the same line, but each changed file shows its diff.
  - **All details**: each tool, each changed file with its diff, and each thought (closed).
    A click on a tool opens its input and output.
- The line counts a file one time.
  It does not count a tool that failed, but the details show it.
  A tool with no known kind, for example a tool of an MCP server, counts in `Used 2 tools`.
  A line of thoughts only shows "Thinking".
- When the agent asks for a permission, a card above the message field has one button for each option of the agent.
- When the agent asks a question (P-83), the same place shows the answer form of the cards.
  "Skip" gives no answer, and the agent continues.
  A second click on a selected option clears it, also in the form of a card.
  The human can then send only the text.
  The field "Other answer..." does not show when the agent accepts only its options.
  The answered question stays in the conversation.
- `enter` sends the message, `shift-enter` makes a new line.
  A message during a turn waits for the end of the turn.
  "Stop turn" stops the work, and the conversation stays open.
  "End conversation" stops the agent.
- **Commands** (P-126).
  A menu shows above the field when the message starts with `/` and the cursor is in the first word.
  It has the commands of the last `available_commands_update` of the conversation, also after its end.
  It shows first the names that start with the word, then the names that contain it, with no difference of case.
  Each row has the name and the description on one line.
  `up` and `down` move the selection.
  `enter`, `tab` or a click put `/name ` in the field, and send nothing.
  `esc` closes only the menu, until the text changes.
  With no row, the keys work as usual.
- **Files** (P-128).
  The same menu, with the same keys, shows the files and folders of the folder of the conversation when the word of the cursor starts with `@`, at the start or after a space.
  `name@email.com` does not open it.
  Each row has the icon, the name and the path.
  The list is read in the background each time the menu opens.
  A file replaces the word with `@path `, or `@"path with space" `.
  A folder gives `@folder/` with no space, and the menu shows its content.
  A folder with a space gives `@"my folder/"`, with the cursor before the last quote.
  To mention the folder, close the menu with `esc`: the cursor goes after the quote and a space.
  Without git or with no result, there is no menu.
- A line below the field shows the agent, the model, the effort, the context and the cost, for example `Claude · claude-opus-5-6 · high · Context: 7% (66k/1.0M) · $0.27`.
  It shows only what is known.
  The data depends on the agent: Codex, for example, sends no cost.
  The cost is the total of the conversation in US dollars, as the agent reports it, and it changes when the agent sends it (Claude: at the end of each turn).
  A cost of zero does not show.
  With Claude, the line ends with the use of the limit of the plan, for example `5h: 79% · Week: 29%`.
  The tooltip has the local time when each window starts again.
  A window that started again after the last update does not show.
  In a narrow window the line breaks (G-177).
- A conversation that waits for a permission, an answer or a message counts in "Waiting for me" and in the Dock badge, and sends one notification.
  After a card is complete, it does not wait for you.
- When you answer the question of a card after the end of the turn, the agent does not get the answer.
  The conversation then shows "Your answer came late.
  Send a message to continue", and the notification has the same text (G-169).
- The agent does not stop when the board closes.
  The conversation shows again at the next start.
- The view reads only the new bytes of the file, each 150 ms, while it shows.
- `--screenshot --open talk` shows the first open conversation (`make shot OPEN=talk`).
  `talk-commands` also opens the menu of the commands, and `talk-files` the menu of the files.
  The sample data of `scripts/docs-shots.sh` has a conversation with commands.

## Conversations of a project (P-89, G-160)

`crates/gui/src/app/chats.rs`.
The page "Conversations" is below "Plans" in the sidebar.
The rules are in [workflow.md](../../business-rules/workflow/chats.md#conversations-of-a-project-p-89).

- **List**: "New conversation", then the conversations, the newest creation first.
  A message or a new start of the agent does not change the order.
  A row has the state, the title, the agent and the age since the creation.
  The icon shows the state, with a tooltip: the green loader ("Working"), the bell ("Asks a question" or "Waits for your permission"), a green message ("Active") or a faint message ("Ended").
  The header of the conversation has the same icon.
- **Unread** (P-112, G-175): a row with an answer that you did not see has a semibold title and a dot with the tooltip "New messages".
  The item "Conversations" of the sidebar shows a dot when the project has one.
  The conversation becomes seen when it shows in an active window.
- **New conversation**: the message, the agent, the model, the effort and the checkbox "Send the instructions and the memory of the project".
  The checkbox is on for each new conversation.
  The conversation shows this text closed, above your first message.
  `enter` sends.
  When the start fails, the message shows the reason and the text stays in the field.
- **Conversation**: the same view as for a card.
  After the end, the field stays: a message starts the agent again.
- **Idle close** (P-114): after 1 hour with no work, the process of the agent closes and the conversation shows as ended.
  A message continues it.
  See [workflow.md](../../business-rules/workflow/chats.md#conversations-of-a-project-p-89) for the exceptions.
- **Plan** (P-105, G-172): ask the agent for a plan.
  A line below the header shows the number and the state of the open plan, with "Open plan".
  On the page of the plan, the tab "Agent" shows the conversation, and "Ask for changes" sends the request there.
  A failed plan has "Continue", but no "Start over".
- **Pin** (P-113, G-176): "Pin" or "Unpin" is in the right click menu of the row, above "Delete…", also while the agent runs.
  With a pin, the list has the section PINNED and then CONVERSATIONS.
  A pinned one shows only in PINNED.
  When all are pinned, the second label does not show.
  With no pin, the list has no labels.
- **Delete…**: in the right click menu of the row and in the header, only after the end.
  It asks first.
- When the agent answers and the conversation does not show, Kartaro sends one notification (`conversation_waiting`).
- `Esc` goes back to the board.
  The palette has "Conversations of `<project>`" and "New conversation in `<project>`".
  The menu of a project in the switcher has "New conversation…".
- `--open chats` shows a new conversation in a screenshot, `--open chat` the last conversation.
