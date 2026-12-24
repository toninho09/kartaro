//! The content of an ACP conversation (P-80): the lines of its event file become the items of the view.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use kartaro_core::{Answer, Question};
use serde_json::Value;

/// The longest text of a tool call that the view keeps.
const MAX_TEXT: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    User(String),
    Agent(String),
    Thought(String),
    Tool(Tool),
    /// The steps of the agent: the text and the status.
    Plan(Vec<(String, String)>),
    /// The end of a turn that is not normal, or an error.
    Note(String),
    /// A question of the agent with its answers (P-83).
    Question {
        state: String,
        questions: Vec<Question>,
        answers: Vec<Answer>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Tool {
    pub id: String,
    pub title: String,
    pub status: String,
    pub input: String,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Text(String),
    Diff { path: String, lines: Vec<(char, String)> },
}

/// The items of a conversation, in the order of the file.
#[derive(Default)]
pub(super) struct Log {
    pub items: Vec<Item>,
    /// The tokens in the context and its size.
    pub context: Option<(i64, i64)>,
    /// The place of each tool call in `items`, by its ID.
    tools: HashMap<String, usize>,
}

impl Log {
    /// Adds one event. Returns the item that is new or changed.
    pub fn apply(&mut self, event: &Value) -> Option<usize> {
        let text = || event["text"].as_str().unwrap_or_default().to_string();
        match event["kind"].as_str()? {
            "user" => self.push(Item::User(text())),
            "error" => self.push(Item::Note(text())),
            "turn" => match event["reason"].as_str()? {
                "end_turn" => None,
                "cancelled" => self.push(Item::Note("You stopped the turn.".into())),
                reason => self.push(Item::Note(format!("The turn ended: {}.", reason.replace('_', " ")))),
            },
            "question" => {
                let questions = serde_json::from_value(event["questions"].clone()).ok()?;
                let answers = serde_json::from_value(event["answers"].clone()).unwrap_or_default();
                let state = event["state"].as_str().unwrap_or_default().to_string();
                self.push(Item::Question { state, questions, answers })
            }
            "update" => self.update(&event["update"]),
            _ => None,
        }
    }

    fn push(&mut self, item: Item) -> Option<usize> {
        self.items.push(item);
        Some(self.items.len() - 1)
    }

    fn update(&mut self, update: &Value) -> Option<usize> {
        match update["sessionUpdate"].as_str()? {
            "agent_message_chunk" => {
                let text = block_text(&update["content"])?;
                if let Some(Item::Agent(last)) = self.items.last_mut() {
                    last.push_str(&text);
                    return Some(self.items.len() - 1);
                }
                self.push(Item::Agent(text))
            }
            "agent_thought_chunk" => {
                let text = block_text(&update["content"])?;
                if let Some(Item::Thought(last)) = self.items.last_mut() {
                    last.push_str(&text);
                    return Some(self.items.len() - 1);
                }
                self.push(Item::Thought(text))
            }
            "tool_call" | "tool_call_update" => {
                let id = update["toolCallId"].as_str()?;
                let at = match self.tools.get(id) {
                    Some(at) => *at,
                    None => {
                        let at = self.push(Item::Tool(Tool { id: id.into(), ..Tool::default() }))?;
                        self.tools.insert(id.into(), at);
                        at
                    }
                };
                if let Item::Tool(tool) = &mut self.items[at] {
                    tool.change(update);
                }
                Some(at)
            }
            "plan" => {
                let text = |e: &Value, key: &str| e[key].as_str().unwrap_or_default().to_string();
                let steps =
                    update["entries"].as_array()?.iter().map(|e| (text(e, "content"), text(e, "status"))).collect();
                // The agent sends the full plan again at each change.
                match self.items.iter().rposition(|i| matches!(i, Item::Plan(_))) {
                    Some(at) => {
                        self.items[at] = Item::Plan(steps);
                        Some(at)
                    }
                    None => self.push(Item::Plan(steps)),
                }
            }
            "usage_update" => {
                self.context = Some((update["used"].as_i64()?, update["size"].as_i64()?));
                None
            }
            _ => None,
        }
    }
}

impl Tool {
    /// The tool call of a permission request or of an update. A field that is not there does not change.
    pub fn change(&mut self, update: &Value) {
        if let Some(title) = update["title"].as_str() {
            self.title = title.into();
        }
        if let Some(status) = update["status"].as_str() {
            self.status = status.into();
        }
        if let Some(input) = update["rawInput"].as_object().filter(|o| !o.is_empty()) {
            self.input = input_text(input);
        }
        if let Some(content) = update["content"].as_array() {
            self.parts = content.iter().filter_map(part).collect();
        }
    }
}

/// The command of a shell tool, else all the arguments.
fn input_text(input: &serde_json::Map<String, Value>) -> String {
    let command = ["command", "cmd", "CommandLine"].iter().find_map(|k| input.get(*k)?.as_str());
    match command {
        Some(command) => short(command),
        None => short(&serde_json::to_string_pretty(input).unwrap_or_default()),
    }
}

fn part(content: &Value) -> Option<Part> {
    match content["type"].as_str()? {
        "content" => block_text(&content["content"]).map(|t| Part::Text(short(&t))),
        "diff" => Some(Part::Diff {
            path: content["path"].as_str().unwrap_or_default().into(),
            lines: diff(content["oldText"].as_str().unwrap_or_default(), content["newText"].as_str()?),
        }),
        _ => None,
    }
}

/// The text of a content block. Other blocks show their type.
fn block_text(block: &Value) -> Option<String> {
    match block["type"].as_str()? {
        "text" => block["text"].as_str().map(str::to_string),
        "resource_link" => block["uri"].as_str().map(str::to_string),
        other => Some(format!("[{other}]")),
    }
}

fn short(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// The changed lines between the equal start and the equal end, with 2 lines around them.
fn diff(old: &str, new: &str) -> Vec<(char, String)> {
    const AROUND: usize = 2;
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let mark = |mark: char, lines: &[&str]| lines.iter().map(|l| (mark, l.to_string())).collect::<Vec<_>>();
    let after = old.len() - end;
    [
        mark(' ', &old[start.saturating_sub(AROUND)..start]),
        mark('-', &old[start..after]),
        mark('+', &new[start..new.len() - end]),
        mark(' ', &old[after..old.len().min(after + AROUND)]),
    ]
    .concat()
}

/// The complete lines of the file after `offset`, and the offset of the next read.
pub(super) fn read_from(path: &Path, offset: u64) -> std::io::Result<(Vec<Value>, u64)> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    // The process can be in the middle of a line.
    let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let events = bytes[..end].split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect();
    Ok((events, offset + end as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn log(updates: &[Value]) -> Log {
        let mut log = Log::default();
        for update in updates {
            log.apply(&json!({"kind": "update", "update": update}));
        }
        log
    }

    #[test]
    fn chunks_of_one_message_become_one_item() {
        let chunk = |kind: &str, text: &str| json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}});
        let log = log(&[
            chunk("agent_thought_chunk", "Hm"),
            chunk("agent_message_chunk", "Hel"),
            chunk("agent_message_chunk", "lo"),
        ]);
        assert_eq!(log.items, [Item::Thought("Hm".into()), Item::Agent("Hello".into())]);
    }

    #[test]
    fn an_update_changes_only_its_fields_of_the_tool_call() {
        let log = log(&[
            json!({"sessionUpdate": "tool_call", "toolCallId": "a", "title": "Run", "status": "pending", "rawInput": {"command": "ls"}}),
            json!({"sessionUpdate": "tool_call", "toolCallId": "b", "title": "Read"}),
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "a", "status": "completed",
                "content": [{"type": "content", "content": {"type": "text", "text": "ok"}}]}),
        ]);
        let Item::Tool(tool) = &log.items[0] else { panic!("not a tool") };
        assert_eq!((tool.title.as_str(), tool.status.as_str(), tool.input.as_str()), ("Run", "completed", "ls"));
        assert_eq!(tool.parts, [Part::Text("ok".into())]);
        assert_eq!(log.items.len(), 2);
    }

    #[test]
    fn a_new_plan_replaces_the_old_one() {
        let plan = |status: &str| json!({"sessionUpdate": "plan", "entries": [{"content": "Test", "status": status}]});
        let log = log(&[plan("pending"), plan("completed")]);
        assert_eq!(log.items, [Item::Plan(vec![("Test".into(), "completed".into())])]);
    }

    #[test]
    fn only_an_abnormal_end_of_a_turn_shows() {
        let mut log = Log::default();
        assert_eq!(log.apply(&json!({"kind": "turn", "reason": "end_turn"})), None);
        log.apply(&json!({"kind": "turn", "reason": "max_tokens"}));
        assert_eq!(log.items, [Item::Note("The turn ended: max tokens.".into())]);
    }

    #[test]
    fn a_question_keeps_its_answer() {
        let mut log = Log::default();
        let question = json!({"question": "Which?", "options": [{"label": "A"}]});
        log.apply(&json!({"kind": "question", "state": "answered", "questions": [question],
            "answers": [{"selected": ["A"]}]}));
        let [Item::Question { state, questions, answers }] = log.items.as_slice() else { panic!("{:?}", log.items) };
        assert_eq!((state.as_str(), questions.len(), &answers[0].selected[0]), ("answered", 1, &"A".to_string()));
    }

    #[test]
    fn a_diff_has_the_changed_lines_and_some_context() {
        let lines = diff("a\nb\nc\nd\ne\nf\ng", "a\nb\nc\nX\ne\nf\ng");
        let text: Vec<String> = lines.iter().map(|(m, l)| format!("{m}{l}")).collect();
        assert_eq!(text, [" b", " c", "-d", "+X", " e", " f"]);
        assert_eq!(diff("", "new"), [('+', "new".to_string())]);
        assert_eq!(diff("a\na", "a"), [(' ', "a".to_string()), ('-', "a".to_string())]);
    }

    #[test]
    fn a_read_stops_before_an_incomplete_line() {
        let path = std::env::temp_dir().join(format!("kartaro-talk-{}.jsonl", std::process::id()));
        std::fs::write(&path, "{\"n\":1}\nbad\n{\"n\":").expect("write");
        let (events, offset) = read_from(&path, 0).expect("read");
        assert_eq!((events, offset), (vec![json!({"n": 1})], 12));
        std::fs::write(&path, "{\"n\":1}\nbad\n{\"n\":2}\n").expect("write");
        assert_eq!(read_from(&path, offset).expect("read").0, [json!({"n": 2})]);
        std::fs::remove_file(path).expect("remove");
    }
}
