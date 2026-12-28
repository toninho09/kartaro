//! The writes of the human from the browser.

use super::*;

/// Each write, with values that work for the first card.
const WRITES: [(&str, &[(&str, &str)]); 91] = [
    ("/do/move", &[("cards", "api#1"), ("status", "doing")]),
    ("/do/priority", &[("cards", "api#1"), ("priority", "0")]),
    ("/do/tag", &[("cards", "api#1"), ("tag", "new"), ("on", "true")]),
    ("/do/human", &[("card", "api#1"), ("on", "true")]),
    ("/do/delete", &[("cards", "api#1")]),
    ("/do/column", &[("action", "delete-all"), ("project", "api")]),
    ("/do/undo", &[]),
    ("/do/new", &[("project", "api"), ("title", "x"), ("status", "todo")]),
    ("/do/pause", &[("project", "api"), ("on", "true")]),
    ("/do/finish", &[("project", "api"), ("on", "true")]),
    ("/do/order", &[("name", "api"), ("delta", "1")]),
    ("/do/view", &[("name", "x"), ("query", "tag:x")]),
    ("/do/view-delete", &[("name", "x")]),
    ("/do/view-order", &[("name", "x"), ("delta", "1")]),
    ("/do/theme", &[("theme", "dark")]),
    ("/do/card", &[("card", "api#1"), ("title", "x")]),
    ("/do/step", &[("card", "api#1"), ("action", "add"), ("text", "x")]),
    ("/do/reviewers", &[("card", "api#1"), ("id", "1"), ("on", "true")]),
    ("/do/agent", &[("card", "api#1"), ("agent", "claude")]),
    ("/do/seen", &[("card", "api#1")]),
    ("/do/comment", &[("card", "api#1"), ("comment", "x")]),
    ("/do/comment-edit", &[("card", "api#1"), ("id", "1"), ("text", "x")]),
    ("/do/comment-delete", &[("card", "api#1"), ("id", "1")]),
    ("/do/answer", &[("card", "api#1"), ("question", "1"), ("other-0", "x")]),
    ("/do/approve", &[("card", "api#1")]),
    ("/do/talk-send", &[("talk", "1"), ("text", "x")]),
    ("/do/talk-stop", &[("talk", "1")]),
    ("/do/talk-end", &[("talk", "1")]),
    ("/do/talk-permission", &[("request", "1"), ("option", "x")]),
    ("/do/talk-answer", &[("talk", "1"), ("request", "1")]),
    ("/do/talk-skip", &[("request", "1")]),
    ("/do/talk-seen", &[("talk", "1")]),
    ("/do/chat", &[("project", "api"), ("text", "x"), ("agent", "x")]),
    ("/do/chat-pin", &[("talk", "1"), ("on", "true")]),
    ("/do/chat-delete", &[("talk", "1")]),
    ("/do/run", &[("what", "stop"), ("id", "1")]),
    ("/do/run-agent", &[("card", "api#1"), ("agent", "x"), ("mode", "acp")]),
    ("/do/continue", &[("card", "api#1")]),
    ("/do/send", &[("card", "api#1"), ("rule", "work")]),
    ("/do/note", &[("project", "api"), ("text", "x")]),
    ("/do/note-accept", &[("id", "1"), ("text", "x")]),
    ("/do/note-delete", &[("id", "1")]),
    ("/do/attach?card=api%231&name=x.txt", &[]),
    ("/do/file-delete", &[("card", "api#1"), ("id", "1")]),
    ("/do/line-note", &[("card", "api#1"), ("round", "1"), ("path", "a"), ("start_side", "new"), ("start", "1")]),
    ("/do/note-resolve", &[("card", "api#1"), ("id", "1"), ("resolved", "true")]),
    ("/do/merge", &[("card", "api#1"), ("target", "main"), ("kind", "merge"), ("action", "merge")]),
    ("/do/request", &[("card", "api#1"), ("target", "main"), ("title", "x"), ("action", "send")]),
    ("/do/revert", &[("card", "api#1"), ("message", "x")]),
    ("/do/queue", &[("orders", "api#1=x"), ("target", "main"), ("kind", "merge")]),
    ("/do/unqueue", &[("card", "api#1")]),
    ("/do/stop", &[("job", "merge api#1")]),
    ("/do/request-refresh", &[("id", "1")]),
    ("/do/request-fix", &[("id", "1")]),
    ("/do/plan", &[("project", "api"), ("goal", "A goal"), ("agent", "claude")]),
    ("/do/plan-retry", &[("plan", "1"), ("fresh", "false")]),
    ("/do/guide", &[("on", "true")]),
    ("/do/connect", &[("agent", "claude")]),
    ("/do/default-agent", &[("agent", "claude")]),
    ("/do/project-new", &[("name", "Shop"), ("autonomy", "Off")]),
    ("/do/project-link", &[("project", "api"), ("folder", "/tmp")]),
    ("/do/first-commit", &[("folder", "/tmp"), ("files", "1")]),
    ("/do/plan-discard", &[("plan", "1")]),
    ("/do/schedule", &[("project", "api"), ("id", "0"), ("name", "Weekly"), ("title", "Card"), ("time", "09:00")]),
    ("/do/schedule-on", &[("id", "1"), ("on", "false")]),
    ("/do/schedule-delete", &[("id", "1")]),
    ("/do/plan-archive", &[("plan", "1"), ("on", "true")]),
    ("/do/plan-waits", &[("plan", "1"), ("other", "2"), ("on", "true")]),
    ("/do/plan-approve", &[("plan", "1"), ("shape", "1:1"), ("status", "todo")]),
    ("/do/draft", &[("plan", "1"), ("shape", "1:1"), ("item", "1"), ("field", "title"), ("text", "Title")]),
    ("/do/draft-new", &[("plan", "1")]),
    ("/do/draft-ask", &[("plan", "1"), ("shape", "1:1")]),
    ("/do/activity-seen", &[("project", "api"), ("at", "1")]),
    ("/do/used", &[]),
    ("/do/away-dismiss", &[]),
    ("/do/issues", &[("project", "api"), ("issue-1", "on")]),
    ("/do/setting", &[("field", "celebrations"), ("item", ""), ("text", "off")]),
    ("/do/agent-options", &[("agent", "claude"), ("model", "opus")]),
    ("/do/clean-up", &[("days", "90")]),
    ("/do/alert-test", &[("destination", "slack")]),
    ("/do/telegram", &[("token", "1:a")]),
    ("/do/slack-webhook", &[("url", "https://hooks.slack.com/services/T1")]),
    ("/do/slack-token", &[("token", "xoxb-1")]),
    ("/do/slack-channel", &[("channel", "C1")]),
    ("/do/slack-cancel", &[]),
    ("/do/ntfy", &[("server", "https://ntfy.sh"), ("topic", "a"), ("token", "")]),
    ("/do/disconnect", &[("destination", "slack")]),
    ("/do/git-logins", &[]),
    ("/do/server", &[("project", "api"), ("host", "github.com"), ("path", "a/b")]),
    ("/do/workflow-agent", &[("project", "api"), ("of", "work"), ("agent", "claude")]),
    ("/do/member", &[("project", "api"), ("id", "0"), ("of", "member"), ("name", "Ana"), ("agent", "claude")]),
];

