# Workflow and terminals

Index: [agents.md](../agents.md).

## Workflow

The page Workflow of the settings has these parts (G-105, `settings/workflow.rs`, `settings/workflow_flow.rs` and `settings/reviewers.rs`):

- **Autonomy** (P-84, G-152, `app/autonomy.rs`): the cards "Off", "Assisted" and "Automatic".
  A click changes the settings below.
  When cards are ready, it asks before it starts agents.
  No card is selected when the values are "Custom".
  With "Automatic", a note names the agents that can stop to ask for permissions, with a button for "Skip permissions".
- **Diagram** (G-106): the columns Todo, Doing, Review and Done.
  Each agent is in the column that starts it: "Author" (new card) and "Changes" (back from Review) in Todo, "Reviewer" in Review.
  Doing shows the number of authors that work, "Reviewer" shows its own number.
  The arrows are the moves of a card: an accent arrow needs no human.
  The way back tells who can ask for changes: you, or also the reviewer when "Review rounds" is 1 or more and "Reviewer" and "Changes" are on.
  A stage that is on has the accent color.
  A stage that is off is dashed.
  A click selects a stage.
- **Options of the selected stage**: the switch, the agent fields (P-44, with "Default agent"), "Opens in" (default, terminal, conversation or headless, P-80) and the prompt, a field with more than one line.
  "Author" also has the switch "Same agent for the cards of a plan" (P-72, off by default).
  "Reviewer" also has the switch "Approve automatically" (P-84); the arrow from Review to Done then has the accent color.
  "Changes" also has the switch "Continue the conversation" at the top (P-61, on by default).
  When it is on, the agent fields of "Changes" do not show, and the diagram shows "Same as Author" (P-63).
  When cards are ready, the switch asks before it starts agents.
  A headless stage shows a note about permissions with a link to the Agents page.
  When the agent is Claude Code with no headless command of the user, "Permit" saves the command of P-75 for all the projects.
  The note does not show when the command of the agent skips the permissions (P-79).
- **Reviewers** (P-122, in the options of "Reviewer"): the button "Add reviewer".
  With 2 or more reviewers, also the list with the name and the agent of each one.
  A click selects a reviewer: "Name", the agent fields, "Opens in" and the prompt are then for that reviewer.
  The arrows change the order and "×" removes a reviewer.
  The first reviewer does not move and you cannot remove it: the switch of the stage turns off the review.
  "Order" has "One after the other" (default) and "At the same time".
  A warning shows when "Runs of a card" is smaller than 1 + the number of reviewers, because a round cannot end.
  A name saves on Enter or when the field loses the focus.
  The diagram then shows the number of reviewers in place of the agent.
- **Prompt** (G-194, "Customize prompt"): the field has the text of the project, or the default of Settings → Prompts.
  "Save" writes an empty text when the field has the default or nothing, thus the project follows a later change of the default.
  "Restore default" shows when the field or the saved text is not the default.
  With a saved text of the project it asks first, then deletes that text.
  With only an edit of the field, it does not ask.
  A changed default shows in the fields with no text of the project and no edit.
- **Agents by card** (P-41): the rows that select an agent and its options by tag and priority, with the number of cards in Todo.
  The arrows change the order.
  "Add" or `Enter` saves the new row.
- **Limits**: the concurrency as three cards, the numbers with "−" and "+", and the agent fields "Reserve agent" (P-95, G-167, "None: wait for the reset" by default).
  Each click saves.
- A project with no linked folder shows "Link repository folder…" at the top.

The board starts the agents of the workflow while it is open (`crates/gui/src/app/workflow.rs`).
The work is in a background thread with its own database connection.
It looks for changes each second, and does a full step at least each 5 seconds.
A terminal rule opens a terminal under TERMINALS.
It does not open a dialog and does not take the focus.

A card shows a mark next to its age: an agent runs, the card waits in the queue, or the run failed.
The tooltip gives the reason.

The card that the workflow of the project starts next shows a `Next` pill after its reference, in the color of the agent work (G-144).
The pill is the first candidate that can start now, else the first candidate with no obstacle of its own.
The obstacles of the card are a wait on another card, a dependency with no merge in the base branch, the run limit, the budget of the card, and the merge queue.
The limits of the project and of the day do not move the pill: the tooltip `Next card for the agents` gives the reason.
A project whose workflow rules are off shows no pill.
A filter does not move the pill to another card.

A card has a comparison icon when its branch changes the same files as another card (P-59): red for a conflict, gray for the same files.
The tooltip has the cards and the files.
An orange triangle in place of the run icon is a quiet agent (P-57).

