# Web interface

`kartaro serve` shows the board in a browser (P-146). It only reads. Code: `crates/web`.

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
| `/p/<key>/<number>` | The same board with the dialog of a card. |

The address has all that the page shows, so "Back", a reload and a link on another device show the same:

| Value | Content |
|---|---|
| `q` | The filter, with the [search syntax](search.md). |
| `open` | The columns that show as a strip until you open them (G-50), for example `done,archived`. |
| `cards` | The number of cards of a column. A column shows 50 cards, and "Show more" adds 50. |

The pages have the look of the GUI: the colors, the icons and the texts of the marks come from the same code (A-47). On a screen of 760 px or less, the board shows one column at a time with tabs, and the sidebar opens from the menu button.

- A change of the board shows at once. The scroll, the open menus and the text in a field stay.
- The page shows Markdown as plain text.
- Each open page keeps one connection. Without `https`, a browser opens six connections at most to one address, so keep five pages open at most.
- The server marks no card as seen (G-43) and writes nothing in the database. The first start writes the token in `secrets.toml`.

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
| `crates/web/src/login.rs` | The token and the sessions. |
| `crates/web/src/pool.rs` | The connections for the reads. |
| `crates/web/src/address.rs` | The values of an address (`Params`). |
| `crates/web/src/shell.rs` | The frame of a page: the document, the sidebar, the header (`maud`). |
| `crates/web/src/theme.rs` | `theme.css`: the colors of `kartaro-app`, light and dark. |
| `crates/web/src/ui.rs` | The small elements: icons, marks, pills. |
| `crates/web/src/{projects,board,card}.rs` | The pages. |
| `crates/web/assets/app.js` | The code for the browser: dialogs, menus, toasts, tabs. It has no build step. |
| `crates/web/assets/` | The CSS, the icons, htmx, its extension for events and idiomorph. They are in the binary. `scripts/web-icons.py <name>` adds an icon. |

- The content comes from `kartaro-app` (`Board`, `sections`, `comment_text`) and from `Service`. The crate has no business rule.
- `/events` sends one `change` for each new event of the board (server-sent events). The page then reads its address again, and idiomorph changes only the parts of `#app` that are different.
- An element gets its color from a class of `theme.css`, because the content security policy forbids `style=`.
- A read runs in `spawn_blocking` with a connection of its own, because `Service` blocks. `watch_database` waits for the changes on its own thread.
