//! The questions of an agent in ACP: a form (`elicitation/create`), or a permission request whose
//! options are the answers.
//! Doc: docs/business-rules.md

use serde_json::{Map, Value, json};

use crate::{AgentSession, Answer, Question, QuestionOption, SessionOwner, TalkQuestion};

/// The name of the MCP server that Kartaro gives to the agent of a conversation.
pub(crate) const SERVER: &str = "kartaro-chat";

/// How an agent asks the human in a conversation. Each agent has one way, so it does not see two equal tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asks {
    /// A form of ACP.
    Form,
    /// The tools of `kartaro mcp --talk <id>`, that ACP gives to the agent.
    Server,
    /// The same tools in the MCP server that the agent has in its settings. `KARTARO_TALK` shows them.
    Env,
    /// A permission request.
    Permission,
}

impl Asks {
    pub(crate) fn of(agent: &str) -> Self {
        match agent {
            "claude" => Self::Form,
            // `pi-acp` does not give the MCP servers to Pi.
            "pi" => Self::Env,
            "commandcode" => Self::Permission,
            // The form of Codex does not wait: its turn ends before the answer.
            _ => Self::Server,
        }
    }
}

/// The tools of the MCP server of one conversation. Each operation has one tool, so an agent that asks in
/// a different way does not get the question tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TalkTools {
    /// `ask_in_chat` and `wait_for_chat_answer`.
    pub questions: bool,
    /// `start_plan`, only in a conversation of a project. The other agents have a task or a plan already.
    pub plan: bool,
    /// The tools that decide in place of the human (M-43). The board knows the coordinator, not the session.
    pub coordinator: bool,
}

impl TalkTools {
    pub fn of(s: &AgentSession) -> Self {
        Self {
            questions: matches!(Asks::of(&s.agent), Asks::Server | Asks::Env),
            plan: matches!(s.owner, SessionOwner::Chat(_)),
            coordinator: false,
        }
    }

    /// `true` when ACP gives the server to the agent. Pi has the tools in the server of its settings.
    pub(super) fn needs_server(self, asks: Asks) -> bool {
        asks != Asks::Env && (self.questions || self.plan)
    }
}

/// How the answers go back into the fields of the form.
#[derive(Debug, PartialEq)]
pub(super) struct Form(Vec<Field>);

#[derive(Debug, PartialEq)]
struct Field {
    name: String,
    kind: Kind,
    /// The label and the value of each option.
    options: Vec<(String, Value)>,
    /// The text field for an answer that is not an option.
    other: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    One,
    Many,
    Text,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_string()
}

/// The label of a value with no title. The value can be a number.
fn value_label(value: &Value) -> String {
    if value.is_string() { text(value) } else { value.to_string() }
}

/// The options of a field, with their descriptions.
fn options(schema: &Value) -> Vec<(QuestionOption, Value)> {
    let titled = schema["oneOf"].as_array().or(schema["anyOf"].as_array());
    if let Some(list) = titled {
        let option = |o: &Value| {
            let value = o["const"].clone();
            let label = Some(text(&o["title"])).filter(|t| !t.is_empty()).unwrap_or_else(|| value_label(&value));
            (QuestionOption { label, description: text(&o["description"]) }, value)
        };
        return list.iter().map(option).collect();
    }
    let plain = |v: &Value| (QuestionOption { label: value_label(v), description: String::new() }, v.clone());
    schema["enum"].as_array().map(|list| list.iter().map(plain).collect()).unwrap_or_default()
}

