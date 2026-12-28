# Web interface

`kartaro serve` shows the board in a browser (P-151). You can work on the cards and talk to the agents there (P-148). Code: `crates/web`.

## Start

```sh
kartaro serve
```

1. The first start prints the token of the login. `kartaro serve --show-token` prints it again.
2. Open the address that the command prints, `http://kartaro.localhost:4780`.
3. Type the token. The login stays for 30 days, or until the command stops.

`--port <n>` selects a different port. `Ctrl+C` stops the server.

The server also starts the agents of the workflows and of the schedules (P-149):

- It starts the agents that work in the background and the ones that work in a conversation. A rule that opens a terminal waits for the app, and its card tells it.
- The GUI and `kartaro work` can stay open. A card starts one time.
- The pause button in the header of a board stops the new starts of its project, as in the GUI.
- After `Ctrl+C`, the agents that run continue.

## Pages

| Address | Content |
|---|---|
| `/` | The projects in the sections of the switcher: open cards, questions, cards to review. |
| `/p/<key>` | The board of a project, with its visible columns (G-30). |
| `/p/<key>/<number>` | The same board with the dialog of a card. |
| `/files/<id>` | A file of a card. |
| `/log/<kind>/<id>` | The end of the log of a run, a schedule or a process, as text (1 MiB at most). |

The address has all that the page shows, so "Back", a reload and a link on another device show the same:

| Value | Content |
|---|---|
| `q` | The filter, with the [search syntax](search.md). In "Plans" it is the search of the plans, and in "Costs" the tag of the quality. |
| `view` | Another view in place of the board: `inbox` ("Waiting for me"), `review` ("To review"), `my-tasks`, `agents` ("Agents"), `chats`, `plans`, `schedules` or `costs` (the pages of a project), `settings`, `guide` ("Getting started"), or `filter:<name>` for a saved filter. On `/` it shows the cards of all the projects. |
| `group` | The lanes of the columns: `priority`, `owner` or `tag` (G-29). |
| `columns` | The columns that you opened or collapsed (G-50, G-134), for example `done,archived`. |
| `archive` | The search of the column Archived (G-92). |
| `cards` | The number of cards of a column. A column shows 50 cards, and "Show more" adds 50. |
| `round` | The code round of the open card. With no value, it is the last one. |
| `talk` | The open conversation. |
| `range` | The days of the usage in "Agents": no value for 7 days, `1` for 30 days. |
| `plan`, `item`, `edit` | The open plan, the card of its draft in the panel, and the fields of that card. |
| `tab` | The part of a page: `timeline`, `plan` or `agent` of a plan, `month` or `week` of the schedules, `week` or `all` of the costs, the page of the settings. In the page `team` of the settings, `item` is the member whose memory shows. |
| `scale`, `open`, `day` | The scale of a chart, the open rows of a list, the day of the calendar. |

The pages have the look of the GUI: the colors, the icons and the texts of the marks come from the same code (A-47). On a screen of 760 px or less, the board shows one column at a time with tabs, and the sidebar opens from the menu button.

- A change of the board shows at once. The scroll, the open menus and the text in a field stay.
- The theme of the palette command and the width of the panels are for one browser. The zoom is the one of the browser. The other options come from `config.toml`, and a change of the GUI in this file shows after 5 s at most (A-55).
- Each open page keeps one connection. Without `https`, a browser opens six connections at most to one address, so keep five pages open at most.
- A read of a page writes nothing in the database. When you open a card with new changes of the agents, the browser sends a write that marks the card as seen (G-43). The first start writes the token in `secrets.toml`.

## Work on the board

The controls, the keys and the texts are those of the [GUI](gui.md). `?` shows the keys. These parts are different:

| Part | In the browser |
|---|---|
| Move a card | Drag it, or use "Move to" in its menu. A touch screen has only the menu. |
| Menu of a card, a column or a filter | The button "…", the right mouse button or a long touch. |
| Select cards | `x`, `Shift` or `Ctrl` with a click, or "Select" in the menu of a card. |
| Open a project by its number | `1` to `9`, because the browser uses `Ctrl+1` to `Ctrl+9`. |
| Another window | "Open in new tab" in the menu of a card. |
| Undo | `Ctrl+Z` reverts the changes of this login only. In a field, it reverts the text. |
| A text that you did not save | The browser keeps it for this tab, also after a reload. |