## Terminals

The sidebar section TERMINALS has one item for each open terminal of the project and "New terminal" (G-87).
A terminal belongs to the project where it started, also a shell.
"All projects" lists all the terminals, with the mark of their projects (G-159).
The terminals of the other projects continue to run, and a bell counts in the project switcher.

- "New terminal" starts the login shell of the user.
  The folder is the linked repo folder of the current project, else the home folder.
  The name is the name of the folder.
- A click on an item shows the terminal in the main area, in the place of the board.
  The header shows the state icon, the name, the state (see below) and "Close".
  A click on a page or a view takes its place.
  When you open a terminal of another project, for example from the palette, the window goes to that project.
  The process continues when the terminal is not visible.
- The terminal gets all keys except the cmd shortcuts of the app.
  Enter, escape, tab and shift-tab go to the program (completion in the shell), not to the dialog or the focus of the window. cmd-c copies the selection and cmd-v pastes.
- Shift+Enter and Ctrl+Enter break the line in an agent CLI (`\n`, G-139).
  In a shell they run the command, as Enter.
- When the process ends, the item shows `exited` and the terminal stays open with its text.
  "Close" removes it.
- The board closes the terminal of a workflow run by itself (G-140) when the run is `done` for 30 s and the terminal is idle or exited.
  A terminal that shows stays open until you leave it.
  A terminal whose task waits for an answer stays open.
  The bell does not keep it open.
  The terminals of failed and cancelled runs, of "Run agent", of plans and of the user stay open.
  The switch is "Close finished terminals" in Settings → Terminals.
- Each item shows the state of its terminal (G-88).
  The first state that applies is used:
  1. **Exited**: a muted terminal icon and `exited`.
  2. **Waits for your answer**: the task of a "Run agent" in Kartaro is in `awaiting_human`.
     A bell icon in the question color that pulses.
     The moving icons have 8 steps, because each step draws the window again.
  3. **Needs you**: the program rang the bell (`BEL`).
     A bell icon in the question color.
     The bell pulses.
     Input in the terminal or a click on the item clears it.
  4. **Working**: output in the last 5 s.
     The same title again, with no change of the screen, is not output (G-146): Command Code sends it each 5 s when it is idle.
     A green loader icon that turns.
  5. **Idle**: no output for 5 s.
     A muted terminal icon that does not move.
- An accent dot shows when a terminal that is not visible has new output.
- The item of a "Run agent" in Kartaro also shows the mark of its project (G-91), tooltip the project name.
  A free shell from "New terminal" shows no project mark.
- The item of a "Run agent" in Kartaro for a task also shows the status icon of its task.
  A `doing` task with an expired lease (P-15) shows a warning clock.
  Kartaro reads the status at each reload of the board.
- The tooltip of the item and the header of the terminal show the state, the task status and the title that the program sets (OSC 0 or 2).
- A terminal that rang the bell counts in "Waiting for me" and in the Dock badge.
  "Waiting for me" shows it at the top of the feed with "Open terminal".
  The menu bar item has `<name> · needs you`, and a click shows the terminal.
  A terminal whose task waits for an answer counts only one time, as the question.
- Claude Code rings the bell when it waits for you only with the setting `preferredNotifChannel` set to `terminal_bell` (`claude config set --global preferredNotifChannel terminal_bell`).
- A right click on an item has "Rename…" and "Close".
  "Close" on a running terminal asks first, then sends SIGHUP to the process.
- The terminal has the keyboard: the shortcuts of the board do not work in it.
  `cmd-c` copies the selection, `cmd-v` pastes (bracketed paste when the program asks for it).
  The other `cmd` shortcuts (`cmd-k`, `cmd-q`) stay with the app.
  Option is Meta (`option-b` sends `ESC b`).
- Mouse: drag selects, a double click selects a word, a triple click selects a line.
  The wheel scrolls the history (10,000 lines).
  A program that asks for the mouse (Claude Code in full screen, `tmux`, `htop`) gets the wheel events.
  Another full screen program (`less`, `vim`) gets arrow keys.
- Colors: the 16 ANSI colors come from the theme; 256 colors and true color work.
  The font is the mono font of the theme, 13 px.
- `cmd-q` or "Quit Kartaro" with running terminals shows "Quit Kartaro?" with the count.
  "Quit" stops the processes (SIGHUP) and waits for at most 1 s.
  The terminals do not open again after a restart.
- `--screenshot --open terminal` opens a new terminal before the capture (`make shot OPEN=terminal`).