/// Reads the parameters of `elicitation/create`. The error tells why Kartaro cannot show the form.
pub(super) fn read(params: &Value) -> Result<(TalkQuestion, Form), String> {
    if params["mode"].as_str().is_some_and(|m| m != "form") {
        return Err(format!("Kartaro cannot show the mode {}", params["mode"]));
    }
    let fields = params["requestedSchema"]["properties"].as_object().ok_or("the form has no fields")?;
    let message = text(&params["message"]);
    let mut ask = TalkQuestion::default();
    let mut form: Vec<Field> = Vec::new();
    for (name, schema) in fields {
        // A text field after a choice is its "Other" answer, not one more question.
        let custom = name.strip_suffix("_custom");
        if let Some(owner) = custom.and_then(|n| form.iter().position(|f| f.name == n)) {
            form[owner].other = Some(name.clone());
            ask.other[owner] = true;
            continue;
        }
        let (kind, choices) = match schema["type"].as_str() {
            Some("array") => (Kind::Many, options(&schema["items"])),
            Some("boolean") => {
                let option = |label: &str, value: bool| {
                    (QuestionOption { label: label.into(), description: String::new() }, value.into())
                };
                (Kind::One, vec![option("Yes", true), option("No", false)])
            }
            Some("string") => {
                let choices = options(schema);
                (if choices.is_empty() { Kind::Text } else { Kind::One }, choices)
            }
            other => return Err(format!("Kartaro cannot show the field {name} of type {}", other.unwrap_or("none"))),
        };
        if kind == Kind::Many && choices.is_empty() {
            return Err(format!("the field {name} has no options"));
        }
        let (title, description) = (text(&schema["title"]), text(&schema["description"]));
        let (header, question) = if description.is_empty() { (String::new(), title) } else { (title, description) };
        let (known, values): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        let labels = known.iter().map(|o: &QuestionOption| o.label.clone());
        form.push(Field { name: name.clone(), kind, options: labels.zip(values).collect(), other: None });
        ask.other.push(kind == Kind::Text);
        let question = if question.is_empty() { name.clone() } else { question };
        ask.questions.push(Question { header, question, options: known, multi_select: kind == Kind::Many });
    }
    match ask.questions.as_mut_slice() {
        [] => return Err("the form has no fields".into()),
        // The message is the question, and the title of the field is its label.
        [one] if !message.is_empty() => {
            if one.header.is_empty() {
                one.header = std::mem::take(&mut one.question);
                one.question = message;
            } else {
                ask.message = message;
            }
        }
        _ => ask.message = message,
    }
    Ok((ask, Form(form)))
}

impl Form {
    /// The result of `elicitation/create` for the answers of the human.
    pub(super) fn result(&self, answers: &[Answer]) -> Value {
        let mut content = Map::new();
        for (field, answer) in self.0.iter().zip(answers) {
            let value = |label: &String| field.options.iter().find(|(l, _)| l == label).map(|(_, v)| v.clone());
            let mut values = answer.selected.iter().filter_map(value);
            match field.kind {
                Kind::Many => {
                    content.insert(field.name.clone(), values.collect());
                }
                Kind::One => content.extend(values.next().map(|v| (field.name.clone(), v))),
                Kind::Text => content.extend(answer.other.clone().map(|t| (field.name.clone(), t.into()))),
            }
            if let (Some(name), Some(other)) = (&field.other, &answer.other) {
                content.insert(name.clone(), other.clone().into());
            }
        }
        json!({"action": "accept", "content": content})
    }
}

/// The option of Cursor CLI to skip a question. Only its questions have it.
const SKIP: &str = "__ask_question_skip__";

/// The question in a permission request: two or more options, and each one permits one time.
/// The human skips a question with the form, so `SKIP` is not an answer.
pub(super) fn choice(params: &Value) -> Option<TalkQuestion> {
    let all = params["options"].as_array().filter(|l| l.len() > 1)?;
    let list: Vec<&Value> = all.iter().filter(|o| o["optionId"] != SKIP).collect();
    if list.is_empty() || !list.iter().all(|o| o["kind"] == "allow_once") {
        return None;
    }
    let call = &params["toolCall"];
    let question = [&call["rawInput"]["question"], &call["title"]].into_iter().map(text).find(|t| !t.is_empty());
    let options = list.iter().map(|o| QuestionOption { label: text(&o["name"]), description: String::new() });
    let question = Question {
        header: String::new(),
        question: question.unwrap_or_else(|| "Select an option".into()),
        options: options.collect(),
        multi_select: false,
    };
    Some(TalkQuestion { message: String::new(), questions: vec![question], other: vec![false] })
}