- All the writes are of the human, as in the GUI.
- "Archive", "Delete" and "Delete all archived cards" of a column change only the cards that the question counted. A card that left the column before your answer stays.
- The palette shows only the commands that the web interface has.

## The dialog of a card

It has the parts of the [task dialog](gui/task-dialog.md): the question of the agent, the title, the description, the files, the properties, the activity and the reply. These parts are different (A-49):

| Part | In the browser |
|---|---|
| A property, a step, a reviewer | It saves at once and has Undo. The GUI saves the steps with "Save". |
| Title, description, tags, "Waits on", parent | "Save" writes only the fields that you changed. "Discard" removes your changes. A closed card keeps them in the tab. |
| Files | A paste or a drop on the description or the reply, or "Attach". "Open" opens an image in a new tab. The browser downloads each other type. |
| "Approve" of a card with a branch | It opens the dialog of the merge, or of the pull request (see below). |

- "Waiting for me" has the open questions with their form, and the notes that the agents suggest for the memory. "To review" has "Request changes" and "Approve" for each card.
- An answer is only for the question that you read. When the agent asks a new one, the old form gives an error.
- Markdown shows its HTML as text. A link opens only `http`, `https` and `mailto`. An image of another server is only a link, because the server would know that you read the card.
- A text with more than 100 levels of quotes or lists, or a longer row of the marks of emphasis, shows as plain text (A-50).

## The code of a card

The panel has the rounds, the commits and the files of the [task dialog](gui/task-dialog.md). These parts are different (A-51):

| Part | In the browser |
|---|---|
| Unified or split | The choice is for one browser. A phone shows only the unified diff. |
| Large rounds | The page has the files of the first 1,500 lines. The next files load when you come near them. |
| A note on a line | Click the number of the line, or drag over some numbers (50 lines at most). The browser keeps a note that you did not send. |
| "Viewed" of a file | The page keeps it until a reload. |
| Colors of the code | A page uses one second at most for them. The files after that show with no color. |

## Merge, pull request and revert

The dialogs, the texts and the checks are those of the GUI (`crates/app/src/{merge,request,revert,queue,summary}.rs`).

- The work runs in the server. A closed dialog or browser does not stop it, and "Stop the check" does. Its message comes to each page of your login.
- The dialog reads the branch again after each change of the board. Your texts stay.
- The server refuses the merge, the push or the queue when the branch has other commits than the dialog showed (A-52). Read the new code, then try again.
- One merge, push or revert of a card runs at one time.
- `Ctrl+C` stops the checks of the server, and it waits 10 seconds at most for git. A stopped check merges nothing.

## Agents and conversations

The views, the texts and the actions are those of the [GUI](gui/agents.md) (`crates/app/src/{work,talks,completion,conversation}.rs`). These parts are different (A-53):

| Part | In the browser |
|---|---|
| Start an agent on a card | "Run agent…" in the menu of the card. It has the modes "Conversation (ACP)" and "Headless". A terminal opens only in the app. |
| A conversation | It takes the place of the board, and its address has `talk`. A conversation of a project shows next to the list. |
| A long conversation | The page has the last 100 parts. "Show earlier messages" adds more. The content of a tool call loads when you open it. |
| `Enter` in the message | It sends the message, and `Shift+Enter` makes a new line. On a phone, `Enter` makes a new line. |
| The log of a run | "Log" opens it in a new tab. |
| Notifications | A message on the page. "Turn on notifications" in the sidebar also sends them to the system while the page does not show. The kinds are those of [the GUI](gui/system.md). |

- The agent works on the computer of the board. A closed browser does not stop it.
- The browser gives notifications only on `localhost` or with `https`, and only while a page is open. Telegram, Slack and ntfy work without a page ([external alerts](gui/settings.md)).
- A start needs an agent of the config, in a mode that the browser has. The server refuses each other name, because Kartaro runs it as a program.

## Plans, schedules, costs and issues

The pages, the texts and the actions are those of the GUI: [plans, costs and schedules](gui/agents.md), [issues](gui/settings.md), [activity](gui/system.md), ["While you were away"](gui/layout.md). These parts are different:

