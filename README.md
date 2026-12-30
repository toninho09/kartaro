<p align="center">
  <img src="crates/gui/assets/icon.png" width="128" alt="Kartaro">
</p>

<!-- decisions (P-26) -->
<h1 align="center">Kartaro</h1>

<p align="center"><strong>The command center for a team of AI agents.</strong></p>

<p align="center">Plan with an agent. The board gives each card to the right agent, a reviewer agent reads the diff, and you approve. You see who works, what waits for you and what it costs.</p>

<p align="center">
  <a href="#get-started"><img src="https://img.shields.io/badge/Get%20started-5%20minutes-brightgreen" alt="Get started in 5 minutes"></a>
  <a href="docs/guide.md"><img src="https://img.shields.io/badge/User%20guide-docs%2Fguide.md-blue" alt="User guide"></a>
  <a href="https://github.com/toninho09/kartaro/releases"><img src="https://img.shields.io/badge/platform-macOS_%7C_Linux_%7C_Windows-black.svg" alt="Platform: macOS, Linux and Windows"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT_OR_Apache--2.0-lightgrey.svg" alt="License: MIT OR Apache-2.0"></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/team-board-dark.png">
  <img src="docs/images/team-board-light.png" alt="The board of the project Checkout: the cards of a plan in Backlog, Todo, Doing and Review, with the avatar of the agent that owns each card, the progress of the steps, the cost of the card and the marks of the runs of the workflow">
</picture>

_One board, five agents. Each card shows its owner, its progress and its cost._

## One agent in a terminal is not a team

You give a goal to an agent. It works for an hour, and nobody agreed on the plan, nobody reviewed the diff, and you learn what it spent only on the invoice.

Kartaro gives the agents roles, rules and limits, and keeps you as the lead:

| Role | Who | The work |
|---|---|---|
| **Planner** | An agent CLI: Claude Code, Codex, Gemini CLI, Pi, … | Reads your goal and the repository, asks you questions, and sends a draft of cards in stages. You approve the draft. The cards appear on the board with their dependencies. |
| **Author** | The agent of the card, or a row of "Agents by card" | Takes a card from `Todo`, writes the code in a worktree, sends its commits, and moves the card to `Review`. |
| **Reviewer** | A second agent CLI | Reads the diff, writes line notes, and sends the card back to the author, as many times as the review rounds of the project allow. |
| **You** | The human | Approve the plan, answer the questions, read the last diff, approve and merge. |

Start with one agent and `next_task`. Add the workflow, the plans and the schedules when you want a team.

## What you get