#[tokio::test]
async fn a_write_needs_the_login_and_a_page_of_the_server() {
    let mut b = Bench::login("write-origin").await;
    let version = b.s.data_version().unwrap();
    for (path, values) in WRITES {
        // An agent can open a server on another port of the same host. Its pages send the cookie too.
        for origin in [None, Some("null"), Some("http://localhost:5000"), Some("https://evil.example")] {
            let reply = b.act_from(origin, path, values).await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path} {origin:?}");
        }
        assert_eq!(b.get(path).await.status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }
    let cookie = std::mem::take(&mut b.cookie);
    for (path, values) in WRITES {
        assert_eq!(b.act(path, values).await.status, StatusCode::UNAUTHORIZED, "{path}");
    }
    assert_eq!(b.s.data_version().unwrap(), version);
    assert!(!b.dir.join("config.toml").exists());
    // The same values work in a page of the server.
    b.cookie = cookie;
    b.done("/do/move", WRITES[0].1).await;
    assert_eq!(b.s.task("api#1").unwrap().status, Status::Doing);
}

fn column(b: &Bench, status: Status) -> Vec<String> {
    let project = b.s.project("api").unwrap().id;
    let mut tasks = b.s.list_tasks(Some(project), &format!("status:{}", status.as_str()), None).unwrap();
    tasks.sort_by(|a, b| a.position.total_cmp(&b.position));
    tasks.into_iter().map(|t| t.reference).collect()
}

