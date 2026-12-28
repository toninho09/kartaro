# Web interface

`kartaro serve` shows the board in a browser (P-146). You can work on the cards of the board there (P-148). Code: `crates/web`.

## Start

```sh
kartaro serve
```

1. The first start prints the token of the login. `kartaro serve --show-token` prints it again.
2. Open the address that the command prints, `http://kartaro.localhost:4780`.
3. Type the token. The login stays for 30 days, or until the command stops.

`--port <n>` selects a different port. `Ctrl+C` stops the server.

The server starts no agent. To run the agents of the workflows, keep the board or `kartaro work` open.

## Pages

| Address | Content |
|---|---|
| `/` | The projects in the sections of the switcher: open cards, questions, cards to review. |
| `/p/<key>` | The board of a project, with its visible columns (G-30). |
| `/p/<key>/<number>` | The same board with the dialog of a card. The dialog only reads. |

The address has all that the page shows, so "Back", a reload and a link on another device show the same:

| Value | Content |
|---|---|
| `q` | The filter, with the [search syntax](search.md). |
| `view` | Another view in place of the board: `my-tasks`, or `filter:<name>` for a saved filter. On `/` it shows the cards of all the projects. |
| `group` | The lanes of the columns: `priority`, `owner` or `tag` (G-29). |
| `columns` | The columns that you opened or collapsed (G-50, G-134), for example `done,archived`. |
| `archive` | The search of the column Archived (G-92). |
| `cards` | The number of cards of a column. A column shows 50 cards, and "Show more" adds 50. |

The pages have the look of the GUI: the colors, the icons and the texts of the marks come from the same code (A-47). On a screen of 760 px or less, the board shows one column at a time with tabs, and the sidebar opens from the menu button.

- A change of the board shows at once. The scroll, the open menus and the text in a field stay.
- The page shows Markdown as plain text.
- The theme of the palette command is for one browser. The other options come from `config.toml`.
- Each open page keeps one connection. Without `https`, a browser opens six connections at most to one address, so keep five pages open at most.
- A page that only shows the board writes nothing in the database, and no card becomes seen (G-43). The first start writes the token in `secrets.toml`.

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
| `crates/web/src/{projects,board,card}.rs` | The pages. |
| `crates/web/src/actions.rs` | The writes, `POST /do/<action>`. |
| `crates/web/src/layer.rs` | The menus and the dialogs that have no address, `GET /layer/<name>`. |
| `crates/web/src/command.rs` | What a command of the palette does in the browser. |
| `crates/web/assets/app.js` | The code for the browser: dialogs, menus, keys, drag, selection, toasts, tabs. It has no build step. |
| `crates/web/assets/` | The CSS, the icons, htmx, its extension for events and idiomorph. They are in the binary. `scripts/web-icons.py <name>` adds an icon. |

- The content comes from `kartaro-app` (`Board`, `sections`, `comment_text`) and from `Service`. The crate has no business rule.
- A write goes through `Edit` of `kartaro-app`, which also records Undo. The reply is JSON with the toast or the error (A-48). The browser sends one write after the other, then the page reads its address again.
- The cursor and the selection are only in the browser. `app.js` marks them again at each new page.
- `/events` sends one `change` for each new event of the board (server-sent events). The page then reads its address again, and idiomorph changes only the parts of `#app` that are different.
- An element gets its color from a class of `theme.css`, because the content security policy forbids `style=`.
- A read runs in `spawn_blocking` with a connection of its own, because `Service` blocks. `watch_database` waits for the changes on its own thread.
