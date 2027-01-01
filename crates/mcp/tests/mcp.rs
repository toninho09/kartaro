//! End-to-end MCP test: a real rmcp client talks to the server over an in-memory pipe.

// Clippy allows `unwrap` in a test, but not in the helper functions of this file.
#![allow(clippy::unwrap_used)]

use kartaro_core::config::RunMode;
use std::path::PathBuf;
use std::time::Duration;

use kartaro_core::ToolProfile;
use kartaro_core::{
    Actor, AgentChoice, Answer, CardReviewers, CodeChange, CodeFile, CodeSnapshot, LineNote, LineRef, MemberDraft,
    NewTask, Rule, Service, Side, Status, Step, TaskUpdate, Verdict, Workflow,
};
use kartaro_mcp::{Chat, KartaroMcp};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use serde_json::{Value, json};

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("kartaro.db")
}

/// Waits until the clock of the board is in a later second. The board saves its times in seconds.
fn next_second() {
    let start = kartaro_core::now();
    while kartaro_core::now() <= start {
        std::thread::sleep(Duration::from_millis(5));
    }
}

type Client = rmcp::service::RunningService<rmcp::RoleClient, ClientConfig>;

/// Checks `value` against the part of JSON Schema that the output schemas use. A field that is not in
/// the schema fails.
fn check_schema(root: &Value, schema: &Value, value: &Value, at: &str) {
    if schema == &json!(true) || schema == &json!({}) {
        return;
    }
    if let Some(name) = schema["$ref"].as_str() {
        let def = &root["$defs"][name.strip_prefix("#/$defs/").unwrap()];
        return check_schema(root, def, value, at);
    }
    if let Some(words) = schema["enum"].as_array() {
        assert!(words.contains(value), "{at}: {value} is not in {words:?}");
        return;
    }
    match schema["type"].as_str().unwrap_or_else(|| panic!("{at}: no single type in {schema}")) {
        "object" => {
            let map = value.as_object().unwrap_or_else(|| panic!("{at}: {value}"));
            for name in schema["required"].as_array().into_iter().flatten() {
                assert!(map.contains_key(name.as_str().unwrap()), "{at}: no {name} in {value}");
            }
            for (name, value) in map {
                let field = &schema["properties"][name];
                assert!(!field.is_null(), "{at}: {name} is not in the schema");
                check_schema(root, field, value, &format!("{at}.{name}"));
            }
        }
        "array" => {
            for value in value.as_array().unwrap_or_else(|| panic!("{at}: {value}")) {
                check_schema(root, &schema["items"], value, &format!("{at}[]"));
            }
        }
        "string" => assert!(value.is_string(), "{at}: {value}"),
        "integer" => assert!(value.is_i64() || value.is_u64(), "{at}: {value}"),
        "boolean" => assert!(value.is_boolean(), "{at}: {value}"),
        other => panic!("{at}: type {other}"),
    }
}

/// Calls a tool. Gives the error flag, the text and the structured content (`null` for an error).
/// Each reply must match the output schema of its tool.
async fn call_full(client: &Client, tool: &'static str, args: Value) -> (bool, String, Value) {
    let Value::Object(map) = args else { panic!("args must be an object") };
    let res = client.call_tool(CallToolRequestParams::new(tool).with_arguments(map)).await.unwrap();
    let text = res.content.iter().filter_map(|c| c.as_text()).map(|t| t.text.clone()).collect::<String>();
    let error = res.is_error.unwrap_or(false);
    let data = res.structured_content.unwrap_or_default();
    if error {
        assert!(data.is_null(), "{tool}: {data}");
    } else {
        let tools = client.list_all_tools().await.unwrap();
        let schema = tools.iter().find(|t| t.name == tool).unwrap().output_schema.as_deref().unwrap().clone();
        let schema = Value::Object(schema);
        check_schema(&schema, &schema, &data, tool);
    }
    (error, text, data)
}

