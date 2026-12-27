# GUI: Agents

Index: [gui.md](../gui.md).

## Workflow

The page Workflow of the settings has these parts (G-105, `settings/workflow.rs`, `settings/workflow_flow.rs` and `settings/reviewers.rs`):

- **Autonomy** (P-84, G-152, `app/autonomy.rs`): the cards "Off", "Assisted" and "Automatic". A click changes the settings below. When cards are ready, it asks before it starts agents. No card is selected when the values are "Custom". With "Automatic", a note names the agents that can stop to ask for permissions, with a button for "Skip permissions".
- **Diagram** (G-106): the columns Todo, Doing, Review and Done. Each agent is in the column that starts it: "Author" (new card) and "Changes" (back from Review) in Todo, "Reviewer" in Review. Doing shows the number of authors that work, "Reviewer" shows its own number. The arrows are the moves of a card: an accent arrow needs no human. The way back tells who can ask for changes: you, or also the reviewer when "Review rounds" is 1 or more and "Reviewer" and "Changes" are on. A stage that is on has the accent color. A stage that is off is dashed. A click selects a stage.
- **Options of the selected stage**: the switch, the agent fields (P-44, with "Default agent"), "Opens in" (default, terminal, conversation or headless, P-80) and the prompt, a field with more than one line. "Author" also has the switch "Same agent for the cards of a plan" (P-72, off by default). "Reviewer" also has the switch "Approve automatically" (P-84); the arrow from Review to Done then has the accent color. "Changes" also has the switch "Continue the conversation" at the top (P-61, on by default). When it is on, the agent fields of "Changes" do not show, and the diagram shows "Same as Author" (P-63). When cards are ready, the switch asks before it starts agents. A headless stage shows a note about permissions with a link to the Agents page. When the agent is Claude Code with no headless command of the user, "Permit" saves the command of P-75 for all the projects. The note does not show when the command of the agent skips the permissions (P-79).
- **Reviewers** (P-122, in the options of "Reviewer"): the button "Add reviewer". With 2 or more reviewers, also the list with the name and the agent of each one. A click selects a reviewer: "Name", the agent fields, "Opens in" and the prompt are then for that reviewer. The arrows change the order and "×" removes a reviewer. The first reviewer does not move and you cannot remove it: the switch of the stage turns off the review. "Order" has "One after the other" (default) and "At the same time". A warning shows when "Runs of a card" is smaller than 1 + the number of reviewers, because a round cannot end. A name saves on Enter or when the field loses the focus. The diagram then shows the number of reviewers in place of the agent.
- **Agents by card** (P-41): the rows that select an agent and its options by tag and priority, with the number of cards in Todo. The arrows change the order. "Add" or `Enter` saves the new row.
- **Limits**: the concurrency as three cards, the numbers with "−" and "+", and the agent fields "Reserve agent" (P-95, G-167, "None: wait for the reset" by default). Each click saves.
- A project with no linked folder shows "Link repository folder…" at the top.

The board starts the agents of the workflow while it is open (`crates/gui/src/app/workflow.rs`). The work is in a background thread with its own database connection. It looks for changes each second, and does a full step at least each 5 seconds. A terminal rule opens a terminal under TERMINALS. It does not open a dialog and does not take the focus.

A card shows a mark next to its age: an agent runs, the card waits in the queue, or the run failed. The tooltip gives the reason.

The card that the workflow of the project starts next shows a `Next` pill after its reference, in the color of the agent work (G-144). The pill is the first candidate that can start now, else the first candidate with no obstacle of its own. The obstacles of the card are a wait on another card, a dependency with no merge in the base branch, the run limit, the budget of the card, and the merge queue. The limits of the project and of the day do not move the pill: the tooltip `Next card for the agents` gives the reason. A project whose workflow rules are off shows no pill. A filter does not move the pill to another card.

A card has a comparison icon when its branch changes the same files as another card (P-59): red for a conflict, gray for the same files. The tooltip has the cards and the files. An orange triangle in place of the run icon is a quiet agent (P-57).

## Terminals

The sidebar section TERMINALS has one item for each open terminal of the project and "New terminal" (G-87). A terminal belongs to the project where it started, also a shell. "All projects" lists all the terminals, with the mark of their projects (G-159). The terminals of the other projects continue to run, and a bell counts in the project switcher.

