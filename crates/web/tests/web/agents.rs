//! The conversations, the page "Agents" and the runs of a card. No test starts an agent: the rows come from SQL, and
//! the text of a conversation from its file.

use std::sync::Arc;

use axum::body::BodyDataStream;
use kartaro_core::config::RunMode;
use kartaro_core::forge::Client;
use kartaro_core::{AgentChoice, MemberDraft, Rule, Workflow, acp, dispatch, platform};
use serde_json::{Value, json};

use super::*;

impl Bench {
    /// A conversation of the card 1, or of the project with no `card`. Gives its ID.
    pub(crate) fn talk(&self, card: bool, turn: &str) -> i64 {
        let (kind, task) = if card { ("task", "1") } else { ("chat", "NULL") };
        self.sql(&format!(
            "INSERT INTO agent_sessions (project_id, kind, task_id, agent, session, folder, created_at, started_at, acp, \
             turn, title) VALUES (1, '{kind}', {task}, 'claude', 's', '{}', 1, 1, 1, '{turn}', 'How does <b> work?')",
            self.dir.display()
        ));
        self.one("SELECT max(id) FROM agent_sessions")
    }

    fn one(&self, sql: &str) -> i64 {
        rusqlite::Connection::open(self.dir.join("kartaro.db")).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    pub(crate) fn ask(&self, talk: i64, kind: &str, body: &Value) -> i64 {
        let body = body.to_string().replace('\'', "''");
        self.sql(&format!(
            "INSERT INTO acp_requests (session_id, kind, body, created_at) VALUES ({talk}, '{kind}', '{body}', 1)"
        ));
        self.one("SELECT max(id) FROM acp_requests")
    }

    /// Adds events to the file of a conversation.
    fn say(&self, talk: i64, events: &[Value]) {
        let path = acp::events_path(&self.dir, talk);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        for event in events {
            writeln!(file, "{event}").unwrap();
        }
    }

    fn run(&self, card: i64, mode: &str, state: &str) -> i64 {
        let ended = if state == "failed" { "9" } else { "NULL" };
        self.sql(&format!(
            "INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, created_at, started_at, ended_at, reason) \
             VALUES ({card}, 'work', 0, 'claude', '{mode}', '', '{state}', 1, 1, {ended}, 'no <i>login')"
        ));
        self.one("SELECT max(id) FROM runs")
    }
}

fn update(value: Value) -> Value {
    json!({ "kind": "update", "update": value })
}

fn chunk(text: &str) -> Value {
    update(json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }))
}

fn tool(id: &str, status: &str, content: Value) -> Value {
    update(json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": format!("Read {id}"), "kind": "read",
        "status": status, "content": content, "rawInput": { "path": format!("{id} {SCRIPT}") } }))
}

/// The value of an attribute of the reply.
fn attribute<'a>(text: &'a str, name: &str) -> &'a str {
    let start = text.find(&format!("{name}=\"")).unwrap() + name.len() + 2;
    text[start..].split('"').next().unwrap()
}

