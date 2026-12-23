//! The calls of the tools in the service log (A-29). The log is one for each process, so this test has its own file.

use kartaro_core::journal::{self, Level};
use kartaro_core::{Actor, NewTask, Service};
use kartaro_mcp::KartaroMcp;
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_call_has_a_line_without_the_text_of_the_card() {
    let home = std::env::temp_dir().join(format!("kartaro-mcp-journal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let db = home.join("kartaro.db");
    let mut svc = Service::open(&db).unwrap();
    svc.create_project("api", "API").unwrap();
    svc.create_task(&Actor::Human, "api", NewTask { title: "Secret".into(), ..Default::default() }).unwrap();
    journal::init(&home, "mcp", Level::Debug);

    let server = KartaroMcp::new(db, std::env::temp_dir()).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let client = info.serve(b).await.unwrap();
    for (tool, args) in [
        ("get_task", json!({"id": "api#1"})),
        ("list_tasks", json!({"project": "api", "query": "is:open"})),
        ("wait_for_tasks", json!({"ids": ["api#1"], "timeout_s": 1})),
        ("update_task", json!({"id": "api#1", "comment": "Secret"})),
        ("get_task", json!({"id": "api#9"})),
    ] {
        let Value::Object(map) = args else { unreachable!() };
        client.call_tool(CallToolRequestParams::new(tool).with_arguments(map)).await.unwrap();
    }
    // The arguments do not match the schema: the protocol can give an error, not a reply.
    let _ = client.call_tool(CallToolRequestParams::new("get_task")).await;

    let lines = journal::read_last(&home, Level::Debug, "mcp.", 100).unwrap();
    let calls: Vec<_> = lines.iter().rev().map(|e| (e.op.as_str(), e.reference.as_str(), e.level)).collect();
    assert_eq!(
        calls,
        [
            ("mcp.get_task", "api#1", Level::Debug),
            ("mcp.list_tasks", "api", Level::Debug),
            ("mcp.wait_for_tasks", "api#1", Level::Debug),
            ("mcp.update_task", "api#1", Level::Debug),
            ("mcp.get_task", "api#9", Level::Warn),
            ("mcp.get_task", "", Level::Warn),
        ]
    );
    assert!(lines[4].text.starts_with("test-agent query=is:open ("), "{}", lines[4].text);
    let text = std::fs::read_to_string(journal::path(&home)).unwrap();
    assert!(text.contains("task.updated") && !text.contains("Secret"), "{text}");
    let _ = std::fs::remove_dir_all(&home);
}