/// The ID of the selected option of a permission request with a question.
pub(super) fn chosen(params: &Value, answers: &[Answer]) -> Option<String> {
    let label = answers.first()?.selected.first()?;
    let option = params["options"].as_array()?.iter().find(|o| text(&o["name"]) == *label)?;
    option["optionId"].as_str().map(str::to_string)
}

/// The ID of the option that skips the question, if the agent has one.
pub(super) fn skip(params: &Value) -> Option<String> {
    params["options"].as_array()?.iter().any(|o| o["optionId"] == SKIP).then(|| SKIP.to_string())
}

/// `true` for the permission to call a tool of the conversation server of Kartaro. The human sees the
/// question itself, and approves the plan itself.
/// The agent writes the input, so a call that says that it runs a command or changes a file does not get this permission.
pub(super) fn own_tool(params: &Value) -> bool {
    let call = &params["toolCall"];
    let input = &call["rawInput"];
    let acts = matches!(call["kind"].as_str(), Some("execute" | "edit" | "delete" | "move" | "fetch"))
        || ["command", "CommandLine"].iter().any(|key| !input[*key].is_null());
    // `claude-agent-acp` writes the name of the server in `_meta`.
    let claude = &call["_meta"]["claudeCode"]["mcpServer"]["name"];
    // Grok writes `<server>__<tool>`.
    let grok = input["variant"] == "MCPTool"
        && input["tool_name"].as_str().and_then(|n| n.strip_prefix(SERVER)).is_some_and(|n| n.starts_with("__"));
    // Cursor CLI gives no input. Its title is `<server>-<tool>: <tool>`.
    let cursor = input.is_null()
        && call["kind"] == "other"
        && call["title"]
            .as_str()
            .and_then(|t| t.strip_prefix(SERVER)?.strip_prefix('-')?.split_once(": "))
            .is_some_and(|(name, tool)| name == tool);
    (input["ServerName"] == SERVER || *claude == SERVER || grok || cursor) && !acts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(selected: &[&str], other: Option<&str>) -> Answer {
        Answer { selected: selected.iter().map(|s| s.to_string()).collect(), other: other.map(str::to_string) }
    }

    #[test]
    fn a_form_of_claude_has_an_other_answer() {
        let params = json!({"mode": "form", "message": "Which color?", "requestedSchema": {"properties": {
            "question_0": {"type": "string", "title": "Color", "oneOf": [
                {"const": "Red", "title": "Red", "description": "warm"}, {"const": "Blue", "title": "Blue"}]},
            "question_0_custom": {"type": "string", "title": "Other"}}}});
        let (ask, form) = read(&params).unwrap();
        let q = &ask.questions[0];
        assert_eq!((ask.questions.len(), q.header.as_str(), q.question.as_str()), (1, "Color", "Which color?"));
        assert_eq!((q.options[0].description.as_str(), &ask.other), ("warm", &vec![true]));
        let content = |a: Answer| form.result(&[a])["content"].clone();
        assert_eq!(content(answer(&["Blue"], None)), json!({"question_0": "Blue"}));
        assert_eq!(content(answer(&[], Some("Green"))), json!({"question_0_custom": "Green"}));
    }

    #[test]
    fn a_form_has_all_the_field_types() {
        let params = json!({"message": "Setup", "requestedSchema": {"properties": {
            "tools": {"type": "array", "title": "Tools", "description": "Which tools?",
                "items": {"anyOf": [{"const": 1, "title": "A"}, {"const": 2, "title": "B"}]}},
            "size": {"type": "string", "enum": ["s", "m"]},
            "name": {"type": "string", "title": "Name"},
            "sure": {"type": "boolean", "title": "Sure?"}}}});
        let (ask, form) = read(&params).unwrap();
        assert_eq!((ask.message.as_str(), &ask.other), ("Setup", &vec![false, false, true, false]));
        assert!(ask.questions[0].multi_select && ask.questions[1].question == "size");
        let answers = [answer(&["A", "B"], None), answer(&["m"], None), answer(&[], Some("x")), answer(&["No"], None)];
        let content = json!({"tools": [1, 2], "size": "m", "name": "x", "sure": false});
        assert_eq!(form.result(&answers), json!({"action": "accept", "content": content}));
    }

    #[test]
    fn a_number_with_no_title_is_its_own_label() {
        let params = json!({"message": "a", "requestedSchema": {"properties": {
            "n": {"type": "array", "items": {"anyOf": [{"const": 1}, {"const": 2}]}}}}});
        let (ask, form) = read(&params).unwrap();
        assert_eq!(ask.questions[0].options[1].label, "2");
        assert_eq!(form.result(&[answer(&["2"], None)])["content"], json!({"n": [2]}));
    }

    #[test]
    fn a_form_that_kartaro_cannot_show_is_an_error() {
        let fields = |f: Value| read(&json!({"message": "a", "requestedSchema": {"properties": f}}));
        assert!(fields(json!({"n": {"type": "integer"}})).unwrap_err().contains("type integer"));
        assert!(fields(json!({"n": {"type": "array"}})).is_err());
        assert!(fields(json!({})).is_err());
        assert!(read(&json!({"mode": "url", "url": "x"})).is_err());
    }

    #[test]
    fn only_a_question_tool_is_an_own_tool() {
        let own = |call: Value| own_tool(&json!({"toolCall": call}));
        assert!(own(json!({"rawInput": {"ServerName": SERVER}})));
        assert!(own(json!({"kind": "other", "rawInput": {"ServerName": SERVER}})));
        let claude =
            |name: &str| json!({"_meta": {"claudeCode": {"mcpServer": {"name": name}}}, "rawInput": {"goal": "a"}});
        assert!(own(claude(SERVER)) && !own(claude("other")));
        assert!(!own(json!({"rawInput": {"ServerName": "other"}})));
        assert!(!own(json!({"kind": "execute", "rawInput": {"ServerName": SERVER}})));
        assert!(!own(json!({"rawInput": {"ServerName": SERVER, "CommandLine": "ls"}})));
        let grok = |name: &str| json!({"kind": "other", "rawInput": {"variant": "MCPTool", "tool_name": name}});
        assert!(own(grok("kartaro-chat__ask_in_chat")));
        assert!(!own(grok("kartaro-chat2__ask")) && !own(grok("other__kartaro-chat__ask")));
        let cursor = |kind: &str, title: &str| json!({"kind": kind, "title": title});
        assert!(own(cursor("other", "kartaro-chat-ask_in_chat: ask_in_chat")));
        assert!(!own(cursor("execute", "kartaro-chat-ask_in_chat: ask_in_chat")));
        assert!(!own(cursor("other", "kartaro-chat-ask_in_chat: rm")));
        assert!(!own(cursor("other", "other-ask_in_chat: ask_in_chat")));
    }

    #[test]
    fn a_permission_with_only_allow_options_is_a_question() {
        let options = |kinds: [&str; 2]| {
            let list = kinds.iter().enumerate();
            let list = list.map(|(n, k)| json!({"optionId": format!("o{n}"), "name": format!("N{n}"), "kind": k}));
            json!({"toolCall": {"title": "Pick"}, "options": list.collect::<Vec<_>>()})
        };
        let params = options(["allow_once", "allow_once"]);
        assert_eq!(choice(&params).unwrap().questions[0].question, "Pick");
        assert_eq!(chosen(&params, &[answer(&["N1"], None)]).as_deref(), Some("o1"));
        assert_eq!(chosen(&params, &[]), None);
        assert_eq!(choice(&options(["allow_once", "reject_once"])), None);
        assert_eq!(skip(&params), None);
        // Cursor CLI adds an option that skips the question.
        let mut cursor = params;
        let option = json!({"optionId": SKIP, "name": "Skip", "kind": "reject_once"});
        cursor["options"].as_array_mut().unwrap().push(option);
        let labels: Vec<_> = choice(&cursor).unwrap().questions[0].options.iter().map(|o| o.label.clone()).collect();
        assert_eq!(labels, ["N0", "N1"]);
        assert_eq!(skip(&cursor).as_deref(), Some(SKIP));
    }
}