async fn call(client: &Client, tool: &'static str, args: Value) -> (bool, String) {
    let (error, text, _) = call_full(client, tool, args).await;
    (error, text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ask_and_wait_roundtrip() {
    let db = temp_db("roundtrip");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix login".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 19);

    // The memory: a suggestion is not in it. The first task shows it, the second does not.
    let (e, out) = call(&client, "get_memory", json!({"project": "api"})).await;
    assert!(!e && out == "the memory of api is empty", "{out}");
    svc.add_note(&Actor::Human, "api", "Use tabs\nin Go").unwrap();
    let (e, out) = call(&client, "remember", json!({"project": "api", "note": "Not yet"})).await;
    assert!(!e && out == "the note waits for the human in api", "{out}");
    assert_eq!(svc.pending_notes().unwrap()[0].author, "test-agent");

    let (e, out, data) = call_full(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e, "{out}");
    let notes =
        json!({"project": "api", "notes": ["Use tabs\nin Go"], "message": "decisions of the human; follow them"});
    assert_eq!(data["memory"], notes);
    assert_eq!((&data["task"]["id"], &data["task"]["status"]), (&json!("api#1"), &json!("doing")));
    let created = svc.task("api#1").unwrap().created_at;
    let time = data["task"]["created_at"].as_str().unwrap();
    assert!(time.ends_with('Z') && time.parse::<jiff::Timestamp>().unwrap().as_second() == created, "{time}");
    assert!(out.starts_with("api#1 [doing] Fix login  owner:test-agent"), "{out}");
    let memory = "memory of api (decisions of the human; follow them):\n- Use tabs\n  in Go";
    assert!(out.ends_with(memory), "{out}");
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!out.contains("Use tabs") && data.get("memory").is_none(), "{out}");
    let (_, out) = call(&client, "get_memory", json!({"project": "api"})).await;
    assert_eq!(out, memory);

    // is:mine and owner:me mean the tasks of this agent.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "query": "is:mine"})).await;
    assert!(!e && out == "api#1 [doing] Fix login  owner:test-agent", "{out}");
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "query": "owner:me"})).await;
    assert!(!e && out == "api#1 [doing] Fix login  owner:test-agent", "{out}");
    // Only the token changes, not a substring.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "query": "xis:mine"})).await;
    assert!(e && out.contains("unknown qualifier"), "{out}");

    // Without the flag, an agent cannot finish a task.
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "status": "done"})).await;
    assert!(e && out.contains("review"), "{out}");

    // ask_human blocks. The human answers from another connection while the agent waits.
    let answer_db = db.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let answers = [
            Answer { selected: vec!["Yes".into()], other: None },
            Answer { selected: vec!["API".into(), "Web".into()], other: Some("also mobile".into()) },
        ];
        Service::open(&answer_db).unwrap().answer("api#1", &answers).unwrap();
    });
    let questions = json!([
        {"header": "Compat", "question": "Keep the old API?", "options": [
            {"label": "Yes", "description": "Keep v1 routes"}, {"label": "No"}]},
        {"question": "What to change?", "multi_select": true, "options": [{"label": "API"}, {"label": "Web"}]}
    ]);
    let args = json!({"id": "api#1", "questions": questions, "timeout_s": 10});
    let (e, out, data) = call_full(&client, "ask_human", args).await;
    assert!(!e, "{out}");
    let answers = json!([
        {"header": "Compat", "question": "Keep the old API?", "selected": ["Yes"]},
        {"question": "What to change?", "selected": ["API", "Web"], "other": "also mobile"}
    ]);
    assert_eq!(
        data,
        json!({"id": "api#1", "outcome": "answered", "status": "doing", "answered_by": "human", "answers": answers})
    );
    assert_eq!(
        out,
        "api#1 answered by human:\n1. [Compat] Keep the old API? → Yes\n2. What to change? → API, Web; other: also mobile\napi#1 is doing: continue if you are the owner, else end your work"
    );

    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    let comments = &data["task"]["comments"];
    assert_eq!(
        (&comments[0]["kind"], &comments[0]["questions"][0]["options"]),
        (&json!("question"), &json!(["Yes", "No"]))
    );
    assert_eq!((&comments[1]["kind"], &comments[1]["answers"]), (&json!("answer"), &answers));
    assert!(out.starts_with("api#1 [doing]"), "{out}");
    assert!(out.contains("1. [Compat] Keep the old API? [options: Yes | No]"), "{out}");
    assert!(out.contains("2. What to change? [options (multi): API | Web]"), "{out}");
    assert!(out.contains("ANSWER:"), "{out}");
    // The answer comment shows the value of each question, in the format of ask_human.
    assert!(
        out.contains(
            " ANSWER:\n  1. [Compat] Keep the old API? → Yes\n  2. What to change? → API, Web; other: also mobile"
        ),
        "{out}"
    );

    // Bad questions are refused before the task moves.
    let (e, out) = call(&client, "ask_human", json!({"id": "api#1", "questions": []})).await;
    assert!(e, "{out}");

    // Timeout: the task stays in awaiting_human; wait_for_decision gets the answer later.
    let args = json!({"id": "api#1", "questions": [{"question": "Ship now?"}], "timeout_s": 1});
    let (e, out, data) = call_full(&client, "ask_human", args).await;
    assert!(!e, "{out}");
    assert_eq!(data, json!({"id": "api#1", "outcome": "timeout", "status": "awaiting_human", "message": out}));
    assert_eq!(out, "no answer after 1s; api#1 waits in awaiting_human; call wait_for_decision");
    let answer_db = db.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let answers = [Answer { selected: vec![], other: Some("yes".into()) }];
        Service::open(&answer_db).unwrap().answer("api#1", &answers).unwrap();
    });
    let (e, out) = call(&client, "wait_for_decision", json!({"id": "api#1", "timeout_s": 10})).await;
    assert!(!e, "{out}");
    assert_eq!(
        out,
        "api#1 answered by human:\n1. Ship now? → other: yes\napi#1 is doing: continue if you are the owner, else end your work"
    );

    let (e, out) =
        call(&client, "update_task", json!({"id": "api#1", "status": "review", "comment": "done, see PR"})).await;
    assert!(!e && out.starts_with("api#1 [review]"), "{out}");

    let (_, out, data) = call_full(&client, "next_task", json!({"project": "api"})).await;
    assert_eq!(out, "no task ready in api; end your work");
    assert_eq!(data, json!({"message": out}));

    let (e, out) = call(
        &client,
        "create_task",
        json!({"project": "api", "title": "Write docs", "tags": ["docs"], "priority": "P1"}),
    )
    .await;
    assert!(!e && out == "created api#2 [todo] P1 Write docs  tags:docs", "{out}");

    let (_, out) = call(&client, "list_tasks", json!({"project": "api", "query": "tag:docs"})).await;
    assert_eq!(out, "api#2 [todo] P1 Write docs  tags:docs");

    // The full task shows the tasks that wait on it, with their status.
    svc.create_task(
        &Actor::Human,
        "api",
        NewTask { title: "Deploy".into(), waits_on: vec!["api#2".into()], ..Default::default() },
    )
    .unwrap();
    let (_, out) = call(&client, "get_task", json!({"id": "api#2"})).await;
    assert!(out.contains("\nblocks: api#3 (todo)"), "{out}");
    let (_, out) = call(&client, "get_task", json!({"id": "api#3"})).await;
    assert!(!out.contains("blocks:"), "{out}");

    // An archived project is not in list_projects and refuses new tasks.
    svc.archive_project("api", true).unwrap();
    let (_, out, data) = call_full(&client, "list_projects", json!({})).await;
    assert_eq!(out, "no projects");
    assert_eq!(data, json!({"projects": []}));
    let (e, out) = call(&client, "create_task", json!({"project": "api", "title": "Later"})).await;
    assert!(e && out.contains("project 'api' is archived"), "{out}");
    svc.archive_project("api", false).unwrap();
    let (_, out) = call(&client, "list_projects", json!({})).await;
    assert!(out.contains("api \"API\""), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn next_task_with_query() {
    let db = temp_db("next-query");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "first".into(), ..Default::default() }).unwrap();
    svc.create_task(
        &Actor::Human,
        "api",
        NewTask { title: "auth\nfix".into(), tags: vec!["auth".into()], ..Default::default() },
    )
    .unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    // The query skips the first task by position. A line break in a title shows as a space.
    let (e, out) = call(&client, "next_task", json!({"project": "api", "query": "tag:auth"})).await;
    assert!(!e, "{out}");
    assert!(out.starts_with("api#2 [doing] auth fix  tags:auth  owner:claude"), "{out}");

    // The reply names the query when no task matches.
    let (e, out) = call(&client, "next_task", json!({"project": "api", "query": "tag:nope"})).await;
    assert!(!e && out.starts_with("no task ready in api for tag:nope; "), "{out}");

    // is:mine is replaced by the agent name: no todo task has an owner.
    let (e, out) = call(&client, "next_task", json!({"project": "api", "query": "is:mine"})).await;
    assert!(!e && out.starts_with("no task ready in api for is:mine; "), "{out}");

    // An invalid query is an error and does not claim.
    let (e, out) = call(&client, "next_task", json!({"project": "api", "query": "foo:bar"})).await;
    assert!(e && out.contains("unknown qualifier"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_task_shows_an_edited_comment() {
    let db = temp_db("comments");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
    let up = TaskUpdate { comment: Some("from human".into()), ..Default::default() };
    svc.update_task(&Actor::Human, "api#1", up).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && out.starts_with("api#1 [doing] Work"), "{out}");
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "comment": "draft"})).await;
    assert!(!e, "{out}");
    let draft_id = svc.task_detail("api#1").unwrap().comment_list.last().unwrap().id;

    svc.update_comment(&Actor::Agent("claude".into()), "api#1", draft_id, "final").unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(out.contains(&format!("#{draft_id} claude")) && out.contains("(edited): final"), "{out}");
    let comments = &data["task"]["comments"];
    assert_eq!((&comments[1]["id"], &comments[1]["edited"]), (&json!(draft_id), &json!(true)));
    assert_eq!((&comments[0]["body"], comments[0].get("edited")), (&json!("from human"), None));

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_task_shows_five_changes() {
    let db = temp_db("changes");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "t0".into(), ..Default::default() }).unwrap();
    for i in 1..=6 {
        let up = TaskUpdate { title: Some(format!("t{i}")), ..Default::default() };
        svc.update_task(&Actor::Human, "api#1", up).unwrap();
    }
    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    let start = lines.iter().position(|l| *l == "changes:").unwrap();
    let list: Vec<&&str> = lines[start + 1..].iter().take_while(|l| l.starts_with("- ")).collect();
    assert_eq!(list.len(), 5);
    assert!(list[0].contains("title t5→t6 by human"), "{out}");
    assert!(list[4].contains("title t1→t2 by human"), "{out}");
    assert!(!out.contains("t0→t1"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_task_rejects_the_task_argument() {
    let db = temp_db("wrong-arg");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    // `task` is an alias of `id` in each tool of a card, and the schema shows only `id`.
    let (e, out) = call(&client, "get_task", json!({"task": "api#1"})).await;
    assert!(!e && out.contains("api#1"), "{out}");
    let (e, out) = call(&client, "get_task", json!({"id": "api#1", "task": "api#1"})).await;
    assert!(e && out.contains("duplicate field"), "{out}");
    let question = json!([{"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]}]);
    for (tool, args) in [
        ("log", json!({"task": "api#99", "text": "x"})),
        ("update_task", json!({"task": "api#99", "comment": "x"})),
        ("review_task", json!({"task": "api#99", "verdict": "approve", "comment": "x"})),
        ("ask_human", json!({"task": "api#99", "questions": question})),
        ("wait_for_decision", json!({"task": "api#99"})),
    ] {
        let (e, out) = call(&client, tool, args).await;
        assert!(e && out.contains("api#99") && !out.contains("field"), "{tool}: {out}");
    }
    let tools = client.list_all_tools().await.unwrap();
    for tool in tools.iter().filter(|t| t.input_schema["properties"].get("id").is_some()) {
        assert!(tool.input_schema["properties"].get("task").is_none(), "{}", tool.name);
    }

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn steps_in_create_update_and_get() {
    let db = temp_db("steps");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(
        &client,
        "create_task",
        json!({"project": "api", "title": "Plan", "steps": [{"text": "one"}, {"text": "two", "done": true}]}),
    )
    .await;
    assert!(!e && out.starts_with("created api#1 [todo] Plan"), "{out}");
    assert!(!out.contains("steps"), "the task line does not show steps: {out}");

    let (e, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e && out.contains("\n\nsteps:\n- [ ] one\n- [x] two"), "{out}");

    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "steps": [{"text": "one", "done": true}]})).await;
    assert!(!e && out.starts_with("api#1 [todo] Plan"), "{out}");
    let (_, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(out.contains("\n\nsteps:\n- [x] one") && !out.contains("- [ ] one"), "{out}");

    let (e, _) = call(&client, "update_task", json!({"id": "api#1", "steps": []})).await;
    assert!(!e);
    let (_, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!out.contains("steps:"), "{out}");

    // The core API returns the same steps.
    svc.update_task(
        &Actor::Human,
        "api#1",
        TaskUpdate { steps: Some(vec![Step { text: "x".into(), done: true }]), ..Default::default() },
    )
    .unwrap();
    assert_eq!(svc.task("api#1").unwrap().steps, vec![Step { text: "x".into(), done: true }]);

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timeout_zero_waits_with_no_limit() {
    let db = temp_db("no-limit");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix login".into(), ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Other".into(), ..Default::default() }).unwrap();
    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        server.serve(a).await.unwrap().waiting().await.unwrap();
    });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();
    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e, "{out}");

    // ask_human with timeout_s 0 waits for the answer, that comes after 300 ms.
    let answer_db = db.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        Service::open(&answer_db)
            .unwrap()
            .answer("api#1", &[Answer { selected: vec!["Yes".into()], other: None }])
            .unwrap();
    });
    let (e, out) = call(
        &client,
        "ask_human",
        json!({"id": "api#1", "questions": [{"question": "Ship now?", "options": [{"label": "Yes"}, {"label": "No"}]}], "timeout_s": 0}),
    )
    .await;
    assert!(!e, "{out}");
    assert!(out.contains("1. Ship now? → Yes"), "{out}");

    // wait_for_decision with timeout_s 0 reads the answer at once.
    let (e, out) = call(&client, "wait_for_decision", json!({"id": "api#1", "timeout_s": 0})).await;
    assert!(!e, "{out}");
    assert!(out.contains("1. Ship now? → Yes"), "{out}");

    // wait_for_tasks with timeout_s 0 ends when the status changes, after 300 ms.
    let path = db.clone();
    let changer = tokio::task::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(300));
        let mut s = Service::open(&path).unwrap();
        let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
        s.update_task(&Actor::Human, "api#2", up).unwrap();
    });
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#2"], "timeout_s": 0})).await;
    changer.await.unwrap();
    assert!(!e && out == "api#2 todo→review", "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wait_for_tasks_status_changes() {
    let db = temp_db("wait-tasks");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "One".into(), ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Two".into(), ..Default::default() }).unwrap();
    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    // An unknown ID fails before the wait.
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#99"], "timeout_s": 1})).await;
    assert!(e, "{out}");
    assert_eq!(out, "api#99 not found");

    // One target changes during the wait; the other times out.
    let path = db.clone();
    let changer = tokio::task::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(250));
        let mut s = Service::open(&path).unwrap();
        let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
        s.update_task(&Actor::Human, "api#1", up).unwrap();
    });
    let (e, out, data) = call_full(&client, "wait_for_tasks", json!({"ids": ["api#1", "api#2"], "timeout_s": 1})).await;
    changer.await.unwrap();
    let tasks =
        json!([{"id": "api#1", "from": "todo", "to": "review"}, {"id": "api#2", "from": "todo", "timeout": true}]);
    assert_eq!(data, json!({"tasks": tasks}));
    assert!(!e, "{out}");
    assert_eq!(out, "api#1 todo→review\napi#2 timeout, still todo");

    // A finished task ends the wait at once.
    let up = TaskUpdate { status: Some(Status::Done), ..Default::default() };
    Service::open(&db).unwrap().update_task(&Actor::Human, "api#1", up).unwrap();
    let (_, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#1"], "timeout_s": 0})).await;
    assert_eq!(out, "api#1 is done");
    let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
    Service::open(&db).unwrap().update_task(&Actor::Human, "api#1", up).unwrap();

    // The wait ends when all the targets change status, before the timeout.
    let path = db.clone();
    let changer = tokio::task::spawn_blocking(move || {
        std::thread::sleep(Duration::from_millis(200));
        let mut s = Service::open(&path).unwrap();
        let up = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
        s.update_task(&Actor::Human, "api#2", up).unwrap();
    });
    let started = std::time::Instant::now();
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#2"], "timeout_s": 10})).await;
    changer.await.unwrap();
    assert!(!e && out == "api#2 todo→doing", "{out}");
    assert!(started.elapsed() < Duration::from_secs(5), "the wait must end after the change");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn next_task_on_a_paused_project() {
    let db = temp_db("paused");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    // While the project is paused, next_task gives no task and the card stays in todo.
    svc.set_paused(&Actor::Human, "api", true).unwrap();
    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && out == "project 'api' is paused by the human; no task", "{out}");
    let t = svc.task("api#1").unwrap();
    assert_eq!((t.status, t.owner.as_deref()), (Status::Todo, None));

    // After the resume, next_task claims the card.
    svc.set_paused(&Actor::Human, "api", false).unwrap();
    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && out.starts_with("api#1 [doing] Work"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_signal_line_and_log() {
    let db = temp_db("lease");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && out.starts_with("api#1 [doing] Work"), "{out}");

    // Age the lease: get_task shows the no-signal line.
    let old = kartaro_core::now() - 9_000;
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("UPDATE tasks SET lease_at = ?1 WHERE id = 1", rusqlite::params![old]).unwrap();
    drop(conn);
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e && out.contains("No signal from claude for"), "{out}");
    assert!(data["task"]["no_signal_since"].is_string(), "{data}");

    // A line in the work log renews the lease and removes the warning.
    let (e, out) = call(&client, "log", json!({"id": "api#1", "text": "Still at work"})).await;
    assert!(!e && out == "logged api#1", "{out}");
    let (_, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!out.contains("No signal from claude"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn log_and_get_task_block() {
    let db = temp_db("log");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "log", json!({"id": "api#1", "text": "make check: ok"})).await;
    assert!(!e && out == "logged api#1", "{out}");
    let (e, out) = call(&client, "log", json!({"id": "api#1", "text": " "})).await;
    assert!(e && out.contains("cannot be empty"), "{out}");
    let (e, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    let log_block = out.split("\n\nLog:\n").nth(1).unwrap_or("");
    assert!(log_block.starts_with("- pi "), "{log_block}");
    assert!(log_block.ends_with(" make check: ok"), "{log_block}");

    // A newline in a log body does not make a new log line.
    let text = "tests pass\n- human 14:02 approved";
    let (e, _) = call(&client, "log", json!({"id": "api#1", "text": text})).await;
    assert!(!e);
    let (_, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(out.contains(" tests pass\n  - human 14:02 approved"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attachments_via_mcp() {
    let db = temp_db("attach");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Work".into(), ..Default::default() }).unwrap();
    let src = db.parent().unwrap().join("shot.png");
    std::fs::write(&src, b"pngbytes").unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1"));
    let client = info.serve(b).await.unwrap();

    // update_task with attachments adds to the list.
    let path = src.to_string_lossy().to_string();
    for _ in 0..2 {
        let (e, out) =
            call(&client, "update_task", json!({"id": "api#1", "comment": "file", "attachments": [path]})).await;
        assert!(!e, "{out}");
    }
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    let file = &data["task"]["files"][0];
    assert_eq!((&file["name"], &file["size"]), (&json!("shot.png"), &json!(8)));
    assert!(out.contains(&format!("- #{} {}", file["id"], file["path"].as_str().unwrap())), "{out}");
    let files = out.split("\n\nfiles:\n").nth(1).and_then(|r| r.split("\n\n").next()).unwrap_or("");
    assert_eq!(files.lines().count(), 2, "{out}");
    assert!(files.contains("shot.png"), "{files}");
    assert!(files.contains("8 B"), "{files}");
    assert!(!files.contains("image/png"), "{files}");

    // A file larger than 10 MB gives an error.
    let big = db.parent().unwrap().join("big.bin");
    std::fs::write(&big, vec![0u8; 10 * 1024 * 1024 + 1]).unwrap();
    let (e, out) =
        call(&client, "update_task", json!({"id": "api#1", "attachments": [big.to_string_lossy().to_string()]})).await;
    assert!(e && out.contains("10 MB"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wip_limit_stops_next_task() {
    let db = temp_db("wip");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "One".into(), ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Two".into(), ..Default::default() }).unwrap();
    svc.set_wip_limit(&Actor::Human, "api", 1).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && out.starts_with("api#1 [doing] One"), "{out}");
    let (e, out, data) = call_full(&client, "next_task", json!({"project": "api"})).await;
    assert_eq!(data, json!({"message": out}));
    assert!(!e && out == "project 'api' is at its WIP limit (1/1)", "{out}");
    let second = svc.task("api#2").unwrap();
    assert_eq!((second.status, second.owner.as_deref()), (Status::Todo, None));

    // A move with update_task continues above the limit.
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "status": "doing"})).await;
    assert!(!e && out.starts_with("api#2 [doing] Two"), "{out}");
    assert_eq!(svc.task("api#2").unwrap().status, Status::Doing);

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_task_with_empty_priority_uses_default() {
    let db = temp_db("empty-priority");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) =
        call(&client, "create_task", json!({"project": "api", "title": "No priority", "priority": ""})).await;
    assert!(!e && out == "created api#1 [todo] No priority", "{out}");
    assert_eq!(svc.task("api#1").unwrap().priority, None);

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_with_a_bad_name_gets_an_error() {
    let db = temp_db("bad-name");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix login".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    // `human` is the name of the human. An agent cannot use it, in any case.
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("Human", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(e && out.contains("agent name 'Human' is reserved"), "{out}");
    let (e, out) = call(&client, "list_tasks", json!({"project": "api"})).await;
    assert!(e && out.contains("agent name 'Human' is reserved"), "{out}");
    // Nothing changed.
    assert!(svc.task("api#1").unwrap().owner.is_none());

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wait_ends_when_the_card_leaves_awaiting_human() {
    let db = temp_db("wait-left");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix login".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && out.starts_with("api#1 [doing]"), "{out}");

    // The human moves the card to review while the agent waits with no limit.
    let mover_db = db.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let up = TaskUpdate { status: Some(Status::Review), ..Default::default() };
        Service::open(&mover_db).unwrap().update_task(&Actor::Human, "api#1", up).unwrap();
    });
    let (e, out) =
        call(&client, "ask_human", json!({"id": "api#1", "questions": [{"question": "Ship now?"}], "timeout_s": 0}))
            .await;
    assert!(!e, "{out}");
    assert_eq!(
        out,
        "api#1 left awaiting_human without an answer. api#1 is review: continue if you are its reviewer, else end your work"
    );
    let (e, out, data) = call_full(&client, "wait_for_decision", json!({"id": "api#1"})).await;
    assert_eq!(data["outcome"], "left");
    assert!(
        !e && out
            == "api#1 left awaiting_human without an answer. api#1 is review: continue if you are its reviewer, else end your work",
        "{out}"
    );
    assert_eq!(svc.task("api#1").unwrap().status, Status::Review);

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wait_for_decision_without_a_question_ends_at_once() {
    let db = temp_db("wait-no-question");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let up = NewTask { title: "Moved by the human".into(), status: Some(Status::AwaitingHuman), ..Default::default() };
    svc.create_task(&Actor::Human, "api", up).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out, data) = call_full(&client, "wait_for_decision", json!({"id": "api#1", "timeout_s": 0})).await;
    assert_eq!(data["outcome"], "no_question");
    assert!(!e && out == "api#1 has no question to answer", "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_tasks_cuts_the_list_at_the_limit() {
    let db = temp_db("list-limit");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    for i in 1..=201 {
        svc.create_task(&Actor::Human, "api", NewTask { title: format!("Task {i}"), ..Default::default() }).unwrap();
    }

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();

    // The default limit is 200. The last line gives the number of the tasks that the reply does not show.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api"})).await;
    assert!(!e, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 201, "{out}");
    assert!(lines[..200].iter().all(|l| l.starts_with("api#")), "{out}");
    assert_eq!(lines[200], "... 1 more; add a query");

    // A limit that does not cut the list adds no line.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "limit": 300})).await;
    assert!(!e && out.lines().count() == 201 && !out.contains("more"), "{out}");

    // A smaller limit.
    let (e, out, data) = call_full(&client, "list_tasks", json!({"project": "api", "limit": 5})).await;
    assert_eq!((data["tasks"].as_array().unwrap().len(), &data["more"]), (5, &json!(196)));
    assert!(!e, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 6, "{out}");
    assert_eq!(lines[5], "... 196 more; add a query");

    client.cancel().await.unwrap();
}

/// Runs git in `dir` and returns its trimmed output.
fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_task_sends_code_for_review() {
    let db = temp_db("code");
    let repo = db.parent().unwrap().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = kartaro_core::platform::real_path(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("a.rs"), "fn a() {}\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "Add a"]);
    let sha = git(&repo, &["rev-parse", "HEAD"]);

    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", &format!("path:{}", repo.display()), None).unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), repo.clone()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();

    let (e, out) = call(&client, "next_task", json!({})).await;
    assert!(!e, "{out}");
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "status": "review"})).await;
    assert!(e && out.contains("needs code"), "{out}");
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "code": {"branch": "main"}})).await;
    assert!(e && out.contains("base"), "{out}");
    let (e, out) =
        call(&client, "update_task", json!({"id": "api#1", "status": "review", "code": {"commits": [&sha[..8]]}}))
            .await;
    assert!(!e, "{out}");
    let (e, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    let line = format!("round 1 · commits {} · 1 commit · 1 file +1 −0", &sha[..7]);
    assert!(out.contains(&line), "{out}");
    let text = format!("{{\"commits\": [\"{}\"]}}", &sha[..8]);
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "code": text})).await;
    assert!(!e, "{out}");

    // A code round with the branch of a card and the plan branch as base shows only the card.
    let wf = Workflow { concurrency: kartaro_core::Concurrency::Worktree, ..svc.workflow("api").unwrap() };
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    let plan = svc.start_plan(&Actor::Human, "api", "Plan", AgentChoice::of("claude")).unwrap();
    let items = [kartaro_core::PlanItem { title: "Card".into(), ..Default::default() }];
    svc.propose_plan(&Actor::Agent("claude".into()), plan.id, None, &items).unwrap();
    svc.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    let plan_branch = format!("kartaro/api-plan{}", plan.id);
    git(&repo, &["branch", &plan_branch, "main"]);
    git(&repo, &["checkout", "-q", &plan_branch]);
    std::fs::write(repo.join("plan.txt"), "plan\n").unwrap();
    git(&repo, &["add", "plan.txt"]);
    git(&repo, &["commit", "-q", "-m", "Plan change"]);
    let card_ref = "api#2";
    let card_branch = "kartaro/api-2";
    git(&repo, &["checkout", "-q", "-b", card_branch, &plan_branch]);
    std::fs::write(repo.join("card.txt"), "card\n").unwrap();
    git(&repo, &["add", "card.txt"]);
    git(&repo, &["commit", "-q", "-m", "Card change"]);
    git(&repo, &["checkout", "-q", "main"]);
    let (e, _, data) = call_full(
        &client,
        "update_task",
        json!({"id": card_ref, "status": "review", "code": {"branch": card_branch, "base": plan_branch}}),
    )
    .await;
    assert!(!e, "{data}");
    let (_, out, data) = call_full(&client, "get_task", json!({"id": card_ref})).await;
    assert!(out.contains("card.txt") || !out.contains("plan.txt"), "{out}");
    let round = &data["task"]["code"][0];
    assert_eq!(round["branch"], card_branch);
    assert_eq!(round["base"], plan_branch);
    assert_eq!(round["file_count"], 1);
    assert_eq!(round["commit_count"], 1);

    // Kartaro gives the base of the branch of a card. The base of the agent does not count.
    git(&repo, &["checkout", "-q", "-b", "feat", "main"]);
    std::fs::write(repo.join("other.txt"), "other\n").unwrap();
    git(&repo, &["add", "other.txt"]);
    git(&repo, &["commit", "-q", "-m", "Other work"]);
    let task = svc.create_task(&Actor::Human, "api", NewTask { title: "Base".into(), ..Default::default() }).unwrap();
    let id = task.reference.as_str();
    let branch = format!("kartaro/api-{}", task.number);
    let trees = db.parent().unwrap().join("trees");
    let (folder, _) = kartaro_core::worktree::ensure(&repo, &trees, &format!("api-{}", task.number), "").unwrap();
    std::fs::write(folder.join("own.txt"), "own\n").unwrap();
    git(&folder, &["add", "own.txt"]);
    git(&folder, &["commit", "-q", "-m", "Own work"]);
    git(&repo, &["checkout", "-q", "main"]);
    let (_, out, data) = call_full(&client, "get_task", json!({"id": id})).await;
    assert!(out.contains(&format!("\nbranch: {branch} (base feat)")), "{out}");
    assert_eq!(data["branch"], json!({"name": branch, "base": "feat"}));
    let code = json!({"branch": branch, "base": "main"});
    let (e, out, data) = call_full(&client, "update_task", json!({"id": id, "code": code})).await;
    assert!(!e && out.ends_with("\nbase: feat (not main)"), "{out}");
    assert_eq!(data["message"], "base: feat (not main)");
    let (e, out, data) = call_full(&client, "update_task", json!({"id": id, "code": {"branch": branch}})).await;
    assert!(!e && !out.contains("base:") && data.get("message").is_none(), "{out}");
    let (_, _, data) = call_full(&client, "get_task", json!({"id": id})).await;
    for round in data["task"]["code"].as_array().unwrap() {
        assert_eq!((&round["base"], &round["file_count"]), (&json!("feat"), &json!(1)), "{round}");
    }

    // A line note on many lines shows each quoted line, then the body.
    let round_id = svc.task_detail("api#1").unwrap().rounds[0].id;
    let at = LineRef {
        round_id,
        round: 0,
        path: "a.rs".into(),
        start: 1,
        start_side: Side::New,
        line: 2,
        side: Side::New,
        code: "fn a() {}\nfn b() {}".into(),
    };
    let up = TaskUpdate { notes: vec![LineNote { at, body: "Merge them".into() }], ..Default::default() };
    svc.update_task(&Actor::Human, "api#1", up).unwrap();
    let (e, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    assert!(out.contains(" on a.rs:1-2 (round 1, open):\n  > fn a() {}\n  > fn b() {}\n  Merge them"), "{out}");
    let id = svc.task_detail("api#1").unwrap().comment_list.last().unwrap().id;
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "resolve_notes": [id]})).await;
    assert!(!e, "{out}");
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(out.contains("(round 1, resolved by test-agent)"), "{out}");
    let note = data["task"]["comments"].as_array().unwrap().last().unwrap();
    let on = json!({"path": "a.rs", "lines": "1-2", "round": 1, "state": "resolved", "code": "fn a() {}\nfn b() {}", "resolved_by": "test-agent"});
    assert_eq!((&note["id"], &note["body"], &note["on"]), (&json!(id), &json!("Merge them"), &on));
    assert_eq!(data["task"]["code"][0]["commits"], json!([sha]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn subtasks_and_the_check() {
    let db = temp_db("subtasks");
    let dir = kartaro_core::platform::real_path(db.parent().unwrap()).unwrap();
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Big".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), dir.clone()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();

    // Subtasks.
    let (e, out) = call(&client, "create_task", json!({"project": "api", "title": "Part", "parent": "api#1"})).await;
    assert!(!e, "{out}");
    assert!(out.contains("parent:api#1"), "{out}");
    let (e, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    assert!(out.contains("subtasks:0/1"), "{out}");
    assert!(out.contains("\nsubtasks:\n- api#2 [todo] Part"), "{out}");
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "parent": ""})).await;
    assert!(!e && !out.contains("parent:"), "{out}");

    // The check: a failure does not move the card and adds a work log line.
    svc.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("echo broken; exit 1").to_string(), timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "status": "doing"})).await;
    assert!(!e, "{out}");
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "status": "review"})).await;
    assert!(e, "{out}");
    assert!(out.starts_with("error: check failed\n✗ echo broken; exit 1: failed (exit 1, "), "{out}");
    assert!(out.ends_with("broken"), "{out}");
    assert_eq!(svc.task("api#2").unwrap().status, Status::Doing);
    let logs = svc.task_detail("api#2").unwrap().logs;
    assert!(logs.last().unwrap().body.starts_with("check failed\n✗ echo broken; exit 1: failed (exit 1, "), "{logs:?}");
    assert_eq!(logs.last().unwrap().body, out.strip_prefix("error: ").unwrap());
    let (e, out) = call(&client, "get_task", json!({"id": "api#2"})).await;
    assert!(!e && out.contains("✗ echo broken; exit 1: failed (exit 1, ") && out.contains("broken"), "{out}");

    // The check list stops at the second command, and the card stays in doing.
    svc.set_check(
        &Actor::Human,
        "api",
        &[
            kartaro_core::CheckItem { command: "true".into(), timeout_s: 30 },
            kartaro_core::CheckItem { command: "echo second; exit 1".into(), timeout_s: 30 },
        ],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let before = svc.task_detail("api#2").unwrap().logs.len();
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "status": "review"})).await;
    assert!(e, "{out}");
    assert!(out.starts_with("error: check failed\n✓ true: passed ("), "{out}");
    assert!(out.contains("\n✗ echo second; exit 1: failed (exit 1, "), "{out}");
    assert!(out.ends_with("second"), "{out}");
    assert_eq!(svc.task("api#2").unwrap().status, Status::Doing);
    assert_eq!(svc.task_detail("api#2").unwrap().logs.len(), before + 1);

    // With Run all, the reply and the work log have the output of both failures.
    svc.set_check(
        &Actor::Human,
        "api",
        &[
            kartaro_core::CheckItem { command: "echo one; exit 1".into(), timeout_s: 30 },
            kartaro_core::CheckItem { command: "echo two; exit 2".into(), timeout_s: 30 },
        ],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::RunAll,
    )
    .unwrap();
    let before = svc.task_detail("api#2").unwrap().logs.len();
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "status": "review"})).await;
    assert!(e, "{out}");
    assert!(out.starts_with("error: check failed\n✗ echo one; exit 1: failed (exit 1, "), "{out}");
    assert!(out.contains("\n✗ echo two; exit 2: failed (exit 2, "), "{out}");
    assert!(out.contains("\necho one; exit 1\none") && out.contains("\necho two; exit 2\ntwo"), "{out}");
    let logs = svc.task_detail("api#2").unwrap().logs;
    assert_eq!(logs.len(), before + 1);
    assert_eq!(logs.last().unwrap().body, out.strip_prefix("error: ").unwrap());
    assert_eq!(svc.task("api#2").unwrap().status, Status::Doing);

    // A check that passes moves the card and adds one entry.
    svc.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: ("true").to_string(), timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();
    let before = svc.task_detail("api#2").unwrap().logs.len();
    let (e, out) = call(&client, "update_task", json!({"id": "api#2", "status": "review"})).await;
    assert!(!e, "{out}");
    assert_eq!(svc.task("api#2").unwrap().status, Status::Review);
    let logs = svc.task_detail("api#2").unwrap().logs;
    assert_eq!(logs.len(), before + 1);
    assert!(logs.last().unwrap().body.starts_with("check passed\n✓ true: passed ("), "{logs:?}");
    let (e, out) = call(&client, "get_task", json!({"id": "api#2"})).await;
    assert!(!e && out.contains("✓ true: passed ("), "{out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_of_the_check_list_during_the_check_before_the_move() {
    let db = temp_db("check-change");
    let repo = db.parent().unwrap().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let repo = kartaro_core::platform::real_path(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "Tester"]);
    std::fs::write(repo.join("a.rs"), "fn a() {}\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "Add a"]);
    let sha = git(&repo, &["rev-parse", "HEAD"]);

    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", &format!("path:{}", repo.display()), None).unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix".into(), ..Default::default() }).unwrap();
    let dir = db.parent().unwrap().to_path_buf();
    let old_marker = dir.join("old-ran");
    let release = dir.join("release");
    let new_marker = dir.join("new-ran");
    let old_cmd =
        format!("touch '{}'; while [ ! -f '{}' ]; do sleep 0.05; done", old_marker.display(), release.display());
    let new_cmd = format!("touch '{}'", new_marker.display());
    svc.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: old_cmd, timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();

    let server = KartaroMcp::new(db.clone(), repo.clone()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();
    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e, "{out}");

    let watcher = {
        let db = db.clone();
        let old_marker = old_marker.clone();
        let release = release.clone();
        let new_cmd = new_cmd.clone();
        std::thread::spawn(move || {
            while !old_marker.exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            let mut svc = Service::open(&db).unwrap();
            svc.set_check(
                &Actor::Human,
                "api",
                &[kartaro_core::CheckItem { command: new_cmd, timeout_s: 30 }],
                kartaro_core::CheckMode::Sequential,
                kartaro_core::CheckOnFailure::Stop,
            )
            .unwrap();
            std::fs::write(&release, "go").unwrap();
        })
    };
    let (e, out) =
        call(&client, "update_task", json!({"id": "api#1", "status": "review", "code": {"commits": [&sha[..8]]}}))
            .await;
    watcher.join().unwrap();
    assert!(!e, "{out}");
    assert_eq!(svc.task("api#1").unwrap().status, Status::Review);
    assert_eq!(svc.task_detail("api#1").unwrap().rounds.last().unwrap().check_secs, None);
    let (check, passed) = svc.check_for_merge("api#1").unwrap();
    assert_eq!(check.unwrap()[0].command, new_cmd);
    assert_eq!(passed, None);
    assert!(!new_marker.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_arguments_give_short_errors() {
    let db = temp_db("bad-args");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_project("web", "Web").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Fix login".into(), ..Default::default() }).unwrap();
    svc.create_task(&Actor::Human, "web", NewTask { title: "Fix page".into(), ..Default::default() }).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();

    // `*` lists the tasks of all projects.
    let (e, out) = call(&client, "list_tasks", json!({"project": "*"})).await;
    assert!(!e && out.contains("api#1") && out.contains("web#1"), "{out}");
    // A query with no match.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "query": "tag:none"})).await;
    assert!(!e && out == "no tasks", "{out}");
    // A limit that is equal to the count adds no line.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "limit": 1})).await;
    assert!(!e && out.lines().count() == 1, "{out}");
    // A quoted value with a space stays one token when the agent writes is:mine.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "query": "\"Fix login\" is:mine"})).await;
    assert!(!e && out == "no tasks", "{out}");

    // The forms of code.
    for (code, text) in [
        (json!({"branch": "feat"}), "needs base"),
        (json!({"commits": ["abc"], "base": "main"}), "give code as"),
        (json!({"none": true, "base": "main"}), "give code as"),
        (json!({}), "give code as"),
    ] {
        let (e, out) = call(&client, "update_task", json!({"id": "api#1", "status": "review", "code": code})).await;
        assert!(e && out.contains(text), "{code}: {out}");
    }
    // Code as text must be the JSON object, with an example when it is not.
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "code": "branch: feat"})).await;
    assert!(e && out.contains("for example") && out.contains("{\"branch\": \"feat\""), "{out}");
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "code": "{\"unknown\": true}"})).await;
    assert!(e && out.contains("unknown field"), "{out}");

    // An empty text removes the priority.
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "priority": ""})).await;
    assert!(!e, "{out}");
    assert_eq!(Service::open(&db).unwrap().task("api#1").unwrap().priority, None);
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "priority": "P9"})).await;
    assert!(e, "{out}");

    // wait_for_tasks needs IDs that exist.
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": []})).await;
    assert!(e && out.contains("at least one task"), "{out}");
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#99"], "timeout_s": 1})).await;
    assert!(e && out.contains("api#99 not found"), "{out}");
    // The same task two times counts one time.
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#1", "api#1"], "timeout_s": 1})).await;
    assert!(!e && out.lines().count() == 1, "{out}");

    // With an open question and no answer, the wait ends at the limit.
    let (e, out) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e, "{out}");
    let questions = json!([{"question": "Keep it?", "options": [{"label": "Yes"}, {"label": "No"}]}]);
    let (e, out) = call(&client, "ask_human", json!({"id": "api#1", "questions": questions, "timeout_s": 1})).await;
    assert!(!e, "{out}");
    let (e, out) = call(&client, "wait_for_decision", json!({"id": "api#1", "timeout_s": 1})).await;
    assert!(!e && out.starts_with("no answer after 1s"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_task_needs_a_review_run() {
    let db = temp_db("review-task");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let new = NewTask { title: "Fix".into(), status: Some(Status::Review), ..Default::default() };
    svc.create_task(&Actor::Human, "api", new).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();

    let args = |verdict: &str| json!({"id": "api#1", "verdict": verdict, "comment": "a.rs:1 is wrong"});
    let (e, out) = call(&client, "review_task", args("approve")).await;
    assert!(e && out.contains("no active review run"), "{out}");
    let candidate = svc.run_candidates("api").unwrap().remove(0);
    svc.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap();
    let (_, out) = call(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(out.contains("workflow: review by claude starting"), "{out}");
    assert!(!out.contains("review notes of other cards"), "{out}");
    // The reviewer sees the review notes of the other cards.
    svc.create_task(&Actor::Human, "api", NewTask { title: "Old".into(), ..Default::default() }).unwrap();
    let up = TaskUpdate { comment: Some("Review: changes\n\nClose the file".into()), ..Default::default() };
    svc.update_task(&Actor::Human, "api#2", up).unwrap();
    svc.add_note(&Actor::Agent("x".into()), "api", "Use tabs").unwrap();
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e && out.ends_with("\n- api#2: Close the file\nsuggested before:\n- Use tabs"), "{out}");
    let history = &data["review_history"];
    assert_eq!(history["notes"], json!([{"id": "api#2", "text": "Close the file"}]));
    assert_eq!(history["suggested_before"], json!(["Use tabs"]));
    let (e, out) = call(&client, "review_task", args("maybe")).await;
    assert!(e && out.contains("unknown variant"), "{out}");
    // `changes` needs a comment or a point. `approve` needs none.
    let (e, out) = call(&client, "review_task", json!({"id": "api#1", "verdict": "changes"})).await;
    assert!(e && out.contains("`changes` needs a comment"), "{out}");
    // The project has no review rounds: the card stays in review.
    let (e, out) = call(&client, "review_task", args("changes")).await;
    assert!(!e && out.starts_with("api#1 [review]"), "{out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_task_accepts_decision_as_alias() {
    let db = temp_db("review-decision");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let new = NewTask { title: "Fix".into(), status: Some(Status::Review), ..Default::default() };
    svc.create_task(&Actor::Human, "api", new).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();
    let candidate = svc.run_candidates("api").unwrap().remove(0);
    svc.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap();

    let (e, out) =
        call(&client, "review_task", json!({"id": "api#1", "decision": "changes", "comment": "a.rs:1 is wrong"})).await;
    assert!(!e && out.starts_with("api#1 [review]"), "{out}");
    let (e, out) = call(
        &client,
        "review_task",
        json!({"id": "api#1", "verdict": "changes", "decision": "changes", "comment": "a.rs:1 is wrong"}),
    )
    .await;
    assert!(e && out.contains("duplicate field"), "{out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_points_save_severity_and_get_task_shows_state() {
    let db = temp_db("review-points");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let author = Actor::Agent("claude".into());
    let task = svc.create_task(&Actor::Human, "api", NewTask { title: "Fix".into(), ..Default::default() }).unwrap();
    svc.update_task(&author, &task.reference, TaskUpdate { status: Some(Status::Doing), ..Default::default() })
        .unwrap();
    let patch = "diff --git a/a.rs b/a.rs\nnew file mode 100644\n--- /dev/null\n+++ b/a.rs\n@@ -0,0 +1,2 @@\n+fn a() {}\n+fn b() {}\n";
    let snapshot = CodeSnapshot {
        branch: Some("fix".into()),
        base: Some("main".into()),
        commits: Vec::new(),
        files: vec![CodeFile { path: "a.rs".into(), old_path: None, added: 2, removed: 0, shown: true, image: None }],
        patch: Some(patch.into()),
        images: Vec::new(),
        range: None,
        since: None,
    };
    let up = TaskUpdate { status: Some(Status::Review), code: Some(CodeChange::Round(snapshot)), ..Default::default() };
    svc.update_task(&author, &task.reference, up).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();
    let candidate = svc.run_candidates("api").unwrap().remove(0);
    svc.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap();

    let bad = json!({"id": "api#1", "verdict": "approve", "comment": "Summary", "points": [
        {"file": "a.rs", "line": 1, "severity": "urgent", "text": "Rename it"}
    ]});
    let (e, out) = call(&client, "review_task", bad).await;
    assert!(e && out.contains("unknown variant"), "{out}");

    let points = json!([
        {"file": "a.rs", "line": 1, "end_line": 2, "severity": "major", "text": "Rename it"},
        {"file": "missing.rs", "line": 8, "severity": "minor", "text": "Not in the diff"}
    ]);
    let args = json!({"id": "api#1", "verdict": "approve", "comment": "Summary", "points": points});
    let (e, out, _) = call_full(&client, "review_task", args).await;
    assert!(!e && out.starts_with("api#1 [review]"), "{out}");

    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e, "{out}");
    let comments = data["task"]["comments"].as_array().unwrap();
    let note = comments.iter().find(|c| !c["on"].is_null()).expect("a line note");
    let id = note["id"].as_i64().unwrap();
    assert_eq!(
        (&note["body"], &note["on"]["severity"], &note["on"]["state"]),
        (&json!("Rename it"), &json!("major"), &json!("open"))
    );
    assert_eq!(note["on"]["path"], "a.rs");
    assert_eq!(note["on"]["lines"], "1-2");
    assert!(out.contains(&format!("- #{id} reviewer")), "{out}");
    assert!(out.contains(" on a.rs:1-2 (round 1, major, open):\n  > fn a() {}\n  > fn b() {}\n  Rename it"), "{out}");
    let review = comments.iter().find(|c| c["body"].as_str().is_some_and(|b| b.contains("Summary"))).unwrap();
    let body = review["body"].as_str().unwrap();
    assert!(body.contains("missing.rs:8: Not in the diff"), "{body}");
    assert!(out.contains("missing.rs:8: Not in the diff"), "{out}");

    // The author closes the note with resolve_notes.
    let up = TaskUpdate { resolve_notes: vec![id], ..Default::default() };
    svc.update_task(&author, &task.reference, up).unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(out.contains("(round 1, major, resolved by claude)"), "{out}");
    let note = data["task"]["comments"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap();
    assert_eq!(
        (&note["on"]["severity"], &note["on"]["state"], &note["on"]["resolved_by"]),
        (&json!("major"), &json!("resolved"), &json!("claude"))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_tasks_show_only_finished_direct_dependency_results() {
    let db = temp_db("dependency-results");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let author = Actor::Agent("claude".into());
    let reviewer = Actor::Agent("reviewer".into());
    let indirect = svc
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "Indirect result".into(), status: Some(Status::Done), ..Default::default() },
        )
        .unwrap();
    let dep = svc
        .create_task(
            &Actor::Human,
            "api",
            NewTask { title: "Add token table".into(), waits_on: vec![indirect.reference], ..Default::default() },
        )
        .unwrap()
        .reference;
    let open = svc
        .create_task(&Actor::Human, "api", NewTask { title: "Open work".into(), ..Default::default() })
        .unwrap()
        .reference;
    let no_comment = svc
        .create_task(&Actor::Human, "api", NewTask { title: "No author comment".into(), ..Default::default() })
        .unwrap()
        .reference;
    let task = svc
        .create_task(
            &Actor::Human,
            "api",
            NewTask {
                title: "Use token table".into(),
                waits_on: vec![dep.clone(), open.clone(), no_comment.clone()],
                ..Default::default()
            },
        )
        .unwrap()
        .reference;
    let move_to = |svc: &mut Service, actor: &Actor, id: &str, status| {
        svc.update_task(actor, id, TaskUpdate { status: Some(status), ..Default::default() }).unwrap();
    };
    let send = |svc: &mut Service, count, comment| {
        move_to(svc, &author, &dep, Status::Doing);
        let CodeChange::Round(mut snapshot) = round(None, None) else { unreachable!() };
        snapshot.commits = (0..count)
            .map(|i| {
                (
                    kartaro_core::CodeCommit {
                        sha: format!("{i:07x}abcdef"),
                        subject: format!("Round of {count}, commit {i}"),
                        author: "claude".into(),
                        committed_at: 0,
                    },
                    String::new(),
                )
            })
            .collect();
        svc.update_task(
            &author,
            &dep,
            TaskUpdate {
                status: Some(Status::Review),
                code: Some(CodeChange::Round(snapshot)),
                comment: Some(comment),
                ..Default::default()
            },
        )
        .unwrap();
    };
    // The comment of each round is in the same call as the round. Each round is in a later second.
    send(&mut svc, 1, "Old author comment".into());
    next_second();
    let long = "a".repeat(1023);
    send(&mut svc, 12, format!("{long}é not shown"));
    let candidate = svc.run_candidates("api").unwrap().remove(0);
    let run = svc.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap();
    svc.review_task(&reviewer, &dep, Verdict::Approve, "Reviewer comment", Some(run.id), &[]).unwrap();
    move_to(&mut svc, &Actor::Human, &dep, Status::Done);
    move_to(&mut svc, &author, &no_comment, Status::Doing);
    svc.ask_human(
        "claude",
        &no_comment,
        &[kartaro_core::Question { question: "Not an author comment?".into(), ..Default::default() }],
    )
    .unwrap();
    move_to(&mut svc, &Actor::Human, &no_comment, Status::Archived);

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();
    let (e, out, data) = call_full(&client, "get_task", json!({"id": task})).await;
    assert!(!e, "{out}");
    assert_eq!(data["task"]["waits_on"], json!([dep, open, no_comment]));
    let results = &data["task"]["dependency_results"];
    let commits: Vec<_> =
        (0..10).map(|i| json!({"sha": format!("{i:07x}"), "subject": format!("Round of 12, commit {i}")})).collect();
    assert_eq!(
        *results,
        json!([
            {"id": dep, "title": "Add token table", "work_summary": "Old author comment", "last_comment": long,
             "last_comment_cut": true, "commits": commits, "commits_more": 2},
            {"id": no_comment, "title": "No author comment"}
        ])
    );
    assert!(
        out.contains(&format!(
            "- {dep} Add token table\n  Work summary: Old author comment\n  Last comment: {long}… (comment cut)"
        )),
        "{out}"
    );
    assert!(out.contains("0000009 Round of 12, commit 9\n  … 2 more commits"), "{out}");
    assert!(out.contains(&format!("- {no_comment} No author comment")), "{out}");
    for hidden in [
        "Open work",
        "Indirect result",
        "Reviewer comment",
        "Not an author comment?",
        "Round of 1,",
        "commit 10",
        "not shown",
    ] {
        assert!(!out.contains(hidden), "{hidden}: {out}");
    }
    // The author of a card is the agent of its code round, not its owner.
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("UPDATE tasks SET owner = NULL WHERE id = ?1", [svc.task(&dep).unwrap().id]).unwrap();
    drop(conn);
    let (e, out, data) = call_full(&client, "get_task", json!({"id": task})).await;
    assert!(!e, "{out}");
    assert_eq!(&data["task"]["dependency_results"][0], &results[0]);
    assert!(out.contains("  Work summary: Old author comment"), "{out}");

    move_to(&mut svc, &Actor::Human, &open, Status::Done);
    let (e, out, data) = call_full(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e && data["task"]["id"] == task, "{out}");
    assert_eq!(&data["task"]["dependency_results"][0], &results[0]);
    assert_eq!(data["task"]["dependency_results"][1], json!({"id": open, "title": "Open work"}));
    assert!(out.contains(&format!("- {open} Open work")), "{out}");
}

/// A code round with the changes `since` the round before it. `range` is the first and the last commit.
fn round(since: Option<&str>, range: Option<(&str, &str)>) -> CodeChange {
    CodeChange::Round(CodeSnapshot {
        branch: Some("fix".into()),
        base: Some("main".into()),
        commits: Vec::new(),
        files: Vec::new(),
        patch: Some("diff --git a/a.rs b/a.rs\n".into()),
        images: Vec::new(),
        range: range.map(|(a, b)| (a.to_string(), b.to_string())),
        since: since.map(Into::into),
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_task_gives_the_changes_since_the_last_review() {
    let db = temp_db("changes-since");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let (author, reviewer) = (Actor::Agent("claude".into()), Actor::Agent("reviewer".into()));
    let task = svc.create_task(&Actor::Human, "api", NewTask { title: "Fix".into(), ..Default::default() }).unwrap();
    let r = &task.reference;
    svc.update_task(&author, r, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
    // The author sends a new code round to review. Returns the number of the review run.
    let send = |svc: &mut Service, code: CodeChange| -> i64 {
        svc.update_task(&author, r, TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
        let up = TaskUpdate { status: Some(Status::Review), code: Some(code), ..Default::default() };
        svc.update_task(&author, r, up).unwrap();
        let candidate = svc.run_candidates("api").unwrap().remove(0);
        svc.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap().id
    };
    // The reviewer gives the verdict and its process ends.
    let verdict = |svc: &mut Service, run: i64| {
        svc.review_task(&reviewer, r, Verdict::Changes, "wrong", Some(run), &[]).unwrap();
        svc.end_run(run, "exit 0").unwrap();
    };

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();

    // The first review of the reviewer has no changes to show.
    let run = send(&mut svc, round(None, Some(("f1", "t1"))));
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "run": run})).await;
    assert!(!e && !out.contains("changes since"), "{out}");
    assert!(data["changes_since"].is_null(), "{data}");
    let (e, out) = call(&client, "get_task", json!({"id": "api#1", "run": run + 100})).await;
    assert!(e && out.contains(&format!("the run {} is not a run of api#1", run + 100)), "{out}");
    verdict(&mut svc, run);

    // The second review of the same reviewer shows only the changes since round 1.
    let run = send(&mut svc, round(Some("diff of round 2\n"), Some(("f1", "t2"))));
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "run": run})).await;
    assert!(!e, "{out}");
    assert!(out.contains("changes since round 1: round 2, 16 bytes\ndiff of round 2\n"), "{out}");
    assert_eq!(
        data["changes_since"],
        json!({"base_round": 1, "last_round": 2, "text": "diff of round 2\n", "bytes": 16, "limit": 32768, "too_large": false})
    );
    // Without `run`, the reply has no changes.
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!out.contains("changes since") && data["changes_since"].is_null(), "{out}");
    verdict(&mut svc, run);

    // The card came back with a rebase and no change: there is no new code round.
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "run": run})).await;
    assert!(out.contains("changes since round 2: none. The card has no new code since your last review."), "{out}");
    assert_eq!(
        data["changes_since"],
        json!({"base_round": 2, "last_round": 2, "text": "", "bytes": 0, "limit": 32768, "too_large": false})
    );

    // The author solved a conflict of the rebase: the changes show the lines with the markers and the solution.
    let solved = "diff --git a/b.txt b/b.txt\n--- a/b.txt\n+++ b/b.txt\n@@ -1,5 +1 @@\n-<<<<<<< main\n-different\n-=======\n-first\n->>>>>>> work\n+both\n";
    let run = send(&mut svc, round(Some(solved), Some(("t2", "t3"))));
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "run": run})).await;
    assert!(!e, "{out}");
    assert!(out.contains(&format!("changes since round 2: round 3, {} bytes\n{solved}", solved.len())), "{out}");
    assert_eq!(data["changes_since"]["text"], solved);
    verdict(&mut svc, run);

    // The changes are over the limit: the reply names the command that reads them.
    let big = "x".repeat(kartaro_core::MAX_CHANGES_BYTES + 1);
    let run = send(&mut svc, round(Some(&big), Some(("t3", "t4"))));
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "run": run})).await;
    assert!(!e, "{out}");
    assert!(
        out.contains(
            "changes since round 3: 32769 bytes, over the limit of 32768 bytes. Read them with `git diff t3..t4`."
        ),
        "{out}"
    );
    assert_eq!(
        data["changes_since"],
        json!({"base_round": 3, "last_round": 4, "bytes": 32769, "limit": 32768, "too_large": true, "command": "git diff t3..t4"})
    );
    verdict(&mut svc, run);

    // Kartaro does not know the changes: the review is complete.
    let run = send(&mut svc, round(None, Some(("t4", "t5"))));
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "run": run})).await;
    assert!(!e, "{out}");
    assert!(out.contains("changes since round 4: round 5, not known. Do a complete review."), "{out}");
    assert_eq!(
        data["changes_since"],
        json!({"base_round": 4, "last_round": 5, "bytes": 0, "limit": 32768, "too_large": false})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn propose_plan_sends_a_draft() {
    let db = temp_db("propose-plan");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let plan = svc.start_plan(&Actor::Human, "api", "Add a login", AgentChoice::of("claude")).unwrap();
    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();

    let bad = json!({"plan": plan.id, "tasks": [{"title": "A", "priority": "P9"}]});
    assert!(call(&client, "propose_plan", bad).await.0);
    let bad = json!({"plan": plan.id, "tasks": [{"title": "A", "waits_on": [2]}]});
    // The card 2 is not in the call.
    let (e, out) = call(&client, "propose_plan", bad).await;
    assert!(e && out.contains("task 1: waits_on 2 is not a task"), "{out}");
    let tasks = json!([
        {"key": "new:1", "title": "Schema", "priority": "P1", "tags": ["db"], "steps": ["Write it"]},
        {"title": "Form", "description": "The page", "priority": "", "waits_on": ["new:1"]}
    ]);
    let (e, out) = call(&client, "propose_plan", json!({"plan": plan.id, "tasks": tasks})).await;
    assert!(!e && out.contains("2 tasks"), "{out}");
    let items = svc.plan(plan.id).unwrap().items;
    assert_eq!((items[0].priority, items[1].priority), (Some(1), None));
    assert_eq!(items[1].waits_on, [1]);
    // The human changes the draft and asks for a new one.
    let mut draft = svc.plan(plan.id).unwrap().draft();
    draft.items[0].skip = true;
    draft.items[1].item.title = "Page".into();
    draft.items[1].comment = "Add a test".into();
    draft.items.push(kartaro_core::DraftItem::default());
    draft.items[2].item.title = "Mine".into();
    draft.notes = "Good".into();
    // The saved draft has the number of the new card.
    let draft = svc.save_draft(&Actor::Human, plan.id, Some(&draft)).unwrap().draft();
    let (_, out) = call(&client, "get_plan", json!({"plan": plan.id})).await;
    assert!(out.contains("[card 2] Form") && out.contains("did not send yet"), "{out}");
    svc.ask_plan_changes(&Actor::Human, plan.id, &draft).unwrap();
    let (e, out, data) = call_full(&client, "get_plan", json!({"plan": plan.id})).await;
    assert_eq!((&data["human_comment"], &data["tasks"][0]["left_out"]), (&json!("Good"), &json!(true)));
    let page = json!({"card": 2, "title": "Page", "waits_on": [1], "description": "The page",
        "changed_by_human": true, "human_comment": "Add a test"});
    assert_eq!(data["tasks"][1], page);
    assert_eq!(data["tasks"][2], json!({"card": 3, "title": "Mine", "added_by_human": true}));
    for text in [
        "goal: Add a login\nHUMAN COMMENT on the plan: Good",
        "[card 1] Schema P1 #db (the human left this task out",
        "- Write it",
        "[card 2] Page waits_on:1 (changed by the human)\nThe page\nHUMAN COMMENT: Add a test",
        "[card 3] Mine (added by the human)",
    ] {
        assert!(!e && out.contains(text), "{text}: {out}");
    }
    let bad = json!({"plan": plan.id, "tasks": [{"title": "A", "card": 9}]});
    let (e, out) = call(&client, "propose_plan", bad).await;
    assert!(e && out.contains("has no card 9"), "{out}");
    let next = json!({"plan": plan.id, "summary": "Use JWT", "tasks": [{"title": "Page and test", "card": 2}]});
    assert!(!call(&client, "propose_plan", next).await.0);
    assert_eq!(svc.plan(plan.id).unwrap().changes().1, [0, 2]);
    // The board has no card before the approval.
    assert_eq!(svc.project("api").unwrap().open_tasks, 0);

    // Each card shows the goal and the decisions. A long goal is cut.
    let mut items = svc.plan(plan.id).unwrap().items;
    items[0].was = None;
    svc.approve_plan(&Actor::Human, plan.id, "Use JWT", &items, Status::Todo, false).unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    let context = "task 1 of 1. This is context: do only this task.\nplan goal: Add a login\nplan decisions: Use JWT";
    assert!(out.contains(context), "{out}");
    // A full goal: the two forms say only that the plan is context.
    assert_eq!(data["task"]["plan"]["goal"], "Add a login");
    assert_eq!(data["task"]["plan"].get("goal_cut"), None);
    assert_eq!(data["task"]["plan"]["message"], "This is context: do only this task.");
    let (_, out) = call(&client, "get_plan", json!({"plan": plan.id})).await;
    assert!(out.contains("[approved]") && out.contains("\ndecisions: Use JWT\n\n[card 2] Page and test"), "{out}");
    let long = svc.start_plan(&Actor::Human, "api", &"g".repeat(1001), AgentChoice::of("claude")).unwrap();
    svc.propose_plan(&Actor::Agent("claude".into()), long.id, None, &items).unwrap();
    svc.approve_plan(&Actor::Human, long.id, "", &items, Status::Todo, false).unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#2"})).await;
    // A cut goal: the two forms say how to read the full one, before the agent starts.
    let hint = format!("The goal is cut. Read the full goal with `get_plan {}` before you start.", long.id);
    assert_eq!(data["task"]["plan"]["goal_cut"], true);
    assert_eq!(data["task"]["plan"]["goal"], "g".repeat(1000));
    assert_eq!(data["task"]["plan"]["message"], format!("This is context: do only this task. {hint}"));
    assert!(out.contains(&format!("plan goal: {}… ({hint})", "g".repeat(1000))) && !out.contains("decisions"), "{out}");
    assert_eq!(data["task"]["plan"].get("branch"), None);

    // A plan that waits for another plan holds its cards.
    svc.set_plan_waits(&Actor::Human, long.id, &[plan.id]).unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": "api#2"})).await;
    assert!(out.contains(&format!("waits_on_plans:{} (waiting)", plan.id)), "{out}");
    assert_eq!((&data["task"]["waits_on_plans"], &data["task"]["waiting"]), (&json!([plan.id]), &json!(true)));
    let (_, out, data) = call_full(&client, "get_plan", json!({"plan": long.id})).await;
    assert!(out.contains(&format!("\nwaits for plans: #{}", plan.id)), "{out}");
    assert_eq!(data["waits_on_plans"], json!([plan.id]));
    let doing = json!({"id": "api#2", "status": "doing", "waits_on": []});
    let (e, out) = call(&client, "update_task", doing).await;
    assert!(e && out.contains(&format!("api#2 waits on plan #{}", plan.id)), "{out}");
    svc.set_plan_waits(&Actor::Human, long.id, &[]).unwrap();

    // The branch of a plan with one agent has the code of all its cards.
    let one = svc.start_plan(&Actor::Human, "api", "One", AgentChoice::of("claude")).unwrap();
    svc.propose_plan(&Actor::Agent("claude".into()), one.id, None, &items).unwrap();
    let card = svc.approve_plan(&Actor::Human, one.id, "", &items, Status::Todo, true).unwrap().remove(0);
    let dir = std::env::temp_dir();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { work, ..Default::default() }).unwrap();
    let list = svc.run_candidates("api").unwrap();
    let candidate = list.into_iter().find(|c| c.task_id == card.id).unwrap();
    let run = svc.claim_run(&candidate, &Default::default()).unwrap().unwrap();
    svc.set_run_folder(run.id, &dir, Some("kartaro/api-plan3")).unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": card.reference})).await;
    assert!(out.contains("\nplan branch: kartaro/api-plan3. It has the code of all the tasks"), "{out}");
    assert_eq!(data["task"]["plan"]["branch"], "kartaro/api-plan3");
    assert!(data["task"]["plan"]["message"].as_str().unwrap().contains("the commits of this task"));

    // A plan with a shared branch has a destination branch for its cards.
    let wf = Workflow { concurrency: kartaro_core::Concurrency::Worktree, ..svc.workflow("api").unwrap() };
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    let shared = svc.start_plan(&Actor::Human, "api", "Shared", AgentChoice::of("claude")).unwrap();
    svc.propose_plan(&Actor::Agent("claude".into()), shared.id, None, &items).unwrap();
    let shared_card = svc.approve_plan(&Actor::Human, shared.id, "", &items, Status::Todo, false).unwrap().remove(0);
    let (_, out, data) = call_full(&client, "get_task", json!({"id": shared_card.reference})).await;
    let branch = format!("kartaro/api-plan{}", shared.id);
    assert!(
        out.contains(&format!("\nplan branch: {branch}. The card starts from it. After approval, the code of the card enters it. Send `code` with the `branch` of the card. Do not commit on the plan branch.")),
        "{out}"
    );
    assert!(!out.contains("It has the code of all the tasks"), "{out}");
    assert_eq!(data["task"]["plan"]["branch"], json!(branch));
    assert_eq!(data["task"]["plan"]["shared_branch"], true);
    let message = data["task"]["plan"]["message"].as_str().unwrap();
    assert!(
        message.contains("The card starts from it")
            && message.contains("Send `code` with the `branch` of the card")
            && message.contains("Do not commit on the plan branch"),
        "{message}"
    );
    assert!(!message.contains("the commits of this task"), "{message}");

    // The final review card checks the whole plan and the answer uses review_task.
    let review = svc
        .create_task(&Actor::Human, "api", NewTask { title: "Review the plan".into(), ..Default::default() })
        .unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE tasks SET plan_id = ?1, plan_item = NULL, plan_review = 1 WHERE id = ?2",
        rusqlite::params![shared.id, review.id],
    )
    .unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": review.reference})).await;
    assert!(out.contains("review of the whole plan"), "{out}");
    assert!(out.contains("The diff is the whole plan. Send the answer with `review_task`."), "{out}");
    assert!(!out.contains("task 0 of"), "{out}");
    assert_eq!(data["task"]["plan"]["plan_review"], true);
    assert_eq!(data["task"]["plan"]["branch"], json!(branch));
    let message = data["task"]["plan"]["message"].as_str().unwrap();
    assert!(message.contains("The diff is the whole plan. Send the answer with `review_task`."), "{message}");

    // A card without a plan has no plan context.
    let alone = svc.create_task(&Actor::Human, "api", NewTask { title: "Alone".into(), ..Default::default() }).unwrap();
    let (_, out, data) = call_full(&client, "get_task", json!({"id": alone.reference})).await;
    assert!(!out.contains("\nplan "), "{out}");
    assert_eq!(data["task"].get("plan"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_plan_accepts_proposals_from_its_worker_and_planner() {
    let db = temp_db("approved-proposals");
    let mut svc = Service::open(&db).unwrap();
    let project = svc.create_project("api", "API").unwrap();
    let planner = Actor::Agent("planner".into());
    let plan = svc.start_plan(&Actor::Human, "api", "Add a login", AgentChoice::of(planner.name())).unwrap();
    let items = ["Source", "Target"].map(|title| kartaro_core::PlanItem { title: title.into(), ..Default::default() });
    let items = svc.propose_plan(&planner, plan.id, None, &items).unwrap().items;
    let cards = svc.approve_plan(&Actor::Human, plan.id, "", &items, Status::Todo, false).unwrap();
    assert_eq!(svc.next_task("worker", project.id, "").unwrap().unwrap().id, cards[0].id);
    let connect = |name: &'static str| {
        let db = db.clone();
        async move {
            let server = KartaroMcp::new(db, std::env::temp_dir()).unwrap();
            let (a, b) = tokio::io::duplex(64 * 1024);
            tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
            ClientConfig::new(ClientCapabilities::default(), Implementation::new(name, "1")).serve(b).await.unwrap()
        }
    };
    let args = json!({"plan": plan.id, "id": cards[0].reference, "reason": "Split the work", "operations": [
        {"op": "create", "key": "new:1", "title": "Test", "waits_on": [1]},
        {"op": "change", "card": 2, "title": "Form", "waits_on": ["new:1"]}
    ]});
    let outsider = connect("outsider").await;
    assert!(call(&outsider, "propose_plan_change", args.clone()).await.0);
    let worker = connect("worker").await;
    let (err, text, sent) = call_full(&worker, "propose_plan_change", args.clone()).await;
    assert!(!err, "{text}");
    assert_eq!(sent["revision"], 1);
    assert_eq!(svc.task(&cards[0].reference).unwrap().status, Status::Doing);
    let (err, text, reply) = call_full(&worker, "get_plan", json!({"plan": plan.id})).await;
    assert!(!err, "{text}");
    assert!(text.contains("api#1 [doing], cannot change") && text.contains("api#2 [todo], can change"), "{text}");
    assert_eq!(reply["tasks"][0]["reference"], cards[0].reference);
    assert_eq!(reply["tasks"][0]["status"], "doing");
    assert_eq!(reply["tasks"][0]["can_change"], false);
    assert_eq!(reply["tasks"][1]["can_change"], true);
    assert_eq!(reply["proposal"]["state"], "pending");
    assert_eq!(reply["proposal"]["operations"][0]["card"]["waits_on"], json!([{ "card": cards[0].reference }]));
    assert_eq!(reply["proposal"]["operations"][1]["card"]["waits_on"], json!([{ "new": 1 }]));
    svc.refuse_plan_change(&Actor::Human, plan.id, 1, "Keep the form").unwrap();
    let (err, text, reply) = call_full(&worker, "get_plan", json!({"plan": plan.id})).await;
    assert!(!err && text.contains("Keep the form"), "{text}");
    assert_eq!(reply["proposal"]["state"], "refused");
    assert_eq!(reply["proposal"]["comment"], "Keep the form");
    assert!(call(&worker, "propose_plan_change", args).await.0);
    let client = connect("planner").await;
    let (err, text, sent) = call_full(
        &client,
        "propose_plan_change",
        json!({"plan": plan.id, "reason": "Remove the form",
        "operations": [{"op": "remove", "card": 2}]}),
    )
    .await;
    assert!(!err, "{text}");
    assert_eq!(sent["revision"], 2);
    assert_eq!(svc.task(&cards[1].reference).unwrap().title, "Target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tool_schemas_and_unknown_fields() {
    let db = temp_db("schemas");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let schema = |name: &str| -> Value {
        let t = tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("missing tool {name}"));
        Value::Object(t.input_schema.as_ref().clone())
    };
    let prop = |tool: &str, field: &str| -> Value { schema(tool)["properties"][field].clone() };

    // The model gets the descriptions and the input schemas in each session: keep them small.
    let mut size = 0;
    for t in &tools {
        let bytes = t.description.as_deref().unwrap_or_default().len() + json!(t.input_schema).to_string().len();
        // The tools of the loop of a plan have their own limit.
        if ["propose_plan_change", "revise_draft", "review_plan"].contains(&t.name.as_ref()) {
            assert!(bytes < 2_500, "{} has {bytes} bytes", t.name);
        } else {
            size += bytes;
        }
    }
    assert!(size < 12_500, "the other tools have {size} bytes");
    for t in &tools {
        let text = json!(t.input_schema).to_string();
        for word in ["$schema", "anyOf", "null", "\"format\"", "\"default\"", "16384"] {
            assert!(!text.contains(word), "{}: {word} in {text}", t.name);
        }
    }
    // One name and one type for each field, and each long text says its limit.
    let mut types = std::collections::HashMap::new();
    for t in &tools {
        let root = json!(t.input_schema);
        let objects = root["$defs"].as_object().into_iter().flat_map(|d| d.values()).chain([&root]);
        for (name, field) in objects.filter_map(|o| o["properties"].as_object()).flatten() {
            assert!(!["was", "reference", "source", "waits_on_new"].contains(&name.as_str()), "{}: {name}", t.name);
            if ["card", "key", "steps", "member", "priority", "summary"].contains(&name.as_str()) {
                let kind = field["type"].clone();
                assert_eq!(*types.entry(name.clone()).or_insert_with(|| kind.clone()), kind, "{}: {name}", t.name);
            }
            if ["title", "description", "comment", "summary", "goal", "reason"].contains(&name.as_str())
                && field["type"] == "string"
                && name != "description"
            {
                let help = field["description"].as_str().unwrap_or_default();
                assert!(help.contains("16 KiB"), "{}: {name} has no limit", t.name);
            }
        }
    }

    // A client can still send null for an optional field.
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "query": null, "limit": null})).await;
    assert!(!e && out == "no tasks", "{out}");

    // Each tool has an output schema: an object, with one type for each field.
    for t in &tools {
        let schema = Value::Object(t.output_schema.as_deref().unwrap_or_else(|| panic!("{}", t.name)).clone());
        assert_eq!(schema["type"], "object", "{}: {schema}", t.name);
        let text = schema.to_string();
        for word in ["anyOf", "oneOf", "null", "uint"] {
            assert!(!text.contains(word), "{}: {word} in {text}", t.name);
        }
    }

    // Every tool with a single task ID uses `id` and rejects `additionalProperties`.
    for name in ["log", "get_task", "update_task", "review_task", "ask_human", "wait_for_decision"] {
        let s = schema(name);
        assert!(s["properties"].get("id").is_some(), "{name}: {s}");
        assert!(s["properties"].get("reference").is_none(), "{name}: {s}");
        assert_eq!(s["additionalProperties"], json!(false), "{name}: {s}");
    }

    // Enum schemas replace free-text status and verdict fields (inline or via $defs/$ref).
    let unwrap_schema = |tool: &str, field: &str| -> Value {
        let s = schema(tool);
        let p = &s["properties"][field];
        let resolve = |v: &Value| -> Value {
            match v["$ref"].as_str().and_then(|r| r.strip_prefix("#/$defs/")) {
                Some(def) => s["$defs"][def].clone(),
                None => v.clone(),
            }
        };
        if let Some(items) = p["anyOf"].as_array() {
            items.iter().find(|i| i["type"] != "null").map(resolve).unwrap_or_else(|| p.clone())
        } else {
            resolve(p)
        }
    };
    assert_eq!(unwrap_schema("create_task", "status")["enum"], json!(["backlog", "todo"]), "{}", schema("create_task"));
    assert_eq!(
        unwrap_schema("update_task", "status")["enum"],
        json!(["backlog", "todo", "doing", "review", "done", "archived"]),
        "{}",
        schema("update_task")
    );
    assert_eq!(
        unwrap_schema("review_task", "verdict")["enum"],
        json!(["approve", "changes"]),
        "{}",
        schema("review_task")
    );
    // priority stays a string field and code stays a flat object.
    assert!(unwrap_schema("create_task", "priority")["enum"].is_null());
    assert!(unwrap_schema("update_task", "code").get("anyOf").is_none());

    // Constraints from kartaro_core appear in the schema.
    assert_eq!(prop("ask_human", "questions")["minItems"], json!(1));
    assert_eq!(prop("ask_human", "questions")["maxItems"], json!(4));
    assert_eq!(prop("ask_human", "timeout_s")["minimum"], json!(0), "{}", schema("ask_human"));
    assert_eq!(prop("ask_human", "timeout_s")["maximum"], json!(300), "{}", schema("ask_human"));
    assert_eq!(prop("list_tasks", "limit")["minimum"], json!(1), "{}", schema("list_tasks"));
    assert_eq!(prop("remember", "note")["minLength"], json!(1));
    assert_eq!(prop("remember", "note")["maxLength"], json!(1000));
    assert_eq!(prop("propose_plan", "tasks")["minItems"], json!(1));
    assert_eq!(prop("propose_plan", "tasks")["maxItems"], json!(50));
    assert_eq!(prop("wait_for_tasks", "ids")["minItems"], json!(1));

    // Unknown fields are rejected.
    let (e, out) = call(&client, "get_task", json!({"reference": "api#1"})).await;
    assert!(e && out.contains("unknown field"), "{out}");
    let (e, out) = call(&client, "list_tasks", json!({"project": "api", "bogus": 1})).await;
    assert!(e && out.contains("unknown field"), "{out}");

    // Exercise the new status enum variants end to end.
    let (e, out) = call(&client, "create_task", json!({"project": "api", "title": "Later", "status": "backlog"})).await;
    assert!(!e && out.contains("[backlog]"), "{out}");
    let (e, out) = call(&client, "create_task", json!({"project": "api", "title": "Now", "status": "todo"})).await;
    assert!(!e && out.contains("[todo]"), "{out}");
    for st in ["todo", "backlog"] {
        let (e, out) = call(&client, "update_task", json!({"id": "api#1", "status": st})).await;
        assert!(!e && out.contains(&format!("[{st}]")), "{st}: {out}");
    }
    let (e, out) = call(&client, "update_task", json!({"id": "api#1", "status": "archived"})).await;
    assert!(e && out.contains("use status review"), "{out}");

    client.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deleted_task_ends_the_wait() {
    let db = temp_db("wait-deleted");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let client = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = client.serve(b).await.unwrap();
    let delete = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        svc.delete_task(&Actor::Human, "api#1").unwrap();
    });
    let (e, out) = call(&client, "wait_for_tasks", json!({"ids": ["api#1"], "timeout_s": 20})).await;
    assert!(e && out.contains("api#1 was deleted"), "{out}");
    delete.join().unwrap();
    client.cancel().await.unwrap();
}