| Part | In the browser |
|---|---|
| The agent of a plan | It works in a conversation (ACP). The page refuses an agent that opens in a terminal. |
| A field of a draft | It saves itself when you leave it, or 0.8 s after the last key (A-54). There is no "Save". |
| A draft that changed | The server refuses a change of an old draft, and the page shows the new one. A message gives back a text that was not saved: a click copies it. |
| The times of a schedule | They are the times of the computer of the board, not of the browser. |
| The calendar on a phone | A day shows only the colors. A touch on the day opens the list of its starts. |
| The text of an issue | It opens below its title, as plain text. |

- The browser and the window share `away.json`: a use of one of them is a use of the board, and "Dismiss" counts in both.
- "Import issues…" shows only when Kartaro knows the git server of the project. The browser sends only the numbers. The server reads each issue again before it makes the first card.
- "Getting started" is not in the browser.

## Settings and projects

"Settings" in the sidebar has the pages of the open project, then the pages of Kartaro. A switch or a choice saves at once. A text has "Save", and it stays in its field until then, also after a reload.

| Page | Difference from the [GUI](gui/settings.md) |
|---|---|
| **Project** | The check command and the setup command only show. |
| **Workflow** | All the stages show below each other. An agent changes in a dialog. When cards are ready, a stage or a preset asks before it starts agents, as in the GUI. |
| **Team** | The reserve agent of a member has its own dialog. |
| **Budget**, **Git server**, **Memory**, **Columns** | None. |
| **Sandbox** | Only shows. |
| **General**, **Appearance**, **Notifications** | The options of the window (the shortcut of Quick add, the menu bar, the terminals, the sounds) are not here. |
| **Integrations** | The alert command only shows. A secret goes to the server and does not come back. |
| **Agents** | The commands, the custom agent and "Run without permission questions" only show. |
| **Prompts**, **Storage**, **Log**, **Sidebar** | None. |

The browser does not change a setting that decides which commands run on the computer (P-150). The server refuses these writes.

- **New project**: in the project switcher. "Choose folder…" lists the folders of your home on the computer of the board, without the hidden ones. "Initialize repository" makes the first commit.
- **Link repository folder** and **Delete project** are in the pages of the project. The human types the key before a delete.
- **Getting started**: the guide with the state of each agent CLI. "Connect" runs the fixed command of `kartaro connect`.

## Not in the browser

- The terminals and the agents that open in one (P-148). Such a card waits for the app and tells it.
- The floating window, the tray icon, the global shortcut and "Show in folder".
- The extra windows: open another tab of the browser.
- A notification shows while a page of Kartaro is open. When no page is open, use Telegram, Slack or ntfy.

## Access from another computer

The server listens only on `127.0.0.1`. No option changes this (P-147). Use a tunnel that encrypts the data:

- **SSH**: on the other computer, run `ssh -L 4780:127.0.0.1:4780 <computer of the board>`. Then open `http://kartaro.localhost:4780` there.
- **Tailscale**: on the computer of the board, run `tailscale serve --bg 4780`. Then open the `https` address that it prints. Do not use `tailscale funnel`: it opens the board to the internet.

## Security

- Each page needs the login, also on this computer. An agent in the sandbox can open the ports of this computer, but it cannot read `secrets.toml`.
- The cookie has a random session and not the token. A script cannot read it, and another site cannot send it (`HttpOnly`, `SameSite=Strict`). With `https`, it also has `Secure`.
- A browser sends a cookie to all the ports of a host name. Use `kartaro.localhost` and not `localhost`, so that the server of a project does not get the cookie.
- A write needs an `Origin` header with the address of the server. `SameSite=Strict` is not sufficient: another port of `localhost` is the same site, and an agent can open a server there.
- The text of a card comes from agents and from issues. The server escapes it, and the content security policy permits only the files of the server.
- A file of a card opens in the page only when it is a PNG, a JPEG, a GIF, a WebP, an AVIF or a BMP. An SVG or an HTML file with a script would have the address of the board, so the browser only downloads it.
- The agent of a card must be one of the agents of the config, and an option is one plain word: Kartaro runs these values as a command.
- The login does not change a command, the sandbox or the permissions of an agent (P-150). But it can approve a card, start a merge and write to an agent.
- An agent without the sandbox has your access: it can read the token.
- To change the token, stop the server, remove `web_token` from `secrets.toml` and start again.

## Code