- **Plan, do not prompt.** A plan is a draft of cards in stages, with dependencies, steps and a summary of the decisions. You change the cards, leave some out, or ask for changes. No card exists before you approve.
- **Agents that work alone, inside limits.** The workflow starts the agents, in one worktree for each card or in a shared folder. Parallel slots, a run limit, a budget for each card and for the day, a WIP limit, a time limit and an alert for a quiet agent. When a CLI reaches its usage limit, the run waits and starts again after the reset.
- **A second agent reads every diff.** The reviewer writes its notes on the lines, and sends the card back to the author. You read the same diff, then approve and merge.
- **You keep the control.** Agents stop at `Review` until you approve. They ask with `ask_human`. You pause a project, release a card, and keep the tasks that are "Human only". The memory of the project tells each agent the decisions that you do not want to repeat.
- **A sandbox, when you want it.** For each project, the agents run in a sandbox (Linux and macOS, off by default): they write only in their folders, and they do not see your secrets or the board. The network stays open, and they read the rest of your home. [What it protects and what it does not](docs/guide.md#sandbox).
- **Know the cost.** Each card shows its time, tokens and cost. The tab Costs shows the total by day, by source, by agent, by plan, and the most expensive cards. `kartaro costs` prints the same in a terminal.
- **One binary, one file.** `kartaro` opens the board. `kartaro mcp` is the MCP server. All the data is in `~/.kartaro/kartaro.db`, with a daily backup. No account, no server, no cloud. The agents continue when the window is closed, with `kartaro work`.
- **Works with the agents that you have.** MCP over stdio. Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, Pi, OpenCode, Command Code, Copilot CLI, Junie and Grok connect with one command. A custom CLI takes a command with `{agent}`, `{model}` and `{effort}`.
- **A native app.** Rust and [GPUI](https://gpui.rs). A fast window, notifications, a light and a dark theme, a menu bar item on macOS, and terminals inside the window.

Kartaro takes its idea from [kanzo](https://github.com/emanuele-em/kanzo). It is for macOS, Linux (Wayland and X11) and Windows. On Linux and Windows a tray icon replaces the menu bar item, and there is no Dock badge and no global shortcut.

## The flow, from the goal to the merge

```mermaid
flowchart LR
    goal([Goal]) --> plan[Plan with an agent<br/>draft of cards in stages]
    plan -->|you approve| todo[Todo]
    todo --> doing[Doing<br/>author agent]
    doing -->|ask_human| human[Awaiting human<br/>you answer]
    human --> doing
    doing -->|commits| review[Review<br/>reviewer agent, then you]
    review -->|request changes| todo
    review -->|approve and merge| done([Done])
```

### 1. Plan with an agent

Click **Plan with agent** in the header. Write the goal. The agent opens in a terminal, reads the repository of the project, and can ask you questions. It sends a draft. No card is created before you approve the draft.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/plan-goal-dark.png">
  <img src="docs/images/plan-goal-light.png" alt="The dialog Plan with an agent: the goal, the agent Claude Code and the button Start the plan">
</picture>

The page of the plan shows the draft by stages. A card waits for the cards of the stages before it. The number of cards that can start at the same time comes from the parallel slots of the project.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/plan-dark.png">
  <img src="docs/images/plan-light.png" alt="The page of the plan: three stages with the cards, the badges New, Changed and Yours, and the panel of a card with its description, the cards that need it, the change of the agent and a comment for the agent">
</picture>

- **Change the draft** before the approval: add, change, remove, reorder, or leave out a card. Kartaro keeps your changes apart from the draft of the agent, so a new draft does not erase them.
- **Badges** on each card: `New`, `Changed` (a new draft changed it), `Edited` (you changed it) and `Yours` (a card that you added).
- **Decisions for all the cards**: a short summary that the agent writes and that you can change. Each agent reads it with its card.
- **Ask for changes**: the draft with your changes and your comments goes back to the agent. It sends a new draft.
- **Create in `Todo`** or in **`Backlog`**: the approval creates all the cards and their dependencies in one step. No agent can claim a card before its dependencies exist.

Set optional cost and token limits before you confirm the approval.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/plan-approval-dark.png">
  <img src="docs/images/plan-approval-light.png" alt="Plan approval with fields for the cost limit and token limit">
</picture>

The tab **Plans** lists the drafts, the plans in progress and the plans that are finished, with the cost and the progress of each one:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/plans-dark.png">
  <img src="docs/images/plans-light.png" alt="The tab Plans of the project Checkout: one draft that waits for the human, one plan in progress with its progress bar and one plan finished">
</picture>

A click on a plan in progress shows the progress of each card, the stages, the cost and the decisions:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/plan-progress-dark.png">
  <img src="docs/images/plan-progress-light.png" alt="The progress of a plan: 5 of 12 cards done and 2 in progress, the totals of time, tokens and cost, the decisions, and the five stages with the state and the cost of each card">
</picture>

The cost of a plan is the cost of its planner and of its cards. A plan is finished when all its cards are in `Done`.

### 2. The workflow of the board

The workflow starts the agents when the cards move. Each project has three rules. A rule is on or off, and has an agent, a mode (a terminal in Kartaro, or headless) and a prompt.

| Rule | Starts an agent for a card that is | The agent |
|---|---|---|
| **Work** | in `Todo`, and did not come from `Review` | The **Author**. It writes the code and sends the commits. |
| **Changes** | in `Todo`, and came from `Review` | The **Author** again, with your line notes. |
| **Review** | in `Review` | The **Reviewer**. It reads the diff, writes notes, and gives its verdict. |

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/workflow-dark.png">
  <img src="docs/images/workflow-light.png" alt="The page Workflow of the project: the diagram Todo, Doing, Review and Done with the agents of each stage, and the options of the selected stage: the agent, the mode terminal or headless and the prompt">
</picture>

- **Agents by card**: rows that select the agent, the model and the effort by tag and by priority. For example, the cards with the tag `frontend` go to Codex, and the cards P0 go to Claude Opus. The agent of the card, when you selected one, wins.
- **Opens in** "Terminal": a terminal in Kartaro. You can talk to the agent. Or "Headless": no window, and the output goes to a log file. A headless agent cannot ask for permissions, so its command must permit file changes.
- **Concurrency**: one agent at a time, many agents in the same folder, or **one worktree for each card** (`worktrees/<project>-<number>`, branch `kartaro/<project>-<number>`). Up to 16 agents in parallel.

The board starts the agents while the window is open. `kartaro work` does the same with no window. A card gets one run for each entry in a column.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/agents-dark.png">
  <img src="docs/images/agents-light.png" alt="The view Agents: Needs attention with the cards that ask a question or that failed, Working with the runs at work and their last output line, Queue with the cards that wait and the reason, and the use of each agent">
</picture>

The view **Agents** is the floor of the team:

- **Needs attention**: a run that failed, or a card that waits for your answer. **Answer**, **Try again**, **Start over**, **Continue**.
- **Working**: the runs at work with the last line of their output. Agents from other tools that own a card in `Doing` are also there ("external"). **Stop**, **Log**, **Terminal**.
- **Queue**: the cards that the workflow does not start yet, with the reason: `waits for a free slot`, `run limit (5/5)`, `card budget ($5.10/$5.00)`, `claude: usage limit until 17:40`, `WIP limit (3/3)`, `merge kartaro/checkout-6 first`.
- **Usage**: per agent CLI, the cards, how many came back from review, the time, the tokens and the cost, for 7 or 30 days.

On the board, a mark next to the age of a card shows a run at work, a run in the queue, or a run that failed. An orange triangle shows a quiet agent (no write for 15 minutes). A red mark shows two cards with a conflict that git cannot merge.

#### The limits that keep a team safe

| Limit | Where | The effect |
|---|---|---|
| Run limit (default 5) | Workflow → Limits | A card stops after its runs. Move the card to start again. |
| Card budget (dollars or tokens) | Workflow → Limits | Same as the run limit. |
| Day budget (dollars or tokens) | Workflow → Limits | No new agent starts in the project for the day. |
| Parallel slots (default 2) | Workflow → Limits | The other cards wait in the queue. |
| Time limit | Workflow → Limits | Kartaro stops the agent. The run fails. |
| WIP limit for `Doing` | Header of the board | The agents get no task. |
| Pause | Header of the board | Nothing starts, and the agents get no task. |
| Review rounds (0 to 20) | Workflow → Limits | How many times the reviewer can send a card back alone. |
| Usage limit of the CLI | Automatic | The run waits and starts again 1 minute after the reset, in the same conversation. |

Only the workflow and the schedules stop at a budget. "Run agent" and the plans continue, because the human starts them.

### 3. Review and merge

In a project with a linked repository, an agent can move a card to `Review` only with a code round: its commits, or a branch and its base. The reviewer agent reads the diff and writes its notes. Then you read the same diff.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/team-code-dark.png">
  <img src="docs/images/team-code-light.png" alt="The task dialog with the code panel: the commits of the round, the check passed, the files, the diff with syntax colors, and the buttons Comment, Request changes and Approve">
</picture>

- The diff has syntax colors for Rust, TypeScript, TSX, JavaScript, Python, Go, TOML and Markdown, in the unified or the split view. The images of the commits show in the panel.
- Write a line note on one line, or on many lines: select the lines and click `+`.
- **Approve** of a card with a branch is **Approve and merge…**: the target branch, a merge commit or a squash, the commit message, and "Delete branch". With a conflict, the button is "Ask the agent to fix".
- **Request changes** needs a comment or a line note. The card returns to `Todo` with its notes, and the author sends a new round.
- A **check command** per project (for example `cargo test`): an agent cannot move code that fails it to `Review`. The agent gets the end of the output.
- The card shows `+a −r` of the latest round, and the run of the reviewer with its cost.

When an agent needs a decision, it asks 1 to 4 questions. The card goes to `Awaiting human` and keeps its owner.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/waiting-dark.png">
  <img src="docs/images/waiting-light.png" alt="The feed Waiting for me with a question of an agent and the answer form">
</picture>

- The feed **Waiting for me** shows the open questions of the project, or of all the projects, each one with its answer form. It also shows the drafts of the plans that wait for you.
- The list **To review** shows the cards in Review of all the projects, with "Approve" and "Request changes" in each row.
- The menu bar item counts the cards that wait for you. A click opens a small answer window. The board window can stay closed.
- A system notification and a sound (optional) tell you that a card waits for you.
- Away from the computer, the alert can go to Telegram, Slack, ntfy or a command of yours ([guide](docs/guide.md#alerts-away-from-the-computer)). It is off by default.
- **Send answer** moves the card back to `Doing` for the same agent, in the same conversation.
- **Save to memory** makes a note of the project from the question and the answer.

### 4. Follow the costs

Each conversation of an agent has a time, tokens and a cost. Kartaro reads them when the process ends. The use stays when the card or the plan goes away.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/costs-dark.png">
  <img src="docs/images/costs-light.png" alt="The tab Costs of the project Checkout: the total cost, time, tokens and conversations for 30 days, one bar for each day, the cost by source, by agent, by plan and the cards with the highest cost">
</picture>

- The tab **Costs** of a project: the total for 7 days, 30 days or all the time, one bar for each day, the cost **by source** (the workflow, the plans, "Run agent", the conversations, the schedules), **by agent**, **by plan**, and the 10 cards with the highest cost. A click opens the plan or the card.
- Each card shows its cost on the board. The page of a plan shows the cost of the plan and of each card.
- The view **Agents** shows the use of each agent CLI: the cards, how many came back from review, the time, the tokens and the cost.
- `kartaro costs` prints the same tables in a terminal, for a report or a script.
- The **budgets** of the workflow use the same numbers: a limit in dollars or in tokens for each card and for the day.
- Claude Code, Pi, OpenCode, Command Code, Copilot CLI and Junie give the tokens and a cost. Codex, Gemini CLI and Antigravity CLI give the tokens only. Cursor CLI, Grok and a custom agent give neither: use the run limit and the time limit for them.

### 5. Agents on a calendar

A schedule creates a card or starts an agent at set times: one time, days of the week, each N hours, or a cron expression. The agents of the schedules use the slots of the workflow.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/schedules-dark.png">
  <img src="docs/images/schedules-light.png" alt="The tab Schedules of the project: the list of the schedules with the time, the next start, the action, the last start and the buttons Run now, Edit and History">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/schedules-month-dark.png">
  <img src="docs/images/schedules-month-light.png" alt="The calendar of the schedules for the month: the starts of each day, with the result of each start">
</picture>

- **Card**: a title, a description, tags, a priority and an agent. The card goes to `Todo` or `Backlog`, and the workflow handles it as any other card. For example, "Changelog draft" each Monday at 09:00.
- **Agent**: a prompt and an agent CLI. The agent is headless and works in the folder of the project. For example, "Nightly dependency audit" each day at 02:30.
- **Catch up** starts a late schedule one time. **Overlap** permits a new start when the last card is not done. The history keeps the last 50 starts of each schedule.
- The calendar shows the starts of each day, with the result. A click on a day makes a one-time schedule.
- The schedules start while the window is open, or with `kartaro work`.

### A memory that all the agents share

The memory is a list of short notes that each agent of the project reads with its first task: the decisions that you do not want to repeat. You write a note in Settings → Memory of the project, or accept a suggestion of an agent. "Save to memory" on an answered question makes a note from the question and the answer.

## Everything on the board

### The board

Seven columns, drag and drop, and cards with the data that you need: the ID, the priority (P0 to P3), the tags with a fixed color, the steps count, the age in the column, the owner avatar and the cost.

- A card that waits on another task is dimmed. The agents skip it.
- A dot on a card shows a change by an agent that you did not see.
- A clock icon shows an expired lease: the owner agent gave no signal for 2 hours.
- `Done` and `Archived` are thin strips. Archived shows the last 10 cards and has a search for older cards. Hide or order the columns of each project in Settings.
- Swimlanes: group the cards of each column by priority, owner or tag.
- Filter with the search syntax. The filter box has chips and autocompletes the values.
- Select many cards with cmd-click, shift-click or `x`. Move, tag, set the priority or delete them together.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/group-dark.png">
  <img src="docs/images/group-light.png" alt="The board with swimlanes by priority in each column">
</picture>

<details>
<summary>Filter and selection</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/filter-dark.png">
  <img src="docs/images/filter-light.png" alt="The filter box with the terms tag:ux and is:open, a chip for each term, the count of the cards and the two cards that match">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/select-dark.png">
  <img src="docs/images/select-light.png" alt="Two selected cards with a check mark, and the selection bar in the header: Move to, Tag, Priority and Delete">
</picture>

</details>

### The task dialog

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/team-task-dark.png">
  <img src="docs/images/team-task-light.png" alt="The task dialog of a card of the workflow: the owner, the agent, the card that it waits on, the steps and the run at work">
</picture>

- A Markdown description with Edit and Preview. For a card of a plan: the goal, the decisions and the position in the plan.
- A steps checklist, `Waits on` and `Blocks`, tags, priority, owner, the agent of the card and "Human only".
- Attachments: paste or drop a file on the description or the comment box (10 MB each).
- Comments with edit, and one timeline of the changes, the comments and the work log of the agents, oldest first.
- The **Workflow** line: the rule, the agent, the state of the run, its time, tokens and cost. **Log** and **Stop**.
- "Copy as Markdown" gives the task with its comments, for a prompt or a document.
- "Run agent" starts Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, OpenCode, Pi, Command Code, Copilot CLI, Junie, Grok or a custom CLI for the task in your repo: in a terminal window, in a terminal inside Kartaro, or headless with a log file. When the agent ends, the task shows "Continue".
- Terminals inside the window: open a shell from the sidebar, next to your board. The sidebar shows when a terminal works, is idle or needs you.
- Subtasks: split a task into children. The parent waits until they are finished.
- "Open in floating window": a small window that stays above the other apps.

<details>
<summary>The task dialog with the activity, and the code panel with an image</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/task-dark.png">
  <img src="docs/images/task-light.png" alt="The task dialog with the description, the properties, the steps and the activity">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/code-image-dark.png">
  <img src="docs/images/code-image-light.png" alt="The code panel with an image of the commits: a thumbnail in the file list and the image large in the place of the diff">
</picture>

</details>

### You keep the control

- Agents stop at `Review`. The switch "Agents can finish" of a project lets them move a card to `Done` or `Archived`.
- **Pause** the agents of a project from the header. The agents get no task until you resume.
- **WIP limit** for `Doing`: the column turns amber at the limit, and the agents get no task.
- **Release** a task when an agent stopped. The owner clears.
- **Human only** tasks are never given to an agent.
- Agents create tasks only in `Backlog` or `Todo`. Agents cannot delete tasks.
- An agent cannot change a task that another agent owns.
- Only the human changes the workflow, starts a plan, changes the memory or changes the schedules.
- Saved filters: a search with a name, as a sidebar view and in the menu of the search box.
- Many projects: pin projects, put them in groups that open and close, and find a project with the search of the project switcher.
- Daily copies of the database in `~/.kartaro/backups`. `kartaro restore` puts one back.
- Storage: the size of the database, the attachments, the logs, the backups and the worktrees, with a limit that warns you and a cleanup of the old content.

<details>
<summary>Activity</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/activity-dark.png">
  <img src="docs/images/activity-light.png" alt="The activity panel of the bell: the recent changes of the agents, with the filter Needs action">
</picture>

</details>

### Every day

- **Quick add**: a global shortcut opens a small window. Type a title, select a project, press `Enter`. The card is in `Backlog`.
- **My tasks**: a view with the tasks that are yours.
- The **bell** in the header shows the activity of the agents, with the filter "Needs action".
- Menu bar counters and the Dock badge for the cards that wait for you.
- Undo with `cmd-z`. The command palette with `cmd-k`. The shortcuts dialog with `?`. All the work is also possible with the mouse.
- A light and a dark theme. The default follows the appearance of the system.
- The CLI, the MCP and the search box use the same search syntax.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/palette-dark.png">
  <img src="docs/images/palette-light.png" alt="The command palette over the board: the search field and the commands, for example Move to Backlog and Priority P0">
</picture>

<details>
<summary>Quick add, shortcuts, My tasks and Settings</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/quick-add-dark.png">
  <img src="docs/images/quick-add-light.png" alt="The quick add window: a title field, a project selector and the button Add">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/help-dark.png">
  <img src="docs/images/help-light.png" alt="The Keyboard shortcuts dialog over the board: the keys of the board, of the task dialog, of the palette and the general keys">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/my-tasks-dark.png">
  <img src="docs/images/my-tasks-light.png" alt="The view My tasks: the human-only open cards of all projects">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.png">
  <img src="docs/images/settings-light.png" alt="The Settings window">
</picture>

</details>

## Works with the agents you already have

The agents connect with MCP over stdio. `kartaro connect` registers the server in each agent CLI that it finds on the machine.

| Agent CLI | How it connects | What Kartaro reads of its use |
|---|---|---|
| Claude Code, Pi, Command Code, Copilot CLI | One command | Time, tokens and cost |
| Junie | Its config file | Time, tokens and cost |
| OpenCode | Its config file | Time and tokens; the cost when the model has a price |
| Codex, Gemini CLI, Antigravity CLI | One command | Time and tokens |
| Grok | One command | Time. Use the run limit and the time limit for it |
| Cursor CLI, a custom command | Its config file, or a command with `{agent}`, `{model}` and `{effort}` | Time. Use the run limit and the time limit for them |

## Get started

**1. Install**

```sh
brew install --cask toninho09/tap/kartaro      # macOS on Apple silicon
```

On Linux, or without Homebrew: a binary from the [releases](https://github.com/toninho09/kartaro/releases), an AppImage, an Arch package, or from source. On Windows: the installer (`kartaro-<version>-x86_64-setup.exe`) from the same page, or the `.zip` file. The steps are in the guide, [1. Install](docs/guide.md#1-install).

**2. Connect your agents and add a project**

```sh
kartaro connect          # registers the MCP server in the agent CLIs found on this machine
kartaro doctor           # checks the data folder, git, the agent CLIs and the projects

cd ~/code/checkout
kartaro project add checkout      # creates the project `checkout` and links this repository
kartaro                            # opens the board
```

**3. Set the team and plan**

1. **Set the team.** In the board: Settings → Checkout → Workflow. Click **Assisted**, or do it by hand: select "Worktrees" for the concurrency, turn on **Work** and **Review**, and select an agent for each stage (for example Claude Code for the author and Codex for the reviewer).
2. **Plan.** Click **Plan with agent**. Write the goal: "Add Stripe payment intents to the checkout". Answer the questions of the planner, then approve the draft. The cards are in `Todo` with their dependencies.
3. **Let the team work.** The board starts the agents. Watch the view **Agents**. When a card goes to `Awaiting human`, answer in "Waiting for me".
4. **Review.** When a card is in `Review`, the reviewer has written its notes. Read the diff and click **Approve and merge**, or **Request changes**.

No workflow? Start an agent in the folder of the repository and say: "Take the next task in Kartaro and do it to the end. Ask me when you need a decision." The agent does the rest.

The guide [docs/guide.md](docs/guide.md) shows each flow step by step, with a table of problems and fixes.

## Documentation

This README is the presentation of Kartaro. The reference is in [docs/](docs/README.md):

| Doc | Content |
|---|---|
| [docs/guide.md](docs/guide.md) | The user guide: the install, each flow step by step, and a table of problems and fixes. |
| [docs/mcp.md](docs/mcp.md) | The MCP server for the agents: the tools, the questions, the code rounds, the plans, the reply format with real replies, and the agent loop. |
| [docs/cli.md](docs/cli.md) | The CLI: all the commands and their options, with the output of `kartaro costs`. |
| [docs/search.md](docs/search.md) | The search syntax of the filter box, the CLI and the MCP. |
| [docs/gui.md](docs/gui.md) | The GUI: layout, themes, dialogs, code review, keyboard, notifications, workflow, agents, plans, costs, schedules. |
| [docs/business-rules.md](docs/business-rules.md) | The rules of the claim, the questions, the lease, the WIP limit, the code review, the workflow, the merge, the plans, the memory, the schedules, and the error texts. |
| [docs/architecture.md](docs/architecture.md) | The binary, the crates, the processes, the IPC, the write path, the events, the config file. |
| [docs/data-model.md](docs/data-model.md) | The schema and the migrations. |
| [docs/development.md](docs/development.md) | The toolchain, `make check`, the CI, the tests, the screenshots. |
| [docs/decisions/](docs/decisions/README.md) | The decisions with their date. |
| [docs/pending.md](docs/pending.md) | The open work. |

For developers: `git clone`, `make check` (format, clippy and tests), `make seed run` (the GUI with test data). More in [docs/development.md](docs/development.md).

Questions and ideas: [issues](https://github.com/toninho09/kartaro/issues).

## License

MIT OR Apache-2.0.