- "New terminal" starts the login shell of the user. The folder is the linked repo folder of the current project, else the home folder. The name is the name of the folder.
- A click on an item shows the terminal in the main area, in the place of the board. The header shows the state icon, the name, the state (see below) and "Close". A click on a page or a view takes its place. When you open a terminal of another project, for example from the palette, the window goes to that project. The process continues when the terminal is not visible.
- The terminal gets all keys except the cmd shortcuts of the app. Enter, escape, tab and shift-tab go to the program (completion in the shell), not to the dialog or the focus of the window. cmd-c copies the selection and cmd-v pastes.
- Shift+Enter and Ctrl+Enter break the line in an agent CLI (`\n`, G-139). In a shell they run the command, as Enter.
- When the process ends, the item shows `exited` and the terminal stays open with its text. "Close" removes it.
- The board closes the terminal of a workflow run by itself (G-140) when the run is `done` for 30 s and the terminal is idle or exited. A terminal that shows stays open until you leave it. A terminal whose task waits for an answer stays open. The bell does not keep it open. The terminals of failed and cancelled runs, of "Run agent", of plans and of the user stay open. The switch is "Close finished terminals" in Settings → Terminals.
- Each item shows the state of its terminal (G-88). The first state that applies is used:
  1. **Exited**: a muted terminal icon and `exited`.
  2. **Waits for your answer**: the task of a "Run agent" in Kartaro is in `awaiting_human`. A bell icon in the question color that pulses. The moving icons have 8 steps, because each step draws the window again.
  3. **Needs you**: the program rang the bell (`BEL`). A bell icon in the question color. The bell pulses. Input in the terminal or a click on the item clears it.
  4. **Working**: output in the last 5 s. The same title again, with no change of the screen, is not output (G-146): Command Code sends it each 5 s when it is idle. A green loader icon that turns.
  5. **Idle**: no output for 5 s. A muted terminal icon that does not move.
- An accent dot shows when a terminal that is not visible has new output.
- The item of a "Run agent" in Kartaro also shows the mark of its project (G-91), tooltip the project name. A free shell from "New terminal" shows no project mark.
- The item of a "Run agent" in Kartaro for a task also shows the status icon of its task. A `doing` task with an expired lease (P-15) shows a warning clock. Kartaro reads the status at each reload of the board.
- The tooltip of the item and the header of the terminal show the state, the task status and the title that the program sets (OSC 0 or 2).
- A terminal that rang the bell counts in "Waiting for me" and in the Dock badge. "Waiting for me" shows it at the top of the feed with "Open terminal". The menu bar item has `<name> · needs you`, and a click shows the terminal. A terminal whose task waits for an answer counts only one time, as the question.
- Claude Code rings the bell when it waits for you only with the setting `preferredNotifChannel` set to `terminal_bell` (`claude config set --global preferredNotifChannel terminal_bell`).
- A right click on an item has "Rename…" and "Close". "Close" on a running terminal asks first, then sends SIGHUP to the process.
- The terminal has the keyboard: the shortcuts of the board do not work in it. `cmd-c` copies the selection, `cmd-v` pastes (bracketed paste when the program asks for it). The other `cmd` shortcuts (`cmd-k`, `cmd-q`) stay with the app. Option is Meta (`option-b` sends `ESC b`).
- Mouse: drag selects, a double click selects a word, a triple click selects a line. The wheel scrolls the history (10,000 lines). A program that asks for the mouse (Claude Code in full screen, `tmux`, `htop`) gets the wheel events. Another full screen program (`less`, `vim`) gets arrow keys.
- Colors: the 16 ANSI colors come from the theme; 256 colors and true color work. The font is the mono font of the theme, 13 px.
- `cmd-q` or "Quit Kartaro" with running terminals shows "Quit Kartaro?" with the count. "Quit" stops the processes (SIGHUP) and waits for at most 1 s. The terminals do not open again after a restart.
- `--screenshot --open terminal` opens a new terminal before the capture (`make shot OPEN=terminal`).

## Conversations (ACP, P-80)