#[tokio::test]
async fn a_card_moves_to_its_place_and_undo_brings_it_back() {
    let mut b = Bench::login("write-move").await;
    for title in ["Two", "Three", "Four"] {
        b.card(title);
    }
    let first = column(&b, Status::Todo);
    b.done("/do/move", &[("cards", "api#4"), ("status", "todo"), ("before", "api#2")]).await;
    assert_eq!(column(&b, Status::Todo), ["api#1", "api#4", "api#2", "api#3"]);
    // The two cards go together, in their order, and Undo reverts them together.
    b.done("/do/move", &[("cards", "api#1,api#3"), ("status", "review"), ("before", "")]).await;
    assert_eq!(column(&b, Status::Review), ["api#1", "api#3"]);
    b.done("/do/undo", &[]).await;
    assert_eq!(column(&b, Status::Todo), ["api#1", "api#4", "api#2", "api#3"]);
    let done = b.done("/do/undo", &[]).await;
    assert!(done["toast"].as_str().unwrap().contains("api#4") && done["card"] == "api#4", "{done}");
    assert_eq!(column(&b, Status::Todo), first);
    assert!(!b.refused("/do/undo", &[]).await.is_empty());

    b.refused("/do/move", &[("cards", "api#1"), ("status", "none")]).await;
    b.refused("/do/move", &[("cards", "api#99"), ("status", "done")]).await;
    // One wrong card does not stop the others.
    let reply = b.done("/do/move", &[("cards", "api#99,api#2"), ("status", "done"), ("before", "")]).await;
    assert!(reply["error"].as_str().unwrap().contains("api#99"), "{reply}");
    assert_eq!(column(&b, Status::Done), ["api#2"]);
}

#[tokio::test]
async fn undo_belongs_to_one_login() {
    let mut b = Bench::login("write-undo").await;
    b.done("/do/priority", &[("cards", "api#1"), ("priority", "")]).await;
    assert_eq!(b.s.task("api#1").unwrap().priority, None);
    let own = b.cookie.clone();
    b.cookie = b.post(TOKEN, "http").await.header("set-cookie").split(';').next().unwrap().to_string();
    b.refused("/do/undo", &[]).await;
    b.cookie = own;
    b.done("/do/undo", &[]).await;
    assert_eq!(b.s.task("api#1").unwrap().priority, Some(1));
}

#[tokio::test]
async fn the_last_card_of_review_gives_the_celebration() {
    let mut b = Bench::login("write-review").await;
    b.card("Two");
    let both = [("cards", "api#1,api#2"), ("status", "review"), ("before", "")];
    let one = |card| [("cards", card), ("status", "done")];
    b.done("/do/move", &both).await;
    b.done("/do/move", &one("api#1")).await;
    // The celebration is off until the human wants it.
    assert_eq!(b.done("/do/move", &one("api#2")).await["celebrate"], serde_json::Value::Null);
    std::fs::write(b.dir.join("config.toml"), "[gui]\ncelebrations = true\n").unwrap();
    b.done("/do/move", &both).await;
    assert_eq!(b.done("/do/move", &one("api#1")).await["celebrate"], serde_json::Value::Null);
    assert_eq!(b.done("/do/move", &one("api#2")).await["celebrate"], true);
}

