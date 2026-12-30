# External alerts

Index: [projects.md](../projects.md).

## 29. External alerts

The core has the settings, the send of one alert (`crates/core/src/alert.rs`), the queue (`service_alert.rs`) and the process that sends (`dispatch/alerts.rs`).

- The alerts are off by default: no destination is ready (P-108, P-118).
  A destination is `command`, `telegram`, `slack` or `ntfy`.
  `architecture.md` says when each one is ready. 
- The events are `question`, `review`, `agent_waiting`, `agent_failed`, `card_stopped`, `merge_failed`, `plan_ready`, `plan_change`, `plan_failed`, `schedule_failed`, `day_budget`, `plan_budget` and `usage_limit`.
  All are on.
  Each destination has its own `muted` list, which turns off an event for it; `[alerts] muted` is for the command.
  `[alerts] command_off` turns the command off and keeps its text (G-180).
  It is independent of the local notifications.
  `when` and `delay_minutes` apply to all destinations.
- The command runs with the shell of the platform in the data folder.
  The time limit is 30 s, and then the whole process tree ends.
- The command gets the alert only in variables: `KARTARO_ALERT_KIND`, `_PROJECT`, `_CARD` (empty with no card), `_TITLE`, `_BODY`, `_TEXT` (title, new line, body) and `_SLACK` (`{"text": ...}` with `&`, `<` and `>` escaped).
  Each value has no NUL and a maximum of 1000 characters.
  The text passes through the service that the user selects.
- A failure gives only `exit code N`, `timed out` or `no exit code`, also in the service log.
  The command and its output can have tokens.
  The command is plain text in `config.toml`.

Telegram (`integrations/telegram.rs`, P-119):

- To connect, `Bot::link` checks the token with `getMe` and makes a random code and the link `https://t.me/<bot>?start=<code>`.
  `Bot::wait_chat` reads `getUpdates` until a message `/start <code>` comes (in a group also `/start@<bot> <code>`) and returns the ID and the name of its chat.
  It accepts only this code.
  It waits 5 minutes at most, and the caller can cancel it.
- A message is the title in bold, the text and the card, or the project with no card.
  It is HTML with `&`, `<` and `>` escaped.
  The title and the text have 1000 characters together, below the 4096 of Telegram.
- The errors say: the token is not valid, the bot is blocked or not in the chat, the chat does not exist, Telegram refuses the request, another program or a webhook reads the updates of the bot (409).
  No error has the token, a URL or a text of the service.
- A send with status 400, 401, 403 or 404 has no other attempt.
  A status 429 waits the time that Telegram gives.

Slack (`integrations/slack.rs`, P-120):

- Webhook mode: `save_webhook` accepts only an address that starts with `https://hooks.slack.com/`.
  A send is a POST to it.
- Bot mode: `Bot::workspace` checks the token with `auth.test` and gives the name of the workspace.
  `Bot::channels` reads all the pages of `conversations.list` (50 pages of 200 at most) and gives the channels that are not archived, by name.
  The private channels come only when the token has `groups:read`.
  A send is `chat.postMessage`.
- The two ways send the same message: a block for the title, one for the text, one for the card or the project, and a plain `text` for the system notification.
  `&`, `<` and `>` are escaped and the blocks are `verbatim`, so a card text cannot mention `@channel`.
  The title and the text have 1000 characters together, and a block has 3000 at most.
- A reply with status 200 and `ok: false` is an error.
  The errors say: the token is not valid or was revoked, a scope is missing (and which one), the bot is not in the channel, the channel is archived or does not exist, the webhook was removed.
  They have no other attempt, the same as each refusal of Slack.
  A status 429 waits `Retry-After`.
  No error has the token, the webhook or a text of the service.

ntfy (`integrations/ntfy.rs`, P-121):

- A send is a POST of JSON (topic, title, message, priority, tags) to the root of the server, so a title can have any character.
  The message is the text and the card, or the project with no card.
- The server starts with `https://` or `http://` (for a server in the local network).
  The access token is optional and goes in the `Authorization` header.
- Priority high (4): `question`, `agent_waiting`, `agent_failed`, `card_stopped`, `merge_failed`, `plan_failed`, `schedule_failed`, `day_budget`, `plan_budget` and `usage_limit`.
  Default (3): `review`, `plan_ready` and `plan_change`.
