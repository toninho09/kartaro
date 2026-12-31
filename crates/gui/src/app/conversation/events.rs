//! The content of an ACP conversation: the lines of its event file become the items of the view.
//! Doc: docs/gui/agents/conversations.md

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use kartaro_core::config::TalkDetail;
use kartaro_core::schedule::{TimeZone, local_text};
use kartaro_core::usage::count;
use kartaro_core::{Answer, Question, WAKE_PREFIX};
use serde_json::Value;

/// The longest text of a tool call that the view keeps.
const MAX_TEXT: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Item {
    User(String),
    /// The text of the project that the agent got before the first message.
    Context(String),
    Agent(String),
    Thought(String),
    Tool(Tool),
    /// The steps of the agent: the text and the status.
    Plan(Vec<(String, String)>),
    /// The end of a turn that is not normal, or an error.
    Note(String),
    /// A question of the agent with its answers.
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
    /// The kind of ACP, for example `read` or `execute`. Empty: the agent did not tell it.
    pub kind: String,
    pub status: String,
    /// The files of the call, when the agent tells them.
    pub files: Vec<String>,
    pub input: String,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Text(String),
    Diff { path: String, lines: Vec<(char, String)> },
}

/// One command of the agent, from `available_commands_update`.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Command {
    pub name: String,
    pub description: String,
    /// What the agent expects after the name. Empty = none.
    #[allow(dead_code)] // No view shows it yet.
    pub hint: String,
}

/// The items of a conversation, in the order of the file.
#[derive(Default)]
pub(super) struct Log {
    pub items: Vec<Item>,
    /// The setup of the worktree runs, so the agent did not start.
    pub preparing: bool,
    /// The commands in the last list of the agent.
    pub commands: Vec<Command>,
    /// The tokens in the context and its size.
    pub context: Option<(i64, i64)>,
    /// The values of the options `model` and `thought_level` of the agent.
    model: Option<String>,
    effort: Option<String>,
    /// The model that answers, when the agent tells it (only Claude).
    real_model: Option<String>,
    /// The cost of the whole conversation in US dollars, from the agent.
    cost: Option<f64>,
    /// The use and the reset time of each window of the limit of the plan, as in `LIMITS` (only Claude).
    limits: [Option<(f64, i64)>; 2],
    /// The place of each tool call in `items`, by its ID.
    tools: HashMap<String, usize>,
}

impl Log {
    /// Adds one event. Returns the item that is new or changed.
    pub fn apply(&mut self, event: &Value) -> Option<usize> {
        let text = || event["text"].as_str().unwrap_or_default().to_string();
        match event["kind"].as_str()? {
            "user" => self.push(Item::User(text())),
            "context" => self.push(Item::Context(text())),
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
            "worktree_setup" => {
                self.preparing = event["on"] == true;
                None
            }
            "setup" => {
                self.set_options(text_of(&event["model"]), text_of(&event["effort"]));
                None
            }
            _ => None,
        }
    }

    /// `true` when Kartaro sent the last message, not the human.
    pub fn woken(&self) -> bool {
        let last = self.items.iter().rev().find_map(|i| match i {
            Item::User(text) => Some(text),
            _ => None,
        });
        last.is_some_and(|text| text.starts_with(WAKE_PREFIX))
    }

    /// All the options of the agent. A new model makes the model that answered old.
    fn set_options(&mut self, model: Option<String>, effort: Option<String>) {
        if model != self.model {
            self.real_model = None;
        }
        (self.model, self.effort) = (model, effort);
    }

    /// The model, the effort and the context, for the line below the field. Only what is known.
    pub fn facts(&self) -> Vec<String> {
        let model = self.real_model.clone().or_else(|| self.model.clone());
        let context = self
            .context
            .filter(|(_, size)| *size > 0)
            .map(|(used, size)| format!("Context: {}% ({}/{})", used * 100 / size, count(used), count(size)));
        [model, self.effort.clone(), context].into_iter().flatten().collect()
    }

    /// The cost for the line below the field. `None`: not known, or zero.
    pub fn cost_text(&self) -> Option<String> {
        let cost = self.cost.filter(|c| *c > 0.)?;
        Some(if cost < 0.01 { "<$0.01".into() } else { format!("${cost:.2}") })
    }