#[tokio::test]
async fn the_fields_of_many_cards_change() {
    let mut b = Bench::login("write-fields").await;
    b.card("Two");
    let both = ("cards", "api#1,api#2");
    b.done("/do/priority", &[both, ("priority", "0")]).await;
    b.done("/do/tag", &[both, ("tag", " new "), ("on", "true")]).await;
    for card in ["api#1", "api#2"] {
        let t = b.s.task(card).unwrap();
        assert!(t.priority == Some(0) && t.tags.contains(&"new".to_string()), "{t:?}");
    }
    b.done("/do/tag", &[both, ("tag", "new"), ("on", "false")]).await;
    assert!(b.s.task("api#2").unwrap().tags.is_empty());
    b.done("/do/human", &[("card", "api#2"), ("on", "true")]).await;
    assert!(b.s.task("api#2").unwrap().human);
    b.refused("/do/priority", &[both, ("priority", "7")]).await;
    b.refused("/do/tag", &[both, ("tag", " "), ("on", "true")]).await;
    b.done("/do/delete", &[both]).await;
    assert!(column(&b, Status::Todo).is_empty());
}

#[tokio::test]
async fn a_new_card_has_the_fields_of_the_form() {
    let b = Bench::login("write-new").await;
    let base = [("project", "api"), ("status", "backlog")];
    assert_eq!(b.refused("/do/new", &[base[0], base[1], ("title", " \n ")]).await, "Enter a title.");
    let more = [("title", "A new\ncard"), ("description", "Text"), ("priority", "2"), ("tags", "a, b")];
    let mut values = [&base[..], &more[..]].concat();
    values.extend([("human", "true"), ("waits_on", "api#1")]);
    assert_eq!(b.done("/do/new", &values).await["card"], "api#2");
    let t = b.s.task("api#2").unwrap();
    assert_eq!((t.title.as_str(), t.status, t.priority, t.human), ("A new card", Status::Backlog, Some(2), true));
    assert!(t.tags == ["a", "b"] && t.waits_on == ["api#1"], "{t:?}");
    b.done("/do/new", &[base[0], base[1], ("title", "Sub"), ("parent", "api#1")]).await;
    assert_eq!(b.s.task("api#3").unwrap().parent.as_deref(), Some("api#1"));
}

