//! Each tool of the server of an agent in a sandbox stays in its project (M-42). A new tool fails the
//! test until it has a line here.
//! Doc: none

use std::collections::BTreeSet;

use kartaro_core::acp::TalkTools;
use kartaro_core::{Actor, NewTask, Service};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use serde_json::{Value, json};

use super::*;

/// What a tool does with another project.
enum Case {
    /// Each call fails with the error of the limit.
    Refused(Vec<Value>),
    /// The call has no argument for another project. The text says why it is safe.
    Own(&'static str),
}

fn cases(plan: i64) -> Vec<(&'static str, Case)> {
    use Case::{Own, Refused};
    let question = json!([{"question": "Why?"}]);
    vec![
        ("next_task", Refused(vec![json!({"project": "web"})])),
        ("list_tasks", Refused(vec![json!({"project": "web"}), json!({"project": "*"})])),
        ("get_task", Refused(vec![json!({"id": "web#1"}), json!({"id": " WEB#1"}), json!({"id": "web#99"})])),
        ("remember", Refused(vec![json!({"project": "web", "note": "x"})])),
        ("get_memory", Refused(vec![json!({"project": "web"})])),
        (
            "create_task",
            Refused(vec![
                json!({"project": "web", "title": "x"}),
                json!({"title": "x", "waits_on": ["web#1"]}),
                json!({"title": "x", "parent": "web#1"}),
            ]),
        ),
        (
            "update_task",
            Refused(vec![
                json!({"id": "web#1", "comment": "x"}),
                json!({"id": "web#1", "status": "review", "code": {"none": true}}),
                json!({"id": "api#1", "waits_on": ["web#1"]}),
                json!({"id": "api#1", "parent": "web#1"}),
            ]),
        ),
        ("review_task", Refused(vec![json!({"id": "web#1", "verdict": "approve", "comment": "x"})])),
        ("propose_plan", Refused(vec![json!({"plan": plan, "tasks": [{"title": "x"}]})])),
        (
            "propose_plan_change",
            Refused(vec![json!({"plan": plan, "reason": "x", "operations": [
                {"op": "create", "title": "x"}
            ]})]),
        ),
        ("get_plan", Refused(vec![json!({"plan": plan})])),
        ("review_plan", Refused(vec![json!({"plan": plan, "verdict": "approve"})])),
        ("revise_draft", Refused(vec![json!({"plan": plan})])),
        ("log", Refused(vec![json!({"id": "web#1", "text": "x"})])),
        (
            "ask_human",
            Refused(vec![json!({"id": "web#1", "questions": question}), json!({"plan": plan, "questions": question})]),
        ),
        (
            "wait_for_decision",
            Refused(vec![json!({"id": "web#1", "timeout_s": 1}), json!({"plan": plan, "timeout_s": 1})]),
        ),
        ("wait_for_tasks", Refused(vec![json!({"ids": ["api#1", "web#1"], "timeout_s": 1})])),
        ("list_projects", Own("the test reads its reply")),
        ("focus", Own("`can_use` removes a card of another project")),
        ("ask_in_chat", Own("the conversation of the agent")),
        ("wait_for_chat_answer", Own("the conversation of the agent")),
        ("start_plan", Own("the project of the conversation of the agent")),
        ("decide_plan", Own("the project of the coordinator, checked by `authority`")),
        ("answer_question", Own("the project of the coordinator, checked by `authority`")),
        ("steer_task", Own("the project of the coordinator, checked by `authority`")),
        ("manage_member", Own("the project of the coordinator, checked by `authority`")),
        ("coordinator_memory", Own("the project of the coordinator, checked by `authority`")),
    ]
}

#[tokio::test]
async fn each_tool_stays_in_the_project_of_the_agent() {
    let root = std::env::temp_dir().join(format!("kartaro-scope-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let db = root.join("kartaro.db");
    let mut svc = Service::open(&db).unwrap();
    for key in ["api", "web"] {
        svc.create_project(key, key).unwrap();
        svc.create_task(&Actor::Human, key, NewTask { title: format!("{key} work"), ..Default::default() }).unwrap();
    }
    let plan = svc.start_plan(&Actor::Human, "web", "goal", kartaro_core::AgentChoice::of("claude")).unwrap().id;
    let before = svc.task_detail("web#1").unwrap();

    let server = KartaroMcp::new(db, root.clone()).unwrap().sandboxed(Some("api")).unwrap();
    let (a, b) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { server.serve(a).await.unwrap().waiting().await.unwrap() });
    let info = ClientConfig::new(ClientCapabilities::default(), Implementation::new("pi", "1"));
    let client = info.serve(b).await.unwrap();
    let call = async |tool: &str, args: Value| {
        let params = CallToolRequestParams::new(tool.to_string()).with_arguments(args.as_object().unwrap().clone());
        let result = client.call_tool(params).await.unwrap();
        let text: String = result.content.iter().filter_map(|c| c.as_text()).map(|t| t.text.clone()).collect();
        (result.is_error == Some(true), text)
    };

    let all =
        schema::talk_router(Some(Default::default()), TalkTools { questions: true, plan: true, coordinator: true })
            .list_all();
    let all: BTreeSet<String> = all.iter().map(|t| t.name.to_string()).collect();
    let cases = cases(plan);
    let covered: BTreeSet<String> = cases.iter().map(|(tool, _)| tool.to_string()).collect();
    assert_eq!(all, covered, "add the new tool to `cases`");

    for (tool, case) in cases {
        match case {
            Case::Refused(calls) => {
                for args in calls {
                    let (error, out) = call(tool, args.clone()).await;
                    assert!(error && out.contains("can only use the project api"), "{tool} {args}: {out}");
                }
            }
            Case::Own(why) => assert!(!why.is_empty()),
        }
    }
    let (error, out) = call("list_projects", json!({})).await;
    assert!(!error && out.starts_with("*api ") && !out.contains("web"), "{out}");
    // Without `project`, each call uses the project of the agent: the folder has no project.
    let (error, out) = call("list_tasks", json!({})).await;
    assert!(!error && out.contains("api#1") && !out.contains("web#1"), "{out}");
    let (error, out) = call("next_task", json!({})).await;
    assert!(!error && out.contains("api#1"), "{out}");

    let after = svc.task_detail("web#1").unwrap();
    assert_eq!((before.task.status, before.task.updated_at), (after.task.status, after.task.updated_at));
    assert!(after.comment_list.is_empty());
    assert_eq!(svc.list_tasks(None, "", None).unwrap().len(), 2);
    drop(client);
    let _ = std::fs::remove_dir_all(&root);
}