    /// The use of the limit of the plan and, for the tooltip, the time when each window starts again.
    /// A window that started again after the last update has an old number, so it does not show.
    pub fn limit_text(&self, now: i64, tz: &TimeZone) -> Option<(String, String)> {
        let windows = LIMITS.iter().zip(self.limits).filter_map(|((_, name), window)| {
            let (used, resets) = window.filter(|(_, resets)| *resets > now)?;
            let text = format!("{name}: {:.0}%", used * 100.);
            Some((text, format!("{name} limit starts again at {}", local_text(resets, tz))))
        });
        let (text, times): (Vec<_>, Vec<_>) = windows.unzip();
        (!text.is_empty()).then(|| (text.join(" · "), times.join("\n")))
    }

    /// The items around `ix` that are tool calls or thoughts with nothing between them.
    pub fn work(&self, ix: usize) -> Option<Range<usize>> {
        self.run(ix, |item| matches!(item, Item::Tool(_) | Item::Thought(_)))
    }

    /// The items that show as one line with `ix`. `None`: the item shows itself.
    pub fn group(&self, ix: usize, detail: TalkDetail) -> Option<Range<usize>> {
        let range = self.run(ix, |item| match item {
            Item::Thought(_) => detail != TalkDetail::Full,
            Item::Tool(tool) => match detail {
                TalkDetail::Summary => true,
                TalkDetail::Changes => !tool.has_diff(),
                TalkDetail::Full => false,
            },
            _ => false,
        })?;
        // A thought has its own line already.
        self.items[range.clone()].iter().any(|i| matches!(i, Item::Tool(_))).then_some(range)
    }

    /// The items around `ix` that all pass `test`.
    fn run(&self, ix: usize, test: impl Fn(&Item) -> bool) -> Option<Range<usize>> {
        self.items.get(ix).filter(|i| test(i))?;
        let before = self.items[..ix].iter().rev().take_while(|i| test(i)).count();
        let after = self.items[ix..].iter().take_while(|i| test(i)).count();
        Some(ix - before..ix + after)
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
                if let (Some(used), Some(size)) = (update["used"].as_i64(), update["size"].as_i64()) {
                    self.context = Some((used, size));
                }
                if update["cost"]["currency"] == "USD"
                    && let Some(amount) = update["cost"]["amount"].as_f64()
                {
                    self.cost = Some(amount);
                }
                if let Some(model) = text_of(&update["_meta"]["_claude/model"]) {
                    self.real_model = Some(model);
                }
                let windows = &update["_meta"]["_claude/rateLimit"]["unifiedWindows"];
                for (last, (key, _)) in self.limits.iter_mut().zip(LIMITS) {
                    let window = &windows[key];
                    if let (Some(used), Some(resets)) = (window["utilization"].as_f64(), window["resetsAt"].as_i64()) {
                        *last = Some((used, resets));
                    }
                }
                None
            }
            "available_commands_update" => {
                let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
                let list = update["availableCommands"].as_array()?.iter();
                let command = |c: &Value| {
                    let (name, description) = (text(&c["name"]), text(&c["description"]));
                    Command { name, description, hint: text(&c["input"]["hint"]) }
                };
                self.commands = list.map(command).filter(|c| !c.name.is_empty()).collect();
                None
            }
            "config_option_update" => {
                let options = update["configOptions"].as_array()?;
                let value =
                    |category: &str| text_of(&options.iter().find(|o| o["category"] == category)?["currentValue"]);
                self.set_options(value("model"), value("thought_level"));
                None
            }
            _ => None,
        }
    }
}

/// The windows of the limit of the plan: the key of the Claude adapter and the name on the screen.
const LIMITS: [(&str, &str); 2] = [("five_hour", "5h"), ("seven_day", "Week")];

fn text_of(value: &Value) -> Option<String> {
    value.as_str().filter(|t| !t.is_empty()).map(Into::into)
}

/// The words for one kind of work in the line of a group: the text before the number, one, more than one.
const WORK: [(&str, &str, &str); 6] = [
    ("Read", "file", "files"),
    ("Did", "search", "searches"),
    ("Opened", "web page", "web pages"),
    ("Ran", "command", "commands"),
    ("Changed", "file", "files"),
    ("Used", "tool", "tools"),
];

/// The line of a group, for example `Read 5 files · Ran 2 commands`. A file counts one time. A call that
/// failed does not count, because the agent usually tries again.
pub(super) fn summary(items: &[Item]) -> String {
    let tools = || items.iter().filter_map(|i| if let Item::Tool(t) = i { Some(t) } else { None });
    let mut counts = [0; WORK.len()];
    let mut seen = HashSet::new();
    for tool in tools().filter(|t| t.status != "failed") {
        let work = tool.work();
        let files = tool.changed_files();
        if files.is_empty() || !matches!(work, 0 | 4) {
            counts[work] += 1;
        } else {
            counts[work] += files.into_iter().filter(|f| seen.insert((work, *f))).count();
        }
    }
    if counts.iter().all(|n| *n == 0) {
        counts[WORK.len() - 1] = tools().count();
    }
    let parts = WORK.iter().zip(counts).filter(|(_, n)| *n > 0);
    let parts = parts.map(|((verb, one, more), n)| format!("{verb} {n} {}", if n == 1 { one } else { more }));
    parts.collect::<Vec<_>>().join(" · ")
}

