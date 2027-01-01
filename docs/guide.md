# User guide

This guide shows the main flows of Kartaro step by step. The reference docs give the details: [gui.md](gui.md), [mcp.md](mcp.md), [cli.md](cli.md), [search.md](search.md) and [business-rules.md](business-rules.md).

The columns of the board: `Backlog` → `Todo` → `Doing` → `Awaiting human` → `Review` → `Done` / `Archived`.

## 1. Install

Requirements: macOS or Linux, and Git. On Linux, use `ctrl` in place of `cmd` in the shortcuts.

### With Homebrew (macOS on Apple silicon)

```sh
brew install --cask toninho09/tap/kartaro
```

The cask installs `Kartaro.app` in `/Applications`, so the app is in Launchpad, Spotlight and the Dock like the other apps. It also links the command `kartaro` in `$(brew --prefix)/bin`. The cask is in [homebrew-tap](https://github.com/toninho09/homebrew-tap).

The app has no Apple signature (T-28). macOS marks the download with the quarantine flag and stops a quarantined app that has no Apple signature. The cask removes the flag after each install and upgrade, so no other step is necessary.

If you have the old formula, do this one time:

```sh
brew uninstall toninho09/tap/kartaro
brew install --cask toninho09/tap/kartaro
kartaro connect     # the path of the binary changed
```

### From a release

For the app with the icon, download `kartaro-<version>-aarch64-apple-darwin.zip` from [Releases](https://github.com/toninho09/kartaro/releases), then move `Kartaro.app` to Applications. The app has no Apple signature, so remove the quarantine flag before the first start:

```sh
unzip kartaro-*-aarch64-apple-darwin.zip
mv Kartaro.app /Applications/
xattr -dr com.apple.quarantine /Applications/Kartaro.app
```

For the command line only, download `kartaro-<version>-aarch64-apple-darwin.tar.gz`. The binary has no Apple signature. Remove the quarantine flag before the first start:

```sh
tar -xzf kartaro-*-aarch64-apple-darwin.tar.gz
cd kartaro-*-aarch64-apple-darwin
xattr -d com.apple.quarantine kartaro
mv kartaro /usr/local/bin/      # or another folder in your PATH
```

On Linux (x86_64, glibc 2.39 or newer, for example Ubuntu 24.04), download `kartaro-<version>-x86_64-unknown-linux-gnu.tar.gz`:

```sh
tar -xzf kartaro-*-x86_64-unknown-linux-gnu.tar.gz
mkdir -p ~/.local/bin
mv kartaro-*-x86_64-unknown-linux-gnu/kartaro ~/.local/bin/   # or another folder in your PATH
```

To show Kartaro in the app menu of the desktop, copy the desktop file and the icon of the same folder:

```sh
install -Dm644 kartaro-*-x86_64-unknown-linux-gnu/kartaro.desktop -t ~/.local/share/applications/
install -Dm644 kartaro-*-x86_64-unknown-linux-gnu/kartaro.png -t ~/.local/share/icons/hicolor/512x512/apps/
```

Or download `kartaro-<version>-x86_64.AppImage`, which is one file with no installation:

```sh
chmod +x kartaro-*-x86_64.AppImage
./kartaro-*-x86_64.AppImage             # also with commands, for example `connect`
```

On Arch Linux, put the `PKGBUILD` of the release in an empty folder and run `makepkg -si` there.

The binary needs a Vulkan driver and the libraries `libxkbcommon-x11`, `libxcb`, `fontconfig` and `libwayland-client`. Most desktops have them.

### Windows (experimental)

Download `kartaro-<version>-x86_64-setup.exe` from [Releases](https://github.com/toninho09/kartaro/releases) (from version 0.6.0) and open it. It installs Kartaro for your user, without an administrator, and adds a shortcut to the Start menu and `kartaro` to the `PATH`. Open a new terminal to use the command.

The installer has no signature. If Windows shows "Windows protected your PC", click "More info", then "Run anyway". The `.sha256` file lets you check the download first.

- To update, open the installer of the new version. If Kartaro is open, the installer asks to close it. Your settings and your board stay.
- To remove Kartaro, quit it from its tray icon, stop the agents that use it, then use Settings → Apps of Windows. The folder `.kartaro` with your data stays.
- Without an installation: download the `.zip` file, extract it and run `kartaro.exe`. You can also build Kartaro from source.

Before the first run:


- Install [Git for Windows](https://git-scm.com/download/win). Kartaro runs the agents and the check commands in its Git Bash.
- To use PowerShell, install PowerShell 7.3 or later and select it in Settings → Agents → **Shell**. Windows PowerShell 5.1 is not sufficient. The check command of each project must then work in PowerShell.
- `kartaro doctor` tells when the selected shell does not exist.
- "Stop" ends an agent at once. The agent has no time to save its work.

### From source

1. Install [rustup](https://rustup.rs). The file `rust-toolchain.toml` selects the channel `stable`. GPUI 0.3 needs Rust 1.101 or later: if your `stable` is older, run `rustup update stable`.
2. Clone the repository and go into it: `git clone https://github.com/toninho09/kartaro && cd kartaro`.
3. Install the binary: `cargo install --path crates/cli`. The first build compiles GPUI and takes some minutes.
4. Verify: `kartaro --version` prints the version.

## 2. Set up a project

1. Open the board: `kartaro`. With no project, the guide "Getting started" opens. It takes you through the agent, the project and the first plan. The steps below do the same by hand.
2. Create the project: click "Open a repository…" in the guide (the folder gives the name and the link), click "New project" in the project switcher at the top of the sidebar, or run `kartaro project add <key> --name "<Name>"` in the folder of the repository. `project add` creates the project and links the repository in one transaction.
3. Link the repository: click "Choose folder…" in the New project dialog. When the folder has no git or no commits, "Initialize repository" makes the first commit. Without it, the agents work in the folder, one at a time, with no diff, merge or revert. For a project that exists, use Settings → Project → "Link repository folder…", or run `kartaro project link <key>` in the repository. `kartaro project link <key> <remote>` links a remote URL.
4. Set the rules of the project in Settings → Project: "Agents can finish" (default off), "WIP limit for doing" (0 = no limit) and the visible columns.
5. Check: `kartaro project list` shows the project with its open count and its repository.

A link is necessary because the MCP server finds the project from the git remote of the folder of the agent. Without a link, the agent gets this error: `no project is linked to <dir>. Pass project, or ask the human to run kartaro project link <key> in this repo`.

Later, `kartaro project rename <key> <name>` changes the name (the key does not change) and `kartaro project archive <key> on|off` hides or shows the project in the project switcher. The tasks stay.

## 3. Connect an agent

1. Run `kartaro connect`. It registers `kartaro mcp` in Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, Pi, OpenCode, Command Code, Copilot CLI, Junie and Grok, when they are on the `PATH`.
2. When a command fails, `connect` prints the command. Run it by hand:

   ```sh
   claude mcp add --scope user kartaro -- "$(command -v kartaro)" mcp
   codex  mcp add kartaro -- "$(command -v kartaro)" mcp
   agy mcp add kartaro -- "$(command -v kartaro)" mcp
   gemini mcp add --scope user kartaro "$(command -v kartaro)" mcp
   commandcode mcp add --scope user kartaro -- "$(command -v kartaro)" mcp
   copilot mcp add kartaro -- "$(command -v kartaro)" mcp
   grok mcp add --scope user kartaro -- "$(command -v kartaro)" mcp
   ```

   Cursor CLI asks before it uses a tool. A headless run cannot ask, so add `"Mcp(kartaro:*)"` to `permissions.allow` in `~/.cursor/cli-config.json`, and the shell commands and folders that the agent needs.

   A headless run of Command Code or Copilot CLI can use the tools of Kartaro, but it cannot change files or run shell commands. To permit them, select "Skip permissions" for `commandcode` or `copilot` in Settings → Agents. This option permits all the commands.

   Junie has no option for the permissions of a headless run. With its Brave Mode on, a headless run changes files and runs commands with no question, also when "Skip permissions" is off.

   Start `junie` one time in the repository and select "Trust this project". Without this trust, Junie starts the server in a temporary folder. The agent then cannot send its code: `update_task` tells that the folder is not a git repository. The trust also applies to the worktrees of the repository.

3. Or use the GUI: Settings → Agents shows each CLI, its path and its state (`Connected`, `Not connected` or `Unknown`). "Connect" runs the same command. When the CLI is not on the `PATH`, "Copy command" copies the command.
4. Start the agent in the folder of the repository. The agent starts `kartaro mcp` on stdio.
5. Check: ask the agent to call `list_projects`. The reply has one line per project. `*` marks the project of the folder.

The name of the agent is the `clientInfo.name` of the MCP handshake, for example `claude-code`. It becomes the owner of the tasks that the agent claims. The name has only letters, digits, `.`, `_` and `-`, at most 64 bytes, and is not `human`. The errors are `agent name cannot be empty`, `agent name is too long (max 64 bytes)` and `agent name '<name>' has invalid characters; use letters, digits, '.', '_' and '-'`.

## 4. Write tasks for agents

1. Write a title that gives the result, for example "Add rate limit to the public endpoints".
2. Write the description in Markdown: the files to change, the rules to keep and the criterion of done. The agent reads it in `get_task`.
3. Set the priority: P0 (urgent) to P3. No priority counts as P2. `next_task` takes the lowest number first, then the position on the board.
4. Set tags, for example `auth`, `infra`. A click on a tag on a card filters the board.
5. Set an order with "Waits on", for example `api#3, api#7`. The card is dimmed and `next_task` skips it until the tasks are finished. The task dialog of `api#3` shows "Blocks".
6. Turn on "Human only" for the tasks that are yours. An agent gets `<id> is for humans only`.
7. Add the steps as a checklist. The card shows the count, for example `2/5`.
8. Split a large task into subtasks: "Add subtask" in the task dialog, `--parent api#3` in `kartaro add`, or `parent` in `create_task`. The parent waits until all its subtasks are finished. The card of the parent shows the count, for example `1/3`. Delete of the parent deletes the subtasks.
9. Make the card: `n`, the "+" of a column, "New card" in the menu of the arrow beside "Plan with agent" in the header, or Quick add (status `backlog`). You can use any status. Agents create tasks only in `Backlog` or `Todo`.

From a terminal:

```sh
kartaro add "Add rate limit" --tags auth,infra --priority P1 --waits-on api#3 --human -d "Files: server.rs. Limit: 100 requests per minute."
```

"Run agent" in the "…" menu of the task dialog (or the right click on a card) starts Claude Code, Codex, Antigravity CLI, Gemini CLI, Cursor CLI, OpenCode, Pi, Command Code, Copilot CLI, Junie, Grok or your custom agent (Settings → Agents) for the task: in a terminal window, in a terminal inside Kartaro (a tab of the task dialog, next to the code), in a conversation, or headless. Link the repository folder first (Settings → Project, or `kartaro project link <key>` in the repo). If the project uses worktrees, the agent works in the worktree of the card. A headless run writes its output to a log file and adds a line to the work log at the end. The right click on a project in the sidebar has "Run agent" too: the agent starts in the repo folder with no prompt, in a terminal window or in a terminal inside Kartaro. "Copy prompt for" copies the prompt of an agent for the task. "Copy as Markdown" copies the task with its comments.

In a conversation, Kartaro shows the messages, the work and the permission questions of the agent, with a field for your messages. The work is one short line, for example "Read 5 files · Ran 2 commands". Click it to see the details. To always see the changed files or all the details, open Settings → Appearance → "Conversations". The agent can also ask you a question with options: select an answer and click "Send answer", or click "Skip". Select "Conversation" in "Run agent" or in "Opens in" of a stage, or keep "Use ACP" on for the agent in Settings → Agents (on by default; without the ACP program, the agent opens in a terminal). The conversation continues when you close the board. Some agents need one more program. Settings → Agents shows it when it is missing: click "Install", or copy the command. It needs `npm`:

| Agent | Command |
|---|---|
| Claude Code | `npm install -g @agentclientprotocol/claude-agent-acp` |
| Codex | `npm install -g @agentclientprotocol/codex-acp` |
| Pi | `npm install -g pi-acp` |

"New terminal" in the sidebar opens a shell inside Kartaro, in the repo folder of the current project. Click a terminal in the sidebar to show it; click "Board" to go back to the board. The shell continues to run. When terminals run, Kartaro asks before it quits.

The sidebar shows the state of each terminal: a green icon while it works, a muted icon after 5 s without output, and a bell when it needs you. For a "Run agent" terminal, the bell also shows when the task waits for your answer, and the icon of the task status shows on the right. The terminal of an agent also shows the mark of its project. A terminal that rang the bell counts in "Waiting for me" and in the Dock badge. For Claude Code, run `claude config set --global preferredNotifChannel terminal_bell` so that it rings the bell when it waits for you.

### Let an agent write the cards

1. Click "Plan with agent" in the header, or right click the project and click "Plan with agent…". Write the goal and select the agent.
2. Answer its questions in the terminal. The agent needs the Kartaro tools (section 3).
3. The draft shows in stages. The cards of one stage can run at the same time. Select a card to read it. Edit it, clear its checkbox to leave it out, or add a card. Your changes save themselves. The selector "Stages | Graph" shows the dependencies of the draft before you create the cards. The checkbox and "Add a card" are only in "Stages".
4. To get a better draft, write a comment on a card or on the plan, then click "Ask for changes". The new draft shows what changed.
5. Click "Create … cards". Until then, the board does not change.
   To do plans one after the other, select the first plan in "Waits for". No agent starts a card of the second plan before the first plan is finished. With worktrees, the code of the first plan must also be merged. You can change this later on the page of the plan.
6. When a plan has many agents and the project uses worktrees, the cards work on the branch of the plan. The base branch does not change during the plan. When all cards are finished, a reviewer checks the whole plan. After the approval, the plan merges into the base branch. A plan with one agent does not have the final review and merges as before.
7. Follow the plan in the tab "Plans" of the project. "Needs you" shows the cards that wait for your answer, your review or a new start.

### A team of agents (optional)

A project can have a team. A member is an agent with a name, a model, a guideline and its own memory. Without a team, all works as before.

1. Create a member: open "Team" in the sidebar and click "New member". Give it a name, the text "when to use", the agent and a guideline. Click "Create".
   With "Reserve agent", the member continues with another agent when its agent is at its usage limit.
2. Use it in a plan: in "Plan with agent", you can select a member as the planner. The planner suggests a member for some cards of the draft. To change it, select the card, click "Edit" and select a member or "No member". With "No member", the workflow decides.
   To choose who reviews, use "Reviewers" below "Member": the reviewers of the project and the members of the team. "Apply to all cards" copies the choice to the other cards of the draft.
3. Follow the team: the page "Team" shows what each member does now and what it cost. Click a member to see its work, its cost and its memory. The member writes notes by itself. You can change or delete each note, and "History" shows each change.

### Talk to one agent only (optional)

In the autonomous mode, one agent, the coordinator, makes the team and the plans, approves them, answers the cards and follows the work. You talk only to it.

1. Open "Project settings", then "Workflow", and turn on "Autonomous mode". Select the agent of the coordinator, the models that it can use and the budget of a day. Click "Turn on".
   Turn on the sandbox too: without it, an agent that runs commands can pass the limits of the mode.
2. Open "Coordinator" in the sidebar and write your goal to the coordinator. It asks you only what it cannot decide.
3. Follow the tab "Decisions": it shows each decision and its reason. The tab "Memory" shows what the next conversation will know. You can change it.
4. Merge the finished plan. The merge into the base branch waits for you, unless you change the option.
5. "Turn off" stops the authority of the coordinator at once. The cards continue.

## 5. The work loop

The agent does this:

1. `next_task` claims a task in `Todo`: no owner, not human-only, not waiting. The card goes to `Doing` with its owner. The claim is atomic.
2. `update_task` with a comment reports the progress. `log` adds a line to the work log. The human sees the comment, the log line and each change in one timeline in the task dialog, oldest first.
3. Each write of the owner renews the lease of the claim. A line with `log` also renews it.

You see this on the board:

1. The card in `Doing` with the mark of the owner and the age in the column, for example `3h`.
2. A dot on the card: an agent changed it and you did not see the change.
3. A clock icon before the age: the lease expired. The owner agent gave no signal for 2 hours. The tooltip is `No signal from <owner> for <age>`. An expired lease is only a warning: the claim does not expire.
4. The bell in the header: the activity of the agents. The filter "Needs action" shows the cards in `Awaiting human` and `Review`.

When an agent stopped and the card stays in `Doing`: click "Release" next to the owner in the task dialog, or move the card to `Todo`. The owner clears and an agent can claim the task again.

## 6. When an agent asks you

The agent calls `ask_human` with 1 to 4 questions: options with a description (one choice or many) and a free text. The card goes to `Awaiting human` and keeps its owner.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/waiting-dark.png">
  <img src="images/waiting-light.png" alt="The feed Waiting for me with a question of an agent and the answer form">
</picture>

1. See that a card waits for you: the count of "Waiting for me" in the sidebar, the counter of the menu bar item, a system notification with the title `<id> asks you`, and a sound (when the sounds are on).
2. Press `i`, or click "Waiting for me". The feed shows the open questions of the project, the newest first. For the questions of all the projects, press `p`, select "All projects" and click "Waiting for me".
3. Answer each question: select the options, or write in "Other answer…". Each question needs one answer at least.
4. Click "Send answer". The item leaves the feed. The card goes back to `Doing` for the same agent, and the lease starts again. The agent gets the answers from `ask_human` or `wait_for_decision`.

Other places to answer:

- The task dialog, in the "Answer form".
- The Activity panel (the bell), with the same form.
- The menu bar item: a click on a question opens a small answer window. The board window can stay closed. "Open in Kartaro" opens the board on the task.

The timeout: `ask_human` blocks 120 s by default (maximum 300 s, 0 = no limit). On a timeout, the card stays in `Awaiting human`. The agent calls `wait_for_decision` or works on another task. When you move the card out of `Awaiting human` without an answer, the agent gets `<id> left awaiting_human without an answer`.

To keep an answer for the later tasks, click "Save to memory" below it. The memory of a project has the decisions that all its agents read. Agents can suggest a note, which waits for you in "Waiting for me". Change the notes in the settings of the project → Memory. Do not write passwords there.

## 7. Review the work

In a project with a linked repository, an agent can move a card to `Review` only with a code round: its commits, or a branch and its base.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/code-dark.png">
  <img src="images/code-light.png" alt="The task dialog with the code panel: the commits of the round, the files and the diff with syntax colors">
</picture>

1. The agent sends the round and moves the card: `update_task(id, status: "review", comment: "summary", code: {"commits": ["a1b2c3d"]})`, or `code: {"branch": "feat/x", "base": "main"}`. Without a round, the move fails: `<id> needs code: send code with commits, or branch and base, or none: true`.
2. You see the card in `Review` with `+a −r` of the round. The notification has the title `<id> is ready for review`.
3. Open the card with `Enter`. The dialog is wide: the task at the left, the code panel at the right. The "Code" button hides and shows the panel.
4. Read the round: the menu of the rounds (the newest first), the commit chips ("All" and one chip per commit), the list of the files with the counts, and the diff in Unified or Split view. "Viewed" folds a file. An image file shows a thumbnail; a click shows the image large, and "Back to the diff" returns.
5. Write a line note: in "All", click the `+` at the end of a line. For a note on many lines, select the lines with the mouse, then click the `+` at the end of the selection (50 lines at most). "Add note" saves the note. Activity shows it as `on <file>:<line> · round <n>`.
6. Approve: click "Approve". The card goes to `Done` and the dialog closes.
7. Ask for changes: write a comment or a line note, then click "Request changes". The card goes to `Todo` and the owner clears. "Request changes" needs a comment or a line note added since the card entered `Review`.
8. An agent claims the task again with `next_task`, reads the notes in `get_task`, changes the code and sends a new round. The menu of the rounds shows "Round 2".

With "Agents can finish" on, an agent can also move a card to `Done` or `Archived` without your review.

Set a check list to stop code that fails your checks: `kartaro project check <key> "make fmt" "make test"`, or Settings → Project → "Check commands". At an agent move to `Review`, `kartaro mcp` runs the commands in order in the folder of the agent, and each command has its own time limit. When one fails, the card stays, the agent gets the last 40 lines of the output of each failed command and the work log gets a line. When all pass, the card shows a check icon next to `+a −r`. The same commands also run on the merged code when you approve a card with a branch. If one fails, the target branch does not change.

By default, the first command that fails stops the check. Select "Run all" under "After a failure" to let each command run to its end, so the agent sees each failure in one check. Select "Parallel" mode to start all check commands together in the same folder. Commands that use the same lock wait for each other, for example two `cargo` commands with one target folder, so parallel mode gives little gain for them. With "Stop", the first command that fails stops the other commands.

### Start the agents from the board

A workflow starts an agent when a card moves. You write the cards and approve the result, or let the reviewer approve it.

1. Right click the project → "Settings…" → "Workflow".
   Select how the agents work. You select it too when you create the project:
   - **Off**: no agent starts by itself.
   - **Assisted**: agents write and review the code, and you approve each card.
   - **Automatic**: agents write, review, approve and merge. Kartaro pushes only when you open or update a pull request. Set a check list and a budget first. A card that cannot continue stops and notifies you.

   The next steps are for your own setup.
2. The diagram shows each agent in the column that starts it. Click "Author", select the agent and where it runs, then turn on its switch. If cards are ready, Kartaro shows how many agents start and asks you first.
3. Turn on "Changes" to start the author again after "Request changes".
4. Turn on "Reviewer" to start a reviewer. The reviewer writes a comment and you approve. To let it send the card back to the author, set "Review rounds" to 1 or more.
   For more than one reviewer, click "Add reviewer". Each one has its own name, agent and prompt, and all of them must approve. They work one after the other. Select "At the same time" to start them together: each one uses a slot of "Maximum agents". Set "Runs of a card" to 1 + the number of reviewers or more.
   To choose who reviews one card, use "Reviewers" in the card or in "New card": the reviewers of the project and the members of the team. A card with no reviewer waits for your approval.
5. To work on many cards at the same time, select "Worktrees" in "Limits". Each card has its own folder and the branch `kartaro/<key>-<number>`. "Base branch" is where new worktrees start.
6. To use another agent or a cheaper model for some cards, add a row in "Agents by card", for example the tag `docs`. For one card, use "Agent" in the card.
   To send the reviews to an agent that you made in the CLI, for example the agent `review` of OpenCode: click "Reviewer", select "OpenCode", then select `review` in "Profile". This agent needs permission for the tools of Kartaro. In OpenCode, give it the mode `primary` or `all`.
   Settings → Agents → "Defaults" has the agent, the model and the effort for the plans, the workflows and "Run agent" when you select nothing else.
7. When you approve a card with a branch, select the target and the type of merge. To merge many cards, select them and click "Merge": Kartaro merges them one after the other. With a conflict, nothing changes, and you can send the card back to the agent.

To merge with a pull request (GitHub) or a merge request (GitLab), also on the server of your company:

1. Install `gh` or `glab` and log in: `gh auth login --hostname <host>` or `glab auth login --hostname <host>`.
2. Open the project settings → "Git server". Select the kind, write the host and the path, then click "Save and test the connection".
3. In "Approved code", select "Pull or merge request".
4. Approve a card: Kartaro shows the title and the text, then pushes the branch and opens the request. Only you push.
5. When the CI fails or a person asks for changes, click "Send to agent" in the card. When the agent is ready, click "Push changes…". After the merge on the server, the card goes to Done.

To make cards from issues, right click the project → "Import issues…".

To change the text that the agents get, for all the projects, open Settings → Prompts.

To give instructions for one project, write them in Settings → Project → "Instructions" and click "Save". The default prompts for new work, changes, reviews and plans include them. A prompt that you changed before gets them only when you add `{project_instructions}` to it.

A headless agent cannot ask you for permissions. For Claude Code, click "Permit" in the note of the headless stage. For another agent, set a command that permits file changes, git and the Kartaro tools in Settings → Agents → "Run agent". If you trust an agent, select "Skip permissions" in its row: it then changes files and runs all commands without a question, in all the projects. The command for Claude Code is `claude -p {prompt} --allowedTools "mcp__kartaro" "Edit" "Write" "Bash(git:*)"`.

After "Run agent", the task shows "Conversation". "Show terminal" goes to the agent that still runs. After its end, "Continue" opens the same conversation in a terminal in Kartaro. When an agent of the workflow stops before the end, the card shows a warning and the reason. Open the card, read the log, then click "Continue": the agent keeps its conversation. "Start over" gives it a new conversation, with the agent and the model that the card has now. Some agents have only "Try again". To start an agent again for a card without a move, for example after an error or for a new review, right click the card and click "Send to author" or "Send to reviewer". This starts a new conversation. The card and the view "Agents" show the time, the tokens and the cost. The tab "Costs" of a project shows the total of all its agents, by day, agent, plan and card. Pause the project to stop new starts. To start headless agents with the board closed, use `kartaro work`.

To talk with an agent with no card, open "Conversations" of a project, write a message and click "Send". The agent works in the repository folder. It gets your message, and the instructions and the memory of the project. To send only your message, clear the checkbox before you send. "End conversation" stops it. Kartaro also stops the agent after 1 hour with no work, to free memory. This also stops a program that the agent left in the background. A later message continues the same conversation. To keep a conversation at the top of the list, right click it and click "Pin". "Delete…" removes the text and keeps the cost.

To turn a conversation into cards, ask the agent for a plan in Kartaro, for example "Make a plan in Kartaro for this". The agent opens the plan and writes the draft. A line at the top of the conversation shows it: click "Open plan" to review it. "Ask for changes" sends your comments to the same conversation. Only you create the cards. A conversation has one open plan at a time. A conversation that was open before an update of Kartaro must end and start again to have this.

To do work at set times, open the tab "Schedules" of a project and click "New schedule". A schedule creates a card or runs an agent. It starts only while the board or `kartaro work` runs. "Month" and "Week" show the starts in a calendar.

## 8. Keep control

| Action | Where | Effect |
|---|---|---|
| Agents can finish (default off) | Settings → Project, the palette, or `kartaro project agents-can-finish <key> on\|off` | Agents can move a card to `Done` or `Archived`. Off, the agent gets `agents cannot finish tasks in project '<key>'; use status review`. |
| Pause the agents | The pause button of the header, or the palette | `next_task` gives `project '<key>' is paused by the human; no task`. The changes, the questions and the comments on a card continue. |
| Check commands | Settings → Project, or `kartaro project check <key> "<command>" [--mode sequential\|parallel] [--on-failure stop\|run-all]` | An agent move to `Review` must pass the commands. "After a failure" selects Stop or Run all. |
| Setup command | Settings → Project, or `kartaro project setup <key> "<command>"` | Prepares each new worktree before the agent starts, for example `cp "$KARTARO_REPO/.env" . && npm ci`. |
| WIP limit for `Doing` | Settings → Project | At the limit, the header of `Doing` turns amber and `next_task` gives `project '<key>' is at its WIP limit (<doing>/<limit>)`. |
| Release a task | "Release" next to the owner, or the palette | The card goes to `Todo` and the owner clears. |
| Human only | The switch in the task dialog, or the palette | An agent gets `<id> is for humans only`. |

What an agent cannot do:

- Delete a task: `agents cannot delete tasks; use status archived or review`.
- Change a task that another agent owns: `<id> belongs to <owner>`. It can still add a comment.
- Create a task in another status than `Backlog` or `Todo`: `agents create tasks only in backlog or todo`.
- Pause a project or change the WIP limit: `agents cannot pause or resume a project`, `agents cannot change the WIP limit`.

### Sandbox

The sandbox runs the agents of a project with less access to your computer. It is off by default. It is a barrier between the agent and your computer, with the limits below. It works on Linux (with `bwrap`, package `bubblewrap`) and macOS. Windows has no sandbox. On macOS, Codex uses its own sandbox with the same rules ([differences](architecture/sandbox.md#the-sandbox-of-codex)).

With the sandbox on:

- An agent writes only in the folder of its run, the git folder of the repository, the state folders of its CLI, the caches of the toolchains, `/tmp` and the folders that you add.
- An agent cannot read the secrets (for example `~/.ssh`, `~/.aws`, `~/.gnupg` and the tokens of `gh`) or the data folder of Kartaro.
- The agent works on the board only through MCP, and only in its project. The check and setup commands also run in the sandbox.
- The network stays open. An agent can send what it reads to any server.
- An agent reads the rest of your home folder, for example other projects and tokens that are not in the list of secrets.
- An agent writes in the state folders of its CLI and in the caches. Some files there run later with no sandbox.
- An agent can change or delete other local branches of the repository (see below).
- The code of an agent that you run is not in the sandbox (see below).
- Some ways out stay open, for example with `agy`, `copilot` and `junie` (see [Ways out of the sandbox](architecture/sandbox.md#ways-out-of-the-sandbox)).

To turn it on, open "Project settings" → "Sandbox", or run `kartaro project sandbox <key> on`. A change applies to the next start of an agent. An agent that runs does not change. When the sandbox cannot start, the agent does not start. `kartaro doctor` shows why.

To let the agents write in one more folder, add it in "Extra writable folders", or run `kartaro project sandbox <key> --write ~/folder`.

To stop the agents from running a program, add it in "Blocked commands", or run `kartaro project sandbox <key> --block docker`. Give a name or a path. This prevents a mistake, not a hostile agent: a copy of the program in another folder still runs. When the name is a link, its target is blocked, so the other commands that use the same file stop too (for example `cargo` and `rustc` of `rustup`). Do not block `sh`, `env` or the CLI of the agent: the agent then does not start.

| Problem | Fix |
|---|---|
| A build fails with "Read-only file system" in a toolchain cache | The usual caches are writable (`~/.cargo`, `~/.rustup`, `~/.npm`, `~/.cache`, `~/.bun`, `~/.gradle`, `~/.m2`, `~/go/pkg`, `~/.local/share/pnpm`). Add the other folder as an extra writable folder. Some files in them stay read only, for example `~/.cargo/bin`. |
| `Kartaro cannot add it to the command of codex` (macOS) | Codex uses its own sandbox with the rules of Kartaro. Write the command of Codex as a simple command, for example `codex exec --model <model> {prompt}`. |
| `the agent does not use its rules; update codex-acp` (macOS) | Install the last version of `@agentclientprotocol/codex-acp`. |
| `git push` over SSH fails | `~/.ssh` is hidden and the sandbox has no SSH agent. Push the branch yourself. Or let the agents read the keys: turn `~/.ssh` off in "Hidden secrets", or run `kartaro project sandbox <key> --unhide '~/.ssh'`. Then they can read your keys, and a key with a passphrase still does not work. |
| `bwrap cannot make a sandbox` | The system blocks user namespaces, for example Ubuntu 24.04 or later with AppArmor. Add an AppArmor profile that permits `userns` for `/usr/bin/bwrap`. `sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0` also works, but it removes this protection for all programs. |

**Local branches are not protected.** To make commits, an agent writes in the common `.git` folder of the repository. Thus it can change or delete other local branches, also `main`, and the stashes. To recover:

1. Find the old commit with `git reflog show main`, or `git reflog` for the commits that you checked out.
2. Move the branch back: `git branch -f main <commit>`. When `main` is checked out, use `git reset --keep <commit>`.
3. Without a reflog, get the branch from the remote: `git fetch origin`, then use `origin/main` as the commit. Fetch first, because an agent can also change the local copy of the remote branches.

The reflog is not sufficient when the branch was deleted (git removes its reflog) and you never checked out its commits, when the reflog expired, or when the agent deleted the reflog files or removed the old commits with `git gc --prune=now`. `git fsck --lost-found` can find commits that still exist. Commits that you did not push can be lost. Push the work that you cannot lose.

**The code of an agent is not in the sandbox when you run it.** A build, a test or a program that you run from its branch or its worktree has your access, also before you approve the card. Read the diff first.

## 9. Every day

| To do this | Do this |
|---|---|
| Add a card from any app | Settings → General → "Quick add": record a shortcut, for example `cmd-shift-k`. The shortcut opens a small window: a title, a project, `Enter`. The card is in `Backlog`. |
| Follow all the projects | Press `p` and select "All projects". "Overview" has one card for each project: what needs you, the agents, the plans and the cost. You can answer and approve there. |
| Follow the agents | Press `a`. The view "Agents" shows the agents of the project (or of "All projects"), their last output line and the queue. |
| See your tasks | Press `u`. The view "My tasks" uses the query of Settings → General → "My tasks" (default `is:human is:open`). |
| Select the notifications | Settings → Notifications: "Notify me about cards", "progress" and "problems". The switch "Notifications" turns them all off. |
| Set the statuses that wait for you | Settings → Notifications: select the statuses and the format of the menu bar counters. The menu bar counters and the Dock badge use this list. Switches turn off the Dock badge, the sounds and the menu bar counters. |
| Change the terminals | Settings → Terminals: the font size (10 to 20) and the idle time (2 to 60 s). The open terminals change at once. |
| Filter the board | Type in the search box (`/`), for example `tag:auth is:open priority:<=P1` or `-is:human -has:deps`. The box suggests the values. |
| See the cards of a member of the team | The "Member" menu of the header of the board. You can select more than one member. It shows the cards that a member worked on or is assigned to. |
| Save a filter | The bookmark button next to the search box → "Save current filter…". The filter shows in the sidebar with the cards of the open project, and in the bookmark menu for the current board. |
| Group the cards | The "Group" menu of the header: Priority, Owner or Tag. |
| Organize many projects | Right-click a project → "Pin", or "Move to group" → "New group…". Drag a project onto a group header. Type in "Find a project" above the projects and press `Enter`. |
| Delete a project and its tasks | Right-click the project → "Delete project…", type the key of the project, then "Delete project". This cannot be undone. |
| Move, tag or delete many cards | Cmd-click or Shift-click the cards, or press `x`. The selection bar of the header has the actions. |
| Undo | `cmd-z` undoes the last change of a card. It does not revert code. |
| Revert the code of a finished card | Open a card in Done that Kartaro merged → "Revert…". Kartaro adds a revert commit and moves the card to Backlog. It does not push. |
| Revert the code of a finished plan | Open a plan with one agent that Kartaro merged → "Revert plan…". Kartaro adds one revert commit and moves all its cards to Backlog. It does not push. |
| Run a command | `cmd-k` opens the palette: move, release, pause, theme, Settings, and more. |
| Keep a task visible | "…" → "Open in floating window": a small window that stays above the other apps. |
| Open a task from a terminal or an agent | `kartaro open <id>`. The command starts the GUI when it is not running. |
| Follow the board in a script | `kartaro watch --json` prints one event per line. |
| Bring back an old state of the board | Kartaro copies the database one time each day and keeps 7 copies. `kartaro restore` lists them. `kartaro restore <name>` puts one back. The attached files are not in the copies. |
| Export | `kartaro export --md` prints all the tasks as Markdown. |
| See the keys | Press `?`. The list is in [gui.md, Keyboard](gui/input.md#keyboard). |

### Alerts away from the computer

Kartaro can send an alert to your phone or to a chat: to Telegram, to Slack, to ntfy or with a command of yours. The alerts are off until you connect one of them in Settings → Integrations. Several can be on at the same time. Kartaro has no server for this: it sends from your computer.

Slack and ntfy connect only after a test message arrives. Telegram connects when your bot gets your message, and then sends a test. "Save" connects the custom command with no test. The tokens, the webhook address and the topic go in `secrets.toml` of the data folder (`~/.kartaro`), which only you can read. "Disconnect" deletes them.

**Telegram**

1. In Telegram, talk to `@BotFather`, send `/newbot` and copy the token.
2. Open the row "Telegram", paste the token and click "Connect".
3. Click "Open Telegram" and press Start in the chat with your bot. For a group, add the bot to the group, then send there the message `/start <code>` that the row shows.

**Slack**, one of two ways:

- **Webhook** (one fixed channel): in [api.slack.com/apps](https://api.slack.com/apps), make an app, turn on "Incoming Webhooks", add a webhook for a channel, paste its address and click "Connect".
- **Bot** (you choose the channel): make an app with the bot scopes that the row shows, install it, invite it to the channel, paste the "Bot User OAuth Token", click "Connect" and select the channel.

**ntfy**

1. Open the row "ntfy". Keep the server `https://ntfy.sh`, or type yours.
2. Click "Generate" for a topic. Add an access token only when the server asks for one.
3. Click "Connect", then click "Copy the topic" and subscribe to it in the ntfy app.

**Anyone who knows the name of a public topic can read it.** With an `http://` server, nothing is encrypted.

**Custom command**

For another service, open the row "Custom command", type a command, click "Send a test" and click "Save". It runs in the shell of the system. It gets the alert in the variables `KARTARO_ALERT_KIND`, `_PROJECT`, `_CARD`, `_TITLE`, `_BODY`, `_TEXT` (the title and the body) and `_SLACK` (the JSON for Slack). The command is plain text in the `[alerts]` section of `config.toml`.

**From a `curl` template to an integration.** A command that you made from an old template continues to work, and Kartaro does not change it. To move: connect the same service in its row, with the topic, the webhook or the token of your command. Then turn off the switch of "Custom command", so that each alert arrives one time. You can also empty the command and click "Save".

"Send" selects one of three modes:

| Mode | An alert goes out |
|---|---|
| Always | For each event. |
| Only when the board is closed | When no board runs. On macOS, a hidden window counts as open. |
| When nobody acts | When you do nothing for the minutes in "Wait" (1 to 1440). |

Each of the 11 events has its own switch, all on by default: a question, a card in review, a conversation that waits for you (for example for a permission), a failed agent, a stopped card, a failed merge, a ready plan, a failed planning, a failed schedule, the daily budget and the usage limit. Each destination has its own switches. They do not change the local notifications.

An alert always has the title and the text, for example the question of the agent. **This text goes through the service that you select.**

The board or `kartaro work` must run. When both are closed, nothing goes out.

## 10. Troubleshoot

| Problem | Cause | Fix |
|---|---|---|
| The agent gets `no project is linked to <dir>. Pass project, or ask the human to run kartaro project link <key> in this repo` | The folder of the agent is not linked to a project. | Run `kartaro project link <key>` in the repository, or link the folder in Settings → Project. |
| macOS says that it cannot verify Kartaro, or `kartaro --version` ends with `Killed: 9` | The quarantine flag is on an app that has no Apple signature. | Run `xattr -dr com.apple.quarantine /Applications/Kartaro.app`. Or, for the app only: System Settings → Privacy & Security → Open Anyway. |
| The agent gets `agent name '<name>' has invalid characters; use letters, digits, '.', '_' and '-'` | The name of the agent client has other characters. | Change the name of the client, or start the agent with a valid name. |
| `kartaro connect` exits with code 1 | One registration failed, for example because `kartaro` is registered already. | `connect` prints the command. Run it by hand, or ignore it when the server is registered. |
| `kartaro open <id>` gives `cannot reach the kartaro gui` | The GUI does not run or does not answer. | Start the board with `kartaro`, then run the command again. |
| A card is dimmed | The card waits on a task that is not finished. The link icon shows `Waits on api#3`. | Finish the task, or remove the dependency in the task dialog. |
| `next_task` gives `project '<key>' is at its WIP limit (<doing>/<limit>)` | `Doing` has the maximum number of cards. | Wait for a review, or change the limit in Settings → Project. |
| `next_task` gives `project '<key>' is paused by the human; no task` | The project is paused. | Click the play button of the header, or the palette command "Resume agents in `<project>`". |
| The agent gets `<id> needs code: send code with commits, or branch and base, or none: true` | The move to `Review` had no code round. | The agent sends `code` in the same `update_task`, or `code: {"none": true}` when the task has no code. |
| The agent gets `<id> belongs to <owner>` | Another agent owns the task. | Only the owner changes the task. Release the task when the owner stopped. |
| The toast `Enter a comment or add a line note, then select Request changes.` | The card in `Review` has no comment and no line note since it entered `Review`. | Write a comment or a line note, then click the button again. |
| A card stays in `Doing` with a clock icon | The owner agent gave no signal for 2 hours. | Check the agent. When it stopped, click "Release" or move the card to `Todo`. |

## 11. Learn more

- [README](../README.md): the presentation of Kartaro and the first steps.
- [mcp.md](mcp.md): the questions, the code rounds, the reply format, the agent loop.
- [gui.md](gui.md): the layout, the dialogs, the code panel, the notifications, the menu bar.
- [cli.md](cli.md): all the commands and the options.
- [search.md](search.md): all the terms of the search syntax.
- [business-rules.md](business-rules.md): each rule with its error text.