| File | Content |
|---|---|
| `crates/web/src/lib.rs` | The server, the routes, the headers, the events. |
| `crates/web/src/login.rs` | The token and the sessions. A session has its Undo stack. |
| `crates/web/src/pool.rs` | The connections: some for the reads, one for the writes. |
| `crates/web/src/address.rs` | The values of an address (`Params`). |
| `crates/web/src/shell.rs` | The frame of a page: the document, the sidebar, the header (`maud`). |
| `crates/web/src/theme.rs` | `theme.css`: the colors of `kartaro-app`, light and dark. |
| `crates/web/src/ui.rs` | The small elements: icons, marks, pills. |
| `crates/web/src/{projects,board,feed}.rs` | The pages. `feed.rs` has "Waiting for me" and "To review". |
| `crates/web/src/{card,question,activity}.rs` | The dialog of a card, the form of a question, the activity and the files. |
| `crates/web/src/markdown.rs` | Markdown to HTML. |
| `crates/web/src/{actions,card_actions}.rs` | The writes, `POST /do/<action>`. `card_actions.rs` has the ones of the dialog of a card, and the files. |
| `crates/web/src/{code,highlight}.rs` | The code panel, the line notes, the colors of the code. |
| `crates/web/src/git.rs` | The dialogs and the writes of the merge, the request, the revert and the queue. |
| `crates/web/src/jobs.rs` | The work that takes long, on its own thread. |
| `crates/web/src/live.rs` | The steps of the dispatcher, the notifications and the files of the open conversations, on their own threads. |
| `crates/web/src/agents.rs` | "Agents", the runs of a card, the marks of the cards, the starts and the logs. |
| `crates/web/src/{talk,chats}.rs` | One conversation with its requests, and the conversations of a project. |
| `crates/web/src/{plans,draft}.rs` | The list, the progress and the start of the plans. The page of a draft. |
| `crates/web/src/chart.rs` | The chart of a card, of a plan and of all the plans, as SVG. |
| `crates/web/src/{schedules,costs,issues,away}.rs` | The schedules with their calendar, the costs, the import of issues, "While you were away". |
| `crates/web/src/settings.rs`, `settings/` | The settings. `settings.rs` has the frame, the small pages and the writes `/do/setting`; `settings/` has one file for each large page. |
| `crates/web/src/{setup,guide}.rs` | The new project with the choice of a folder and the first commit. "Getting started". |
| `crates/web/src/layer.rs` | The menus and the dialogs that have no address, `GET /layer/<name>`. |
| `crates/web/src/command.rs` | What a command of the palette does in the browser. |
| `crates/web/assets/app.js` | The code for the browser: dialogs, menus, keys, drag, selection, toasts, tabs. It has no build step. |
| `crates/web/assets/talk.js` | The messages of a conversation, and the notifications. |
| `crates/web/assets/` | The CSS, the icons, htmx, its extension for events and idiomorph. They are in the binary. `scripts/web-icons.py <name>` adds an icon. |

- The content comes from `kartaro-app` (`Board`, `sections`, `comment_text`) and from `Service`. The crate has no business rule.
- A write goes through `Edit` of `kartaro-app`, which also records Undo. The reply is JSON with the toast or the error (A-48). The browser sends one write after the other, then the page reads its address again.
- `/events` also sends `reply`: the end of a long work. The login that started it gets the full reply, and the other ones only the name of the work.
- `/events` sends `talk` with the ID of a conversation when its file has new text. The page then asks for the parts that are newer than its last number. The server keeps the last 8 conversations in memory. One connection has all the events, because a browser opens only six.
- `/events` sends `notice` for a notification. The server looks for them only while a page is open, and the first look gives no old ones.
- The cursor and the selection are only in the browser. `app.js` marks them again at each new page.
- `/events` sends one `change` for each new event of the board (server-sent events). The page then reads its address again, and idiomorph changes only the parts of `#app` that are different.
- Idiomorph also changes the content of the element with the focus. `app.js` tells it which fields have a text of the human. Do not use its option `ignoreActiveValue`: it stops the change of all that is in the element with the focus, for example of a dialog.
- An element gets its color from a class of `theme.css`, because the content security policy forbids `style=`.
- A read runs in `spawn_blocking` with a connection of its own, because `Service` blocks. `watch_database` waits for the changes on its own thread.