/// One step of the agent in a short list. `done`: `None` for a text.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Step {
    pub done: Option<bool>,
    pub failed: bool,
    pub text: String,
}

/// The steps after the last message to the agent, oldest first.
pub(super) fn steps(items: &[Item]) -> Vec<Step> {
    let from = items.iter().rposition(|i| matches!(i, Item::User(_))).map_or(0, |n| n + 1);
    let last = items.len().saturating_sub(1);
    let step = |(ix, item): (usize, &Item)| {
        let text = |text: &str| Some(Step { done: None, failed: false, text: text.into() });
        match item {
            // The tool of Pi that has the other tools in it.
            Item::Tool(t) if t.title == "codemode" => None,
            Item::Tool(t) => Some(Step { done: Some(!t.open()), failed: t.status == "failed", text: t.label() }),
            Item::Agent(message) => message.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| text(l.trim())),
            Item::Thought(_) if ix == last => text("Thinking…"),
            Item::Note(note) => text(note),
            _ => None,
        }
    };
    items.iter().enumerate().skip(from).filter_map(step).collect()
}

impl Tool {
    /// The title on one line. The tools of the review of a plan have a clear name.
    fn label(&self) -> String {
        let has = |name: &str| self.title.ends_with(name);
        match () {
            _ if has("get_plan") => "Read the plan".into(),
            _ if has("get_memory") => "Read the memory of the project".into(),
            _ if has("review_plan") => "Send the verdict".into(),
            _ if has("revise_draft") => "Send the new draft".into(),
            _ if has("ask_in_chat") || has("wait_for_chat_answer") || has("ask_human") => "Ask you a question".into(),
            _ if self.title.is_empty() => "Tool".into(),
            _ => self.title.split_whitespace().collect::<Vec<_>>().join(" "),
        }
    }

    /// `true` when the call shows the changes of a file.
    pub fn has_diff(&self) -> bool {
        self.parts.iter().any(|p| matches!(p, Part::Diff { .. }))
    }

