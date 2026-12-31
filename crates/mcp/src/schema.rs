//! Small tool schemas. A client sends them to the model in each session.
//! Doc: docs/mcp/tools.md

use std::sync::{Arc, LazyLock};

use kartaro_core::ToolProfile;
use kartaro_core::acp::TalkTools;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::JsonObject;
use serde_json::Value;

use crate::KartaroMcp;

/// A longer text limit is not in the schema. The core still checks it.
const MAX_SHOWN_CHARS: u64 = 1000;

/// The tools of each profile with their small schemas, in the order of `ToolProfile`.
static ROUTERS: LazyLock<[ToolRouter<KartaroMcp>; 5]> =
    LazyLock::new(|| ToolProfile::VALUES.map(|profile| small_tools(board_router(profile))));

/// The tools of the board of `profile`, with their small schemas.
pub fn router(profile: ToolProfile) -> &'static ToolRouter<KartaroMcp> {
    &ROUTERS[profile as usize]
}

/// The names of the tools of the board of `profile`; `None`: all of them.
// The profiles select the tools and the instructions of the server.
fn names(profile: ToolProfile) -> Option<&'static [&'static str]> {
    Some(match profile {
        ToolProfile::All => return None,
        ToolProfile::Work => &[
            "get_task",
            "update_task",
            "log",
            "ask_human",
            "wait_for_decision",
            "remember",
            "propose_plan_change",
            "get_plan",
            "list_tasks",
            "wait_for_tasks",
        ],
        ToolProfile::Review => &["get_task", "review_task", "ask_human", "wait_for_decision", "remember"],
        ToolProfile::Plan => &[
            "get_memory",
            "get_plan",
            "propose_plan",
            "propose_plan_change",
            "revise_draft",
            "ask_human",
            "wait_for_decision",
            "list_tasks",
            "get_task",
            "remember",
        ],
        ToolProfile::DraftReview => &["get_memory", "get_plan", "review_plan"],
    })
}

fn board_router(profile: ToolProfile) -> ToolRouter<KartaroMcp> {
    let mut router = KartaroMcp::tool_router();
    if let Some(names) = names(profile) {
        router.map.retain(|name, _| names.contains(&name.as_ref()));
    }
    router
}

/// The tools of a conversation, with the tools of the board when `board` has a profile.
// Without `question`, the wait uses the last question of the conversation.
pub fn talk_router(board: Option<ToolProfile>, tools: TalkTools) -> ToolRouter<KartaroMcp> {
    let mut router = board.map_or_else(ToolRouter::new, board_router);
    if tools.questions {
        router += KartaroMcp::chat_router();
    }
    if tools.plan {
        router += KartaroMcp::plan_router();
    }
    if tools.coordinator {
        router += KartaroMcp::coordinator_router();
    }
    small_tools(router)
}

/// `tools` with `my_memory`, for a member of a team.
pub fn with_member_tools(mut tools: ToolRouter<KartaroMcp>) -> ToolRouter<KartaroMcp> {
    tools += small_tools(KartaroMcp::member_router());
    tools
}

fn small_tools(mut router: ToolRouter<KartaroMcp>) -> ToolRouter<KartaroMcp> {
    for route in router.map.values_mut() {
        let tool = &mut route.attr;
        small_root(Arc::make_mut(&mut tool.input_schema));
        if let Some(output) = &mut tool.output_schema {
            small_root(Arc::make_mut(output));
        }
    }
    router
}

fn small_root(root: &mut JsonObject) {
    root.remove("$schema");
    if let Some(Value::Object(defs)) = root.get_mut("$defs") {
        // The field that uses the type describes it.
        for def in defs.values_mut().filter_map(Value::as_object_mut) {
            def.remove("description");
            small(def);
        }
    }
    small(root);
}

/// Removes what does not help the model: number formats, defaults, long text limits, and `null` for a
/// field that is optional. The server still accepts `null`.
fn small(schema: &mut JsonObject) {
    schema.remove("format");
    schema.remove("default");
    if schema.get("maxLength").and_then(Value::as_u64).is_some_and(|max| max > MAX_SHOWN_CHARS) {
        schema.remove("maxLength");
    }
    if let Some(Value::Array(types)) = schema.get_mut("type") {
        types.retain(|t| t != "null");
        if let [one] = types.as_slice() {
            let one = one.clone();
            schema.insert("type".into(), one);
        }
    }
    if let Some(Value::Array(mut any)) = schema.remove("anyOf") {
        any.retain(|s| s["type"] != "null");
        match any.as_mut_slice() {
            [Value::Object(one)] => schema.append(one),
            _ => {
                schema.insert("anyOf".into(), Value::Array(any));
            }
        }
    }
    if let Some(Value::Object(fields)) = schema.get_mut("properties") {
        fields.values_mut().filter_map(Value::as_object_mut).for_each(small);
    }
    if let Some(Value::Object(items)) = schema.get_mut("items") {
        small(items);
    }
    if let Some(Value::Array(choices)) = schema.get_mut("oneOf") {
        choices.iter_mut().filter_map(Value::as_object_mut).for_each(small);
    }
}