#[tokio::test]
async fn a_conversation_shows_its_state_and_its_messages_come_in_parts() {
    let b = Bench::login("talk").await;
    let id = b.talk(true, "working");
    let page = b.get(&format!("/p/api?talk={id}")).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    assert!(page.text.contains("Working") && page.text.contains("Stop turn") && page.text.contains("End conversation"));
    assert!(page.text.contains("/p/api/1") && !page.text.contains(SCRIPT));

    let items = format!("/talk/{id}/items");
    let first = b.get(&items).await;
    assert!(first.text.contains("data-all") && !first.text.contains("class=\"unit\""), "{}", first.text);
    b.say(id, &[json!({ "kind": "user", "text": "Do it" }), chunk(&format!("I **start** {SCRIPT}"))]);
    b.say(id, &[tool("a", "completed", json!([])), tool("b", "in_progress", json!([]))]);
    // The file existed after the first read, so its numbers continue.
    let next = b.get(&format!("{items}?after={}", attribute(&first.text, "data-at"))).await;
    assert_eq!(next.text.matches("class=\"unit\"").count(), 3, "{}", next.text);
    assert!(next.text.contains("<strong>start</strong>") && next.text.contains("Read 2 files"), "{}", next.text);
    assert!(!next.text.contains(SCRIPT) && !next.text.contains("data-all"));

    // Only the last run of tool calls changes.
    b.say(id, &[tool("b", "completed", json!([]))]);
    let last = b.get(&format!("{items}?after={}", attribute(&next.text, "data-at"))).await;
    assert_eq!(last.text.matches("class=\"unit\"").count(), 1);
    assert_eq!(attribute(&last.text, "data-unit"), "2");
    let nothing = b.get(&format!("{items}?after={}", attribute(&last.text, "data-at"))).await;
    assert!(!nothing.text.contains("class=\"unit\""));
    // A page of an older server gets all the messages.
    let all = b.get(&format!("{items}?after=1.7")).await;
    assert!(all.text.contains("data-all") && all.text.matches("class=\"unit\"").count() == 3);

    let body = b.get(&format!("/talk/{id}/item/2")).await;
    assert!(body.text.contains("a &lt;script&gt;") && !body.text.contains(SCRIPT), "{}", body.text);
    assert_eq!(b.get(&format!("/talk/{id}/item/0")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(b.get("/talk/99/items").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_long_conversation_starts_with_its_end() {
    let b = Bench::login("long").await;
    let id = b.talk(false, "idle");
    let events: Vec<Value> = (0..250).map(|n| json!({ "kind": "user", "text": format!("message {n}.") })).collect();
    b.say(id, &events);
    let items = format!("/talk/{id}/items");
    let end = b.get(&items).await.text;
    assert!(end.contains("message 249.") && end.contains("message 150.") && !end.contains("message 149."));
    assert_eq!(attribute(&end, "data-more"), "150");
    let older = b.get(&format!("{items}?before=150")).await.text;
    assert!(older.contains("message 149.") && older.contains("message 50.") && !older.contains("message 150."));
    assert_eq!(attribute(&older, "data-more"), "50");
    assert_eq!(attribute(&b.get(&format!("{items}?before=50")).await.text, "data-more"), "0");
}

#[tokio::test]
async fn the_human_answers_the_requests_of_an_agent() {
    let b = Bench::login("requests").await;
    let id = b.talk(true, "working");
    let page = format!("/p/api?talk={id}");
    let talk = id.to_string();
    let options = json!([{ "optionId": "yes", "name": "Allow <once>", "kind": "allow_once" }, { "optionId": "no", "name": "Deny" }]);
    let request = b.ask(
        id,
        "permission",
        &json!({ "toolCall": { "title": "rm x", "rawInput": { "command": "rm x" } }, "options": options }),
    );
    let text = b.get(&page).await.text;
    assert!(text.contains("The agent asks for permission: rm x") && text.contains("Allow &lt;once&gt;"), "{text}");
    let number = request.to_string();
    b.refused("/do/talk-permission", &[("request", &number), ("option", "maybe")]).await;
    b.done("/do/talk-permission", &[("request", &number), ("option", "yes")]).await;
    b.refused("/do/talk-permission", &[("request", &number), ("option", "no")]).await;
    assert!(!b.get(&page).await.text.contains("asks for permission"));

    let question =
        |options: Value| json!({ "question": "Which color?", "header": "", "options": options, "multi_select": false });
    let colors = json!([{ "label": "Red", "description": "" }, { "label": "Blue", "description": "" }]);
    let ask = json!({ "message": "Tell me", "questions": [question(colors)], "other": [false] });
    let number = b.ask(id, "question", &ask).to_string();
    let text = b.get(&page).await.text;
    assert!(text.contains("Which color?") && text.contains("Tell me") && !text.contains("Other answer"), "{text}");
    let own = [("talk", talk.as_str()), ("request", number.as_str())];
    let with = |more: (&'static str, &'static str)| [own[0], own[1], more];
    b.refused("/do/talk-answer", &with(("option-0", "7"))).await;
    b.refused("/do/talk-answer", &with(("other-0", "Green"))).await;
    b.done("/do/talk-answer", &with(("option-0", "1"))).await;
    b.refused("/do/talk-answer", &with(("option-0", "0"))).await;
    let answer: String = rusqlite::Connection::open(b.dir.join("kartaro.db"))
        .unwrap()
        .query_row("SELECT answer FROM acp_requests ORDER BY id DESC", [], |r| r.get(0))
        .unwrap();
    assert!(answer.contains("Blue"), "{answer}");
    let number = b.ask(id, "question", &ask).to_string();
    b.done("/do/talk-skip", &[("request", &number)]).await;
}

#[tokio::test]
async fn a_message_waits_for_the_agent_and_an_ended_one_gets_none() {
    let b = Bench::login("message").await;
    let id = b.talk(true, "working").to_string();
    b.refused("/do/talk-send", &[("talk", &id), ("text", "  ")]).await;
    b.done("/do/talk-send", &[("talk", &id), ("text", "Continue")]).await;
    assert!(b.get(&format!("/p/api?talk={id}")).await.text.contains("1 waiting for the end of the turn"));
    b.done("/do/talk-stop", &[("talk", &id)]).await;
    b.done("/do/talk-end", &[("talk", &id)]).await;
    b.sql("UPDATE agent_sessions SET ended_at = 2");
    let error = b.refused("/do/talk-send", &[("talk", &id), ("text", "Hello")]).await;
    assert!(error.contains("ended"), "{error}");
    // Only a conversation of a project starts again with a message.
    assert!(!b.get(&format!("/p/api?talk={id}")).await.text.contains("Message to the agent"));
}

#[tokio::test]
async fn the_field_knows_the_commands_and_the_files() {
    let b = Bench::login("menu").await;
    let id = b.talk(true, "idle");
    let git = std::process::Command::new("git").args(["init", "-q"]).arg(&b.dir).status().unwrap();
    assert!(git.success());
    std::fs::write(b.dir.join("read me.md"), "").unwrap();
    std::fs::write(b.dir.join("other.rs"), "").unwrap();
    let commands =
        json!([{ "name": "compact", "description": "Make <it> short" }, { "name": "review", "description": "" }]);
    b.say(id, &[update(json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands }))]);
    let menu = |more: &str| format!("/layer/talk-menu?talk={id}&{more}");
    let rows = b.get(&menu("text=/com&after=&first=true")).await.text;
    assert!(rows.contains("data-before=\"/compact \"") && rows.contains("Make &lt;it&gt; short"), "{rows}");
    assert!(!rows.contains("/review"));
    // A command is only the first word of the message.
    assert!(!b.get(&menu("text=/com&after=&first=false")).await.text.contains("compact"));
    let rows = b.get(&menu("text=see%20%40read&after=%20now&first=false")).await.text;
    assert!(
        rows.contains("data-before=\"see @&quot;read me.md&quot; \"") && rows.contains("data-after=\"now\""),
        "{rows}"
    );
    assert!(!rows.contains("other.rs"));
    // Escape goes out of the quotes.
    let rows = b.get(&menu("text=%40%22read%20me.md&after=%22&first=false")).await.text;
    assert!(rows.contains("data-leave"), "{rows}");
}

#[tokio::test]
async fn the_conversations_of_a_project_have_a_list() {
    let b = Bench::login("chats").await;
    let empty = b.get("/p/api?view=chats").await.text;
    assert!(empty.contains("No conversations yet") && empty.contains("New conversation"));
    let id = b.talk(false, "idle");
    b.sql("UPDATE agent_sessions SET unread = 1");
    let number = id.to_string();
    let list = b.get("/p/api?view=chats").await.text;
    assert!(list.contains("How does &lt;b&gt; work?") && list.contains("New messages"), "{list}");
    b.done("/do/talk-seen", &[("talk", &number)]).await;
    assert!(!b.get("/p/api").await.text.contains("New messages"));
    b.done("/do/chat-pin", &[("talk", &number), ("on", "true")]).await;
    assert!(b.get("/p/api?view=chats").await.text.contains("Pinned"));
    let open = b.get(&format!("/p/api?view=chats&talk={id}")).await.text;
    assert!(open.contains("Message to the agent") && open.contains("Idle"));
    b.refused("/do/chat-delete", &[("talk", &number)]).await;
    b.sql("UPDATE agent_sessions SET ended_at = 2");
    assert!(b.get(&format!("/layer/chat-delete?id={id}")).await.text.contains("You cannot undo this"));
    assert_eq!(b.done("/do/chat-delete", &[("talk", &number)]).await["open"], "/p/api?view=chats");
    assert!(b.get("/p/api?view=chats").await.text.contains("No conversations yet"));
    // A conversation is of one project.
    assert!(b.get("/?view=chats").await.text.contains("Open a project"));
}

#[tokio::test]
async fn a_start_refuses_a_program_that_is_not_an_agent() {
    let b = Bench::login("start").await;
    for agent in ["sh", "claude; id", "../x", ""] {
        b.refused("/do/run-agent", &[("card", "api#1"), ("agent", agent), ("mode", "acp")]).await;
        b.refused("/do/chat", &[("project", "api"), ("text", "Hello"), ("agent", agent)]).await;
    }
    // A terminal is only in the app.
    for mode in ["terminal", "kartaro", "x"] {
        b.refused("/do/run-agent", &[("card", "api#1"), ("agent", "claude"), ("mode", mode)]).await;
    }
    assert_eq!(b.one("SELECT count(*) FROM agent_sessions"), 0);
    b.refused("/do/continue", &[("card", "api#1")]).await;
    b.refused("/do/send", &[("card", "api#1"), ("rule", "review")]).await;
    b.refused("/do/send", &[("card", "api#1"), ("rule", "other")]).await;
}

#[tokio::test]
async fn the_runs_of_a_card_show_and_change() {
    let mut b = Bench::login("runs").await;
    b.card("Second");
    let failed = b.run(1, "headless", "failed");
    let waits = b.run(2, "headless", "queued");
    std::fs::create_dir_all(b.dir.join("runs")).unwrap();
    std::fs::write(dispatch::log_path(&b.dir, failed), format!("\u{1b}[31mred\u{1b}[0m {SCRIPT}\n")).unwrap();
    let card = b.get("/p/api/1").await.text;
    assert!(card.contains("Workflow") && card.contains("Try again") && card.contains("no &lt;i&gt;login"), "{card}");
    assert!(b.get("/p/api").await.text.contains("Workflow: work by"));
    let log = b.get(&format!("/log/run/{failed}")).await;
    assert_eq!(log.header("content-type"), "text/plain; charset=utf-8");
    assert_eq!(log.text, format!("red {SCRIPT}\n"));
    for path in ["/log/run/99", "/log/process/1", "/log/schedule/1", "/log/other/1"] {
        assert_eq!(b.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }

    let agents = b.get("/?view=agents").await.text;
    assert!(agents.contains("Needs attention") && agents.contains("An agent failed"), "{agents}");
    assert!(b.get("/p/api?view=agents").await.text.contains("no &lt;i&gt;login"));
    let change = |what: &'static str, id: i64| [("what", what.to_string()), ("id", id.to_string())];
    for (what, id) in [("restart", failed), ("stop", waits)] {
        let values = change(what, id);
        b.done("/do/run", &values.each_ref().map(|(name, value)| (*name, value.as_str()))).await;
    }
    for (what, id) in [("stop", 99), ("stop-process", 1), ("stop-schedule", 99), ("schedule", 99), ("other", failed)] {
        let values = change(what, id);
        b.refused("/do/run", &values.each_ref().map(|(name, value)| (*name, value.as_str()))).await;
    }
    assert_eq!(b.one("SELECT count(*) FROM runs WHERE state = 'cancelled'"), 1);
}

#[tokio::test]
async fn the_menu_of_a_card_has_the_agents_of_the_config() {
    let b = Bench::login("agent-menu").await;
    let config = "[agent_commands.fake]\nacp = \"/bin/sh x\"\nheadless = \"/bin/sh x\"\nterminal = \"/bin/sh x\"\n";
    std::fs::write(b.dir.join("config.toml"), config).unwrap();
    b.sql("UPDATE tasks SET owner = 'claude-code'; UPDATE projects SET instructions = 'Write <b>tests</b>'");
    let menu = b.get("/layer/run-agent?card=api%231").await;
    assert_eq!(menu.status, StatusCode::OK, "{}", menu.text);
    assert!(!menu.text.contains("&quot;kartaro&quot;") && !menu.text.contains("&quot;terminal&quot;"), "{}", menu.text);
    assert!(menu.text.contains("Copy prompt for") && menu.text.contains("Write &lt;b&gt;tests"), "{}", menu.text);
    let form = b.get("/layer/chat?project=api").await.text;
    assert!(form.contains("Send the instructions and the memory of the project"), "{form}");
}

/// The messages for an open page.
struct Messages(BodyDataStream);

impl Messages {
    async fn new(b: &Bench) -> Self {
        let response = b.router.clone().oneshot(b.request("/events")).await.unwrap();
        Self(response.into_body().into_data_stream())
    }

    /// The data of the next message `name` that has `part`.
    async fn next(&mut self, name: &str, part: &str) -> String {
        let start = format!("event: {name}\ndata: ");
        loop {
            let data = tokio::time::timeout(Duration::from_secs(20), self.0.next()).await;
            let data =
                String::from_utf8(data.unwrap_or_else(|_| panic!("no {name} {part}")).unwrap().unwrap().to_vec());
            let found = data.unwrap().strip_prefix(&start).map(|text| text.trim().to_string());
            if let Some(text) = found.filter(|text| text.contains(part)) {
                return text;
            }
        }
    }
}

#[tokio::test]
async fn an_open_page_gets_the_notifications_and_the_new_text() {
    let mut b = Bench::login("news").await;
    b.card("Second");
    b.run(1, "headless", "failed");
    let id = b.talk(true, "working");
    let talk = id.to_string();
    let mut page = Messages::new(&b).await;
    // The first look at the conversations. The failed run is old, so it gives no notification.
    page.next("talk", &talk).await;
    b.run(2, "headless", "failed");
    let failed = page.next("notice", "").await;
    assert!(failed.contains("api#2") && !failed.contains("\"talk\""), "{failed}");
    b.say(id, &[chunk("More")]);
    page.next("talk", &talk).await;
    b.ask(id, "permission", &json!({ "options": [] }));
    let asks: Value = serde_json::from_str(&page.next("notice", "permission").await).unwrap();
    assert_eq!((asks["talk"].as_i64(), &asks["error"]), (Some(id), &Value::Null), "{asks}");
    // A conversation that ended leaves the list.
    b.sql("UPDATE agent_sessions SET ended_at = 2, turn = 'idle'");
    b.card("Third");
    page.next("change", "").await;
}

/// The project has a folder, and its agent `fake` is a script. The process of a conversation ends at once.
pub(crate) async fn with_agent(b: &mut Bench) {
    let script = b.dir.join("agent.sh");
    std::fs::write(&script, "echo 'It <works>'\nsleep 30\n:\n").unwrap();
    let sh = platform::posix_program("sh");
    let command = format!("{} {}", sh.display(), script.display());
    let config = format!(
        "custom_agent = \"fake\"\ndefault_agent = \"fake\"\n[agent_commands.fake]\nacp = '{command}'\nheadless = '{command} {{prompt}}'\n"
    );
    std::fs::write(b.dir.join("config.toml"), config).unwrap();
    let dir = b.dir.clone();
    b.s.link_repo("api", &format!("path:{}", dir.display()), Some(&dir)).unwrap();
    let (exe, client) = (platform::posix_program("true"), Arc::new(Client::new));
    b.router =
        kartaro_web::router_with(&dir.join("kartaro.db"), &dir, TOKEN.into(), computer(&dir, exe, client)).unwrap();
    b.cookie = b.post(TOKEN, "http").await.header("set-cookie").split(';').next().unwrap().to_string();
}

#[cfg(unix)]
#[tokio::test]
async fn the_human_starts_an_agent_and_stops_it() {
    let mut b = Bench::login("run").await;
    with_agent(&mut b).await;
    let start = |mode: &'static str| [("card", "api#1"), ("agent", "fake"), ("mode", mode)];
    assert_eq!(b.done("/do/run-agent", &start("headless")).await["toast"], "Started fake for api#1");
    let mut text = String::new();
    for _ in 0..200 {
        text = b.get("/?view=agents").await.text;
        if text.contains("It &lt;works&gt;") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(text.contains("It &lt;works&gt;") && text.contains("headless"), "{text}");
    let pid = text.split("/log/process/").nth(1).unwrap().split('"').next().unwrap().to_string();
    assert_eq!(b.get(&format!("/log/process/{pid}")).await.text, "It <works>\n");
    let stop = b.done("/do/run", &[("what", "stop-process"), ("id", &pid)]).await;
    assert_eq!(stop["toast"], "Stopping fake on api#1");
    for _ in 0..200 {
        text = b.get("/?view=agents").await.text;
        if !text.contains("/log/process/") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!text.contains("/log/process/"), "{text}");
    // A card that is done has no agent.
    b.sql("UPDATE tasks SET status = 'done'");
    assert!(b.refused("/do/run-agent", &start("acp")).await.contains("cannot start"));
    assert!(b.get("/layer/run-agent?card=api%231").await.text.contains("cannot start on this card now"));
}

#[tokio::test]
async fn the_conversations_start_and_continue() {
    let mut b = Bench::login("talk-start").await;
    with_agent(&mut b).await;
    let open = b.done("/do/run-agent", &[("card", "api#1"), ("agent", "fake"), ("mode", "acp")]).await;
    assert_eq!(open["open"], "/p/api?talk=1");
    assert!(b.get("/p/api/1").await.text.contains("Show conversation"));
    assert!(b.get("/p/api?view=agents").await.text.contains("/p/api?talk=1"));
    b.sql("UPDATE agent_sessions SET ended_at = 2, session = 's'");
    let card = b.get("/p/api/1").await.text;
    assert!(card.contains("ended · started") && card.contains("/do/continue"), "{card}");
    assert_eq!(b.done("/do/continue", &[("card", "api#1")]).await["open"], "/p/api?talk=1");

    // The conversations of the project, with the agent of the config and with a member.
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("fake"), ..Default::default() };
    let member = format!("member:{}", b.s.create_member(&Actor::Human, "api", draft).unwrap());
    let form = b.get(&format!("/layer/chat?project=api&agent={member}")).await.text;
    assert!(form.contains("Ana") && form.contains("selected"), "{form}");
    for agent in ["fake", &member] {
        let values = [("project", "api"), ("text", "How does it work?"), ("agent", agent), ("context", "true")];
        let open = b.done("/do/chat", &values).await;
        assert!(open["open"].as_str().unwrap().starts_with("/p/api?view=chats&talk="), "{open}");
    }
    b.refused("/do/chat", &[("project", "api"), ("text", " "), ("agent", "fake")]).await;
    // The list has each state.
    b.sql("UPDATE agent_sessions SET turn = 'working' WHERE id = 2");
    b.ask(3, "permission", &json!({ "options": [] }));
    let list = b.get("/p/api?view=chats").await.text;
    assert!(list.contains("Working") && list.contains("Waits for you") && list.contains("Ana"), "{list}");
    let menu = |id: i64| format!("/layer/chat-menu?id={id}");
    assert!(b.get(&menu(2)).await.text.contains("End the conversation to delete it"));
    b.sql("UPDATE agent_sessions SET ended_at = 2, pinned = 1");
    let text = b.get(&menu(2)).await.text;
    assert!(text.contains("Unpin") && text.contains("/layer/chat-delete?id=2"), "{text}");
}

#[tokio::test]
async fn a_card_goes_to_the_agent_of_the_workflow() {
    let mut b = Bench::login("send").await;
    with_agent(&mut b).await;
    let rule = || Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let wf = Workflow { work: rule(), review: rule(), ..Default::default() };
    b.s.set_workflow(&Actor::Human, "api", wf).unwrap();
    for (status, rule, who) in [("todo", "work", "author"), ("review", "review", "reviewer")] {
        b.sql(&format!("UPDATE tasks SET status = '{status}'; UPDATE runs SET state = 'done', ended_at = 2"));
        let menu = b.get("/layer/run-agent?card=api%231").await.text;
        assert!(menu.contains(&format!("Send to {who}")), "{menu}");
        let sent = b.done("/do/send", &[("card", "api#1"), ("rule", rule)]).await;
        assert_eq!(sent["toast"], format!("Sent api#1 to the {who}"));
        // The run waits for the dispatcher, and the menu does not send it again.
        assert!(!b.get("/layer/run-agent?card=api%231").await.text.contains("Send to"));
    }
    // A run that waits for the usage limit can start now, and a run that waits for the human has the card.
    b.sql("UPDATE runs SET resume_at = 9999999999 WHERE state = 'queued'");
    assert!(b.get("/?view=agents").await.text.contains("Start now"));
    b.sql("UPDATE runs SET state = 'waiting', mode = 'acp' WHERE state = 'queued'");
    b.talk(true, "idle");
    // The usage has only the last days.
    b.sql(
        "UPDATE agent_sessions SET kind = 'run', task_id = NULL, run_id = (SELECT max(id) FROM runs), \
         created_at = unixepoch(), started_at = unixepoch()",
    );
    let page = b.get("/?view=agents").await.text;
    assert!(page.contains("Answer") && page.contains("/p/api?talk=1") && page.contains("30 days"), "{page}");
    assert!(b.get("/?view=agents&range=1").await.text.contains("cards"));
}