/// The question tools of a conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_has_the_question_tools() {
    let db = temp_db("chat");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let task = svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    // `true` is the program of the conversation, so no agent starts.
    let mut config = kartaro_core::config::Config::default();
    let program = kartaro_core::platform::posix_program("true");
    let acp = program.to_string_lossy().into_owned();
    let command = kartaro_core::config::AgentCommands { acp, ..Default::default() };
    config.agent_commands.insert("fake".into(), command);
    let (owner, choice) = (kartaro_core::SessionOwner::Task(task.id), kartaro_core::AgentChoice::of("fake"));
    let (home, exe) = (db.parent().unwrap().join(format!("kartaro-chat-{}", std::process::id())), program.as_path());
    std::fs::create_dir_all(&home).unwrap();
    let talk =
        kartaro_core::dispatch::start_talk(&mut svc, &home, exe, &config, owner, &choice, &home, "hi", false).unwrap();

    let connect = async |chat| {
        let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap().with_chat(chat).unwrap();
        let (a, b) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
        let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
        info.serve(b).await.unwrap()
    };
    let both = connect(Some(Chat::Also(talk))).await;
    assert_eq!(both.list_all_tools().await.unwrap().len(), 21);
    both.cancel().await.unwrap();
    let client = connect(Some(Chat::Only(talk))).await;
    let mut tools: Vec<_> = client.list_all_tools().await.unwrap().into_iter().map(|t| t.name).collect();
    tools.sort();
    assert_eq!(tools, ["ask_in_chat", "wait_for_chat_answer"]);

    let ask =
        json!({"questions": [{"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]}], "timeout_s": 1});
    let (e, out, data) = call_full(&client, "ask_in_chat", ask.clone()).await;
    assert!(!e && out.contains("no answer after 1s") && data["outcome"] == "timeout", "{out}");
    let id = data["question"].as_i64().unwrap();
    assert_eq!(svc.task("api#1").unwrap().status, task.status, "the card does not change");
    let answer = Answer { selected: vec!["B".into()], other: Some("fast".into()) };
    svc.answer_question(id, &[answer]).unwrap();
    // The number is optional: a client that ended its call does not know it.
    let (e, out, data) = call_full(&client, "wait_for_chat_answer", json!({})).await;
    assert!(!e && out == format!("question {id} answered:\n1. Which? → B; other: fast"), "{out}");
    assert_eq!(data["answers"][0]["selected"], json!(["B"]));

    let (_, _, data) = call_full(&client, "ask_in_chat", ask).await;
    let id = data["question"].as_i64().unwrap();
    svc.decline_question(id).unwrap();
    let (e, out, data) = call_full(&client, "wait_for_chat_answer", json!({"question": id})).await;
    assert!(!e && out.contains("did not answer") && data["outcome"] == "declined", "{out}");
    let (e, _) = call(&client, "ask_in_chat", json!({"questions": []})).await;
    assert!(e);
    let (e, _) = call(&client, "wait_for_chat_answer", json!({"question": 999})).await;
    assert!(e);
    client.cancel().await.unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_task_shows_the_issue_and_the_pull_request() {
    use kartaro_core::forge::{Delivery, ForgeKind, ForgeSettings, Issue};
    let db = temp_db("pull-request");
    let repo = db.with_file_name("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-q", "--allow-empty", "-m", "one"]);
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", &format!("path:{}", repo.display()), Some(&repo)).unwrap();
    let work = Rule { enabled: true, mode: Some(RunMode::Headless), ..Default::default() };
    let concurrency = kartaro_core::Concurrency::Worktree;
    svc.set_workflow(&Actor::Human, "api", Workflow { work, concurrency, ..Default::default() }).unwrap();
    let forge = ForgeSettings {
        kind: Some(ForgeKind::GitLab),
        host: "git.acme.com".into(),
        path: "group/api".into(),
        delivery: Delivery::Request,
        ..Default::default()
    };
    svc.set_forge(&Actor::Human, "api", forge.clone()).unwrap();
    let issue = Issue { number: 7, title: "Fix".into(), url: "https://x/issues/7".into(), ..Default::default() };
    let card = svc.import_issue(&Actor::Human, "api", &forge, &issue).unwrap().task;

    let to = |status| TaskUpdate { status: Some(status), ..Default::default() };
    svc.update_task(&Actor::Human, "api#1", to(Status::Todo)).unwrap();
    let home = db.parent().unwrap().to_path_buf();
    let program = kartaro_core::platform::posix_program("true");
    let mut d = kartaro_core::dispatch::Dispatcher::new(home, program, true, None);
    let run = d.tick(&mut svc, &kartaro_core::config::Config::default()).started.remove(0).0;
    let folder = PathBuf::from(run.folder.unwrap());
    git(&folder, &["-c", "user.name=a", "-c", "user.email=a@b.c", "commit", "-q", "--allow-empty", "-m", "two"]);
    svc.update_task(&Actor::Human, "api#1", to(Status::Review)).unwrap();
    svc.settle_runs(|_| false).unwrap();
    let opened = kartaro_core::request::Opened { number: 5, url: "https://x/5".into(), pushed: "a".repeat(40) };
    let of = kartaro_core::RequestOf::Card(card.id);
    assert!(svc.save_request(&Actor::Agent("x".into()), of, "main", false, &opened).is_err());
    svc.save_request(&Actor::Human, of, "main", false, &opened).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("author", "1"));
    let client = info.serve(b).await.unwrap();
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1"})).await;
    assert!(!e && out.contains("\nissue: https://x/issues/7\n"), "{out}");
    assert!(out.contains("\npull request: https://x/5 (open). The human pushes: do not push."), "{out}");
    assert_eq!(data["task"]["issue"], "https://x/issues/7");
    assert_eq!(
        (&data["task"]["pull_request"]["url"], &data["task"]["pull_request"]["state"]),
        (&json!("https://x/5"), &json!("open"))
    );
}

/// Each operation has one tool: the exact tools of each type of conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_conversation_has_one_tool_for_each_operation() {
    use kartaro_core::config::{AgentCommands, Config};
    use kartaro_core::{AgentChoice, SessionOwner, dispatch};
    let db = temp_db("talk-tools");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let card = svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap().id;
    // `true` is the program of the conversation, so no agent starts.
    let program = kartaro_core::platform::posix_program("true");
    let mut config = Config::default();
    for agent in ["claude", "codex", "pi"] {
        let acp = program.to_string_lossy().into_owned();
        config.agent_commands.insert(agent.into(), AgentCommands { acp, ..Default::default() });
    }
    let (home, exe) = (db.parent().unwrap().join(format!("kartaro-tools-{}", std::process::id())), program.as_path());
    std::fs::create_dir_all(&home).unwrap();
    let connect = async |chat| {
        let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap().with_chat(chat).unwrap();
        let (a, b) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
        let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
        info.serve(b).await.unwrap()
    };
    let names = async |chat| {
        let client = connect(chat).await;
        let mut names: Vec<String> =
            client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
        let about = client.peer_info().unwrap().instructions.clone().unwrap_or_default();
        // The instructions never name a tool that the server does not have.
        let has = |tool: &str| names.iter().any(|n| n == tool);
        assert_eq!(about.contains("start_plan"), has("start_plan"), "{about}");
        assert!(!about.contains("ask_in_chat") || has("ask_in_chat"), "{about}");
        client.cancel().await.unwrap();
        names.sort();
        names
    };
    let board = names(None).await;
    assert!(board.contains(&"propose_plan".into()) && !board.contains(&"start_plan".into()));

    let questions = ["ask_in_chat", "wait_for_chat_answer"];
    let mut chats = Vec::new();
    for agent in ["claude", "codex", "pi"] {
        let choice = AgentChoice::of(agent);
        let chat = dispatch::start_chat(&mut svc, &home, exe, &config, "api", &choice, &home, false, "hi").unwrap();
        chats.push(chat);
        let plan = svc.start_plan(&Actor::Human, "api", "goal", choice.clone()).unwrap().id;
        let mut talk =
            |owner| dispatch::start_talk(&mut svc, &home, exe, &config, owner, &choice, &home, "hi", false).unwrap();
        let talks = [(chat, true), (talk(SessionOwner::Task(card)), false), (talk(SessionOwner::Plan(plan)), false)];
        for (id, starts) in talks {
            let mut expected: Vec<String> = Vec::new();
            if agent != "claude" {
                expected.extend(questions.map(String::from));
            }
            if starts {
                expected.push("start_plan".into());
            }
            let kind = if agent == "pi" { Chat::Also(id) } else { Chat::Only(id) };
            if agent == "pi" {
                expected.extend(board.clone());
            }
            expected.sort();
            assert_eq!(names(Some(kind)).await, expected, "{agent}, start_plan: {starts}");
        }
    }

    let (talk, own) = (connect(Some(Chat::Only(chats[0]))).await, connect(None).await);
    let (e, out, data) = call_full(&talk, "start_plan", json!({"goal": "Add a login"})).await;
    let id = data["plan"].as_i64().unwrap();
    assert!(!e && out.starts_with(&format!("plan {id} started")) && out.contains("Settings → Agents"), "{out}");
    assert!(out.contains(data["instructions"].as_str().unwrap()) && out.contains("Add a login"), "{out}");
    let draft = json!({"plan": id, "tasks": [{"title": "one"}]});
    let (e, out, _) = call_full(&own, "propose_plan", draft).await;
    assert!(!e, "{out}");
    let (e, out, data) = call_full(&own, "get_plan", json!({"plan": id})).await;
    assert!(!e && data["goal"] == "Add a login", "{out}");
    let (e, out) = call(&talk, "start_plan", json!({"goal": "Again"})).await;
    assert!(e && out.contains(&format!("call propose_plan with plan {id}")), "{out}");
    talk.cancel().await.unwrap();
    own.cancel().await.unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_check_of_a_move_to_review_runs_in_the_sandbox() {
    if kartaro_core::platform::sandbox_ready().is_err() {
        return;
    }
    // Not in `/tmp`: the sandbox has its own.
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mcp-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for folder in ["home", "work"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    let db = root.join("home/kartaro.db");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "a".into(), ..Default::default() }).unwrap();
    let change = kartaro_core::SandboxChange { on: Some(true), ..Default::default() };
    svc.set_sandbox(&Actor::Human, "api", &change).unwrap();
    let out = root.join("out");
    let check = format!("if echo x > '{}'; then echo escaped; exit 1; fi; echo built > built", out.display());
    svc.set_check(
        &Actor::Human,
        "api",
        &[kartaro_core::CheckItem { command: check.to_string(), timeout_s: 30 }],
        kartaro_core::CheckMode::Sequential,
        kartaro_core::CheckOnFailure::Stop,
    )
    .unwrap();

    let server = KartaroMcp::new(db, root.join("work")).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let client =
        ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1")).serve(b).await.unwrap();
    let (e, text) = call(&client, "next_task", json!({"project": "api"})).await;
    assert!(!e, "{text}");
    let (e, text) = call(&client, "update_task", json!({"id": "api#1", "status": "review"})).await;
    assert!(!e, "{text}");
    assert!(!out.exists() && root.join("work/built").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn review_task_takes_the_run_of_a_parallel_reviewer() {
    let db = temp_db("review-run");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    let second = kartaro_core::Reviewer { name: "second".into(), ..Default::default() };
    let wf = Workflow {
        review,
        extra_reviewers: vec![kartaro_core::Reviewer { choice: AgentChoice::of("codex"), ..second }],
        review_order: kartaro_core::ReviewOrder::Parallel,
        concurrency: kartaro_core::Concurrency::Parallel,
        ..Default::default()
    };
    svc.set_workflow(&Actor::Human, "api", wf).unwrap();
    let new = NewTask { title: "Fix".into(), status: Some(Status::Review), ..Default::default() };
    svc.create_task(&Actor::Human, "api", new).unwrap();
    let mut runs = Vec::new();
    while let Some(c) = svc.run_candidates("api").unwrap().into_iter().find(|c| c.blocked.is_none()) {
        let run = svc.claim_run(&c, &kartaro_core::config::Config::default()).unwrap().unwrap();
        runs.push(run.id);
    }
    assert_eq!(runs.len(), 2);

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();

    let args = |run: Option<i64>| json!({"id": "api#1", "verdict": "approve", "comment": "ok", "run": run});
    let (e, out) = call(&client, "review_task", args(None)).await;
    assert!(e && out.contains("give `run`"), "{out}");
    let (e, out) = call(&client, "review_task", args(Some(999))).await;
    assert!(e && out.contains("is not a run of api#1"), "{out}");
    let (e, out) = call(&client, "review_task", args(Some(runs[1]))).await;
    assert!(!e && out.starts_with("api#1 [review]"), "{out}");
    svc.end_run(runs[1], "exit 0").unwrap();
    // The later reviewer ended. The task shows the earlier one: at work, then failed.
    let get = || call_full(&client, "get_task", json!({"id": "api#1"}));
    let (_, out, data) = get().await;
    assert!(out.contains("workflow: review by claude starting"), "{out}");
    assert_eq!(data["task"]["workflow"]["agent"], "claude");
    svc.end_run(runs[0], "exit 1").unwrap();
    let (_, out, data) = get().await;
    assert!(out.contains("workflow: review by claude failed"), "{out}");
    assert_eq!(data["task"]["workflow"]["state"], "failed");
}

/// A client of a server with the member `member`.
async fn member_client(db: &std::path::Path, member: Option<i64>) -> Client {
    let server = KartaroMcp::new(db.to_path_buf(), std::env::temp_dir()).unwrap().with_member(member);
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    info.serve(b).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_reads_and_changes_only_its_own_memory() {
    let db = temp_db("member");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let mut add = |name: &str| {
        let draft = MemberDraft { name: name.into(), choice: AgentChoice::of("claude"), ..Default::default() };
        svc.create_member(&Actor::Human, "api", draft).unwrap()
    };
    let (ana, bia) = (add("Ana"), add("Bia"));
    let foreign = svc.add_member_note(&Actor::Human, bia, "Not for Ana.").unwrap();

    let client = member_client(&db, Some(ana)).await;
    let (error, text) = call(&client, "my_memory", json!({})).await;
    assert!(!error && text == "your memory is empty", "{text}");
    let (error, text, data) = call_full(&client, "my_memory", json!({"add": "Tests are slow."})).await;
    let id = data["notes"][0]["id"].as_i64().unwrap();
    assert!(!error && text == format!("your memory:\n- [{id}] Tests are slow."), "{text}");
    let change = json!({"change": {"id": id, "note": "Tests are fast."}});
    let (error, _, data) = call_full(&client, "my_memory", change).await;
    assert!(!error && data["notes"] == json!([{"id": id, "note": "Tests are fast."}]), "{data}");

    for args in [json!({"delete": foreign}), json!({"change": {"id": foreign, "note": "x"}})] {
        let (error, text) = call(&client, "my_memory", args).await;
        assert!(error, "{text}");
    }
    let (error, text) = call(&client, "my_memory", json!({"add": "a", "delete": id})).await;
    assert!(error && text.contains("only one of"), "{text}");
    assert_eq!(svc.member_notes(bia).unwrap()[0].body, "Not for Ana.");

    let (error, _, data) = call_full(&client, "my_memory", json!({"delete": id})).await;
    assert!(!error && data["notes"] == json!([]), "{data}");
    // 8 KiB in total: the ninth note of 1000 characters does not go in.
    for n in 0..9 {
        let (error, text) = call(&client, "my_memory", json!({"add": format!("{n}{}", "x".repeat(999))})).await;
        assert_eq!(error, n == 8, "{n}: {text}");
    }
    assert_eq!(svc.member_notes(ana).unwrap().len(), 8);

    svc.archive_member(&Actor::Human, ana).unwrap();
    let (error, text) = call(&client, "my_memory", json!({})).await;
    assert!(error && text.contains("archived"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_active_member_the_tools_are_as_before() {
    let db = temp_db("no-member");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("claude"), ..Default::default() };
    let ana = svc.create_member(&Actor::Human, "api", draft).unwrap();
    let names = async |member| {
        let tools = member_client(&db, member).await.list_all_tools().await.unwrap();
        tools.iter().map(|t| serde_json::to_string(t).unwrap()).collect::<Vec<_>>()
    };
    let plain = names(None).await;
    assert!(!plain.iter().any(|t| t.contains("my_memory")));
    assert_eq!(names(Some(ana + 1)).await, plain);
    assert_eq!(names(Some(ana)).await.len(), plain.len() + 1);
    svc.archive_member(&Actor::Human, ana).unwrap();
    assert_eq!(names(Some(ana)).await, plain);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_draft_names_the_suggested_members() {
    let db = temp_db("plan-member");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("claude"), ..Default::default() };
    let ana = svc.create_member(&Actor::Human, "api", draft).unwrap();
    let plan = svc.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let client = member_client(&db, None).await;

    let bad = json!({"plan": plan, "tasks": [{"title": "A", "member": "Zed"}]});
    let (e, out) = call(&client, "propose_plan", bad).await;
    assert!(e && out.contains("The members are: Ana"), "{out}");
    let tasks = json!([{"title": "A", "member": "ana"}, {"title": "B"}]);
    assert!(!call(&client, "propose_plan", json!({"plan": plan, "tasks": tasks})).await.0);
    assert_eq!(svc.plan(plan).unwrap().items[0].member, Some(ana));
    let (_, out, data) = call_full(&client, "get_plan", json!({"plan": plan})).await;
    assert_eq!(out.matches("member:Ana").count(), 1, "{out}");
    assert_eq!(data["tasks"][0]["member"], "Ana");
    assert!(data["tasks"][1].get("member").is_none(), "{data}");
}

#[tokio::test]
async fn a_plan_draft_names_the_reviewers_of_each_task() {
    let db = temp_db("plan-reviewers");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("claude"), ..Default::default() };
    let ana = svc.create_member(&Actor::Human, "api", draft).unwrap();
    let plan = svc.start_plan(&Actor::Human, "api", "goal", AgentChoice::of("claude")).unwrap().id;
    let client = member_client(&db, None).await;

    let bad = json!({"plan": plan, "tasks": [{"title": "A", "reviewers": ["Zed"]}]});
    let (e, out) = call(&client, "propose_plan", bad).await;
    assert!(e && out.contains("The reviewers are: Reviewer, Ana"), "{out}");
    let tasks =
        json!([{"title": "A", "reviewers": ["ana", "reviewer"]}, {"title": "B", "reviewers": []}, {"title": "C"}]);
    assert!(!call(&client, "propose_plan", json!({"plan": plan, "tasks": tasks})).await.0);
    let all = CardReviewers { project: None, members: vec![ana] };
    assert_eq!(svc.plan(plan).unwrap().items[0].reviewers, Some(all));
    let (_, out, data) = call_full(&client, "get_plan", json!({"plan": plan})).await;
    assert!(out.contains("reviewers:Reviewer,Ana") && out.contains("reviewers:none"), "{out}");
    assert_eq!(data["tasks"][0]["reviewers"], json!(["Reviewer", "Ana"]));
    assert_eq!(data["tasks"][1]["reviewers"], json!([]));
    assert!(data["tasks"][2].get("reviewers").is_none(), "{data}");

    svc.archive_member(&Actor::Human, ana).unwrap();
    let (_, _, data) = call_full(&client, "get_plan", json!({"plan": plan})).await;
    assert_eq!(data["tasks"][0]["reviewers"], json!(["Reviewer"]));
}

/// The tools and the instructions of a server with `profile`.
async fn profile_server(
    db: &std::path::Path,
    profile: ToolProfile,
    chat: Option<Chat>,
    member: Option<i64>,
) -> (Vec<String>, String) {
    let server = KartaroMcp::new(db.to_path_buf(), std::env::temp_dir()).unwrap().with_profile(profile);
    let server = server.with_chat(chat).unwrap().with_member(member);
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
    let client = info.serve(b).await.unwrap();
    let mut names: Vec<String> =
        client.list_all_tools().await.unwrap().into_iter().map(|t| t.name.to_string()).collect();
    names.sort();
    let about = client.peer_info().unwrap().instructions.clone().unwrap_or_default();
    client.cancel().await.unwrap();
    (names, about)
}

/// The tools of `all` that `text` names and `names` does not have.
fn absent<'a>(all: &'a [String], names: &[String], text: &str) -> Vec<&'a String> {
    let words: Vec<&str> = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').collect();
    // `log` is also a word of the git commands, so only the tools with `_` and `focus` are certain.
    all.iter()
        .filter(|t| (t.contains('_') || *t == "focus") && words.contains(&t.as_str()) && !names.contains(t))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_gives_only_the_tools_of_its_moment() {
    use kartaro_core::prompts::PromptKind;
    let db = temp_db("profiles");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    let draft = MemberDraft { name: "Ana".into(), choice: AgentChoice::of("claude"), ..Default::default() };
    let ana = svc.create_member(&Actor::Human, "api", draft).unwrap();
    let (all, about) = profile_server(&db, ToolProfile::All, None, None).await;
    assert_eq!(all.len(), 19);
    assert!(about.contains("next_task") && about.contains("Call focus"), "{about}");

    let expected: [(ToolProfile, &[&str], &[PromptKind]); 4] = [
        (
            ToolProfile::Work,
            &[
                "ask_human",
                "get_plan",
                "get_task",
                "list_tasks",
                "log",
                "propose_plan_change",
                "remember",
                "update_task",
                "wait_for_decision",
                "wait_for_tasks",
            ],
            &[PromptKind::Task, PromptKind::Work, PromptKind::Changes, PromptKind::Resume],
        ),
        (
            ToolProfile::Review,
            &["ask_human", "get_task", "remember", "review_task", "wait_for_decision"],
            &[PromptKind::Review],
        ),
        (
            ToolProfile::Plan,
            &[
                "ask_human",
                "get_memory",
                "get_plan",
                "get_task",
                "list_tasks",
                "propose_plan",
                "propose_plan_change",
                "remember",
                "revise_draft",
                "wait_for_decision",
            ],
            &[PromptKind::Plan, PromptKind::PlanChanges, PromptKind::PlanContinue],
        ),
        (ToolProfile::DraftReview, &["get_memory", "get_plan", "review_plan"], &[PromptKind::DraftReview]),
    ];
    for (profile, tools, prompts) in expected {
        let (names, about) = profile_server(&db, profile, None, None).await;
        assert_eq!(names, tools, "{profile:?}");
        assert!(absent(&all, &names, &about).is_empty(), "{profile:?}: {about}");
        for kind in prompts {
            let wrong = absent(&all, &names, kind.builtin());
            assert!(wrong.is_empty(), "{kind:?}: {wrong:?}");
        }
        // The tools of a member come on top of each profile.
        let (with_member, _) = profile_server(&db, profile, None, Some(ana)).await;
        assert_eq!(with_member.len(), names.len() + 1, "{profile:?}");
    }
}

#[tokio::test]
async fn the_reviewer_and_the_planner_of_a_draft_send_their_results() {
    let db = temp_db("draft-review");
    let dir = db.parent().unwrap().join(format!("kartaro-draft-review-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(&dir)).unwrap();
    let mut config = kartaro_core::config::Config::default();
    let commands = kartaro_core::config::AgentCommands { headless: "exit 0 #{prompt}".into(), ..Default::default() };
    config.agent_commands.insert("claude".into(), commands);
    let defaults = kartaro_core::config::AgentDefaults { acp: false, ..Default::default() };
    config.agent_defaults.insert("claude".into(), defaults);
    let plan = svc.start_plan(&Actor::Human, "api", "Login", AgentChoice::of("claude")).unwrap().id;
    let reviewer = kartaro_core::CardReviewers { project: Some(vec![0]), members: vec![] };
    let settings = kartaro_core::DraftReviewSettings { reviewer, rounds: 2 };
    svc.set_draft_review(&Actor::Human, plan, Some(&settings)).unwrap();

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();
    let step = |svc: &mut Service| {
        let exe = if cfg!(windows) { "cmd" } else { "true" };
        kartaro_core::dispatch::Dispatcher::new(dir.clone(), exe.into(), false, None).tick(svc, &config);
    };

    let tasks = json!({"plan": plan, "tasks": [{"title": "Schema"}]});
    assert!(!call(&client, "propose_plan", tasks).await.0);
    step(&mut svc);
    let points = json!([{"card": 1, "comment": "Too large"}]);
    let args = json!({"plan": plan, "verdict": "changes", "comment": "Split it", "points": points});
    let (e, out) = call(&client, "review_plan", args).await;
    assert!(!e && out.contains("changes"), "{out}");
    let (_, out) = call(&client, "get_plan", json!({"plan": plan})).await;
    assert!(out.contains("Split it") && out.contains("Too large"), "{out}");
    step(&mut svc);
    let operations = json!([
        {"op": "change", "card": 1, "title": "Tables", "priority": "P1"},
        {"op": "create", "title": "Page", "waits_on": [1]},
    ]);
    let replies = json!([{"card": 1, "comment": "Done"}]);
    let args = json!({"plan": plan, "operations": operations, "replies": replies, "summary": "Two"});
    let (e, out) = call(&client, "revise_draft", args).await;
    assert!(!e && out.contains("2 tasks"), "{out}");

    // The planner asks and the human answers.
    let questions = json!([{"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]}]);
    for (args, text) in [
        (json!({"plan": plan, "id": "api#1", "questions": questions}), "not both"),
        (json!({"plan": plan, "run": 1, "questions": questions}), "run is for"),
    ] {
        let (e, out) = call(&client, "ask_human", args).await;
        assert!(e && out.contains(text), "{out}");
    }
    let (_, out) = call(&client, "ask_human", json!({"plan": plan, "questions": questions, "timeout_s": 1})).await;
    assert!(out.contains("wait_for_decision"), "{out}");
    svc.answer_plan(plan, &[Answer { selected: vec!["B".into()], other: None }]).unwrap();
    let (e, out) = call(&client, "wait_for_decision", json!({"plan": plan})).await;
    assert!(!e && out.contains('B'), "{out}");
}

/// A card with four code rounds. Round `n` is at the time `n * 100`, and each round has one review with a point.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_task_is_short_for_a_long_thread() {
    let db = temp_db("long-thread");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.link_repo("api", "path:/nowhere", Some(std::path::Path::new("/"))).unwrap();
    let review = Rule { enabled: true, ..Default::default() };
    svc.set_workflow(&Actor::Human, "api", Workflow { review, ..Default::default() }).unwrap();
    let (author, reviewer) = (Actor::Agent("claude".into()), Actor::Agent("reviewer".into()));
    let new = NewTask { title: "Fix".into(), description: "What to do".into(), ..Default::default() };
    svc.create_task(&Actor::Human, "api", new).unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    let patch =
        "diff --git a/a.rs b/a.rs\nnew file mode 100644\n--- /dev/null\n+++ b/a.rs\n@@ -0,0 +1 @@\n+fn a() {}\n";
    let mut run = 0;
    for n in 1..=4 {
        svc.update_task(&author, "api#1", TaskUpdate { status: Some(Status::Doing), ..Default::default() }).unwrap();
        svc.add_log(&author, "api#1", &format!("log {n}")).unwrap();
        let CodeChange::Round(snap) = round(Some("x\n"), None) else { panic!("not a round") };
        let code = Some(CodeChange::Round(CodeSnapshot { patch: Some(patch.into()), ..snap }));
        let comment = Some(format!("Work {n}\n\nThe details of the work {n}."));
        let up = TaskUpdate { status: Some(Status::Review), code, comment, ..Default::default() };
        svc.update_task(&author, "api#1", up).unwrap();
        let candidate = svc.run_candidates("api").unwrap().remove(0);
        run = svc.claim_run(&candidate, &kartaro_core::config::Config::default()).unwrap().unwrap().id;
        if n < 4 {
            let point = kartaro_core::ReviewPoint {
                file: "a.rs".into(),
                line: 1,
                end_line: None,
                severity: kartaro_core::Severity::Major,
                text: format!("Point {n}"),
            };
            svc.review_task(&reviewer, "api#1", Verdict::Changes, "wrong", Some(run), &[point]).unwrap();
            svc.end_run(run, "exit 0").unwrap();
        }
        // All the rows of this loop get the time of the round.
        for sql in [
            "UPDATE code_rounds SET created_at = ?1 * 100 WHERE round = ?1",
            "UPDATE comments SET created_at = ?1 * 100 WHERE created_at > 1000",
            "UPDATE work_log SET created_at = ?1 * 100 WHERE created_at > 1000",
        ] {
            conn.execute(sql, [n]).unwrap();
        }
    }
    conn.execute("UPDATE comments SET resolved_by = 'claude', resolved_at = 400 WHERE path IS NOT NULL", []).unwrap();
    let list = svc.task_detail("api#1").unwrap().comment_list;
    let id = |text: &str| list.iter().find(|c| c.body.starts_with(text)).unwrap().id;

    let server = KartaroMcp::new(db.clone(), std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("reviewer", "1"));
    let client = info.serve(b).await.unwrap();

    // The default: the comments before round 3 are short. The reviewer sees its last points complete.
    for args in [json!({"id": "api#1"}), json!({"id": "api#1", "run": run})] {
        let (e, out, data) = call_full(&client, "get_task", args).await;
        assert!(!e, "{out}");
        assert!(out.contains(": Work 1 The details of the work 1. (cut)"), "{out}");
        assert!(out.contains(" on a.rs:1 (round 2, major, resolved by claude): Point 2 (cut)"), "{out}");
        assert!(out.contains(" on a.rs:1 (round 3, major, resolved by claude):\n  > fn a() {}\n  Point 3"), "{out}");
        assert!(out.contains(": Work 3\n  \n  The details of the work 3."), "{out}");
        assert!(out.contains("\nLog:\n… 2 older lines\n- claude"), "{out}");
        let comments = data["task"]["comments"].as_array().unwrap();
        let by_id = |id: i64| comments.iter().find(|c| c["id"] == id).unwrap();
        assert_eq!(by_id(id("Work 1"))["body"], "Work 1 The details of the work 1.");
        let old = by_id(id("Point 2"));
        assert_eq!((&old["cut"], old["on"].get("code")), (&json!(true), None));
        let last = by_id(id("Point 3"));
        assert_eq!((last.get("cut"), &last["on"]["code"]), (None, &json!("fn a() {}")));
        assert_eq!((data["task"]["log"].as_array().unwrap().len(), &data["task"]["log_older"]), (2, &json!(2)));
        assert!(out.contains(data["task"]["message"].as_str().unwrap()), "{out}");
    }

    // The full text by ID.
    let ids = [id("Work 1"), id("Point 2")];
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "comments": ids})).await;
    assert!(!e, "{out}");
    assert!(
        out.contains(": Work 1\n  \n  The details of the work 1.") && out.contains("  > fn a() {}\n  Point 2"),
        "{out}"
    );
    assert!(!out.contains("What to do") && !out.contains("Work 3") && !out.contains("Log:"), "{out}");
    let got: Vec<i64> =
        data["task"]["comments"].as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()).collect();
    assert_eq!(got, ids);

    // Only what is new.
    let (e, out, data) = call_full(&client, "get_task", json!({"id": "api#1", "since": id("Point 3")})).await;
    assert!(!e, "{out}");
    assert!(out.contains("Work 4") && !out.contains("Work 3") && out.contains("What to do"), "{out}");
    assert_eq!(data["task"]["comments"].as_array().unwrap().len(), 1);
    assert!(out.contains(data["task"]["message"].as_str().unwrap()), "{out}");

    for (args, text) in [
        (json!({"id": "api#1", "comments": [999]}), "api#1 has no comment #999"),
        (json!({"id": "api#1", "comments": [1], "since": 1}), "send `since` or `comments`, not the two"),
    ] {
        let (e, out) = call(&client, "get_task", args).await;
        assert!(e && out.contains(text), "{out}");
    }
}

/// The tools of the coordinator are only in its conversation, and they do the work of the human.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_coordinator_decides_from_its_conversation() {
    use kartaro_core::config::{self, AgentCommands, Config};
    use kartaro_core::*;
    let root = std::env::temp_dir().join(format!("kartaro-mcp-coordinator-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(&repo).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.email=a@b.c", "-c", "user.name=a", "commit", "-q", "--allow-empty", "-m", "a"]);
    // `true` is the program of the conversation, so no agent starts.
    let program = platform::posix_program("true");
    let mut config = Config::default();
    let acp = program.to_string_lossy().into_owned();
    config.agent_commands.insert("claude".into(), AgentCommands { acp, ..Default::default() });
    config::save(&root, &config).unwrap();
    let db = root.join("kartaro.db");
    let mut svc = Service::open(&db).unwrap();
    let remote = format!("path:{}", repo.display());
    svc.create_project_with("api", "API", Some((&remote, Some(&repo))), &AutonomySetup::default()).unwrap();
    let allowed = AllowedModel { agent: "claude".into(), model: "sonnet".into(), effort: "low".into() };
    let settings =
        CoordinatorSettings { agent: AgentChoice::of("claude"), models: vec![allowed], ..Default::default() };
    let autonomy =
        AutonomySetup { mode: Autonomy::Automatic, author: "claude".into(), installed: vec!["claude".into()] };
    let setup = CoordinatorSetup { settings, autonomy, draft_reviewer: None, day_cost_cents: 0, day_tokens: 0 };
    svc.enable_coordinator(&Actor::Human, "api", setup).unwrap();
    let mut dispatcher = dispatch::Dispatcher::new(root.clone(), program.clone(), false, None);
    assert!(dispatcher.tick(&mut svc, &config).errors.is_empty());
    let chat = svc.coordinator_chat("api").unwrap().unwrap();
    let connect = async |chat| {
        let server = KartaroMcp::new(db.clone(), repo.clone()).unwrap().with_chat(chat).unwrap();
        let (a, b) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
        let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("claude", "1"));
        info.serve(b).await.unwrap()
    };
    let (own, talk) = (connect(None).await, connect(Some(Chat::Only(chat))).await);
    let own_tools = own.list_all_tools().await.unwrap();
    assert!(own_tools.iter().all(|t| t.name != "decide_plan"));
    assert!(talk.peer_info().unwrap().instructions.clone().unwrap().contains("You are the coordinator"));

    // The team, with the permitted models only.
    let (e, out, data) = call_full(&talk, "manage_member", json!({})).await;
    assert!(!e && out == "the team has no member\npermitted models:\n- claude sonnet (effort low)", "{out}");
    assert_eq!(data["models"].as_array().unwrap().len(), 1);
    let member = |model: &str| {
        let agent = json!({"command": "claude", "model": model, "effort": "low"});
        json!({"create": {"name": "Ana", "use_for": "code", "agent": agent, "reserve": agent}, "reason": "needed"})
    };
    let (e, out) = call(&talk, "manage_member", member("opus")).await;
    assert!(e && out.contains("permitted models"), "{out}");
    let (e, out, data) = call_full(&talk, "manage_member", member("sonnet")).await;
    let ana = data["member"].as_i64().unwrap();
    let line = format!("[{ana}] Ana: code (claude sonnet low), reserve claude sonnet low");
    assert!(!e && out.contains(&line), "{out}");
    assert_eq!(data["team"][0]["agent"], "claude sonnet low");
    let two = json!({"archive": ana, "create": member("sonnet")["create"], "reason": "x"});
    assert!(call(&talk, "manage_member", two).await.0);

    // A plan: the draft, the review, the decision and a proposal.
    let (_, _, data) = call_full(&talk, "start_plan", json!({"goal": "Add a login"})).await;
    let plan = data["plan"].as_i64().unwrap();
    let draft = json!({"plan": plan, "tasks": [{"title": "one", "member": "ana"}]});
    let (e, out, _) = call_full(&own, "propose_plan", draft).await;
    assert!(!e && out.ends_with("waits for its review"), "{out}");
    let decide = |revision: i64, decision: &str, change: bool| json!({"plan": plan, "revision": revision, "decision": decision, "change": change, "reason": "good"});
    let revision = svc.plan(plan).unwrap().revision;
    let (e, out) = call(&talk, "decide_plan", decide(revision, "approve", false)).await;
    assert!(e && out.contains("review"), "{out}");
    dispatcher.tick(&mut svc, &config);
    svc.review_plan(&Actor::Agent("claude".into()), plan, Verdict::Approve, "", &[]).unwrap();
    let (e, out) = call(&talk, "decide_plan", decide(revision, "refuse", false)).await;
    assert!(e && out.contains("propose_plan"), "{out}");
    let (e, out, data) = call_full(&talk, "decide_plan", decide(revision, "approve", false)).await;
    assert!(!e && out.starts_with(&format!("plan {plan} approved: api#1.")), "{out}");
    assert_eq!(data["task_count"], 1);
    let proposal = json!({"plan": plan, "reason": "more", "operations": [{"op": "create", "title": "two"}]});
    let (e, out, data) = call_full(&own, "propose_plan_change", proposal).await;
    assert!(!e && out.ends_with("waits for its reviewer"), "{out}");
    let mut settings = svc.project("api").unwrap().coordinator;
    settings.changes = ChangeApproval::All;
    settings.team = TeamPolicy::Suggest;
    svc.set_coordinator(&Actor::Human, "api", settings).unwrap();
    let revision = data["revision"].as_i64().unwrap();
    let (e, out) = call(&talk, "decide_plan", decide(revision, "refuse", true)).await;
    assert!(!e && out == format!("plan {plan} proposal {revision} refused"), "{out}");

    // A change of the team waits for the human.
    let archive = async |answer: &'static str| {
        let (mut svc, db) = (Service::open(&db).unwrap(), db.clone());
        let last = svc.last_question(chat).unwrap_or(0);
        let human = tokio::task::spawn_blocking(move || {
            while svc.last_question(chat).unwrap_or(0) == last {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let id = Service::open(&db).unwrap().last_question(chat).unwrap();
            svc.answer_question(id, &[Answer { selected: vec![answer.into()], ..Default::default() }]).unwrap();
        });
        let reply = call(&talk, "manage_member", json!({"archive": ana, "reason": "old"})).await;
        human.await.unwrap();
        reply
    };
    let (e, out) = archive("Do not change").await;
    assert!(e && out.contains("did not confirm"), "{out}");
    let (e, out) = archive("Confirm").await;
    assert!(!e && out.starts_with(&format!("member {ana} saved\nthe team has no member")), "{out}");

    // A question of a card, then a new start.
    let card = NewTask { title: "b".into(), ..Default::default() };
    let card = svc.create_task(&Actor::Human, "api", card).unwrap().reference;
    let doing = TaskUpdate { status: Some(Status::Doing), ..Default::default() };
    svc.update_task(&Actor::Agent("pi".into()), &card, doing).unwrap();
    let ask = Question { question: "Which color?".into(), ..Default::default() };
    svc.ask_human("pi", &card, &[ask]).unwrap();
    let answer = json!({"id": card, "answers": [{"other": "blue"}], "reason": "the goal says it"});
    let (e, out) = call(&talk, "answer_question", answer).await;
    assert!(!e && out.starts_with(&format!("{card} has your answer [")), "{out}");
    let steer = |action: &str| json!({"id": card, "action": action, "guidance": "use blue"});
    let (e, out) = call(&talk, "steer_task", steer("stop")).await;
    assert!(e && out.contains("no run that works"), "{out}");
    let unknown = json!({"id": card, "action": "retry", "guidance": "x", "member": "Bob"});
    assert!(call(&talk, "steer_task", unknown).await.1.contains("Bob"));
    for (action, text) in [("retry", "continues its conversation"), ("fresh", "a new conversation")] {
        let to = TaskUpdate { status: Some(Status::Todo), ..Default::default() };
        svc.update_task(&Actor::Human, &card, to).unwrap();
        let (e, out) = call(&talk, "steer_task", steer(action)).await;
        assert!(!e && out.contains(text), "{out}");
    }

    // The notes.
    let (_, out) = call(&talk, "coordinator_memory", json!({})).await;
    assert_eq!(out, "your memory is empty");
    let (e, out, data) = call_full(&talk, "coordinator_memory", json!({"add": "goal: login"})).await;
    let id = data["notes"][0]["id"].as_i64().unwrap();
    assert!(!e && out == format!("your memory:\n- [{id}] goal: login"), "{out}");
    let (_, out) = call(&talk, "coordinator_memory", json!({"change": {"id": id, "note": "done"}})).await;
    assert!(out.ends_with("done"), "{out}");
    let (_, out) = call(&talk, "coordinator_memory", json!({"add": "use tabs", "project": true})).await;
    assert!(out.starts_with("saved in the memory of the project"), "{out}");
    // `remember` waits for the human, but not in a server that knows the coordinator.
    let also = connect(Some(Chat::Also(chat))).await;
    let (_, out) = call(&also, "remember", json!({"project": "api", "note": "use LF"})).await;
    assert_eq!(out, "saved in the memory of api");
    also.cancel().await.unwrap();
    let (_, out) = call(&own, "remember", json!({"project": "api", "note": "use CRLF"})).await;
    assert_eq!(out, "the note waits for the human in api");
    for wrong in [json!({"delete": id, "project": true}), json!({"delete": id, "add": "x"})] {
        assert!(call(&talk, "coordinator_memory", wrong).await.0);
    }
    let (_, out) = call(&talk, "coordinator_memory", json!({"delete": id})).await;
    assert_eq!(out, "your memory is empty");

    // The switch of the human stops a server that works.
    let settings = CoordinatorSettings { on: false, ..svc.project("api").unwrap().coordinator };
    svc.set_coordinator(&Actor::Human, "api", settings).unwrap();
    let (e, out) = call(&talk, "steer_task", steer("retry")).await;
    assert!(e && out.contains("the autonomous mode is off"), "{out}");
    talk.cancel().await.unwrap();
    own.cancel().await.unwrap();
    let _ = std::fs::remove_dir_all(&root);
}