    /// `true` when the call did not end.
    pub fn open(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "in_progress")
    }

    /// The index in `WORK`.
    fn work(&self) -> usize {
        match self.kind.as_str() {
            _ if self.has_diff() => 4,
            "read" => 0,
            "search" => 1,
            "fetch" => 2,
            "execute" => 3,
            "edit" | "delete" | "move" => 4,
            _ => 5,
        }
    }

    /// The files of the diffs, else the files that the agent told.
    fn changed_files(&self) -> Vec<&str> {
        let diffs =
            self.parts.iter().filter_map(|p| if let Part::Diff { path, .. } = p { Some(path.as_str()) } else { None });
        let diffs: Vec<&str> = diffs.collect();
        if diffs.is_empty() { self.files.iter().map(String::as_str).collect() } else { diffs }
    }

    /// The tool call of a permission request or of an update. A field that is not there does not change.
    pub fn change(&mut self, update: &Value) {
        if let Some(title) = update["title"].as_str() {
            self.title = title.into();
        }
        if let Some(kind) = update["kind"].as_str() {
            self.kind = kind.into();
        }
        if let Some(files) = update["locations"].as_array().filter(|l| !l.is_empty()) {
            self.files = files.iter().filter_map(|l| Some(l["path"].as_str()?.to_string())).collect();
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
    fn the_worktree_setup_has_a_start_and_an_end() {
        let mut log = Log::default();
        for on in [true, false] {
            assert_eq!(log.apply(&json!({"kind": "worktree_setup", "on": on})), None);
            assert_eq!(log.preparing, on);
        }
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
    fn each_list_of_commands_replaces_the_old_one() {
        let list =
            |commands: Value| json!({"sessionUpdate": "available_commands_update", "availableCommands": commands});
        let first = json!([{"name": "old", "description": "a"}]);
        let second = json!([{"name": "compact", "description": "b", "input": {"hint": "focus"}}, {"name": "cost"}]);
        let log = log(&[list(first), list(second)]);
        let command = |name: &str, description: &str, hint: &str| Command {
            name: name.into(),
            description: description.into(),
            hint: hint.into(),
        };
        assert_eq!(log.commands, [command("compact", "b", "focus"), command("cost", "", "")]);
    }

    fn call(id: &str, kind: &str, file: &str) -> Value {
        let locations = if file.is_empty() { json!([]) } else { json!([{"path": file}]) };
        json!({"sessionUpdate": "tool_call", "toolCallId": id, "kind": kind, "status": "completed", "locations": locations})
    }

    fn edit(id: &str, file: &str) -> Value {
        json!({"sessionUpdate": "tool_call_update", "toolCallId": id,
            "content": [{"type": "diff", "path": file, "oldText": "a", "newText": "b"}]})
    }

    fn text(kind: &str) -> Value {
        json!({"sessionUpdate": kind, "content": {"type": "text", "text": "Hm"}})
    }

    #[test]
    fn the_summary_counts_each_kind_of_work() {
        let one = ["read", "search", "fetch", "execute", "delete", "other"].map(|k| call(k, k, ""));
        let one = log(&one);
        assert_eq!(
            summary(&one.items),
            "Read 1 file · Did 1 search · Opened 1 web page · Ran 1 command · Changed 1 file · Used 1 tool"
        );
        let more = ["read", "search", "fetch", "execute", "move", ""];
        let more: Vec<Value> = (0..12).map(|n| call(&n.to_string(), more[n % 6], "")).collect();
        assert_eq!(
            summary(&log(&more).items),
            "Read 2 files · Did 2 searches · Opened 2 web pages · Ran 2 commands · Changed 2 files · Used 2 tools"
        );
    }

    #[test]
    fn the_summary_counts_a_file_one_time_and_no_failed_call() {
        let failed = |id: &str| json!({"sessionUpdate": "tool_call_update", "toolCallId": id, "status": "failed"});
        let log_of = log(&[
            call("a", "read", "x.rs"),
            call("b", "read", "x.rs"),
            call("c", "edit", "x.rs"),
            edit("c", "x.rs"),
            call("d", "other", ""),
            edit("d", "x.rs"),
            call("e", "execute", ""),
            failed("e"),
        ]);
        assert_eq!(summary(&log_of.items), "Read 1 file · Changed 1 file");
        // The line is never empty.
        assert_eq!(summary(&log(&[call("a", "execute", ""), failed("a")]).items), "Used 1 tool");
    }

    #[test]
    fn the_steps_start_after_the_last_message_to_the_agent() {
        let tool = |title: &str, status: &str| {
            Item::Tool(Tool { title: title.into(), status: status.into(), ..Default::default() })
        };
        let items = [
            Item::User("Round 1".into()),
            tool("old", "completed"),
            Item::User("Round 2".into()),
            tool("codemode", "pending"),
            tool("mcp__kartaro__get_plan", "completed"),
            Item::Thought("Hm".into()),
            Item::Agent("One\n\nTwo\n".into()),
            tool("cat  a.rs\nb.rs", "in_progress"),
        ];
        let found = steps(&items);
        let found: Vec<_> = found.iter().map(|s| (s.done, s.text.as_str())).collect();
        assert_eq!(found, [(Some(true), "Read the plan"), (None, "Two"), (Some(false), "cat a.rs b.rs")]);
        assert_eq!(steps(&items[..6]).last().unwrap().text, "Thinking…");
    }

    #[test]
    fn a_group_has_the_work_between_two_messages() {
        let log = log(&[
            text("agent_message_chunk"),
            text("agent_thought_chunk"),
            call("a", "read", ""),
            call("b", "edit", ""),
            // The changes come later.
            edit("b", "x.rs"),
            call("c", "execute", ""),
            text("agent_message_chunk"),
            text("agent_thought_chunk"),
        ]);
        let groups = |detail| (0..log.items.len()).map(|ix| log.group(ix, detail)).collect::<Vec<_>>();
        let all = Some(1..5);
        assert_eq!(groups(TalkDetail::Summary), [None, all.clone(), all.clone(), all.clone(), all, None, None]);
        let (first, last) = (Some(1..3), Some(4..5));
        assert_eq!(groups(TalkDetail::Changes), [None, first.clone(), first, None, last, None, None]);
        assert_eq!(groups(TalkDetail::Full), vec![None; 7]);
        assert_eq!((log.work(3), log.work(6), log.work(0), log.work(9)), (Some(1..5), Some(6..7), None, None));
    }

    #[test]
    fn the_context_of_the_project_is_not_a_part_of_the_message() {
        let mut log = Log::default();
        log.apply(&json!({"kind": "context", "text": "Use tabs."}));
        log.apply(&json!({"kind": "user", "text": "Hello"}));
        assert_eq!(log.items, [Item::Context("Use tabs.".into()), Item::User("Hello".into())]);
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

    fn usage(cost: Value) -> Value {
        json!({"sessionUpdate": "usage_update", "used": 66_000, "size": 1_000_000, "cost": cost})
    }

    fn usd(amount: f64) -> Value {
        usage(json!({"amount": amount, "currency": "USD"}))
    }

    #[test]
    fn the_line_has_the_model_and_the_effort_of_each_source() {
        let mut log = Log::default();
        log.apply(&json!({"kind": "setup", "model": "opus", "effort": "high"}));
        assert_eq!(log.facts(), ["opus", "high"]);

        // The model that answers wins, also with no `used` and `size`.
        let real = json!({"sessionUpdate": "usage_update", "_meta": {"_claude/model": "claude-opus-5-6"}});
        log.apply(&json!({"kind": "update", "update": real}));
        assert_eq!(log.facts(), ["claude-opus-5-6", "high"]);
        // A new start with the same model keeps it.
        log.apply(&json!({"kind": "setup", "model": "opus", "effort": "high"}));
        assert_eq!(log.facts(), ["claude-opus-5-6", "high"]);

        let options = |list: Value| json!({"kind": "update", "update": {"sessionUpdate": "config_option_update", "configOptions": list}});
        log.apply(&options(json!([
            {"id": "m", "category": "model", "currentValue": "sonnet"},
            {"id": "e", "category": "thought_level", "currentValue": "low"},
        ])));
        assert_eq!(log.facts(), ["sonnet", "low"]);
        // A model with no effort levels has no effort option.
        log.apply(&options(json!([{"id": "m", "category": "model", "currentValue": "haiku"}])));
        assert_eq!(log.facts(), ["haiku"]);
    }

    #[test]
    fn the_cost_stays_and_shows_only_when_it_is_more_than_zero() {
        let mut log = log(&[usd(0.27)]);
        assert_eq!(log.facts(), ["Context: 6% (66k/1.0M)"]);
        assert_eq!(log.cost_text().as_deref(), Some("$0.27"));
        // An update with no cost, or with a different currency, keeps the last one.
        for cost in [Value::Null, json!({"amount": 9.0, "currency": "EUR"})] {
            log.apply(&json!({"kind": "update", "update": usage(cost)}));
            assert_eq!(log.cost_text().as_deref(), Some("$0.27"));
        }
        assert_eq!(self::log(&[usd(0.)]).cost_text(), None);
        assert_eq!(self::log(&[usd(0.004)]).cost_text().as_deref(), Some("<$0.01"));
        assert_eq!(self::log(&[usage(json!({"amount": 1.0, "currency": "EUR"}))]).cost_text(), None);
        // An agent with no cost, for example Codex.
        assert_eq!(self::log(&[usage(Value::Null)]).cost_text(), None);
    }

    #[test]
    fn the_limit_of_the_plan_shows_until_its_window_starts_again() {
        let limit = |windows: Value| json!({"sessionUpdate": "usage_update", "_meta": {"_claude/rateLimit": {"unifiedWindows": windows}}});
        let example = limit(json!({
            "five_hour": {"utilization": 0.79, "resetsAt": 1_798_251_600, "status": "allowed"},
            "seven_day": {"utilization": 0.29, "resetsAt": 1_798_466_400, "status": "allowed"},
        }));
        let text = |log: &Log, now| log.limit_text(now, &TimeZone::UTC).map(|(text, _)| text);
        let mut log = log(&[example]);
        let (line, tooltip) = log.limit_text(1_798_000_000, &TimeZone::UTC).unwrap();
        assert_eq!(line, "5h: 79% · Week: 29%");
        assert_eq!(tooltip, "5h limit starts again at 2026-12-26 02:20\nWeek limit starts again at 2026-12-28 14:00");

        // No data, or bad data, keeps the last windows.
        for update in [usd(0.1), limit(json!("bad")), limit(json!({"five_hour": {"utilization": "high"}}))] {
            log.apply(&json!({"kind": "update", "update": update}));
            assert_eq!(text(&log, 1_798_000_000).as_deref(), Some("5h: 79% · Week: 29%"));
        }
        assert_eq!(text(&log, 1_798_251_600).as_deref(), Some("Week: 29%"));
        assert_eq!(text(&log, 1_798_466_400), None);
        assert_eq!(text(&self::log(&[usd(0.1)]), 0), None);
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