`crates/gui/src/app/conversation/`: `mod.rs` has the state, `view.rs` the elements, `events.rs` reads the file of events. The rules are in [workflow.md](../business-rules/workflow.md#conversations-acp).

- A conversation has an item in TERMINALS and a tab in the task dialog, as a terminal has. On the page of a plan it takes the place of the terminal. A conversation of a project is only on its page (G-160).
- It shows your messages, the text of the agent, its work, its steps and its errors. `[gui] talk_detail` in Settings → Appearance selects how the work shows (G-161):
  - **Summary** (the default): the tools, the changed files and the thoughts between two messages are one line, for example `Read 5 files · Ran 2 commands · Changed 1 file`. A click opens the details below the line. The line has an icon while a tool works.
  - **Summary and file changes**: the same line, but each changed file shows its diff.
  - **All details**: each tool, each changed file with its diff, and each thought (closed). A click on a tool opens its input and output.
- The line counts a file one time. It does not count a tool that failed, but the details show it. A tool with no known kind, for example a tool of an MCP server, counts in `Used 2 tools`. A line of thoughts only shows "Thinking".
- When the agent asks for a permission, a card above the message field has one button for each option of the agent.
- When the agent asks a question (P-83), the same place shows the answer form of the cards. "Skip" gives no answer, and the agent continues. A second click on a selected option clears it, also in the form of a card. The human can then send only the text. The field "Other answer..." does not show when the agent accepts only its options. The answered question stays in the conversation.
- `enter` sends the message, `shift-enter` makes a new line. A message during a turn waits for the end of the turn. "Stop turn" stops the work, and the conversation stays open. "End conversation" stops the agent.
- **Commands** (P-126). A menu shows above the field when the message starts with `/` and the cursor is in the first word. It has the commands of the last `available_commands_update` of the conversation, also after its end. It shows first the names that start with the word, then the names that contain it, with no difference of case. Each row has the name and the description on one line. `up` and `down` move the selection. `enter`, `tab` or a click put `/name ` in the field, and send nothing. `esc` closes only the menu, until the text changes. With no row, the keys work as usual.
- **Files** (P-128). The same menu, with the same keys, shows the files and folders of the folder of the conversation when the word of the cursor starts with `@`, at the start or after a space. `name@email.com` does not open it. Each row has the icon, the name and the path. The list is read in the background each time the menu opens. A file replaces the word with `@path `, or `@"path with space" `. A folder gives `@folder/` with no space, and the menu shows its content. A folder with a space gives `@"my folder/"`, with the cursor before the last quote. To mention the folder, close the menu with `esc`: the cursor goes after the quote and a space. Without git or with no result, there is no menu.
- A line below the field shows the agent, the model, the effort, the context and the cost, for example `Claude · claude-opus-5-6 · high · Context: 7% (66k/1.0M) · $0.27`. It shows only what is known. The data depends on the agent: Codex, for example, sends no cost. The cost is the total of the conversation in US dollars, as the agent reports it, and it changes when the agent sends it (Claude: at the end of each turn). A cost of zero does not show. With Claude, the line ends with the use of the limit of the plan, for example `5h: 79% · Week: 29%`. The tooltip has the local time when each window starts again. A window that started again after the last update does not show. In a narrow window the line breaks (G-177).
- A conversation that waits for a permission, an answer or a message counts in "Waiting for me" and in the Dock badge, and sends one notification. After a card is complete, it does not wait for you.
- When you answer the question of a card after the end of the turn, the agent does not get the answer. The conversation then shows "Your answer came late. Send a message to continue", and the notification has the same text (G-169).
- The agent does not stop when the board closes. The conversation shows again at the next start.
- The view reads only the new bytes of the file, each 150 ms, while it shows.
- `--screenshot --open talk` shows the first open conversation (`make shot OPEN=talk`). `talk-commands` also opens the menu of the commands, and `talk-files` the menu of the files. The sample data of `scripts/docs-shots.sh` has a conversation with commands.

## Conversations of a project (P-89, G-160)

`crates/gui/src/app/chats.rs`. The page "Conversations" is below "Plans" in the sidebar. The rules are in [workflow.md](../business-rules/workflow.md#conversations-of-a-project-p-89).

- **List**: "New conversation", then the conversations, the newest creation first. A message or a new start of the agent does not change the order. A row has the state, the title, the agent and the age since the creation. The icon shows the state, with a tooltip: the green loader ("Working"), the bell ("Asks a question" or "Waits for your permission"), a green message ("Active") or a faint message ("Ended"). The header of the conversation has the same icon.
- **Unread** (P-112, G-175): a row with an answer that you did not see has a semibold title and a dot with the tooltip "New messages". The item "Conversations" of the sidebar shows a dot when the project has one. The conversation becomes seen when it shows in an active window.
- **New conversation**: the message, the agent, the model, the effort and the checkbox "Send the instructions and the memory of the project". The checkbox is on for each new conversation. The conversation shows this text closed, above your first message. `enter` sends. When the start fails, the message shows the reason and the text stays in the field.
- **Conversation**: the same view as for a card. After the end, the field stays: a message starts the agent again.
- **Idle close** (P-114): after 1 hour with no work, the process of the agent closes and the conversation shows as ended. A message continues it. See [workflow.md](../business-rules/workflow.md#conversations-of-a-project-p-89) for the exceptions.
- **Plan** (P-105, G-172): ask the agent for a plan. A line below the header shows the number and the state of the open plan, with "Open plan". On the page of the plan, the tab "Agent" shows the conversation, and "Ask for changes" sends the request there. A failed plan has "Continue", but no "Start over".
- **Pin** (P-113, G-176): "Pin" or "Unpin" is in the right click menu of the row, above "Delete…", also while the agent runs. With a pin, the list has the section PINNED and then CONVERSATIONS. A pinned one shows only in PINNED. When all are pinned, the second label does not show. With no pin, the list has no labels.
- **Delete…**: in the right click menu of the row and in the header, only after the end. It asks first.
- When the agent answers and the conversation does not show, Kartaro sends one notification (`conversation_waiting`).
- `Esc` goes back to the board. The palette has "Conversations of `<project>`" and "New conversation in `<project>`". The menu of a project in the switcher has "New conversation…".
- `--open chats` shows a new conversation in a screenshot, `--open chat` the last conversation.

## Members of the team in the agent fields (P-138)

`app/agent_picker.rs` and `app/members.rs`. A project with no team looks as before.

- The menu of the agent fields shows the empty choice (when there is one), then the active members (`Ana · Claude Code`), then the CLIs. These places have it: the agent of a card, the stages and the reviewers, "Agents by card", the schedules (card and agent) and a new conversation and the plan dialog (the planner). The reserve agent, Settings → Agents and the page "Team" do not.
- With a member, the fields of the profile, the model and the effort are hidden. A short text shows the preset: the CLI, then the profile, the model and the effort.
- The members are in memory and a reload reads them. The render runs no SQL (G-67).
- The warning "Ana can review their own work." shows below the reviewers when a member reviews (the stage is on) and is also the author of the stage "Author" or of a row of "Agents by card". The same warning shows below the agent of a card whose member reviews. It does not stop a save.
- A member shows by name with the CLI as the second text: on the card (a chip, the tooltip has the CLI), in the runs and the reviewers of the task dialog, in the view "Agents", in the conversations, and in the list and the calendar of the schedules. An old run of an archived member keeps the name. With the reserve agent, the CLI is the one that works. A past start in the calendar has the member of its run, also a run that creates a card; when an entry has many runs, it is the run that gives the state.
- "Run agent" of a card with a member runs as the member when the CLI is the one of the member (P-133).

## Sync with agents

See [architecture.md](../architecture.md#change-detection). The GUI waits for a change of the database (A-24) and reloads the projects, the menu bar item, the counts, the activity, and the open task. After a write, the GUI changes only the cards of the tasks in the events of the write, of the tasks that wait on them and of their parents (G-142), when the view is one project with no filter (G-66). A filter, the views "My tasks" and "Waiting for me", an event of a project, a deleted task, a new parent, and a cursor that is too old read the full board. The result is the same. The full read costs more time.

A render runs no SQL (G-67). The reload reads the agent names for the "Copy prompt for" prompts. Settings reads its lists of projects when it opens and at each reload while it is open. The menu bar item changes only when its cards, its counters or its format change.

## Agents view (G-110)

`crates/gui/src/app/agents.rs`. The view has no filter box and no columns. An empty section does not show:

| Section | Rows | Buttons |
|---|---|---|
| Needs attention | Runs that failed or wait for an answer; terminals that ask or rang the bell | "Continue", "Start over", "Try again", "Answer", "Terminal" |
| Working | Active runs (a quiet run shows `no activity for 20m`, P-57), the terminals and the headless agents of "Run agent" (G-120), and the cards in Doing of other agents ("external", at most 50) | "Stop", "Log", "Terminal" |
| Queue | The cards that the workflow does not start yet, with the reason. The projects keep their order. In a project, the rows have the start order. The next card of a project has the label `next` | None |
| Recent | The last 20 ended runs | "Log" |
| Usage (P-40) | For each agent CLI: the cards, how many came back from review, the time, the tokens and the cost | "7 days", "30 days" |

A row has the card (a click opens it), the last output line, the rule, the agent and the time. The rule, the agent, the time and the buttons are in columns with a fixed width (G-133). A headless run reads the end of its log. A terminal reads its screen. An external agent shows the progress text of its card (G-109), or for how long it gave no signal. The view reads the output each second on a background thread, only while it is open. "Stop" sends `SIGTERM` to the agent and its children, then `SIGKILL` after `stop_grace_s` (P-50). A run shows "finishing" when its card is complete and its process still works (P-51). An external agent has no "Stop": Kartaro does not control its process.

## Plan with an agent (P-35, G-113)

`crates/gui/src/app/plan/`. "Plan with agent…" is in the menu of a project, in the header as "Plan with agent" (G-157), in the palette and in the Todo column of a project with no cards. The project needs a linked folder. The dialog (`goal.rs`) asks for the goal and the agent, which can be a member of the team.

The page of the plan (`page.rs`) takes the place of the board. The page of a draft shows the number of the plan (`#14`) before the goal. It opens when the plan starts, from "Waiting for me", and from the terminal of the agent in the sidebar. The plan is in the count of "Waiting for me" until you create the cards or discard the plan.

- **While the agent makes the plan**: the goal and the terminal. The agent can ask you questions there.
- **Stages** (`stages.rs`): one column for each stage. A card is one stage after the last card that it waits for. The cards of a stage *can* run at the same time; the workflow of the project has the real limit. A card shows its number, title, priority, tags and number of steps. The badges are "New" and "Changed" (by the agent, in the last draft), "Edited" and "Yours" (by you). The selected card shows its neighbors with a border and "Needed first" or "Waits for it".
- **Checkbox of a card**: a card with no check is not created. A note tells which cards do not wait for it any more.
- **Panel** (`panel.rs`): "Card" shows the card as text, "Edit" opens the fields, and "…" moves or removes the card. It also has the comment for the agent and what the agent changed. "Plan" has the whole goal, the decisions for all the cards (P-37), the comment on the whole plan and the cards that the last draft removed. "Agent" has the terminal.
- **Members** (P-139): in a project with a team, a card of the draft shows its member, and "Card" has the line "Member". The fields of the card have a selector with the active members and "No member" (the workflow decides). A change is an edit of the human. A card whose member is archived shows "No member", and the panel tells the name. With a member on a card, the tooltip of "Same agent for all the cards" tells that each member continues its own conversation.
- **Save**: each change saves itself after 500 ms, and when the page closes or Kartaro quits. An error keeps the text on the screen.
- **Ask for changes**: sends one line to the terminal of the agent, or one message to its conversation (P-80) (the prompt "Changes to a plan", G-112). The agent reads your changes and comments with `get_plan`. The comment fields become empty, and the panel shows the text below "Sent to the agent" until the new draft. The button is off until you write or change something more. When the agent stopped, the button is "Ask again": Kartaro starts the agent again with the same request.
- **A new draft**: a note counts the new, changed and removed cards until "Got it". When you changed the draft after the request, your changes stay and "Use the new draft" replaces them.
- **Create**: "Create in" selects Todo or Backlog. "Same agent for all the cards" (P-72) starts with the value of the workflow. A note shows when the workflow can start agents for the cards of stage 1. The approval closes all terminals of the plan and removes them from the sidebar. The use of the planner then enters the cost of the plan (P-76).
- **Waits for** (`waits.rs`, P-85, G-153): a menu in the footer of a draft and in the top row of the progress page. It selects the plans of the project that must finish first. It has the plans that are not finished and the selected plans. Each click saves. In a draft, the note then says "The cards start after plan #14." The menu does not show for a finished or archived plan. The row of a plan in the list has the badge "Waits for #14" while the other plan is open.
- **Page "Plans"** (`list.rs`, P-38): the sidebar of a project has "Board", "Plans", "Conversations", "Schedules" and "Costs" (G-159). The list has the drafts, the plans in progress and the finished plans. Each row, also of a draft or a failed plan, shows the number of the plan (`#14`) before the goal. It is the number that the agents use. The count is the number of plans that are not finished and not archived. `Esc` goes back one level. The row of an approved plan has a button "Archive plan" (G-150, P-82). It opens the dialog "Archive plan #14?" with the number of open cards and of cards in Done that go to Archived, a warning when cards are open (and one more sentence when a card is in Doing), and "Unarchive" brings back the plan, but not the status of the cards. The archived plans are in a last section "Archived", with its count. It is closed at the start, a click on its title opens it, and Kartaro does not save this state. The row of an archived plan has "Unarchive plan", with no dialog. Drafts and failed plans have no archive button. A field "Search plans…" at the top finds the plans of the project, also the archived ones (G-151). `#14` finds only the plan 14. Else each word must be in the number, the goal, the decisions or a card title; the case does not matter. The sections keep only the plans that match. While the field has text, the section "Archived" is open. With no result, the list shows "No plans match". `Esc` in the field first clears it. The text stays when you open a plan and go back, and becomes empty when the project changes. A project with no plans has no field. A selector "List | Timeline" is beside the field (G-186). "List" is the default, and Kartaro keeps the selection only while it runs. The selector does not show for a project with no plans.
- **Timeline of all the plans** (`roadmap.rs`, G-186): the chart of the timeline of a plan, with the full width. One row for each approved plan with a card that started, also an archived plan, which is faint. Drafts are not on it. The latest start is first. A row has the number and the first line of the goal. Its bar has one color and goes from the first start of its cards to the milestone of the plan, or to "Now" while a phase is open, else to the end of the last phase. A diamond shows the milestone. The arrow of a row shows or hides its cards, the newest first as in the chart of one plan but with no groups by stage (G-188), with the rows of the chart of one plan. All the plans are closed at the start. A click on a plan opens its progress page, and `Esc` there comes back to the chart. A click on a card opens the card. The field filters the chart as it filters the list ("No plans match"). With no started plan, a text says that the chart shows when the first card of a plan starts.
- **Progress** (`progress.rs`, P-38): a plan with cards shows its number (`#14`) and goal, its progress, its decisions, the cards that need you and the stages with the real cards: status, agent, time in the status and why a card does not move. Only a card in Backlog or Todo shows the cards and plans that it waits for. A click opens the card. The page opens after "Create cards" too. A plan with one agent has the badge "Same agent". The top row has "Archive" or "Unarchive", as in the list. After an archive, the list shows. An archived plan keeps "Merge plan" when its branch can merge. It gets no new card: "Ask the agent to fix" shows the error `plan <n> is archived`. An archived plan has the badge "Archived" in place of "Finished", also when you open it from the tab "Costs". When its branch can merge, "Merge plan" opens the merge dialog (P-73). After a conflict or a failed check, "Ask the agent to fix" creates a card in the plan. The dialog has no "Approve without merge" and no "Add to queue" for a plan. A plan that can revert has "Revert plan…" (P-94, G-166). It opens the [revert dialog](task-dialog.md#revert-dialog-p-77).
- **Stages | Timeline** (G-185): a selector between the top and the cards of the progress page. "Stages" is the default each time a plan opens. The top and "Needs you" do not change.
- **Timeline** (`timeline.rs`, P-129): one row for each card, in groups by stage. The newest is at the top (G-188): the last stage is first, its title is above its cards, and in a stage the latest first start is first. The cards that did not start are above the others of their stage. Cards with the same start, and cards with no start, have the reverse order of the draft. A deleted card has no row. The axis has the local time, and its step (minutes, hours, days, weeks or more) comes from the period. The scale of the chart is in "Scale" below. A bar has one color for each phase (Doing, Awaiting human, Review), with a minimum width of 2 px. The tooltip of a bar has the phase, the start, the end and the duration. "✓" shows where a card was done, and a diamond the milestone of a stage. A line "Now" shows while a phase is open. A card that did not start has its status and no bar. A card that was archived with no delivery is faint. A click on a row opens the card. The chart component does not know the plans. Kartaro reads the timelines only while the tab "Plans" is open.
- **Scale** (G-187): the buttons "Fit | Hour | Day | Week" are at the right of the legend of both charts. "Fit" is the default: the period fits the width. "Hour", "Day" and "Week" give one hour 60 px, one day 120 px and one week 140 px, and the marks of the axis follow the width. When the chart is wider than its area, it scrolls horizontally (scrollbar, horizontal wheel or `Shift` and wheel). The labels stay, and the axis moves with the bars. When you change the scale, or open a plan, the chart goes to the end of the period. A narrower chart is at the left. Each of the two charts keeps its scale only while Kartaro runs. Only the marks of the visible part become elements.
- **A plan that failed** shows its reason with "Discard" (it asks first, G-162) and "Continue" and "Start over", or "Try again" when the agent cannot continue (P-39).

Keys: the arrows select a card, `Space` changes its checkbox, `Enter` opens the fields, `Esc` closes the fields, then the page.

## Memory of a project (P-43)

`crates/gui/src/app/memory.rs`. "Waiting for me" shows each suggestion of an agent after the questions, and the counter of the sidebar includes it. "Edit" opens the text in its row, and "Save" accepts it. An answered question in the task dialog has "Save to memory".

## Costs of a project (P-52, G-123)

`crates/gui/src/app/costs.rs`. The page "Costs" is below "Schedules" in the sidebar. `Esc` goes back to the board. The palette has "Costs of `<project>`", and `--open costs` shows the page in a screenshot.

- **Range**: "7 days", "30 days" (at the start) or "All". It changes all the page.
- **Total**: the cost, the time, the tokens and the number of conversations. There is one bar for each day, or for each month with "All". The tooltip of a bar has its cost. Two lines show the highest cost and its half (G-133).
- **Lists**: by source (workflow, plans, "Run agent", conversations, schedules), by agent, by plan, and the 10 cards with the highest cost. A click opens the plan or the card.
- **Many reviewers** (P-124): each reviewer that works on a card has its own row, and the counts of the agents count each one. As with one run, a run that waits in the queue also counts. The card menu item "Send to reviewer" is disabled while one of them works.
- **Quality** (P-66): for each agent and model, the cards approved the first time, the returns, the failed checks and the cost of a card. The menu shows only the cards with one tag.
- The list of the plans and the cards in a plan show their cost too.

## Schedules of a project (P-47, G-118, G-119)

`crates/gui/src/app/schedules/` has the views: `mod.rs` (the tab, the list and the rows of the view "Agents"), `form.rs` (the dialog) and `calendar.rs` (the month and the week).

- **Page "Schedules"**: in the sidebar, with "Board", "Plans", "Conversations" and "Costs". The count is the number of schedules that are on. A row has the time, the next start, the action, the last start, "Run now", "Edit" and a switch. "History" shows the last 10 starts, with "Open" for a card and "Log" for an agent. `Esc` goes back to the board.
- **Dialog**: the name (empty = the title of the card), the action, the time and the two options of rule 23. "One time" and the start of "Interval" have a field that opens a calendar with a time (`date_field.rs`). The `DatePicker` of the library is not used: its calendar has a fixed width, and the days go out of it when the zoom is not 100%. "One time" does not permit the days before today. "Days" has a time field. The next 3 starts show below the time. An error shows above the buttons. "Delete" asks first (G-162). A dialog with changes asks before it closes.
- **View "Agents"**: the agents of the schedules are in "Working", "Queue" and "Needs attention", with "Log", "Stop" and "Run again". A failed agent stays in "Needs attention" until the next start of its schedule.
- **Notification**: an agent of a schedule that fails, or that ends with no error (G-154).
- **Palette**: "Schedules of `<project>`" and "New schedule in `<project>`".
- **Calendar (G-119)**: the control "List", "Month", "Week" above the tab. The tab opens with the list, and keeps the selected view until the app closes. The arrows and "Today" change the period. The week starts on Monday.
  - A start that occurred has a filled background and the icon of its result, at the time when it occurred. A next start has only a border. The color comes from the name of the schedule.
  - The starts of one schedule in one day (month) or one hour (week) are one entry, for example `288× Logs`. The icon shows the worst result: failed, then skipped. The past shows only the last 50 starts of each schedule, and each start whose card is open. A schedule that is off has no next starts.
  - A click on an entry opens its schedule. A click on a day opens a new schedule for one time, at 09:00, or at the next hour if 09:00 is in the past. A click on an hour uses that hour. A click on the past does nothing.
  - `+N` opens the dialog with all the starts of the day, by hour.
  - The render does not calculate the entries. They change with the data, with the period and each minute.
- `--open schedules`, `schedules-month`, `schedules-week` and `schedule` show the views and the dialog in a screenshot.