#[tokio::test]
async fn a_column_changes_only_the_cards_that_the_human_confirmed() {
    let mut b = Bench::login("write-column").await;
    for title in ["Two", "Three"] {
        b.card(title);
    }
    b.done("/do/move", &[("cards", "api#1,api#2,api#3"), ("status", "done"), ("before", "")]).await;
    let menu = b.get("/layer/column?project=api&status=done").await.text;
    assert!(menu.contains("Archive 3 cards") && menu.contains("action=archive"), "{menu}");
    let ask = b.get("/layer/column-confirm?project=api&status=done&action=archive").await.text;
    assert!(ask.contains("api#1,api#2,api#3") && ask.contains("data-post=\"/do/column\""), "{ask}");
    // A card that left the column before the answer stays where it is.
    b.done("/do/move", &[("cards", "api#3"), ("status", "todo")]).await;
    b.done("/do/column", &[("action", "archive"), ("cards", "api#1,api#2,api#3")]).await;
    assert_eq!((column(&b, Status::Archived).len(), column(&b, Status::Todo).len()), (2, 1));
    b.done("/do/column", &[("action", "delete"), ("cards", "api#1,api#3")]).await;
    assert_eq!(column(&b, Status::Archived), ["api#2"]);
    b.done("/do/column", &[("action", "delete-all"), ("project", "api")]).await;
    assert_eq!((column(&b, Status::Archived).len(), column(&b, Status::Todo).len()), (0, 1));
    b.refused("/do/column", &[("action", "none")]).await;
    assert_eq!(
        b.get("/layer/column-confirm?project=api&status=todo&action=archive").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn the_project_and_its_order_change() {
    let mut b = Bench::login("write-project").await;
    b.s.create_project("web", "Web").unwrap();
    b.done("/do/pause", &[("project", "api"), ("on", "true")]).await;
    b.done("/do/finish", &[("project", "api"), ("on", "true")]).await;
    let p = b.s.project("api").unwrap();
    assert!(p.paused && p.agents_can_finish);
    assert!(b.get("/p/api").await.text.contains("Resume agents"));
    let keys = |b: &Bench| b.s.list_projects().unwrap().into_iter().map(|p| p.key).collect::<Vec<_>>();
    b.done("/do/order", &[("name", "web"), ("delta", "-1")]).await;
    assert_eq!(keys(&b), ["web", "api"]);
    b.done("/do/order", &[("name", "web"), ("delta", "-1")]).await;
    b.done("/do/order", &[("name", "web"), ("delta", "1")]).await;
    assert_eq!(keys(&b), ["api", "web"]);
    b.refused("/do/pause", &[("project", "none"), ("on", "true")]).await;
}

#[tokio::test]
async fn a_saved_filter_has_a_page() {
    let mut b = Bench::login("write-view").await;
    b.s.create_project("web", "Web").unwrap();
    let card = NewTask { title: "Of the web".into(), tags: vec!["ux".into()], ..Default::default() };
    b.s.create_task(&Actor::Human, "web", card).unwrap();
    std::fs::write(b.dir.join("config.toml"), "[gui]\nbacklog_collapsed = false\n").unwrap();
    b.done("/do/view", &[("name", "Design"), ("query", "tag:ux")]).await;
    b.done("/do/view", &[("name", "Mine & <b>"), ("query", "is:human")]).await;
    b.refused("/do/view", &[("name", "Design"), ("query", "tag:x")]).await;
    b.done("/do/view-order", &[("name", "Mine & <b>"), ("delta", "-1")]).await;
    let config = std::fs::read_to_string(b.dir.join("config.toml")).unwrap();
    assert!(config.find("Mine & <b>") < config.find("Design"), "{config}");

    // All the projects, or only one.
    let all = b.get("/?view=filter%3ADesign").await.text;
    assert!(all.contains("<h1>Design</h1>") && all.contains("web#1") && all.contains("Mine &amp; &lt;b&gt;"), "{all}");
    assert!(all.contains("/p/web/1?view=filter%3ADesign&amp;all=true"), "{all}");
    let own = b.get("/p/api?view=filter%3ADesign").await.text;
    assert!(own.contains("<h1>Design</h1>") && !own.contains("web#1"), "{own}");
    // A card stays over its view.
    let card = b.get("/p/web/1?view=filter%3ADesign&all=true").await.text;
    assert!(card.contains("<h1>Design</h1>") && card.contains("href=\"/?view=filter%3ADesign\" data-close"), "{card}");

    b.done("/do/view", &[("old", "Design"), ("name", "UX"), ("query", "tag:ux")]).await;
    b.done("/do/view-delete", &[("name", "Mine & <b>")]).await;
    let config = std::fs::read_to_string(b.dir.join("config.toml")).unwrap();
    assert!(config.contains("UX") && !config.contains("Design") && !config.contains("Mine"), "{config}");
    // The page of a filter that is not there anymore.
    assert!(b.get("/?view=filter%3ADesign").await.text.contains("<h1>All projects</h1>"));
    assert!(b.get("/p/api?view=filter%3ADesign").await.text.contains("<h1>Board</h1>"));
}

#[tokio::test]
async fn the_theme_belongs_to_the_browser() {
    let mut b = Bench::login("write-theme").await;
    b.refused("/do/theme", &[("theme", "pink")]).await;
    let reply = b.act("/do/theme", &[("theme", "Light")]).await;
    assert!(reply.header("set-cookie").starts_with("kartaro_theme=light; Path=/; HttpOnly"));
    assert!(b.get("/p/api").await.text.contains("data-scheme=\"light dark\""));
    b.cookie += "; kartaro_theme=light";
    assert!(b.get("/p/api").await.text.contains("data-scheme=\"light\""));
    assert!(!b.dir.join("config.toml").exists());
}
