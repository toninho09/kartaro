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
| `/` | The projects in the order of the switcher: open cards, questions, cards to review. |
| `/p/<key>?q=<filter>` | The board of a project, with its visible columns (G-30). The filter has the [search syntax](search.md). |
| `/p/<key>/<number>` | A card: description, steps, comments, work log. |

- A change of the board shows at once. The scroll and the text of the filter stay.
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
- The text of a card comes from agents and from issues. The server escapes it, and the content security policy permits only the files of the server.
- An agent without the sandbox has your access: it can read the token.
- To change the token, stop the server, remove `web_token` from `secrets.toml` and start again.

## Code

| File | Content |
|---|---|
| `crates/web/src/lib.rs` | The server, the routes, the headers, the events. |
| `crates/web/src/login.rs` | The token and the sessions. |
| `crates/web/src/pages.rs` | The HTML (`maud`). |
| `crates/web/assets/` | The CSS, htmx and its extension for events. They are in the binary. |

- The content comes from `kartaro-app` (`Board`, `sections`, `comment_text`) and from `Service`. The crate has no business rule.
- `/events` sends one `change` for each new event of the board (server-sent events). The page then reads its address again and replaces its content.
- A read runs in `spawn_blocking`, because `Service` blocks. `watch_database` waits for the changes on its own thread.