- A topic has letters, digits, `-` and `_`, 64 at most.
  `random_topic` gives `kartaro-` and 24 random characters: on a public server the name is the only protection.
- The errors say: the token is not valid, no access to the topic, the limit is reached (429), the server is not found, the server refuses the request.
  Only a 429, a status 500 or more and a failure of the connection have another attempt.
  No error has the topic, the token, a URL or a text of the service.

The queue (`Service::collect_alerts`, P-109):

| Event | Source | One alert for each |
|---|---|---|
| `question`, `review` | The last `task.moved` of a card, to `awaiting_human` or `review`. A move of the human sends none. A review that the reviewer agent approves sends none. A card that waits for its check sends `review` at `check.passed` (P-d20261229-2). | event |
| `merge_failed` | `merge.failed`, `plan.merge_failed` | event |
| `agent_failed` | A run in `failed` | run and time of its end |
| `card_stopped` | `stalled_cards`: also a card of any project whose check cannot run or failed 3 times | card and reason. A card that goes on and stops again gives a new one. |
| `day_budget` | `over_day_budget` | project and day |
| `plan_budget` | A plan reaches a limit (P-c145) | plan, limit type and value |
| `usage_limit` | A queued run with a later `resume_at` | CLI and time |
| `agent_waiting` | A permission or a question with no answer in an open ACP conversation of a run, "Run agent", a plan or a schedule | request |
| `agent_waiting` | A turn on a card that ended and waits for a message (`notice::card_waits_for_message`), with no message in the queue | turn |
| `plan_ready` | A plan in `ready` | plan and revision |
| `plan_change` | A proposal that waits for the human (P-c148) | plan and proposal revision |
| `plan_failed` | A plan in `failed` | plan and the start of its last agent. A plan that starts again and fails again gives a new one. |
| `question`, `plan_failed` | A question of a planner, or a review of a draft that failed. `plan_ready` waits for the end of the review | question, or round |
| `schedule_failed` | A run of a schedule in `failed` | run of the schedule |

- A chat of a project sends no `agent_waiting`.
  A card in `awaiting_human` or `review` sends none for its conversation: `question` or `review` covers it.
  A permission that "Skip permissions" or Kartaro answers is not a request, so it sends none.

- The titles are the titles of the local notifications (`alert::notice`).
- The first collect, also after all destinations were off, marks the present state as seen.
  With no ready destination, the queue is empty.
- A new event gets one delivery for each destination that is ready and wants it.
  An event with no such destination, or of an archived project, is only marked as seen.
  A destination that the human turns on later gets only new events.
  One that is off or not ready drops its pending deliveries.
- A `secrets.toml` that is broken leaves the services that need a secret not ready.
  The command continues to work.
- When the cursor is older than the events, the collect goes on from the last event.
- A collect reads with no lock.
  It writes only for news, in one `IMMEDIATE` transaction.
  A unique key gives one alert for each event, also with two processes.
- `alert_is_current` tells if a waiting alert is still true: the card, the run, the budget, the limit, the request, the conversation, the draft or the failure did not change.
- A proposal alert is not current after replacement, approval, refusal or cancellation.
  Do not send it after any of these actions.
- A finished alert goes away after 7 days, when its state is not there.

The send (P-110):

- Each step of the dispatcher reads `config.toml` and `secrets.toml`, collects, and starts `kartaro alert-exec` when a delivery is due.
  Only one of these processes works.
  An error here does not stop the cards.
- Before a send, `alert-exec` claims the delivery in one transaction for 90 s.
  When the process dies, another one sends it after this time.
- Each destination has one send at a time, apart from the others.
  A slow destination does not hold the others.
- `when = always`: the alert is due at once.
  `board_closed`: the same, but with a GUI that listens on the socket, the alert is dropped.
  `unanswered`: the alert is due `delay_minutes` after its creation.
- An alert that is due and not current is dropped, in all modes.
  A delivery whose destination is off, or does not want the event, is due at once and dropped.
- A send that fails has 3 attempts, 1 minute apart.
  A service can ask for a longer wait.
  Some failures allow no other attempt.
  Then the delivery is failed, and the service log has an error with the destination and no part of the command or of a secret.
  The failure of one destination does not send again to another one.
- `last_deliveries` gives the last send of each destination: the time, sent or failed, and a short error.
  It reads only the alerts that are still in the queue.
